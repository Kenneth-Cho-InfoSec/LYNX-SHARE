//! Port of `core/KeyMap.{h,cpp}`: the built-in actions with LYNX's default chords (`makeActions()`)
//! and `findAction`, the remappable `KeyMap` class (user chords, JSON, platform defaults via
//! `crate::os_keys`, shortcut-set and FL File-key moves, conflicts, function-key bindings) and the
//! F1 shortcut sheet (`sheet`). The chord types and key codes are the chord part of KeyMap, already
//! ported in `lynx-platform::keys`; `Context` is defined here (the platform module has none); the
//! chord text for the screen is `lynx_platform::keytext`. The typing-piano layouts and scan-code
//! places are in `crate::typing_piano`.
//!
//! Each action: stable id, English description (for tr()), its context, its default chords, `while_piano`
//! (a plain printable key that keeps working while the typing piano is on) and `before_piano` (the focused
//! panel takes the key before the typing piano plays it).

use lynx_platform::keys::{self, key, Chord};

/// Where a binding applies: global bindings work everywhere; the others only while that panel has focus.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Context {
    Global,
    ChannelRack,
    PianoRoll,
    Playlist,
    Mixer,
    Browser,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Action {
    pub id: &'static str,
    pub description: &'static str,
    pub context: Context,
    pub defaults: &'static [Chord],
    pub while_piano: bool,
    pub before_piano: bool,
}

pub static ACTIONS: &[Action] = &[
    Action { id: "transport.playStop", description: "Play / stop (back to where playback started)", context: Context::Global, defaults: &[Chord::new(key::SPACE, keys::NONE)], while_piano: false, before_piano: false },
    Action { id: "transport.pause", description: "Play / pause", context: Context::Global, defaults: &[Chord::new(key::SPACE, keys::CTRL)], while_piano: false, before_piano: false },
    Action { id: "transport.playFromStart", description: "Play, or stop at the start of the song or pattern", context: Context::Global, defaults: &[Chord::new(key::SPACE, keys::SHIFT)], while_piano: false, before_piano: false },
    Action { id: "transport.toStart", description: "Move the playback marker to the start of the song or pattern", context: Context::Global, defaults: &[], while_piano: false, before_piano: false },
    Action { id: "transport.toggleMode", description: "Pattern / song mode", context: Context::Global, defaults: &[Chord::new('L' as i32, keys::NONE)], while_piano: true, before_piano: false },
    Action { id: "transport.nextMarker", description: "Jump to the next song marker (Quantize song jumps while playing)", context: Context::Global, defaults: &[Chord::new(key::NUMPAD_MULTIPLY, keys::ALT)], while_piano: false, before_piano: false },
    Action { id: "transport.previousMarker", description: "Jump to the previous song marker", context: Context::Global, defaults: &[Chord::new(key::NUMPAD_DIVIDE, keys::ALT)], while_piano: false, before_piano: false },
    Action { id: "view.typingPiano", description: "Typing keyboard to piano on/off", context: Context::Global, defaults: &[Chord::new('T' as i32, keys::CTRL)], while_piano: false, before_piano: false },
    Action { id: "options.multilink", description: "Multilink to controllers on/off", context: Context::Global, defaults: &[Chord::new('J' as i32, keys::CTRL)], while_piano: false, before_piano: false },
    Action { id: "view.toolbar", description: "Show or hide the toolbar panels", context: Context::Global, defaults: &[Chord::new(key::F11, keys::CTRL)], while_piano: false, before_piano: false },
    Action { id: "view.audioEditor", description: "Open the audio editor", context: Context::Global, defaults: &[], while_piano: false, before_piano: false },
    Action { id: "view.tempoTapper", description: "Tempo tapper (tap the tempo)", context: Context::Global, defaults: &[Chord::new(key::F5, keys::CTRL)], while_piano: false, before_piano: false },
    Action { id: "view.sampleBrowser", description: "Sample browser (separate window)", context: Context::Global, defaults: &[], while_piano: false, before_piano: false },
    Action { id: "view.notes", description: "Show or hide the Notes window (project, track, insert, marker and clip notes)", context: Context::Global, defaults: &[], while_piano: false, before_piano: false },
    Action { id: "channel.soloSelected", description: "Solo the selected channel (from any window)", context: Context::Global, defaults: &[], while_piano: false, before_piano: false },
    Action { id: "automation.lastTweaked", description: "Create automation clip for the last tweaked control", context: Context::Global, defaults: &[], while_piano: false, before_piano: false },
    Action { id: "automation.volume", description: "Create volume automation for the selected channel (Mixer: the selected insert)", context: Context::Global, defaults: &[], while_piano: false, before_piano: false },
    Action { id: "automation.pan", description: "Create pan automation for the selected channel (Mixer: the selected insert)", context: Context::Global, defaults: &[], while_piano: false, before_piano: false },
    Action { id: "panel.playlist", description: "Show, focus or hide the Playlist", context: Context::Global, defaults: &[Chord::new(key::F5, keys::NONE)], while_piano: false, before_piano: false },
    Action { id: "panel.channelRack", description: "Show, focus or hide the Channel Rack", context: Context::Global, defaults: &[Chord::new(key::F6, keys::NONE)], while_piano: false, before_piano: false },
    Action { id: "panel.pianoRoll", description: "Show, focus or hide the Piano Roll", context: Context::Global, defaults: &[Chord::new(key::F7, keys::NONE)], while_piano: false, before_piano: false },
    Action { id: "panel.browser", description: "Show, focus or hide the Browser", context: Context::Global, defaults: &[Chord::new(key::F8, keys::ALT)], while_piano: false, before_piano: false },
    Action { id: "panel.quickAdd", description: "Quick-add palette: instruments and effects (press again to close)", context: Context::Global, defaults: &[], while_piano: false, before_piano: false },
    Action { id: "view.pluginPicker", description: "Plugin picker: every generator and effect, the categories as tabs (press again to close)", context: Context::Global, defaults: &[Chord::new(key::F8, keys::NONE)], while_piano: false, before_piano: false },
    Action { id: "view.projectPicker", description: "Project picker: the patterns and channels (press again to close)", context: Context::Global, defaults: &[Chord::new(key::F8, keys::CTRL)], while_piano: false, before_piano: false },
    Action { id: "panel.mixer", description: "Show, focus or hide the Mixer", context: Context::Global, defaults: &[Chord::new(key::F9, keys::NONE)], while_piano: false, before_piano: false },
    Action { id: "view.pluginDatabase", description: "Plugin database (in the Browser)", context: Context::Global, defaults: &[Chord::new(key::F8, keys::SHIFT)], while_piano: false, before_piano: false },
    Action { id: "view.midiSettings", description: "MIDI settings (press again to close)", context: Context::Global, defaults: &[Chord::new(key::F10, keys::NONE)], while_piano: false, before_piano: false },
    Action { id: "view.projectInfo", description: "Project info (press again to close)", context: Context::Global, defaults: &[Chord::new(key::F11, keys::NONE)], while_piano: false, before_piano: false },
    Action { id: "view.settings", description: "Settings (press again to close)", context: Context::Global, defaults: &[Chord::new(',' as i32, keys::CTRL)], while_piano: false, before_piano: false },
    Action { id: "view.closeWindows", description: "Close all windows (plugins, channel settings, tools)", context: Context::Global, defaults: &[Chord::new(key::F12, keys::NONE)], while_piano: false, before_piano: false },
    Action { id: "view.detailToggle", description: "Clip-launch workflow: show or hide the detail view", context: Context::Global, defaults: &[Chord::new('L' as i32, keys::CTRL | keys::ALT)], while_piano: false, before_piano: false },
    Action { id: "view.detailClip", description: "Clip-launch workflow: clip view", context: Context::Global, defaults: &[Chord::new('3' as i32, keys::CTRL | keys::ALT)], while_piano: false, before_piano: false },
    Action { id: "view.detailDevices", description: "Clip-launch workflow: device view", context: Context::Global, defaults: &[Chord::new('4' as i32, keys::CTRL | keys::ALT)], while_piano: false, before_piano: false },
    Action { id: "view.detailSwitch", description: "Clip-launch workflow: switch between clip view and device view", context: Context::Global, defaults: &[Chord::new(key::TAB, keys::SHIFT)], while_piano: false, before_piano: false },
    Action { id: "view.detailInfo", description: "Clip-launch workflow: show or hide the Info View", context: Context::Global, defaults: &[Chord::new('/' as i32, keys::SHIFT)], while_piano: false, before_piano: false },
    Action { id: "view.hotSwap", description: "Hot-swap: link the Browser to the selected device, instrument or sample (again: end)", context: Context::Global, defaults: &[Chord::new('Q' as i32, keys::NONE)], while_piano: false, before_piano: false },
    Action { id: "view.closePluginWindows", description: "Close all plugin windows", context: Context::Global, defaults: &[Chord::new(key::F12, keys::ALT)], while_piano: false, before_piano: false },
    Action { id: "view.closeUnfocusedWindows", description: "Close all windows except the focused one", context: Context::Global, defaults: &[Chord::new(key::F12, keys::CTRL)], while_piano: false, before_piano: false },
    Action { id: "view.alignChannelEditors", description: "Align all channel editors", context: Context::Global, defaults: &[Chord::new(key::F12, keys::SHIFT)], while_piano: false, before_piano: false },
    Action { id: "view.touchKeyboard", description: "Show or hide the Touch keyboard", context: Context::Global, defaults: &[Chord::new(key::F7, keys::ALT)], while_piano: false, before_piano: false },
    Action { id: "transport.fill", description: "Fill on or off (notes with a Fill condition)", context: Context::Global, defaults: &[], while_piano: false, before_piano: false },
    Action { id: "view.tracker", description: "Show or hide the Tracker (the pattern's notes as rows and channels)", context: Context::Global, defaults: &[Chord::new(key::F7, keys::SHIFT)], while_piano: false, before_piano: false },
    Action { id: "panel.maximisePlaylist", description: "Maximize or restore the Playlist", context: Context::Global, defaults: &[Chord::new(key::ENTER, keys::NONE)], while_piano: false, before_piano: false },
    Action { id: "pattern.next", description: "Next pattern", context: Context::Global, defaults: &[Chord::new(key::NUMPAD_PLUS, keys::NONE)], while_piano: false, before_piano: false },
    Action { id: "pattern.previous", description: "Previous pattern", context: Context::Global, defaults: &[Chord::new(key::NUMPAD_MINUS, keys::NONE)], while_piano: false, before_piano: false },
    Action { id: "pattern.nextEmpty", description: "Next empty pattern (and name it)", context: Context::Global, defaults: &[Chord::new(key::F4, keys::NONE)], while_piano: false, before_piano: false },
    Action { id: "pattern.firstEmpty", description: "First empty pattern (and name it)", context: Context::Global, defaults: &[Chord::new(key::F4, keys::SHIFT)], while_piano: false, before_piano: false },
    Action { id: "pattern.nextEmptyNoName", description: "Next empty pattern (no naming)", context: Context::Global, defaults: &[Chord::new(key::F4, keys::CTRL)], while_piano: false, before_piano: false },
    Action { id: "pattern.rename", description: "Rename and color the pattern", context: Context::Global, defaults: &[Chord::new(key::F2, keys::NONE)], while_piano: false, before_piano: false },
    Action { id: "pattern.insert", description: "Insert an empty pattern before the current one", context: Context::Global, defaults: &[Chord::new(key::INSERT, keys::CTRL | keys::SHIFT)], while_piano: false, before_piano: false },
    Action { id: "pattern.clone", description: "Clone the current pattern", context: Context::Global, defaults: &[Chord::new('C' as i32, keys::CTRL | keys::SHIFT)], while_piano: false, before_piano: false },
    Action { id: "pattern.delete", description: "Delete the current pattern", context: Context::Global, defaults: &[Chord::new(key::DEL, keys::CTRL | keys::SHIFT)], while_piano: false, before_piano: false },
    Action { id: "pattern.moveUp", description: "Move the current pattern up", context: Context::Global, defaults: &[Chord::new(key::UP, keys::CTRL | keys::SHIFT)], while_piano: false, before_piano: false },
    Action { id: "pattern.moveDown", description: "Move the current pattern down", context: Context::Global, defaults: &[Chord::new(key::DOWN, keys::CTRL | keys::SHIFT)], while_piano: false, before_piano: false },
    Action { id: "pattern.openInBrowser", description: "Open the current pattern in the project browser", context: Context::Global, defaults: &[Chord::new('P' as i32, keys::CTRL | keys::SHIFT)], while_piano: false, before_piano: false },
    Action { id: "transport.record", description: "Recording on/off", context: Context::Global, defaults: &[Chord::new('R' as i32, keys::NONE)], while_piano: false, before_piano: false },
    Action { id: "transport.metronome", description: "Metronome on/off", context: Context::Global, defaults: &[Chord::new('M' as i32, keys::CTRL)], while_piano: false, before_piano: false },
    Action { id: "record.countIn", description: "Count-in before recording on/off", context: Context::Global, defaults: &[Chord::new('P' as i32, keys::CTRL)], while_piano: false, before_piano: false },
    Action { id: "record.waitForInput", description: "Recording waits for the first note on/off", context: Context::Global, defaults: &[Chord::new('I' as i32, keys::CTRL)], while_piano: false, before_piano: false },
    Action { id: "record.blend", description: "Blend recorded notes on/off (off: replace)", context: Context::Global, defaults: &[Chord::new('B' as i32, keys::CTRL)], while_piano: false, before_piano: false },
    Action { id: "record.loop", description: "Loop record on/off", context: Context::Global, defaults: &[], while_piano: false, before_piano: false },
    Action { id: "record.stepEdit", description: "Step edit on/off", context: Context::Global, defaults: &[Chord::new('E' as i32, keys::CTRL)], while_piano: false, before_piano: false },
    Action { id: "record.punch", description: "Punch in/out on the loop region on/off", context: Context::Global, defaults: &[], while_piano: false, before_piano: false },
    Action { id: "record.quickAudio", description: "Record audio now: arm the selected insert and record (press again to stop)", context: Context::Global, defaults: &[Chord::new('R' as i32, keys::SHIFT)], while_piano: false, before_piano: false },
    Action { id: "record.captureMidi", description: "Capture MIDI: the notes just played without recording into the pattern", context: Context::Global, defaults: &[Chord::new('R' as i32, keys::CTRL | keys::SHIFT | keys::ALT)], while_piano: false, before_piano: false },
    Action { id: "record.captureAutomation", description: "Capture automation: the moves just made without recording become automation", context: Context::Global, defaults: &[], while_piano: false, before_piano: false },
    Action { id: "file.new", description: "New project", context: Context::Global, defaults: &[Chord::new('N' as i32, keys::CTRL)], while_piano: false, before_piano: false },
    Action { id: "file.open", description: "Open project", context: Context::Global, defaults: &[Chord::new('O' as i32, keys::CTRL)], while_piano: false, before_piano: false },
    Action { id: "file.save", description: "Save project", context: Context::Global, defaults: &[Chord::new('S' as i32, keys::CTRL)], while_piano: false, before_piano: false },
    Action { id: "file.saveAs", description: "Save project as", context: Context::Global, defaults: &[Chord::new('S' as i32, keys::CTRL | keys::SHIFT)], while_piano: false, before_piano: false },
    Action { id: "file.saveNewVersion", description: "Save new version (Song_2, Song_3...)", context: Context::Global, defaults: &[Chord::new('S' as i32, keys::CTRL | keys::ALT)], while_piano: false, before_piano: false },
    Action { id: "file.openProjectFolder", description: "Open the project's folder in the file manager", context: Context::Global, defaults: &[], while_piano: false, before_piano: false },
    Action { id: "file.importAudio", description: "Import audio file...", context: Context::Global, defaults: &[], while_piano: false, before_piano: false },
    Action { id: "file.recent1", description: "Open recent project 1", context: Context::Global, defaults: &[Chord::new('1' as i32, keys::ALT)], while_piano: false, before_piano: false },
    Action { id: "file.recent2", description: "Open recent project 2", context: Context::Global, defaults: &[Chord::new('2' as i32, keys::ALT)], while_piano: false, before_piano: false },
    Action { id: "file.recent3", description: "Open recent project 3", context: Context::Global, defaults: &[Chord::new('3' as i32, keys::ALT)], while_piano: false, before_piano: false },
    Action { id: "file.recent4", description: "Open recent project 4", context: Context::Global, defaults: &[Chord::new('4' as i32, keys::ALT)], while_piano: false, before_piano: false },
    Action { id: "file.recent5", description: "Open recent project 5", context: Context::Global, defaults: &[Chord::new('5' as i32, keys::ALT)], while_piano: false, before_piano: false },
    Action { id: "file.recent6", description: "Open recent project 6", context: Context::Global, defaults: &[Chord::new('6' as i32, keys::ALT)], while_piano: false, before_piano: false },
    Action { id: "file.recent7", description: "Open recent project 7", context: Context::Global, defaults: &[Chord::new('7' as i32, keys::ALT)], while_piano: false, before_piano: false },
    Action { id: "file.recent8", description: "Open recent project 8", context: Context::Global, defaults: &[Chord::new('8' as i32, keys::ALT)], while_piano: false, before_piano: false },
    Action { id: "file.recent9", description: "Open recent project 9", context: Context::Global, defaults: &[Chord::new('9' as i32, keys::ALT)], while_piano: false, before_piano: false },
    Action { id: "file.recent10", description: "Open recent project 10", context: Context::Global, defaults: &[Chord::new('0' as i32, keys::ALT)], while_piano: false, before_piano: false },
    Action { id: "file.export", description: "Export audio", context: Context::Global, defaults: &[Chord::new('R' as i32, keys::CTRL)], while_piano: false, before_piano: false },
    Action { id: "file.exportMp3", description: "Export an MP3 file", context: Context::Global, defaults: &[Chord::new('R' as i32, keys::CTRL | keys::SHIFT)], while_piano: false, before_piano: false },
    Action { id: "file.exportMidi", description: "Export a MIDI file", context: Context::Global, defaults: &[Chord::new('M' as i32, keys::CTRL | keys::SHIFT)], while_piano: false, before_piano: false },
    Action { id: "file.exportMaster", description: "Export and master the project", context: Context::Global, defaults: &[Chord::new('M' as i32, keys::CTRL | keys::ALT)], while_piano: false, before_piano: false },
    Action { id: "file.exit", description: "Exit LYNX SHARE (asks to save the changes first)", context: Context::Global, defaults: &[Chord::new(key::F4, keys::ALT)], while_piano: false, before_piano: false },
    Action { id: "tools.consolidateSelection", description: "Consolidate playlist selection (from selection start)", context: Context::Global, defaults: &[Chord::new('C' as i32, keys::CTRL | keys::ALT)], while_piano: false, before_piano: false },
    Action { id: "tools.consolidateSelectionSongStart", description: "Consolidate playlist selection (from song start)", context: Context::Global, defaults: &[Chord::new('C' as i32, keys::CTRL | keys::SHIFT | keys::ALT)], while_piano: false, before_piano: false },
    Action { id: "edit.undo", description: "Undo", context: Context::Global, defaults: &[Chord::new('Z' as i32, keys::CTRL)], while_piano: false, before_piano: false },
    Action { id: "edit.undoBackwards", description: "Undo backwards", context: Context::Global, defaults: &[Chord::new('Z' as i32, keys::CTRL | keys::ALT)], while_piano: false, before_piano: false },
    Action { id: "edit.redo", description: "Redo", context: Context::Global, defaults: &[Chord::new('Y' as i32, keys::CTRL), Chord::new('Z' as i32, keys::CTRL | keys::SHIFT)], while_piano: false, before_piano: false },
    Action { id: "edit.history", description: "Undo history", context: Context::Global, defaults: &[Chord::new('H' as i32, keys::CTRL | keys::ALT)], while_piano: false, before_piano: false },
    Action { id: "tools.stopSound", description: "Stop sound (all notes off)", context: Context::Global, defaults: &[Chord::new('H' as i32, keys::CTRL)], while_piano: false, before_piano: false },
    Action { id: "help.shortcuts", description: "Shortcut sheet (press again to close)", context: Context::Global, defaults: &[Chord::new(key::F1, keys::NONE)], while_piano: false, before_piano: false },
    Action { id: "help.searchActions", description: "Search every LYNX action and run it", context: Context::Global, defaults: &[], while_piano: false, before_piano: false },
    Action { id: "help.toolsGuide", description: "Tools guide: every window, tool, instrument and effect, with Show me", context: Context::Global, defaults: &[], while_piano: false, before_piano: false },
    Action { id: "tools.analyseSample", description: "Analyse sample: the tempo, key and loudness of an audio file, and use them in the project", context: Context::Global, defaults: &[], while_piano: false, before_piano: false },
    Action { id: "view.commandPalette", description: "Command palette: find and run any command, menu item, LYNX extra or setting", context: Context::Global, defaults: &[Chord::new('Y' as i32, keys::CTRL | keys::SHIFT)], while_piano: false, before_piano: false },
    Action { id: "browser.search", description: "Search the Browser", context: Context::Global, defaults: &[Chord::new('F' as i32, keys::CTRL)], while_piano: false, before_piano: false },
    Action { id: "rack.selectPrevious", description: "Select the channel above", context: Context::ChannelRack, defaults: &[Chord::new(key::UP, keys::NONE)], while_piano: false, before_piano: false },
    Action { id: "rack.selectNext", description: "Select the channel below", context: Context::ChannelRack, defaults: &[Chord::new(key::DOWN, keys::NONE)], while_piano: false, before_piano: false },
    Action { id: "rack.extendUp", description: "Extend the selection up", context: Context::ChannelRack, defaults: &[Chord::new(key::UP, keys::SHIFT)], while_piano: false, before_piano: false },
    Action { id: "rack.extendDown", description: "Extend the selection down", context: Context::ChannelRack, defaults: &[Chord::new(key::DOWN, keys::SHIFT)], while_piano: false, before_piano: false },
    Action { id: "rack.moveUp", description: "Move the selected channels up", context: Context::ChannelRack, defaults: &[Chord::new(key::UP, keys::ALT)], while_piano: false, before_piano: false },
    Action { id: "rack.moveDown", description: "Move the selected channels down", context: Context::ChannelRack, defaults: &[Chord::new(key::DOWN, keys::ALT)], while_piano: false, before_piano: false },
    Action { id: "rack.selectAll", description: "Select all channels", context: Context::ChannelRack, defaults: &[Chord::new('A' as i32, keys::CTRL)], while_piano: false, before_piano: false },
    Action { id: "rack.clone", description: "Clone the selected channels", context: Context::ChannelRack, defaults: &[Chord::new('C' as i32, keys::ALT)], while_piano: false, before_piano: false },
    Action { id: "rack.deleteSelected", description: "Delete the selected channels", context: Context::ChannelRack, defaults: &[Chord::new(key::DEL, keys::ALT)], while_piano: false, before_piano: false },
    Action { id: "rack.shiftDragSelection", description: "Channel rack: Shift+drag on a knob moves every selected channel's, on/off (LYNX)", context: Context::ChannelRack, defaults: &[], while_piano: false, before_piano: false },
    Action { id: "rack.selectionControls", description: "Channel rack: knobs and mute switches act on every selected channel, on/off (LYNX)", context: Context::ChannelRack, defaults: &[], while_piano: false, before_piano: false },
    Action { id: "rack.cut", description: "Cut the selected channels' steps", context: Context::ChannelRack, defaults: &[Chord::new('X' as i32, keys::CTRL)], while_piano: false, before_piano: false },
    Action { id: "rack.copy", description: "Copy the selected channels' steps", context: Context::ChannelRack, defaults: &[Chord::new('C' as i32, keys::CTRL)], while_piano: false, before_piano: false },
    Action { id: "rack.paste", description: "Paste steps into the selected channels", context: Context::ChannelRack, defaults: &[Chord::new('V' as i32, keys::CTRL)], while_piano: false, before_piano: false },
    Action { id: "rack.sendToInserts", description: "Route to free mixer track", context: Context::ChannelRack, defaults: &[Chord::new('L' as i32, keys::CTRL)], while_piano: false, before_piano: false },
    Action { id: "rack.graphEditor", description: "Step graph lanes on/off", context: Context::ChannelRack, defaults: &[Chord::new('K' as i32, keys::CTRL)], while_piano: false, before_piano: false },
    Action { id: "rack.pianoRollView", description: "Piano-roll view of all channels on/off", context: Context::ChannelRack, defaults: &[], while_piano: false, before_piano: false },
    Action { id: "rack.follow", description: "Follow the playhead (page along with the playing step) on/off", context: Context::ChannelRack, defaults: &[], while_piano: false, before_piano: false },
    Action { id: "rack.groupSelected", description: "Put the selected channels in a new filter group", context: Context::ChannelRack, defaults: &[Chord::new('G' as i32, keys::ALT)], while_piano: false, before_piano: false },
    Action { id: "rack.rename", description: "Rename and color the selected channel", context: Context::ChannelRack, defaults: &[Chord::new(key::F2, keys::NONE)], while_piano: false, before_piano: false },
    Action { id: "rack.changeIcon", description: "Change the selected channel's icon", context: Context::ChannelRack, defaults: &[Chord::new(key::F3, keys::NONE)], while_piano: false, before_piano: false },
    Action { id: "rack.rotateLeft", description: "Rotate the selected channels' steps left", context: Context::ChannelRack, defaults: &[Chord::new(key::LEFT, keys::CTRL | keys::SHIFT)], while_piano: false, before_piano: false },
    Action { id: "rack.rotateRight", description: "Rotate the selected channels' steps right", context: Context::ChannelRack, defaults: &[Chord::new(key::RIGHT, keys::CTRL | keys::SHIFT)], while_piano: false, before_piano: false },
    Action { id: "rack.filterPrevious", description: "Previous filter group", context: Context::ChannelRack, defaults: &[Chord::new(key::PAGE_UP, keys::NONE)], while_piano: false, before_piano: false },
    Action { id: "rack.filterNext", description: "Next filter group", context: Context::ChannelRack, defaults: &[Chord::new(key::PAGE_DOWN, keys::NONE)], while_piano: false, before_piano: false },
    Action { id: "rack.mixerSelectors", description: "Show mixer track selectors", context: Context::ChannelRack, defaults: &[Chord::new('M' as i32, keys::ALT)], while_piano: false, before_piano: false },
    Action { id: "rack.zipSelected", description: "Zip selected", context: Context::ChannelRack, defaults: &[Chord::new('Z' as i32, keys::ALT)], while_piano: false, before_piano: false },
    Action { id: "rack.unzipAll", description: "Unzip all", context: Context::ChannelRack, defaults: &[Chord::new('U' as i32, keys::ALT)], while_piano: false, before_piano: false },
    Action { id: "rack.restretchAll", description: "Restretch all", context: Context::ChannelRack, defaults: &[Chord::new('R' as i32, keys::CTRL | keys::ALT)], while_piano: false, before_piano: false },
    Action { id: "pianoRoll.toStart", description: "Move the playback marker to start", context: Context::PianoRoll, defaults: &[Chord::new(key::HOME, keys::NONE)], while_piano: false, before_piano: false },
    Action { id: "pianoRoll.arpeggiate", description: "Arpeggiate...", context: Context::PianoRoll, defaults: &[Chord::new('A' as i32, keys::ALT)], while_piano: false, before_piano: false },
    Action { id: "pianoRoll.strum", description: "Strum...", context: Context::PianoRoll, defaults: &[Chord::new('S' as i32, keys::ALT)], while_piano: false, before_piano: false },
    Action { id: "pianoRoll.flip", description: "Flip...", context: Context::PianoRoll, defaults: &[Chord::new('Y' as i32, keys::ALT)], while_piano: false, before_piano: false },
    Action { id: "pianoRoll.randomise", description: "Randomise...", context: Context::PianoRoll, defaults: &[Chord::new('R' as i32, keys::ALT)], while_piano: false, before_piano: false },
    Action { id: "pianoRoll.scaleLevels", description: "Scale levels...", context: Context::PianoRoll, defaults: &[Chord::new('X' as i32, keys::ALT)], while_piano: false, before_piano: false },
    Action { id: "pianoRoll.limit", description: "Limit to a range...", context: Context::PianoRoll, defaults: &[Chord::new('K' as i32, keys::ALT)], while_piano: false, before_piano: false },
    Action { id: "pianoRoll.quantize", description: "Quantize...", context: Context::PianoRoll, defaults: &[Chord::new('Q' as i32, keys::ALT)], while_piano: false, before_piano: false },
    Action { id: "pianoRoll.chop", description: "Chop...", context: Context::PianoRoll, defaults: &[Chord::new('U' as i32, keys::ALT)], while_piano: false, before_piano: false },
    Action { id: "pianoRoll.liveGridNarrower", description: "Clip-launch editor: narrow the grid", context: Context::PianoRoll, defaults: &[Chord::new('1' as i32, keys::CTRL)], while_piano: false, before_piano: false },
    Action { id: "pianoRoll.liveGridWider", description: "Clip-launch editor: widen the grid", context: Context::PianoRoll, defaults: &[Chord::new('2' as i32, keys::CTRL)], while_piano: false, before_piano: false },
    Action { id: "pianoRoll.liveGridTriplet", description: "Clip-launch editor: triplet grid", context: Context::PianoRoll, defaults: &[Chord::new('3' as i32, keys::CTRL)], while_piano: false, before_piano: false },
    Action { id: "pianoRoll.liveGridSnap", description: "Clip-launch editor: snap to grid", context: Context::PianoRoll, defaults: &[Chord::new('4' as i32, keys::CTRL)], while_piano: false, before_piano: false },
    Action { id: "pianoRoll.liveGridFixed", description: "Clip-launch editor: fixed or adaptive grid", context: Context::PianoRoll, defaults: &[Chord::new('5' as i32, keys::CTRL)], while_piano: false, before_piano: false },
    Action { id: "pianoRoll.liveQuantize", description: "Clip-launch editor: quantize", context: Context::PianoRoll, defaults: &[Chord::new('U' as i32, keys::CTRL)], while_piano: false, before_piano: false },
    Action { id: "pianoRoll.liveQuantizeSettings", description: "Clip-launch editor: quantize settings...", context: Context::PianoRoll, defaults: &[Chord::new('U' as i32, keys::CTRL | keys::SHIFT)], while_piano: false, before_piano: false },
    Action { id: "pianoRoll.flam", description: "Flam...", context: Context::PianoRoll, defaults: &[Chord::new('F' as i32, keys::ALT)], while_piano: false, before_piano: false },
    Action { id: "pianoRoll.claw", description: "Claw machine...", context: Context::PianoRoll, defaults: &[Chord::new('W' as i32, keys::ALT)], while_piano: false, before_piano: false },
    Action { id: "pianoRoll.lfo", description: "LFO...", context: Context::PianoRoll, defaults: &[Chord::new('O' as i32, keys::ALT)], while_piano: false, before_piano: false },
    Action { id: "pianoRoll.articulate", description: "Articulate...", context: Context::PianoRoll, defaults: &[Chord::new('L' as i32, keys::ALT)], while_piano: false, before_piano: false },
    Action { id: "pianoRoll.riffMachine", description: "Riff machine...", context: Context::PianoRoll, defaults: &[Chord::new('E' as i32, keys::ALT)], while_piano: false, before_piano: false },
    Action { id: "pianoRoll.chordProgression", description: "Generate chord progression...", context: Context::PianoRoll, defaults: &[Chord::new('P' as i32, keys::ALT)], while_piano: false, before_piano: false },
    Action { id: "pianoRoll.chordHelper", description: "Chord helper...", context: Context::PianoRoll, defaults: &[], while_piano: false, before_piano: false },
    Action { id: "pianoRoll.runLastScript", description: "Run last script again", context: Context::PianoRoll, defaults: &[Chord::new('Y' as i32, keys::CTRL | keys::ALT)], while_piano: false, before_piano: false },
    Action { id: "pianoRoll.colourSelected", description: "Colour the selected notes with the note colour", context: Context::PianoRoll, defaults: &[Chord::new('C' as i32, keys::ALT)], while_piano: false, before_piano: false },
    Action { id: "pianoRoll.selectByColour", description: "Select the notes of the same colour", context: Context::PianoRoll, defaults: &[Chord::new('C' as i32, keys::SHIFT)], while_piano: false, before_piano: false },
    Action { id: "pianoRoll.invertSelection", description: "Invert the note selection", context: Context::PianoRoll, defaults: &[Chord::new('I' as i32, keys::SHIFT)], while_piano: false, before_piano: false },
    Action { id: "pianoRoll.selectTimeAround", description: "Select time around selection", context: Context::PianoRoll, defaults: &[Chord::new(key::ENTER, keys::CTRL)], while_piano: false, before_piano: false },
    Action { id: "pianoRoll.timePrevious", description: "Select previous time", context: Context::PianoRoll, defaults: &[Chord::new(key::LEFT, keys::CTRL)], while_piano: false, before_piano: false },
    Action { id: "pianoRoll.timeNext", description: "Select next time", context: Context::PianoRoll, defaults: &[Chord::new(key::RIGHT, keys::CTRL)], while_piano: false, before_piano: false },
    Action { id: "pianoRoll.groupNotes", description: "Group the selected notes", context: Context::PianoRoll, defaults: &[Chord::new('G' as i32, keys::SHIFT)], while_piano: false, before_piano: false },
    Action { id: "pianoRoll.ungroupNotes", description: "Ungroup the selected notes", context: Context::PianoRoll, defaults: &[Chord::new('G' as i32, keys::ALT)], while_piano: false, before_piano: false },
    Action { id: "pianoRoll.zoomIn", description: "Zoom in", context: Context::PianoRoll, defaults: &[Chord::new(key::PAGE_UP, keys::NONE)], while_piano: false, before_piano: false },
    Action { id: "pianoRoll.zoomOut", description: "Zoom out", context: Context::PianoRoll, defaults: &[Chord::new(key::PAGE_DOWN, keys::NONE)], while_piano: false, before_piano: false },
    Action { id: "pianoRoll.zoom1", description: "Zoom: one bar", context: Context::PianoRoll, defaults: &[Chord::new('1' as i32, keys::SHIFT)], while_piano: true, before_piano: false },
    Action { id: "pianoRoll.zoom2", description: "Zoom: four bars", context: Context::PianoRoll, defaults: &[Chord::new('2' as i32, keys::SHIFT)], while_piano: true, before_piano: false },
    Action { id: "pianoRoll.zoom3", description: "Zoom: sixteen bars", context: Context::PianoRoll, defaults: &[Chord::new('3' as i32, keys::SHIFT)], while_piano: true, before_piano: false },
    Action { id: "pianoRoll.zoomAll", description: "Zoom to show everything", context: Context::PianoRoll, defaults: &[Chord::new('4' as i32, keys::SHIFT)], while_piano: true, before_piano: false },
    Action { id: "pianoRoll.zoomSelection", description: "Zoom to the selection", context: Context::PianoRoll, defaults: &[Chord::new('5' as i32, keys::SHIFT)], while_piano: true, before_piano: false },
    Action { id: "pianoRoll.previousView", description: "Previous view (before the zoom to the selection)", context: Context::PianoRoll, defaults: &[], while_piano: false, before_piano: false },
    Action { id: "pianoRoll.restoreSelection", description: "Restore selection", context: Context::PianoRoll, defaults: &[], while_piano: false, before_piano: false },
    Action { id: "pianoRoll.centrePlayhead", description: "Centre the view on the playhead", context: Context::PianoRoll, defaults: &[Chord::new('0' as i32, keys::SHIFT)], while_piano: true, before_piano: false },
    Action { id: "pianoRoll.quickQuantize", description: "Quick quantize (starts and lengths)", context: Context::PianoRoll, defaults: &[Chord::new('Q' as i32, keys::CTRL)], while_piano: false, before_piano: false },
    Action { id: "pianoRoll.quantizeStarts", description: "Quantize starts", context: Context::PianoRoll, defaults: &[Chord::new('Q' as i32, keys::SHIFT)], while_piano: true, before_piano: false },
    Action { id: "pianoRoll.quantizeHalf", description: "Quantize starts 50% (halfway to the grid)", context: Context::PianoRoll, defaults: &[], while_piano: false, before_piano: false },
    Action { id: "pianoRoll.discardLengths", description: "Discard lengths", context: Context::PianoRoll, defaults: &[Chord::new('D' as i32, keys::SHIFT)], while_piano: false, before_piano: false },
    Action { id: "pianoRoll.shrinkToGrid", description: "Shrink to grid", context: Context::PianoRoll, defaults: &[], while_piano: false, before_piano: false },
    Action { id: "pianoRoll.follow", description: "Follow the playhead (auto scrolling) on/off", context: Context::PianoRoll, defaults: &[], while_piano: false, before_piano: false },
    Action { id: "pianoRoll.eventPaneAlternate", description: "Event editor: alternate size", context: Context::PianoRoll, defaults: &[Chord::new(key::ENTER, keys::SHIFT)], while_piano: false, before_piano: false },
    Action { id: "pianoRoll.gridHighlights", description: "Note grid highlights on/off", context: Context::PianoRoll, defaults: &[Chord::new('B' as i32, keys::ALT)], while_piano: false, before_piano: false },
    Action { id: "pianoRoll.backgroundWave", description: "Background waveform on/off", context: Context::PianoRoll, defaults: &[Chord::new('N' as i32, keys::ALT)], while_piano: false, before_piano: false },
    Action { id: "pianoRoll.showChordName", description: "Show chord name for selection on/off", context: Context::PianoRoll, defaults: &[], while_piano: false, before_piano: false },
    Action { id: "pianoRoll.songBarsRuler", description: "Piano roll ruler: song bars on/off", context: Context::PianoRoll, defaults: &[], while_piano: false, before_piano: false },
    Action { id: "pianoRoll.shiftSelectsInDraw", description: "Piano roll: Shift selects with the Draw tool too, and only adds, on/off (LYNX)", context: Context::PianoRoll, defaults: &[], while_piano: false, before_piano: false },
    Action { id: "pianoRoll.stackedLanes", description: "Piano roll: stacked controller lanes on/off (LYNX)", context: Context::PianoRoll, defaults: &[], while_piano: false, before_piano: false },
    Action { id: "pianoRoll.selectRandomOne", description: "Select one at random", context: Context::PianoRoll, defaults: &[Chord::new('R' as i32, keys::SHIFT)], while_piano: true, before_piano: false },
    Action { id: "pianoRoll.selectRandomMore", description: "Select more at random", context: Context::PianoRoll, defaults: &[Chord::new('M' as i32, keys::SHIFT)], while_piano: true, before_piano: false },
    Action { id: "pianoRoll.selectOddSteps", description: "Select odd (swung) notes", context: Context::PianoRoll, defaults: &[Chord::new('O' as i32, keys::SHIFT)], while_piano: true, before_piano: false },
    Action { id: "pianoRoll.stampNone", description: "Stamp: none (single notes)", context: Context::PianoRoll, defaults: &[Chord::new('N' as i32, keys::SHIFT)], while_piano: true, before_piano: false },
    Action { id: "pianoRoll.insertSpace", description: "Insert space (the time selection)", context: Context::PianoRoll, defaults: &[Chord::new(key::INSERT, keys::CTRL)], while_piano: false, before_piano: false },
    Action { id: "pianoRoll.sliceInsertSpace", description: "Slice & insert space", context: Context::PianoRoll, defaults: &[Chord::new(key::INSERT, keys::CTRL | keys::ALT)], while_piano: false, before_piano: false },
    Action { id: "pianoRoll.deleteSpace", description: "Delete space (the time selection)", context: Context::PianoRoll, defaults: &[Chord::new(key::DEL, keys::CTRL)], while_piano: false, before_piano: false },
    Action { id: "pianoRoll.trimSpace", description: "Trim to the time selection", context: Context::PianoRoll, defaults: &[], while_piano: false, before_piano: false },
    Action { id: "pianoRoll.deleteAll", description: "Delete all the channel's notes", context: Context::PianoRoll, defaults: &[], while_piano: false, before_piano: false },
    Action { id: "pianoRoll.insertControllerValue", description: "Insert current controller value", context: Context::PianoRoll, defaults: &[Chord::new('I' as i32, keys::CTRL)], while_piano: false, before_piano: false },
    Action { id: "pianoRoll.importMidi", description: "Import MIDI file...", context: Context::PianoRoll, defaults: &[Chord::new('M' as i32, keys::CTRL)], while_piano: false, before_piano: false },
    Action { id: "pianoRoll.exportMidi", description: "Export as MIDI file...", context: Context::PianoRoll, defaults: &[Chord::new('M' as i32, keys::CTRL | keys::SHIFT)], while_piano: false, before_piano: false },
    Action { id: "pianoRoll.pasteMidiClipboard", description: "Paste from MIDI clipboard...", context: Context::PianoRoll, defaults: &[Chord::new('V' as i32, keys::CTRL | keys::SHIFT)], while_piano: false, before_piano: false },
    Action { id: "pianoRoll.copyMidiClipboard", description: "Copy to MIDI clipboard", context: Context::PianoRoll, defaults: &[], while_piano: false, before_piano: false },
    Action { id: "pianoRoll.openScore", description: "Open score...", context: Context::PianoRoll, defaults: &[], while_piano: false, before_piano: false },
    Action { id: "pianoRoll.saveScore", description: "Save score as...", context: Context::PianoRoll, defaults: &[], while_piano: false, before_piano: false },
    Action { id: "pianoRoll.browseScores", description: "Browse scores", context: Context::PianoRoll, defaults: &[], while_piano: false, before_piano: false },
    Action { id: "pianoRoll.markerAdd", description: "Pattern time markers: Add one...", context: Context::PianoRoll, defaults: &[Chord::new('T' as i32, keys::ALT)], while_piano: false, before_piano: false },
    Action { id: "pianoRoll.markerAuto", description: "Pattern time markers: Add auto", context: Context::PianoRoll, defaults: &[Chord::new('T' as i32, keys::CTRL)], while_piano: false, before_piano: false },
    Action { id: "pianoRoll.markerSignature", description: "Pattern time markers: Add time signature change...", context: Context::PianoRoll, defaults: &[Chord::new('T' as i32, keys::SHIFT | keys::ALT)], while_piano: false, before_piano: false },
    Action { id: "pianoRoll.tool.pencil", description: "Tool: Draw", context: Context::PianoRoll, defaults: &[Chord::new('P' as i32, keys::NONE)], while_piano: false, before_piano: false },
    Action { id: "pianoRoll.tool.brush", description: "Tool: Paint", context: Context::PianoRoll, defaults: &[Chord::new('B' as i32, keys::NONE)], while_piano: false, before_piano: false },
    Action { id: "pianoRoll.tool.drumPaint", description: "Tool: Paint drum sequencer", context: Context::PianoRoll, defaults: &[Chord::new('N' as i32, keys::NONE)], while_piano: false, before_piano: false },
    Action { id: "pianoRoll.tool.eraser", description: "Tool: Delete", context: Context::PianoRoll, defaults: &[Chord::new('D' as i32, keys::NONE)], while_piano: false, before_piano: false },
    Action { id: "pianoRoll.tool.mute", description: "Tool: Mute", context: Context::PianoRoll, defaults: &[Chord::new('T' as i32, keys::NONE)], while_piano: false, before_piano: false },
    Action { id: "pianoRoll.tool.knife", description: "Tool: Slice", context: Context::PianoRoll, defaults: &[Chord::new('C' as i32, keys::NONE)], while_piano: false, before_piano: false },
    Action { id: "pianoRoll.tool.lasso", description: "Tool: Select", context: Context::PianoRoll, defaults: &[Chord::new('E' as i32, keys::NONE)], while_piano: false, before_piano: false },
    Action { id: "pianoRoll.tool.zoom", description: "Tool: Zoom", context: Context::PianoRoll, defaults: &[Chord::new('Z' as i32, keys::NONE)], while_piano: false, before_piano: false },
    Action { id: "pianoRoll.tool.listen", description: "Tool: Playback", context: Context::PianoRoll, defaults: &[Chord::new('Y' as i32, keys::NONE)], while_piano: false, before_piano: false },
    Action { id: "pianoRoll.slide", description: "Slide notes on/off (new notes)", context: Context::PianoRoll, defaults: &[Chord::new('S' as i32, keys::NONE)], while_piano: false, before_piano: false },
    Action { id: "pianoRoll.scaleSnap", description: "Snap notes to the scale on/off", context: Context::PianoRoll, defaults: &[], while_piano: false, before_piano: false },
    Action { id: "pianoRoll.previousChannel", description: "Previous channel", context: Context::PianoRoll, defaults: &[Chord::new('G' as i32, keys::NONE)], while_piano: false, before_piano: false },
    Action { id: "pianoRoll.nextChannel", description: "Next channel", context: Context::PianoRoll, defaults: &[Chord::new('K' as i32, keys::NONE)], while_piano: false, before_piano: false },
    Action { id: "pianoRoll.previousChannelWithNotes", description: "Previous channel with notes", context: Context::PianoRoll, defaults: &[Chord::new('H' as i32, keys::NONE)], while_piano: false, before_piano: false },
    Action { id: "pianoRoll.nextChannelWithNotes", description: "Next channel with notes", context: Context::PianoRoll, defaults: &[Chord::new('J' as i32, keys::NONE)], while_piano: false, before_piano: false },
    Action { id: "pianoRoll.selectAll", description: "Select all notes", context: Context::PianoRoll, defaults: &[Chord::new('A' as i32, keys::CTRL)], while_piano: false, before_piano: false },
    Action { id: "pianoRoll.copy", description: "Copy the selected notes", context: Context::PianoRoll, defaults: &[Chord::new('C' as i32, keys::CTRL)], while_piano: false, before_piano: false },
    Action { id: "pianoRoll.cut", description: "Cut the selected notes (all when none is selected)", context: Context::PianoRoll, defaults: &[Chord::new('X' as i32, keys::CTRL)], while_piano: false, before_piano: false },
    Action { id: "pianoRoll.paste", description: "Paste notes", context: Context::PianoRoll, defaults: &[Chord::new('V' as i32, keys::CTRL)], while_piano: false, before_piano: false },
    Action { id: "pianoRoll.duplicate", description: "Duplicate the selected notes (to the right)", context: Context::PianoRoll, defaults: &[Chord::new('B' as i32, keys::CTRL)], while_piano: false, before_piano: false },
    Action { id: "pianoRoll.portamento", description: "Portamento on/off (the selected notes)", context: Context::PianoRoll, defaults: &[Chord::new('P' as i32, keys::CTRL)], while_piano: false, before_piano: false },
    Action { id: "pianoRoll.deselect", description: "Deselect (notes and time)", context: Context::PianoRoll, defaults: &[Chord::new('D' as i32, keys::CTRL)], while_piano: false, before_piano: false },
    Action { id: "pianoRoll.muteNotes", description: "Mute the selected notes (all when none is selected)", context: Context::PianoRoll, defaults: &[Chord::new('M' as i32, keys::ALT)], while_piano: false, before_piano: false },
    Action { id: "pianoRoll.unmuteNotes", description: "Unmute the selected notes (all when none is selected)", context: Context::PianoRoll, defaults: &[Chord::new('M' as i32, keys::SHIFT | keys::ALT)], while_piano: false, before_piano: false },
    Action { id: "pianoRoll.transposeUp", description: "Transpose up (the selected notes, a semitone)", context: Context::PianoRoll, defaults: &[Chord::new(key::UP, keys::SHIFT)], while_piano: false, before_piano: false },
    Action { id: "pianoRoll.transposeDown", description: "Transpose down (the selected notes, a semitone)", context: Context::PianoRoll, defaults: &[Chord::new(key::DOWN, keys::SHIFT)], while_piano: false, before_piano: false },
    Action { id: "pianoRoll.octaveUp", description: "Transpose one octave up (the selected notes)", context: Context::PianoRoll, defaults: &[Chord::new(key::UP, keys::CTRL)], while_piano: false, before_piano: false },
    Action { id: "pianoRoll.octaveDown", description: "Transpose one octave down (the selected notes)", context: Context::PianoRoll, defaults: &[Chord::new(key::DOWN, keys::CTRL)], while_piano: false, before_piano: false },
    Action { id: "pianoRoll.shiftLeft", description: "Shift left (the selected notes, one grid step)", context: Context::PianoRoll, defaults: &[Chord::new(key::LEFT, keys::SHIFT)], while_piano: false, before_piano: false },
    Action { id: "pianoRoll.shiftRight", description: "Shift right (the selected notes, one grid step)", context: Context::PianoRoll, defaults: &[Chord::new(key::RIGHT, keys::SHIFT)], while_piano: false, before_piano: false },
    Action { id: "pianoRoll.arrowUp", description: "Up arrow: scroll up (FL), or transpose the selected notes up", context: Context::PianoRoll, defaults: &[Chord::new(key::UP, keys::NONE)], while_piano: false, before_piano: false },
    Action { id: "pianoRoll.arrowDown", description: "Down arrow: scroll down (FL), or transpose the selected notes down", context: Context::PianoRoll, defaults: &[Chord::new(key::DOWN, keys::NONE)], while_piano: false, before_piano: false },
    Action { id: "pianoRoll.arrowLeft", description: "Left arrow: scroll left (FL), or shift the selected notes left", context: Context::PianoRoll, defaults: &[Chord::new(key::LEFT, keys::NONE)], while_piano: false, before_piano: false },
    Action { id: "pianoRoll.arrowRight", description: "Right arrow: scroll right (FL), or shift the selected notes right", context: Context::PianoRoll, defaults: &[Chord::new(key::RIGHT, keys::NONE)], while_piano: false, before_piano: false },
    Action { id: "playlist.zoomIn", description: "Zoom in", context: Context::Playlist, defaults: &[Chord::new(key::PAGE_UP, keys::NONE)], while_piano: false, before_piano: false },
    Action { id: "playlist.zoomOut", description: "Zoom out", context: Context::Playlist, defaults: &[Chord::new(key::PAGE_DOWN, keys::NONE)], while_piano: false, before_piano: false },
    Action { id: "playlist.zoom1", description: "Zoom: one bar", context: Context::Playlist, defaults: &[Chord::new('1' as i32, keys::SHIFT), Chord::new('1' as i32, keys::NONE)], while_piano: true, before_piano: false },
    Action { id: "playlist.zoom2", description: "Zoom: four bars", context: Context::Playlist, defaults: &[Chord::new('2' as i32, keys::SHIFT), Chord::new('2' as i32, keys::NONE)], while_piano: true, before_piano: false },
    Action { id: "playlist.zoom3", description: "Zoom: sixteen bars", context: Context::Playlist, defaults: &[Chord::new('3' as i32, keys::SHIFT), Chord::new('3' as i32, keys::NONE)], while_piano: true, before_piano: false },
    Action { id: "playlist.zoomAll", description: "Zoom to show everything", context: Context::Playlist, defaults: &[Chord::new('4' as i32, keys::SHIFT), Chord::new('4' as i32, keys::NONE)], while_piano: true, before_piano: false },
    Action { id: "playlist.zoomSelection", description: "Zoom to the selection", context: Context::Playlist, defaults: &[Chord::new('5' as i32, keys::SHIFT), Chord::new('5' as i32, keys::NONE)], while_piano: true, before_piano: false },
    Action { id: "playlist.previousView", description: "Previous view (before the zoom to the selection)", context: Context::Playlist, defaults: &[], while_piano: false, before_piano: false },
    Action { id: "playlist.restoreSelection", description: "Restore selection", context: Context::Playlist, defaults: &[], while_piano: false, before_piano: false },
    Action { id: "playlist.centrePlayhead", description: "Centre the view on the playhead", context: Context::Playlist, defaults: &[Chord::new('0' as i32, keys::SHIFT)], while_piano: true, before_piano: false },
    Action { id: "playlist.rippleDelete", description: "Delete the selected clips and close the gaps", context: Context::Playlist, defaults: &[Chord::new(key::DEL, keys::SHIFT)], while_piano: false, before_piano: false },
    Action { id: "playlist.ripple", description: "Ripple editing on/off", context: Context::Playlist, defaults: &[Chord::new('S' as i32, keys::SHIFT)], while_piano: false, before_piano: false },
    Action { id: "playlist.autoCrossfades", description: "Automatic crossfades (current project) on/off", context: Context::Playlist, defaults: &[], while_piano: false, before_piano: false },
    Action { id: "playlist.linkTracks", description: "Link Playlist tracks to mixer tracks: route track N to insert N (current project) on/off", context: Context::Playlist, defaults: &[], while_piano: false, before_piano: false },
    Action { id: "playlist.trackInserts", description: "Show insert effects on linked tracks on/off", context: Context::Playlist, defaults: &[], while_piano: false, before_piano: false },
    Action { id: "playlist.showHiddenTracks", description: "Show hidden tracks on/off", context: Context::Playlist, defaults: &[], while_piano: false, before_piano: false },
    Action { id: "playlist.hideUnusedTracks", description: "Hide unused tracks", context: Context::Playlist, defaults: &[], while_piano: false, before_piano: false },
    Action { id: "playlist.patternBlocks", description: "Pattern blocks (current project) on/off", context: Context::Playlist, defaults: &[], while_piano: false, before_piano: false },
    Action { id: "playlist.automationLanes", description: "Automation lanes on/off", context: Context::Playlist, defaults: &[], while_piano: false, before_piano: false },
    Action { id: "playlist.wheelZones", description: "Wheel: scroll over the track headers, zoom over the arrangement on/off", context: Context::Playlist, defaults: &[], while_piano: false, before_piano: false },
    Action { id: "playlist.addStretchMarker", description: "Add a stretch marker at the mouse", context: Context::Playlist, defaults: &[], while_piano: false, before_piano: false },
    Action { id: "playlist.stretchLonger", description: "Stretch the selected audio clips one grid step longer", context: Context::Playlist, defaults: &[], while_piano: false, before_piano: false },
    Action { id: "playlist.stretchShorter", description: "Stretch the selected audio clips one grid step shorter", context: Context::Playlist, defaults: &[], while_piano: false, before_piano: false },
    Action { id: "playlist.stretchLongerFine", description: "Stretch the selected audio clips a tenth of a grid step longer", context: Context::Playlist, defaults: &[], while_piano: false, before_piano: false },
    Action { id: "playlist.stretchShorterFine", description: "Stretch the selected audio clips a tenth of a grid step shorter", context: Context::Playlist, defaults: &[], while_piano: false, before_piano: false },
    Action { id: "editing.tempTools", description: "Hold a tool key for a temporary tool on/off", context: Context::Playlist, defaults: &[], while_piano: false, before_piano: false },
    Action { id: "playlist.pointerClick", description: "Pointer click (a click on an empty spot selects and moves the song position) on/off", context: Context::Playlist, defaults: &[], while_piano: false, before_piano: false },
    Action { id: "playlist.clipLanes", description: "Automation clips as lanes under their tracks on/off", context: Context::Playlist, defaults: &[], while_piano: false, before_piano: false },
    Action { id: "playlist.headerWidth", description: "Drag the track header column's right edge to widen it on/off", context: Context::Playlist, defaults: &[], while_piano: false, before_piano: false },
    Action { id: "playlist.midiDrop", description: "MIDI files dropped on the Playlist become pattern clips on/off", context: Context::Playlist, defaults: &[], while_piano: false, before_piano: false },
    Action { id: "playlist.clipsToLanes", description: "Move automation clips into their tracks' lanes", context: Context::Playlist, defaults: &[], while_piano: false, before_piano: false },
    Action { id: "playlist.lanesToClips", description: "Turn automation lanes back into clips", context: Context::Playlist, defaults: &[], while_piano: false, before_piano: false },
    Action { id: "playlist.selectedClipsToLanes", description: "Move the selected automation clips into their tracks' lanes", context: Context::Playlist, defaults: &[], while_piano: false, before_piano: false },
    Action { id: "playlist.laneRangeToClip", description: "Make an automation clip from the time selection of the selected track's lanes", context: Context::Playlist, defaults: &[], while_piano: false, before_piano: false },
    Action { id: "layout.trackOnly", description: "Track-only mode on/off", context: Context::Playlist, defaults: &[], while_piano: false, before_piano: false },
    Action { id: "layout.convertTrackOnly", description: "Convert project to Track-only", context: Context::Playlist, defaults: &[], while_piano: false, before_piano: false },
    Action { id: "playlist.pickerPanel", description: "Picker panel on / off", context: Context::Playlist, defaults: &[Chord::new('P' as i32, keys::ALT)], while_piano: false, before_piano: false },
    Action { id: "playlist.blocksToClips", description: "Turn pattern blocks into clips", context: Context::Playlist, defaults: &[], while_piano: false, before_piano: false },
    Action { id: "playlist.selectTimeAround", description: "Select time around selection", context: Context::Playlist, defaults: &[Chord::new(key::ENTER, keys::CTRL)], while_piano: false, before_piano: false },
    Action { id: "playlist.swipeSelectionToComp", description: "Send the time selection of the take lane to its comp", context: Context::Playlist, defaults: &[], while_piano: false, before_piano: false },
    Action { id: "playlist.timePrevious", description: "Select previous time", context: Context::Playlist, defaults: &[Chord::new(key::LEFT, keys::CTRL)], while_piano: false, before_piano: false },
    Action { id: "playlist.timeNext", description: "Select next time", context: Context::Playlist, defaults: &[Chord::new(key::RIGHT, keys::CTRL)], while_piano: false, before_piano: false },
    Action { id: "playlist.nextTransient", description: "Song position to the next transient of the selected audio clips", context: Context::Playlist, defaults: &[], while_piano: false, before_piano: false },
    Action { id: "playlist.prevTransient", description: "Song position to the previous transient of the selected audio clips", context: Context::Playlist, defaults: &[], while_piano: false, before_piano: false },
    Action { id: "playlist.extendToNextTransient", description: "Extend the time selection to the next transient", context: Context::Playlist, defaults: &[], while_piano: false, before_piano: false },
    Action { id: "playlist.extendToPrevTransient", description: "Extend the time selection to the previous transient", context: Context::Playlist, defaults: &[], while_piano: false, before_piano: false },
    Action { id: "audioEditor.nextTransient", description: "Audio editor / Clip View: cursor to the next transient", context: Context::Global, defaults: &[], while_piano: false, before_piano: false },
    Action { id: "audioEditor.prevTransient", description: "Audio editor / Clip View: cursor to the previous transient", context: Context::Global, defaults: &[], while_piano: false, before_piano: false },
    Action { id: "audioEditor.extendToNextTransient", description: "Audio editor / Clip View: extend the selection to the next transient", context: Context::Global, defaults: &[], while_piano: false, before_piano: false },
    Action { id: "audioEditor.extendToPrevTransient", description: "Audio editor / Clip View: extend the selection to the previous transient", context: Context::Global, defaults: &[], while_piano: false, before_piano: false },
    Action { id: "playlist.markerAdd", description: "Time markers: Add one...", context: Context::Playlist, defaults: &[Chord::new('T' as i32, keys::ALT)], while_piano: false, before_piano: false },
    Action { id: "playlist.markerAuto", description: "Time markers: Add auto", context: Context::Playlist, defaults: &[Chord::new('T' as i32, keys::CTRL)], while_piano: false, before_piano: false },
    Action { id: "playlist.markerSignature", description: "Time markers: Add time signature change...", context: Context::Playlist, defaults: &[Chord::new('T' as i32, keys::SHIFT | keys::ALT)], while_piano: false, before_piano: false },
    Action { id: "playlist.markerLoop", description: "Time markers: Place loop", context: Context::Playlist, defaults: &[Chord::new('T' as i32, keys::SHIFT)], while_piano: false, before_piano: false },
    Action { id: "playlist.pitchClipsDown", description: "Pitch selected audio clips one semitone down", context: Context::Playlist, defaults: &[Chord::new('7' as i32, keys::NONE), Chord::new('7' as i32, keys::SHIFT)], while_piano: true, before_piano: true },
    Action { id: "playlist.pitchClipsUp", description: "Pitch selected audio clips one semitone up", context: Context::Playlist, defaults: &[Chord::new('8' as i32, keys::NONE), Chord::new('8' as i32, keys::SHIFT)], while_piano: true, before_piano: true },
    Action { id: "playlist.reverseClips", description: "Reverse selected audio clips", context: Context::Playlist, defaults: &[Chord::new('9' as i32, keys::NONE), Chord::new('9' as i32, keys::SHIFT), Chord::new('9' as i32, keys::CTRL), Chord::new('9' as i32, keys::CTRL | keys::SHIFT), Chord::new('9' as i32, keys::CTRL | keys::ALT)], while_piano: true, before_piano: true },
    Action { id: "playlist.pitchClipsDownIncremental", description: "Pitch selected audio clips down, one semitone more for each (incremental)", context: Context::Playlist, defaults: &[Chord::new('7' as i32, keys::CTRL), Chord::new('7' as i32, keys::CTRL | keys::SHIFT), Chord::new('7' as i32, keys::CTRL | keys::ALT)], while_piano: false, before_piano: false },
    Action { id: "playlist.pitchClipsUpIncremental", description: "Pitch selected audio clips up, one semitone more for each (incremental)", context: Context::Playlist, defaults: &[Chord::new('8' as i32, keys::CTRL), Chord::new('8' as i32, keys::CTRL | keys::SHIFT), Chord::new('8' as i32, keys::CTRL | keys::ALT)], while_piano: false, before_piano: false },
    Action { id: "playlist.quantizeStarts", description: "Quantize the clips' starts", context: Context::Playlist, defaults: &[Chord::new('Q' as i32, keys::CTRL)], while_piano: false, before_piano: false },
    Action { id: "playlist.quantizeHalf", description: "Quantize the clips' starts 50% (halfway to the grid)", context: Context::Playlist, defaults: &[], while_piano: false, before_piano: false },
    Action { id: "playlist.follow", description: "Follow the playhead (auto scrolling) on/off", context: Context::Playlist, defaults: &[], while_piano: false, before_piano: false },
    Action { id: "playlist.tool.pencil", description: "Tool: Draw", context: Context::Playlist, defaults: &[Chord::new('P' as i32, keys::NONE)], while_piano: false, before_piano: false },
    Action { id: "playlist.tool.brush", description: "Tool: Paint", context: Context::Playlist, defaults: &[Chord::new('B' as i32, keys::NONE)], while_piano: false, before_piano: false },
    Action { id: "playlist.tool.eraser", description: "Tool: Delete", context: Context::Playlist, defaults: &[Chord::new('D' as i32, keys::NONE)], while_piano: false, before_piano: false },
    Action { id: "playlist.tool.mute", description: "Tool: Mute", context: Context::Playlist, defaults: &[Chord::new('T' as i32, keys::NONE)], while_piano: false, before_piano: false },
    Action { id: "playlist.tool.knife", description: "Tool: Slice", context: Context::Playlist, defaults: &[Chord::new('C' as i32, keys::NONE)], while_piano: false, before_piano: false },
    Action { id: "playlist.tool.lasso", description: "Tool: Select", context: Context::Playlist, defaults: &[Chord::new('E' as i32, keys::NONE)], while_piano: false, before_piano: false },
    Action { id: "playlist.tool.zoom", description: "Tool: Zoom", context: Context::Playlist, defaults: &[Chord::new('Z' as i32, keys::NONE)], while_piano: false, before_piano: false },
    Action { id: "playlist.tool.listen", description: "Tool: Playback", context: Context::Playlist, defaults: &[Chord::new('Y' as i32, keys::NONE)], while_piano: false, before_piano: false },
    Action { id: "playlist.tool.slip", description: "Tool: Slip", context: Context::Playlist, defaults: &[Chord::new('S' as i32, keys::NONE)], while_piano: false, before_piano: false },
    Action { id: "playlist.snapToggle", description: "Snap on/off (the main snap)", context: Context::Playlist, defaults: &[Chord::new(key::BACKSPACE, keys::NONE)], while_piano: false, before_piano: false },
    Action { id: "playlist.changeIcon", description: "Change the selected tracks' icon", context: Context::Playlist, defaults: &[Chord::new(key::F3, keys::NONE)], while_piano: false, before_piano: false },
    Action { id: "pianoRoll.snapToggle", description: "Snap on/off (the main snap)", context: Context::PianoRoll, defaults: &[Chord::new(key::BACKSPACE, keys::NONE)], while_piano: false, before_piano: false },
    Action { id: "snap.toggle", description: "Snap on/off, from any window (the main snap)", context: Context::Global, defaults: &[], while_piano: false, before_piano: false },
    Action { id: "playlist.performanceMode", description: "Performance mode on/off (launch the clips before the Start marker)", context: Context::Playlist, defaults: &[Chord::new('P' as i32, keys::CTRL)], while_piano: false, before_piano: false },
    Action { id: "playlist.zoomPerformance", description: "Zoom on the performance clips", context: Context::Playlist, defaults: &[Chord::new('6' as i32, keys::SHIFT)], while_piano: true, before_piano: false },
    Action { id: "playlist.perfClipProgress", description: "Show the performance clips' progress", context: Context::Playlist, defaults: &[], while_piano: false, before_piano: false },
    Action { id: "playlist.perfTrackProgress", description: "Show the performance tracks' progress", context: Context::Playlist, defaults: &[], while_piano: false, before_piano: false },
    Action { id: "playlist.mergePatternClips", description: "Merge pattern clips", context: Context::Playlist, defaults: &[Chord::new('G' as i32, keys::CTRL)], while_piano: false, before_piano: false },
    Action { id: "playlist.mergeSimilarClips", description: "Merge similar pattern clips", context: Context::Playlist, defaults: &[Chord::new('G' as i32, keys::CTRL | keys::SHIFT)], while_piano: false, before_piano: false },
    Action { id: "playlist.mergeAutomationClips", description: "Merge automation clips", context: Context::Playlist, defaults: &[Chord::new('G' as i32, keys::CTRL | keys::ALT)], while_piano: false, before_piano: false },
    Action { id: "playlist.cloneTracks", description: "Clone selected playlist track(s)", context: Context::Playlist, defaults: &[Chord::new('B' as i32, keys::CTRL | keys::SHIFT)], while_piano: false, before_piano: false },
    Action { id: "playlist.muteTracks", description: "Mute / unmute the selected playlist track(s)", context: Context::Playlist, defaults: &[], while_piano: false, before_piano: false },
    Action { id: "playlist.soloTrack", description: "Solo / unsolo the selected playlist track", context: Context::Playlist, defaults: &[], while_piano: false, before_piano: false },
    Action { id: "playlist.makeUnique", description: "Make the selected clips unique", context: Context::Playlist, defaults: &[Chord::new('V' as i32, keys::CTRL | keys::SHIFT)], while_piano: false, before_piano: false },
    Action { id: "playlist.muteClips", description: "Mute the selected clips (all when none is selected)", context: Context::Playlist, defaults: &[Chord::new('M' as i32, keys::ALT)], while_piano: false, before_piano: false },
    Action { id: "playlist.unmuteClips", description: "Unmute the selected clips (all when none is selected)", context: Context::Playlist, defaults: &[Chord::new('M' as i32, keys::SHIFT | keys::ALT)], while_piano: false, before_piano: false },
    Action { id: "playlist.stretchMode", description: "Stretch audio when resizing audio clips on/off", context: Context::Playlist, defaults: &[Chord::new('M' as i32, keys::SHIFT)], while_piano: false, before_piano: false },
    Action { id: "playlist.createVariants", description: "Create variants when stretching audio clips on/off", context: Context::Playlist, defaults: &[], while_piano: false, before_piano: false },
    Action { id: "playlist.lockAllToContent", description: "Lock all playlist tracks to content", context: Context::Playlist, defaults: &[], while_piano: false, before_piano: false },
    Action { id: "playlist.unlockAllFromContent", description: "Unlock all playlist tracks from content", context: Context::Playlist, defaults: &[], while_piano: false, before_piano: false },
    Action { id: "playlist.resetEmptyTracks", description: "Reset empty playlist tracks", context: Context::Playlist, defaults: &[], while_piano: false, before_piano: false },
    Action { id: "playlist.collapseAllGroups", description: "Collapse all grouped tracks", context: Context::Playlist, defaults: &[], while_piano: false, before_piano: false },
    Action { id: "playlist.expandAllGroups", description: "Expand all grouped tracks", context: Context::Playlist, defaults: &[], while_piano: false, before_piano: false },
    Action { id: "playlist.purgeUnusedAudio", description: "Purge unused audio clips", context: Context::Playlist, defaults: &[], while_piano: false, before_piano: false },
    Action { id: "playlist.shiftLeft", description: "Shift the selected clips left (one snap step)", context: Context::Playlist, defaults: &[Chord::new(key::LEFT, keys::SHIFT)], while_piano: false, before_piano: false },
    Action { id: "playlist.shiftRight", description: "Shift the selected clips right (one snap step)", context: Context::Playlist, defaults: &[Chord::new(key::RIGHT, keys::SHIFT)], while_piano: false, before_piano: false },
    Action { id: "playlist.shiftUp", description: "Shift the selected clips up (one track)", context: Context::Playlist, defaults: &[Chord::new(key::UP, keys::SHIFT)], while_piano: false, before_piano: false },
    Action { id: "playlist.shiftDown", description: "Shift the selected clips down (one track)", context: Context::Playlist, defaults: &[Chord::new(key::DOWN, keys::SHIFT)], while_piano: false, before_piano: false },
    Action { id: "playlist.moveTrackUp", description: "Move the selected tracks up", context: Context::Playlist, defaults: &[Chord::new(key::UP, keys::ALT)], while_piano: false, before_piano: false },
    Action { id: "playlist.moveTrackDown", description: "Move the selected tracks down", context: Context::Playlist, defaults: &[Chord::new(key::DOWN, keys::ALT)], while_piano: false, before_piano: false },
    Action { id: "playlist.arrowUp", description: "Up arrow: scroll up a track (FL)", context: Context::Playlist, defaults: &[Chord::new(key::UP, keys::NONE)], while_piano: false, before_piano: false },
    Action { id: "playlist.arrowDown", description: "Down arrow: scroll down a track (FL)", context: Context::Playlist, defaults: &[Chord::new(key::DOWN, keys::NONE)], while_piano: false, before_piano: false },
    Action { id: "playlist.nudgeLeft", description: "Nudge the selected clips left (fine step, no snap)", context: Context::Playlist, defaults: &[Chord::new(key::LEFT, keys::ALT), Chord::new(key::LEFT, keys::ALT | keys::SHIFT)], while_piano: false, before_piano: false },
    Action { id: "playlist.nudgeRight", description: "Nudge the selected clips right (fine step, no snap)", context: Context::Playlist, defaults: &[Chord::new(key::RIGHT, keys::ALT), Chord::new(key::RIGHT, keys::ALT | keys::SHIFT)], while_piano: false, before_piano: false },
    Action { id: "playlist.sliceInsertSpace", description: "Slice & insert space", context: Context::Playlist, defaults: &[Chord::new(key::INSERT, keys::CTRL | keys::ALT)], while_piano: false, before_piano: false },
    Action { id: "playlist.sliceAtMouse", description: "Slice the clip under the mouse (at the nearest grid line)", context: Context::Playlist, defaults: &[Chord::new(key::INSERT, keys::NONE)], while_piano: false, before_piano: false },
    Action { id: "playlist.trimSpace", description: "Trim selection (keep only the time selection)", context: Context::Playlist, defaults: &[], while_piano: false, before_piano: false },
    Action { id: "playlist.splitAtPlayhead", description: "Cut clips at the song position (the selected ones, else every clip there)", context: Context::Playlist, defaults: &[], while_piano: false, before_piano: false },
    Action { id: "playlist.loopSwitch", description: "Loop the time selection on/off (the range stays)", context: Context::Playlist, defaults: &[], while_piano: false, before_piano: false },
    Action { id: "playlist.loopHalve", description: "Halve the time selection", context: Context::Playlist, defaults: &[], while_piano: false, before_piano: false },
    Action { id: "playlist.loopDouble", description: "Double the time selection", context: Context::Playlist, defaults: &[], while_piano: false, before_piano: false },
    Action { id: "playlist.duplicateTime", description: "Duplicate time", context: Context::Playlist, defaults: &[], while_piano: false, before_piano: false },
    Action { id: "playlist.duplicateLinked", description: "Duplicate the selected clips as linked copies (track clips share their notes)", context: Context::Playlist, defaults: &[Chord::new('B' as i32, keys::CTRL | keys::ALT)], while_piano: false, before_piano: false },
    Action { id: "playlist.cutTime", description: "Cut time", context: Context::Playlist, defaults: &[], while_piano: false, before_piano: false },
    Action { id: "playlist.copyTime", description: "Copy time", context: Context::Playlist, defaults: &[], while_piano: false, before_piano: false },
    Action { id: "playlist.pasteTime", description: "Paste time", context: Context::Playlist, defaults: &[], while_piano: false, before_piano: false },
    Action { id: "playlist.cropClips", description: "Crop the selected clips to the time selection", context: Context::Playlist, defaults: &[], while_piano: false, before_piano: false },
    Action { id: "playlist.automationFollowsClips", description: "Automation follows clips on/off", context: Context::Playlist, defaults: &[], while_piano: false, before_piano: false },
    Action { id: "playlist.deselect", description: "Deselect (clips and time)", context: Context::Playlist, defaults: &[Chord::new('D' as i32, keys::CTRL)], while_piano: false, before_piano: false },
    Action { id: "playlist.selectAll", description: "Select all (clips and time)", context: Context::Playlist, defaults: &[Chord::new('A' as i32, keys::CTRL)], while_piano: false, before_piano: false },
    Action { id: "playlist.copy", description: "Copy the selected clips", context: Context::Playlist, defaults: &[Chord::new('C' as i32, keys::CTRL)], while_piano: false, before_piano: false },
    Action { id: "playlist.cut", description: "Cut the selected clips", context: Context::Playlist, defaults: &[Chord::new('X' as i32, keys::CTRL)], while_piano: false, before_piano: false },
    Action { id: "playlist.paste", description: "Paste clips", context: Context::Playlist, defaults: &[Chord::new('V' as i32, keys::CTRL)], while_piano: false, before_piano: false },
    Action { id: "playlist.duplicate", description: "Duplicate the selected clips (to the right)", context: Context::Playlist, defaults: &[Chord::new('B' as i32, keys::CTRL)], while_piano: false, before_piano: false },
    Action { id: "playlist.selectBySource", description: "Select by selected source", context: Context::Playlist, defaults: &[Chord::new('C' as i32, keys::SHIFT)], while_piano: false, before_piano: false },
    Action { id: "playlist.invertSelection", description: "Invert selection", context: Context::Playlist, defaults: &[Chord::new('I' as i32, keys::SHIFT)], while_piano: false, before_piano: false },
    Action { id: "playlist.makeUniqueAsSample", description: "Make the selected audio clips unique as samples", context: Context::Playlist, defaults: &[], while_piano: false, before_piano: false },
    Action { id: "playlist.toStart", description: "Move the playback marker to start", context: Context::Playlist, defaults: &[Chord::new(key::HOME, keys::NONE)], while_piano: false, before_piano: false },
    Action { id: "playlist.leftResizing", description: "Allow resizing clips from the left on/off", context: Context::Playlist, defaults: &[Chord::new(key::HOME, keys::CTRL | keys::ALT)], while_piano: false, before_piano: false },
    Action { id: "playlist.wheelNudging", description: "Nudge clips with Shift+mouse wheel on/off", context: Context::Playlist, defaults: &[], while_piano: false, before_piano: false },
    Action { id: "playlist.manualFades", description: "Create new clips with manual fades on/off", context: Context::Playlist, defaults: &[], while_piano: false, before_piano: false },
    Action { id: "playlist.snapFadeHandles", description: "Snap fade handles on/off", context: Context::Playlist, defaults: &[], while_piano: false, before_piano: false },
    Action { id: "playlist.magicLasso", description: "Magic lasso (circle clips with the mouse to select them) on/off", context: Context::Playlist, defaults: &[], while_piano: false, before_piano: false },
    Action { id: "browser.previous", description: "Previous file (preview)", context: Context::Browser, defaults: &[Chord::new(key::UP, keys::NONE)], while_piano: false, before_piano: false },
    Action { id: "browser.next", description: "Next file (preview)", context: Context::Browser, defaults: &[Chord::new(key::DOWN, keys::NONE)], while_piano: false, before_piano: false },
    Action { id: "browser.swapPrevious", description: "Previous file into the selected channel", context: Context::Browser, defaults: &[Chord::new(key::UP, keys::SHIFT)], while_piano: false, before_piano: false },
    Action { id: "browser.swapNext", description: "Next file into the selected channel", context: Context::Browser, defaults: &[Chord::new(key::DOWN, keys::SHIFT)], while_piano: false, before_piano: false },
    Action { id: "browser.load", description: "Load the file into the selected channel", context: Context::Browser, defaults: &[Chord::new(key::ENTER, keys::NONE)], while_piano: false, before_piano: false },
    Action { id: "browser.previewLive", description: "Preview the selected file (Clip-launch layout)", context: Context::Browser, defaults: &[Chord::new(key::ENTER, keys::SHIFT)], while_piano: false, before_piano: false },
    Action { id: "browser.closeFolder", description: "Close the folder (or go to the parent folder)", context: Context::Browser, defaults: &[Chord::new(key::LEFT, keys::NONE)], while_piano: false, before_piano: false },
    Action { id: "browser.openFolder", description: "Open the folder", context: Context::Browser, defaults: &[Chord::new(key::RIGHT, keys::NONE)], while_piano: false, before_piano: false },
    Action { id: "browser.rename", description: "Rename the selected plugin (Plugin database)", context: Context::Browser, defaults: &[], while_piano: false, before_piano: false },
    Action { id: "browser.findNext", description: "Next search match", context: Context::Browser, defaults: &[Chord::new(key::F3, keys::NONE)], while_piano: false, before_piano: false },
    Action { id: "browser.findPrevious", description: "Previous search match", context: Context::Browser, defaults: &[Chord::new(key::F2, keys::NONE), Chord::new(key::F3, keys::SHIFT)], while_piano: false, before_piano: false },
    Action { id: "browser.historyBack", description: "Previous location", context: Context::Browser, defaults: &[Chord::new(key::BACKSPACE, keys::NONE), Chord::new('[' as i32, keys::CTRL)], while_piano: false, before_piano: false },
    Action { id: "browser.historyForward", description: "Next location", context: Context::Browser, defaults: &[Chord::new(key::BACKSPACE, keys::SHIFT), Chord::new(']' as i32, keys::CTRL)], while_piano: false, before_piano: false },
    Action { id: "browser.collapseAll", description: "Collapse structure (close every folder)", context: Context::Browser, defaults: &[Chord::new(key::UP, keys::CTRL)], while_piano: false, before_piano: false },
    Action { id: "browser.paste", description: "Paste files copied in the file manager into the selected folder", context: Context::Browser, defaults: &[Chord::new('V' as i32, keys::CTRL)], while_piano: false, before_piano: false },
    Action { id: "browser.collection1", description: "Collection 1 (Starred): add or remove the selected item", context: Context::Browser, defaults: &[Chord::new('1' as i32, keys::NONE)], while_piano: false, before_piano: false },
    Action { id: "browser.collection2", description: "Collection 2: add or remove the selected item", context: Context::Browser, defaults: &[Chord::new('2' as i32, keys::NONE)], while_piano: false, before_piano: false },
    Action { id: "browser.collection3", description: "Collection 3: add or remove the selected item", context: Context::Browser, defaults: &[Chord::new('3' as i32, keys::NONE)], while_piano: false, before_piano: false },
    Action { id: "browser.collection4", description: "Collection 4: add or remove the selected item", context: Context::Browser, defaults: &[Chord::new('4' as i32, keys::NONE)], while_piano: false, before_piano: false },
    Action { id: "browser.collection5", description: "Collection 5: add or remove the selected item", context: Context::Browser, defaults: &[Chord::new('5' as i32, keys::NONE)], while_piano: false, before_piano: false },
    Action { id: "browser.collection6", description: "Collection 6: add or remove the selected item", context: Context::Browser, defaults: &[Chord::new('6' as i32, keys::NONE)], while_piano: false, before_piano: false },
    Action { id: "browser.collection7", description: "Collection 7: add or remove the selected item", context: Context::Browser, defaults: &[Chord::new('7' as i32, keys::NONE)], while_piano: false, before_piano: false },
    Action { id: "browser.clearCollections", description: "Remove the selected item from every collection", context: Context::Browser, defaults: &[Chord::new('0' as i32, keys::NONE)], while_piano: false, before_piano: false },
    Action { id: "mixer.moveLeft", description: "Move the selected inserts left", context: Context::Mixer, defaults: &[Chord::new(key::LEFT, keys::ALT)], while_piano: false, before_piano: false },
    Action { id: "mixer.moveRight", description: "Move the selected inserts right", context: Context::Mixer, defaults: &[Chord::new(key::RIGHT, keys::ALT)], while_piano: false, before_piano: false },
    Action { id: "mixer.selectPrevious", description: "Select the previous mixer track", context: Context::Mixer, defaults: &[Chord::new(key::LEFT, keys::NONE), Chord::new(key::LEFT, keys::CTRL), Chord::new(key::LEFT, keys::SHIFT)], while_piano: false, before_piano: false },
    Action { id: "mixer.selectNext", description: "Select the next mixer track", context: Context::Mixer, defaults: &[Chord::new(key::RIGHT, keys::NONE), Chord::new(key::RIGHT, keys::CTRL), Chord::new(key::RIGHT, keys::SHIFT)], while_piano: false, before_piano: false },
    Action { id: "mixer.linkChannels", description: "Route selected channels to this track", context: Context::Mixer, defaults: &[Chord::new('L' as i32, keys::CTRL)], while_piano: false, before_piano: false },
    Action { id: "mixer.linkChannelsFrom", description: "Route selected channels starting from this track", context: Context::Mixer, defaults: &[Chord::new('L' as i32, keys::CTRL | keys::SHIFT)], while_piano: false, before_piano: false },
    Action { id: "mixer.selectLinkedChannels", description: "Select the channels linked to the selected insert", context: Context::Mixer, defaults: &[Chord::new('L' as i32, keys::ALT)], while_piano: false, before_piano: false },
    Action { id: "mixer.waveforms", description: "Waveforms instead of the peak meters", context: Context::Mixer, defaults: &[Chord::new('W' as i32, keys::ALT)], while_piano: false, before_piano: false },
    Action { id: "mixer.rename", description: "Rename, color and icon of the selected mixer track", context: Context::Mixer, defaults: &[Chord::new(key::F2, keys::NONE)], while_piano: false, before_piano: false },
    Action { id: "mixer.changeIcon", description: "Change the selected mixer track's icon", context: Context::Mixer, defaults: &[Chord::new(key::F3, keys::NONE)], while_piano: false, before_piano: false },
    Action { id: "mixer.audioEditor", description: "Open the audio editor", context: Context::Mixer, defaults: &[Chord::new('E' as i32, keys::CTRL)], while_piano: false, before_piano: false },
    Action { id: "mixer.audioEditorRecord", description: "Open the audio editor and record", context: Context::Mixer, defaults: &[Chord::new('E' as i32, keys::SHIFT)], while_piano: false, before_piano: false },
    Action { id: "mixer.saveTrackState", description: "Save the selected mixer track's state as...", context: Context::Mixer, defaults: &[Chord::new('S' as i32, keys::CTRL | keys::SHIFT)], while_piano: false, before_piano: false },
    Action { id: "mixer.soloSelected", description: "Solo the selected mixer track(s)", context: Context::Mixer, defaults: &[Chord::new('S' as i32, keys::NONE)], while_piano: false, before_piano: false },
    Action { id: "mixer.altSoloSelected", description: "Alt solo the selected mixer track(s) (with the tracks that feed them)", context: Context::Mixer, defaults: &[Chord::new('S' as i32, keys::ALT)], while_piano: false, before_piano: false },
    Action { id: "mixer.renderArmed", description: "Disk recording: render the armed tracks to wave file(s)", context: Context::Mixer, defaults: &[Chord::new('R' as i32, keys::ALT)], while_piano: false, before_piano: false },
    Action { id: "mixer.renderSelected", description: "Disk recording: render the selected tracks to wave file(s)", context: Context::Mixer, defaults: &[Chord::new('R' as i32, keys::SHIFT | keys::ALT)], while_piano: false, before_piano: false },
    Action { id: "mixer.deleteTracks", description: "Delete the selected mixer tracks", context: Context::Mixer, defaults: &[Chord::new(key::DEL, keys::NONE)], while_piano: false, before_piano: false },
    Action { id: "mixer.deleteEffect", description: "Delete the selected effect slot's plugin", context: Context::Mixer, defaults: &[], while_piano: false, before_piano: false },
    Action { id: "mixer.unsoloAll", description: "Un-solo all / restore (mixer)", context: Context::Global, defaults: &[], while_piano: false, before_piano: false },
    Action { id: "mixer.unmuteAll", description: "Un-mute all / restore (mixer)", context: Context::Global, defaults: &[], while_piano: false, before_piano: false },
    Action { id: "mixer.inputMonitoring", description: "Input monitoring on/off (selected mixer track)", context: Context::Global, defaults: &[], while_piano: false, before_piano: false },
    Action { id: "pattern.select1", description: "Select pattern {0}", context: Context::Global, defaults: &[Chord::new(key::NUMPAD1, keys::NONE)], while_piano: false, before_piano: false },
    Action { id: "pattern.select2", description: "Select pattern {0}", context: Context::Global, defaults: &[Chord::new(key::NUMPAD2, keys::NONE)], while_piano: false, before_piano: false },
    Action { id: "pattern.select3", description: "Select pattern {0}", context: Context::Global, defaults: &[Chord::new(key::NUMPAD3, keys::NONE)], while_piano: false, before_piano: false },
    Action { id: "pattern.select4", description: "Select pattern {0}", context: Context::Global, defaults: &[Chord::new(key::NUMPAD4, keys::NONE)], while_piano: false, before_piano: false },
    Action { id: "pattern.select5", description: "Select pattern {0}", context: Context::Global, defaults: &[Chord::new(key::NUMPAD5, keys::NONE)], while_piano: false, before_piano: false },
    Action { id: "pattern.select6", description: "Select pattern {0}", context: Context::Global, defaults: &[Chord::new(key::NUMPAD6, keys::NONE)], while_piano: false, before_piano: false },
    Action { id: "pattern.select7", description: "Select pattern {0}", context: Context::Global, defaults: &[Chord::new(key::NUMPAD7, keys::NONE)], while_piano: false, before_piano: false },
    Action { id: "pattern.select8", description: "Select pattern {0}", context: Context::Global, defaults: &[Chord::new(key::NUMPAD8, keys::NONE)], while_piano: false, before_piano: false },
    Action { id: "pattern.select9", description: "Select pattern {0}", context: Context::Global, defaults: &[Chord::new(key::NUMPAD9, keys::NONE)], while_piano: false, before_piano: false },
    Action { id: "playlist.jumpMarker1", description: "Jump to time marker {0}", context: Context::Playlist, defaults: &[], while_piano: false, before_piano: false },
    Action { id: "playlist.jumpMarker2", description: "Jump to time marker {0}", context: Context::Playlist, defaults: &[], while_piano: false, before_piano: false },
    Action { id: "playlist.jumpMarker3", description: "Jump to time marker {0}", context: Context::Playlist, defaults: &[], while_piano: false, before_piano: false },
    Action { id: "playlist.jumpMarker4", description: "Jump to time marker {0}", context: Context::Playlist, defaults: &[], while_piano: false, before_piano: false },
    Action { id: "playlist.jumpMarker5", description: "Jump to time marker {0}", context: Context::Playlist, defaults: &[], while_piano: false, before_piano: false },
    Action { id: "playlist.jumpMarker6", description: "Jump to time marker {0}", context: Context::Playlist, defaults: &[], while_piano: false, before_piano: false },
    Action { id: "playlist.jumpMarker7", description: "Jump to time marker {0}", context: Context::Playlist, defaults: &[], while_piano: false, before_piano: false },
    Action { id: "playlist.jumpMarker8", description: "Jump to time marker {0}", context: Context::Playlist, defaults: &[], while_piano: false, before_piano: false },
    Action { id: "playlist.jumpMarker9", description: "Jump to time marker {0}", context: Context::Playlist, defaults: &[], while_piano: false, before_piano: false },
    Action { id: "rack.mute1", description: "Mute or unmute channel {0}", context: Context::ChannelRack, defaults: &[Chord::new('1' as i32, keys::NONE)], while_piano: false, before_piano: false },
    Action { id: "rack.solo1", description: "Solo channel {0}", context: Context::ChannelRack, defaults: &[Chord::new('1' as i32, keys::CTRL)], while_piano: false, before_piano: false },
    Action { id: "rack.mute2", description: "Mute or unmute channel {0}", context: Context::ChannelRack, defaults: &[Chord::new('2' as i32, keys::NONE)], while_piano: false, before_piano: false },
    Action { id: "rack.solo2", description: "Solo channel {0}", context: Context::ChannelRack, defaults: &[Chord::new('2' as i32, keys::CTRL)], while_piano: false, before_piano: false },
    Action { id: "rack.mute3", description: "Mute or unmute channel {0}", context: Context::ChannelRack, defaults: &[Chord::new('3' as i32, keys::NONE)], while_piano: false, before_piano: false },
    Action { id: "rack.solo3", description: "Solo channel {0}", context: Context::ChannelRack, defaults: &[Chord::new('3' as i32, keys::CTRL)], while_piano: false, before_piano: false },
    Action { id: "rack.mute4", description: "Mute or unmute channel {0}", context: Context::ChannelRack, defaults: &[Chord::new('4' as i32, keys::NONE)], while_piano: false, before_piano: false },
    Action { id: "rack.solo4", description: "Solo channel {0}", context: Context::ChannelRack, defaults: &[Chord::new('4' as i32, keys::CTRL)], while_piano: false, before_piano: false },
    Action { id: "rack.mute5", description: "Mute or unmute channel {0}", context: Context::ChannelRack, defaults: &[Chord::new('5' as i32, keys::NONE)], while_piano: false, before_piano: false },
    Action { id: "rack.solo5", description: "Solo channel {0}", context: Context::ChannelRack, defaults: &[Chord::new('5' as i32, keys::CTRL)], while_piano: false, before_piano: false },
    Action { id: "rack.mute6", description: "Mute or unmute channel {0}", context: Context::ChannelRack, defaults: &[Chord::new('6' as i32, keys::NONE)], while_piano: false, before_piano: false },
    Action { id: "rack.solo6", description: "Solo channel {0}", context: Context::ChannelRack, defaults: &[Chord::new('6' as i32, keys::CTRL)], while_piano: false, before_piano: false },
    Action { id: "rack.mute7", description: "Mute or unmute channel {0}", context: Context::ChannelRack, defaults: &[Chord::new('7' as i32, keys::NONE)], while_piano: false, before_piano: false },
    Action { id: "rack.solo7", description: "Solo channel {0}", context: Context::ChannelRack, defaults: &[Chord::new('7' as i32, keys::CTRL)], while_piano: false, before_piano: false },
    Action { id: "rack.mute8", description: "Mute or unmute channel {0}", context: Context::ChannelRack, defaults: &[Chord::new('8' as i32, keys::NONE)], while_piano: false, before_piano: false },
    Action { id: "rack.solo8", description: "Solo channel {0}", context: Context::ChannelRack, defaults: &[Chord::new('8' as i32, keys::CTRL)], while_piano: false, before_piano: false },
    Action { id: "rack.mute9", description: "Mute or unmute channel {0}", context: Context::ChannelRack, defaults: &[Chord::new('9' as i32, keys::NONE)], while_piano: false, before_piano: false },
    Action { id: "rack.solo9", description: "Solo channel {0}", context: Context::ChannelRack, defaults: &[Chord::new('9' as i32, keys::CTRL)], while_piano: false, before_piano: false },
    Action { id: "rack.mute10", description: "Mute or unmute channel {0}", context: Context::ChannelRack, defaults: &[Chord::new('0' as i32, keys::NONE)], while_piano: false, before_piano: false },
    Action { id: "rack.solo10", description: "Solo channel {0}", context: Context::ChannelRack, defaults: &[Chord::new('0' as i32, keys::CTRL)], while_piano: false, before_piano: false },
];

/// The built-in actions with LYNX's default chords, in the C++ table's order.
pub fn actions() -> &'static [Action] {
    ACTIONS
}

/// The built-in action with this id, or none (the C++ `findAction`: a linear scan of `actions()`).
pub fn find_action(id: &str) -> Option<&'static Action> {
    ACTIONS.iter().find(|a| a.id == id)
}

// --- the remappable KeyMap class (core/KeyMap.{h,cpp}) -----------------------------------------------------

use crate::os_keys;
use crate::typing_piano;
use lynx_platform::keytext;
use lynx_platform::modmap::Os;
use lynx_platform::os_keys_ui::Platform;
use lynx_platform::shortcut_manager::{self, ShortcutSet};

pub const FILE_VERSION: i32 = 2; // keys.json's "$keymap" (round 190uk)

pub fn shortcut_set_id(set: ShortcutSet) -> &'static str {
    shortcut_manager::shortcut_set_id(set)
}

pub fn shortcut_set_from_id(id: &str) -> ShortcutSet {
    shortcut_manager::shortcut_set_from_id(id)
}

pub fn shortcut_set_name(set: ShortcutSet) -> &'static str {
    shortcut_manager::shortcut_set_name(set)
}

fn contexts_meet(a: Context, b: Context) -> bool {
    a == b || a == Context::Global || b == Context::Global
}

fn context_index(c: Context) -> usize {
    match c {
        Context::Global => 0,
        Context::ChannelRack => 1,
        Context::PianoRoll => 2,
        Context::Playlist => 3,
        Context::Mixer => 4,
        Context::Browser => 5,
    }
}

// tiny JSON reader for {"id": "chord" | ["chord", ...], ...}
struct Json {
    chars: Vec<char>,
    i: usize,
}

impl Json {
    fn new(s: &str) -> Self {
        Self { chars: s.chars().collect(), i: 0 }
    }

    fn skip(&mut self) {
        while self.i < self.chars.len() && self.chars[self.i].is_whitespace() {
            self.i += 1;
        }
    }

    fn eat(&mut self, c: char) -> bool {
        self.skip();
        if self.i < self.chars.len() && self.chars[self.i] == c {
            self.i += 1;
            true
        } else {
            false
        }
    }

    fn string(&mut self) -> Option<String> {
        self.skip();
        if self.i >= self.chars.len() || self.chars[self.i] != '"' {
            return None;
        }
        let mut out = String::new();
        self.i += 1;
        while self.i < self.chars.len() {
            let c = self.chars[self.i];
            self.i += 1;
            if c == '"' {
                return Some(out);
            }
            if c == '\\' && self.i < self.chars.len() {
                let n = self.chars[self.i];
                self.i += 1;
                out.push(match n {
                    'n' => '\n',
                    't' => '\t',
                    other => other,
                });
            } else {
                out.push(c);
            }
        }
        None
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Binding {
    pub chord: Chord,
    pub action_id: String,
    pub context: Context,
}

/// The remappable key map: every action's current chords, its platform's defaults, and which
/// actions the user set himself. `KeyMap::new()` is FL's reference platform (the app sets the
/// platform it runs on); `with_platform` builds another platform's defaults.
pub struct KeyMap {
    plat: Platform,
    plat_defaults: Vec<Vec<Chord>>, // parallel to ACTIONS: FL's defaults on this platform
    moved_taken: Vec<Chord>,        // keys moved here for this platform that one of the user's own bindings already uses
    chords: Vec<Vec<Chord>>,        // parallel to ACTIONS
    user_set: Vec<bool>,            // parallel to ACTIONS: set by set_chords / load_json (the user's own keys)
    fl_file: bool,
    key_set: ShortcutSet,
    ctrl_n_taken_by_user: bool, // (set by set_fl_file_keys: one of the user's own bindings uses Ctrl+N)
    loading: bool,
}

impl KeyMap {
    pub fn new() -> Self {
        Self::with_platform(Platform::fl_reference())
    }

    pub fn with_platform(p: Platform) -> Self {
        let all: Vec<(&str, Context, &[Chord])> = ACTIONS.iter().map(|a| (a.id, a.context, a.defaults)).collect();
        let plat_defaults = os_keys::platform_defaults(&all, p);
        let mut map = Self {
            plat: p,
            plat_defaults,
            moved_taken: Vec::new(),
            chords: Vec::new(),
            user_set: Vec::new(),
            fl_file: false,
            key_set: ShortcutSet::Fl,
            ctrl_n_taken_by_user: false,
            loading: false,
        };
        map.reset_to_defaults();
        map
    }

    pub fn platform(&self) -> Platform {
        self.plat
    }

    fn index_of(&self, action_id: &str) -> Option<usize> {
        ACTIONS.iter().position(|a| a.id == action_id)
    }

    pub fn reset_to_defaults(&mut self) {
        self.ctrl_n_taken_by_user = false;
        self.moved_taken.clear();
        self.user_set = vec![false; ACTIONS.len()];
        self.chords = (0..ACTIONS.len()).map(|i| self.default_chords(i)).collect();
    }

    // Round 190uk: a key this platform moved to an action that one of the user's own bindings already
    // uses in a place that meets the action's stays the user's: the action's default goes without it.
    fn refresh_moved(&mut self) {
        let mut taken: Vec<Chord> = Vec::new();
        for i in 0..ACTIONS.len() {
            for &c in &self.plat_defaults[i] {
                if ACTIONS[i].defaults.contains(&c) {
                    continue;
                }
                for u in 0..ACTIONS.len() {
                    if u != i
                        && self.user_set[u]
                        && contexts_meet(ACTIONS[u].context, ACTIONS[i].context)
                        && self.chords[u].contains(&c)
                        && !taken.contains(&c)
                    {
                        taken.push(c);
                    }
                }
            }
        }
        if taken == self.moved_taken {
            return;
        }
        let at_default: Vec<bool> = (0..ACTIONS.len())
            .map(|i| !self.user_set[i] && self.chords[i] == self.default_chords(i))
            .collect();
        self.moved_taken = taken;
        for i in 0..ACTIONS.len() {
            if at_default[i] {
                self.chords[i] = self.default_chords(i);
            }
        }
    }

    /// A key of the user's own (not a default) on any action, in any place.
    pub fn user_binds(&self, c: &Chord) -> bool {
        if !c.is_valid() {
            return false;
        }
        (0..ACTIONS.len()).any(|i| {
            self.user_set[i] && self.chords[i].contains(c) && !self.default_chords(i).contains(c)
        })
    }

    pub fn fl_new_project_chords() -> Vec<Chord> {
        Vec::new() // FL 2026's File › New has no key of its own (live check, round 190rs)
    }

    /// The default chords of an action under the current layout's rule (the Shortcut manager's "Reset to default").
    pub fn defaults_for(&self, action_id: &str) -> Vec<Chord> {
        self.index_of(action_id).map(|i| self.default_chords(i)).unwrap_or_default()
    }

    fn fl_default_chords(&self, index: usize) -> Vec<Chord> {
        let a = &ACTIONS[index];
        let mut base: Vec<Chord> = self.plat_defaults[index]
            .iter()
            .filter(|c| !(self.moved_taken.contains(c) && !a.defaults.contains(c)))
            .copied()
            .collect();
        if !self.fl_file {
            return base;
        }
        if a.id == "file.new" {
            return Self::fl_new_project_chords();
        }
        if a.id == "file.saveNewVersion" && !self.ctrl_n_taken_by_user {
            base.insert(0, Chord::new('N' as i32, keys::CTRL));
        }
        base
    }

    // The "Live / Reaper style" set's moves over FL's defaults (issue #412, round 190vq).
    fn default_chords(&self, index: usize) -> Vec<Chord> {
        let mut out = self.fl_default_chords(index);
        if self.key_set != ShortcutSet::LiveReaper {
            return out;
        }
        let ctrl_d = Chord::new('D' as i32, keys::CTRL);
        let ctrl_b = Chord::new('B' as i32, keys::CTRL);
        match ACTIONS[index].id {
            "pianoRoll.duplicate" | "playlist.duplicate" => {
                if out.contains(&ctrl_b) && !out.contains(&ctrl_d) {
                    out.insert(0, ctrl_d); // (Ctrl+D first: the menus and the F1 sheet show it; Ctrl+B still works)
                }
            }
            "pianoRoll.deselect" | "playlist.deselect" => {
                for c in &mut out {
                    if *c == ctrl_d {
                        *c = Chord::new('A' as i32, keys::CTRL | keys::SHIFT);
                    }
                }
            }
            _ => {}
        }
        out
    }

    pub fn set_shortcut_set(&mut self, set: ShortcutSet) {
        if set == self.key_set {
            return;
        }
        let at_default: Vec<bool> = (0..ACTIONS.len())
            .map(|i| !self.user_set[i] && self.chords[i] == self.default_chords(i))
            .collect();
        self.key_set = set;
        for i in 0..ACTIONS.len() {
            if at_default[i] {
                self.chords[i] = self.default_chords(i);
            }
        }
    }

    pub fn shortcut_set(&self) -> ShortcutSet {
        self.key_set
    }

    pub fn fl_file_keys(&self) -> bool {
        self.fl_file
    }

    // Round 190rs: in the Pattern layout (FL's) the defaults follow FL: Save new version gets Ctrl+N
    // (and keeps Ctrl+Alt+S) and New project takes fl_new_project_chords(). Only the actions still at
    // their defaults move; a key the user set himself stays, and Save new version doesn't take Ctrl+N
    // while one of the user's own bindings uses it.
    pub fn set_fl_file_keys(&mut self, on: bool) {
        if on == self.fl_file {
            return;
        }
        let at_default: Vec<bool> = (0..ACTIONS.len())
            .map(|i| !self.user_set[i] && self.chords[i] == self.default_chords(i))
            .collect();
        self.fl_file = on;
        let ctrl_n = Chord::new('N' as i32, keys::CTRL);
        self.ctrl_n_taken_by_user =
            (0..ACTIONS.len()).any(|i| !at_default[i] && self.chords[i].contains(&ctrl_n));
        for i in 0..ACTIONS.len() {
            if at_default[i] {
                self.chords[i] = self.default_chords(i);
            }
        }
    }

    /// True when the chord plays a note (piano on, unmodified, mapped key).
    pub fn plays_note(c: &Chord, typing_piano: bool) -> bool {
        typing_piano
            && (c.mods & (keys::CTRL | keys::ALT | keys::SHIFT)) == 0
            && typing_piano::typing_piano_note(c.key, typing_piano::DEFAULT_OCTAVE, 0) >= 0
    }

    fn find_before_piano_str(&self, c: &Chord, focus: Context) -> String {
        if focus == Context::Global {
            return String::new();
        }
        for (i, a) in ACTIONS.iter().enumerate() {
            if a.before_piano && a.context == focus && self.chords[i].contains(c) {
                return a.id.to_string();
            }
        }
        String::new()
    }

    /// The action triggered by `c` with `focus` focused; "" for none. `typing_piano`: the piano is on.
    pub fn find(&self, c: &Chord, focus: Context, typing_piano: bool) -> String {
        if !c.is_valid() {
            return String::new();
        }
        if typing_piano {
            let first = self.find_before_piano_str(c, focus);
            if !first.is_empty() {
                return first;
            }
        }
        if Self::plays_note(c, typing_piano) {
            return String::new();
        }
        let plain_printable = c.is_printable() && (c.mods & (keys::CTRL | keys::ALT)) == 0;
        let mut global_match: Option<&str> = None;
        for (i, a) in ACTIONS.iter().enumerate() {
            if a.context != Context::Global && a.context != focus {
                continue;
            }
            if !self.chords[i].contains(c) {
                continue;
            }
            if typing_piano && plain_printable && !a.while_piano {
                continue;
            }
            if a.context == focus && focus != Context::Global {
                return a.id.to_string(); // the focused panel wins
            }
            if global_match.is_none() {
                global_match = Some(a.id);
            }
        }
        global_match.unwrap_or("").to_string()
    }

    /// Like find(), but only an action the user gave `c` himself (not one of its default keys).
    pub fn find_user_bound(&self, c: &Chord, focus: Context, typing_piano: bool) -> String {
        if !c.is_valid() {
            return String::new();
        }
        if typing_piano && !self.find_before_piano_str(c, focus).is_empty() {
            return String::new(); // (round 190so: find() gives it to the panel before the typing piano)
        }
        if Self::plays_note(c, typing_piano) {
            return String::new();
        }
        let plain_printable = c.is_printable() && (c.mods & (keys::CTRL | keys::ALT)) == 0;
        let mut global_match: Option<&str> = None;
        for (i, a) in ACTIONS.iter().enumerate() {
            let defaults = self.default_chords(i);
            if (a.context != Context::Global && a.context != focus) || self.chords[i] == defaults {
                continue;
            }
            if !self.chords[i].contains(c) || defaults.contains(c) {
                continue; // (a default key keeps its usual priority)
            }
            if typing_piano && plain_printable && !a.while_piano {
                continue;
            }
            if a.context == focus && focus != Context::Global {
                return a.id.to_string();
            }
            if global_match.is_none() {
                global_match = Some(a.id);
            }
        }
        global_match.unwrap_or("").to_string()
    }

    /// The focused panel's action marked beforePiano that has `c` ("" = none).
    pub fn find_before_piano(&self, c: &Chord, focus: Context) -> String {
        self.find_before_piano_str(c, focus)
    }

    /// While the typing keyboard is on, Alt + a tool's letter picks the tool in the Playlist and the
    /// Piano roll, unless that Alt key has a job there. Off, Alt + the letter does nothing.
    pub fn find_tool_with_alt(&self, c: &Chord, focus: Context, typing_piano: bool) -> String {
        if !typing_piano
            || (c.mods & (keys::CTRL | keys::SHIFT | keys::ALT)) != keys::ALT
            || !('A' as i32..='Z' as i32).contains(&c.key)
            || !self.find(c, focus, typing_piano).is_empty()
        {
            return String::new();
        }
        let plain = Chord::new(c.key, keys::NONE);
        let id = self.find(&plain, focus, false);
        if id.starts_with("playlist.tool.") || id.starts_with("pianoRoll.tool.") {
            id
        } else {
            String::new()
        }
    }

    /// A key a secondary window did not use: the global action it runs there, or "".
    pub fn find_from_secondary_window(&self, c: &Chord, typing_into_text: bool, typing_piano: bool) -> String {
        if !c.is_valid() || c.key == key::ESCAPE {
            return String::new(); // (Esc closes the window)
        }
        let editing_key = c.is_printable()
            || c.key == key::SPACE
            || c.key == key::ENTER
            || c.key == key::TAB
            || c.key == key::BACKSPACE
            || c.key == key::DEL
            || c.key == key::INSERT
            || (c.key >= key::UP && c.key <= key::END);
        if typing_into_text && editing_key && (c.mods & (keys::CTRL | keys::ALT)) == 0 {
            return String::new();
        }
        let own = self.find_user_bound(c, Context::Global, typing_piano);
        if !own.is_empty() {
            return own;
        }
        self.find(c, Context::Global, typing_piano)
    }

    /// A key the typing piano takes plays its note from a secondary window too, unless a focused text field keeps it.
    pub fn secondary_window_plays_note(piano_takes: bool, typing_into_text: bool) -> bool {
        piano_takes && !typing_into_text
    }

    /// The actions of the other places bound to `c` too.
    pub fn shadowed_by(&self, c: &Chord, action_id: &str) -> Vec<String> {
        let mut out = Vec::new();
        let Some(owner) = find_action(action_id) else {
            return out;
        };
        if !c.is_valid() {
            return out;
        }
        for (i, a) in ACTIONS.iter().enumerate() {
            if action_id == a.id || a.context == owner.context {
                continue;
            }
            if owner.context != Context::Global && a.context != Context::Global {
                continue; // two different panels never meet
            }
            if self.chords[i].contains(c) {
                out.push(a.id.to_string());
            }
        }
        out
    }

    pub fn chords_for(&self, action_id: &str) -> &[Chord] {
        self.index_of(action_id).map(|i| &self.chords[i][..]).unwrap_or(&[])
    }

    pub fn set_chords(&mut self, action_id: &str, new_chords: Vec<Chord>) {
        if let Some(i) = self.index_of(action_id) {
            self.chords[i] = new_chords;
            self.user_set[i] = true;
        }
        if !self.loading {
            self.refresh_moved();
        }
    }

    /// Overrides from a JSON object {"action.id": "Ctrl+L", "other.id": ["F4", "Shift+F4"], "x": ""}.
    /// Unknown ids and unreadable chords are reported in `errors` and skipped. Returns false if the
    /// text is not a JSON object. A file without "$keymap" (version 2) that gives an action exactly
    /// FL's default keys where this platform's defaults differ leaves that action at this platform's defaults.
    pub fn load_json(&mut self, json: &str, errors: &mut Vec<String>) -> bool {
        let mut p = Json::new(json);
        let fail = |errors: &mut Vec<String>, message: String| errors.push(message);
        if !p.eat('{') {
            return false;
        }
        if p.eat('}') {
            return true;
        }
        let mut version: i32 = 1;
        let mut entries: Vec<(String, Vec<Chord>)> = Vec::new();
        loop {
            let Some(id) = p.string() else { return false };
            if !p.eat(':') {
                return false;
            }
            let mut values: Vec<String> = Vec::new();
            if p.eat('[') {
                if !p.eat(']') {
                    loop {
                        let Some(v) = p.string() else { return false };
                        values.push(v);
                        if p.eat(']') {
                            break;
                        }
                        if !p.eat(',') {
                            return false;
                        }
                    }
                }
            } else if let Some(v) = p.string() {
                if !v.trim_matches(|c| matches!(c, ' ' | '\t' | '\r' | '\n')).is_empty() {
                    values.push(v);
                }
            } else {
                return false;
            }

            if id == "$keymap" {
                version = values.first().map(|v| atoi_prefix(v)).unwrap_or(0);
            } else if find_action(&id).is_none() {
                fail(errors, format!("unknown action: {id}"));
            } else {
                let mut parsed = Vec::new();
                for v in &values {
                    match keys::parse_chord(v) {
                        Some(c) => parsed.push(c),
                        None => fail(errors, format!("unreadable key for {id}: {v}")),
                    }
                }
                entries.push((id, parsed));
            }

            if p.eat('}') {
                break;
            }
            if !p.eat(',') {
                return false;
            }
        }

        self.loading = true;
        for (id, parsed) in entries {
            if version < FILE_VERSION {
                if let Some(a) = find_action(&id) {
                    if parsed == a.defaults && self.defaults_for(&id) != a.defaults {
                        continue;
                    }
                }
            }
            self.set_chords(&id, parsed);
        }
        self.loading = false;
        self.refresh_moved();
        true
    }

    /// Every action with its current chords.
    pub fn to_json(&self) -> String {
        let mut out = String::from("{\n");
        for (i, a) in ACTIONS.iter().enumerate() {
            out += &format!("  \"{}\": [", a.id);
            for (k, c) in self.chords[i].iter().enumerate() {
                out += &(if k > 0 { ", \"" } else { "\"" }).to_string();
                out += &keys::to_string(c);
                out.push('"');
            }
            out += if i + 1 < ACTIONS.len() { "],\n" } else { "]\n" };
        }
        out + "}\n"
    }

    /// Only the actions whose chords differ from the defaults, as load_json reads them.
    pub fn overrides_json(&self) -> String {
        let mut out = String::from("{\n");
        let mut first = true;
        for (i, a) in ACTIONS.iter().enumerate() {
            if self.chords[i] == self.default_chords(i) {
                continue;
            }
            if first {
                out += &format!("  \"$keymap\": \"{FILE_VERSION}\",\n");
            } else {
                out += ",\n";
            }
            first = false;
            out += &format!("  \"{}\": [", a.id);
            for (k, c) in self.chords[i].iter().enumerate() {
                out += &(if k > 0 { ", \"" } else { "\"" }).to_string();
                out += &keys::to_string(c);
                out.push('"');
            }
            out.push(']');
        }
        out + if first { "}\n" } else { "\n}\n" }
    }

    /// Pairs of actions bound to the same chord in overlapping contexts.
    pub fn conflicts(&self) -> Vec<(String, String)> {
        let mut out = Vec::new();
        for a in 0..ACTIONS.len() {
            for b in a + 1..ACTIONS.len() {
                if ACTIONS[a].context != ACTIONS[b].context {
                    continue;
                }
                if self.chords[a].iter().any(|c| self.chords[b].contains(c)) {
                    out.push((ACTIONS[a].id.to_string(), ACTIONS[b].id.to_string()));
                }
            }
        }
        out
    }

    /// The actions other than `except` that `c` triggers in `context` (same context only).
    pub fn actions_with(&self, chord: &Chord, context: Context, except: &str) -> Vec<String> {
        ACTIONS
            .iter()
            .enumerate()
            .filter(|(i, a)| a.context == context && except != a.id && self.chords[*i].contains(chord))
            .map(|(_, a)| a.id.to_string())
            .collect()
    }

    pub fn is_default(&self, action_id: &str) -> bool {
        self.index_of(action_id).map(|i| self.chords[i] == self.default_chords(i)).unwrap_or(true)
    }

    /// Every binding on F1…F12 (any context, the user's own keys included), ordered F1 → F12 and per
    /// key plain, Shift, Ctrl, Alt, then the combinations; global before a panel's own.
    pub fn function_key_bindings(&self) -> Vec<Binding> {
        let mut out: Vec<Binding> = Vec::new();
        for (i, a) in ACTIONS.iter().enumerate() {
            for &c in &self.chords[i] {
                if (key::F1..=key::F12).contains(&c.key) {
                    out.push(Binding { chord: c, action_id: a.id.to_string(), context: a.context });
                }
            }
        }
        fn mod_rank(m: u8) -> i32 {
            match m {
                keys::NONE => 0,
                keys::SHIFT => 1,
                keys::CTRL => 2,
                keys::ALT => 3,
                other => 4 + other as i32,
            }
        }
        out.sort_by(|a, b| {
            a.chord
                .key
                .cmp(&b.chord.key)
                .then_with(|| mod_rank(a.chord.mods).cmp(&mod_rank(b.chord.mods)))
                .then_with(|| context_index(a.context).cmp(&context_index(b.context)))
        });
        out
    }
}

impl Default for KeyMap {
    fn default() -> Self {
        Self::new()
    }
}

fn atoi_prefix(s: &str) -> i32 {
    let b = s.as_bytes();
    let mut p = 0usize;
    let neg = if p < b.len() && b[p] == b'-' {
        p += 1;
        true
    } else {
        false
    };
    let mut n: i32 = 0;
    while p < b.len() && b[p].is_ascii_digit() {
        n = n * 10 + (b[p] - b'0') as i32;
        p += 1;
    }
    if neg { -n } else { n }
}

/// F10 / F11 (MIDI settings / Project info), FL's rule: when the Settings window is open on the asked
/// page the key closes it; open on another page it switches to the asked one; closed, it opens.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SettingsKey {
    Open,
    SwitchPage,
    Close,
}

pub const fn settings_key_press(window_open: bool, shown_page: i32, asked_page: i32) -> SettingsKey {
    if !window_open {
        SettingsKey::Open
    } else if shown_page == asked_page {
        SettingsKey::Close
    } else {
        SettingsKey::SwitchPage
    }
}

/// displayString for the screen: chordLabel in lynx-platform::keytext (macOS ⌘/⌥ style).
pub fn display_string(c: &Chord, os: Os) -> String {
    keytext::chord_label(c, os)
}

// --- the F1 shortcut sheet (issue #327, round 190sj) ---------------------------------------------------------

pub mod sheet {
    use super::*;

    #[derive(Clone, Copy, Debug, PartialEq, Eq)]
    pub enum Section {
        General,
        Workspace,
        ChannelRackMixer,
        PianoRoll,
        Playlist,
    }

    #[derive(Clone, Copy, Debug, PartialEq, Eq)]
    pub struct Row {
        pub section: Section,
        pub gesture: &'static str, // a mouse gesture or a place, shown before the keys; "" for none
        pub actions: &'static [&'static str], // the key-map actions of the row's keys (none: a mouse row)
        pub description: &'static str, // English (translated by the UI)
        pub typing_keys: bool,        // the typing keyboard's note keys
    }

    pub fn rows() -> &'static [Row] {
        &[
        Row { section: Section::General, gesture: "", actions: &["transport.playStop"], description: "Play / stop (back to where playback started)", typing_keys: false },
        Row { section: Section::General, gesture: "", actions: &["transport.pause"], description: "Play / pause", typing_keys: false },
        Row { section: Section::General, gesture: "", actions: &["edit.undo", "edit.redo"], description: "Undo / redo", typing_keys: false },
        Row { section: Section::General, gesture: "", actions: &["file.new", "file.open"], description: "New project / open", typing_keys: false },
        Row { section: Section::General, gesture: "", actions: &["file.save", "file.saveAs"], description: "Save / save as", typing_keys: false },
        Row { section: Section::General, gesture: "", actions: &["file.export"], description: "Export audio", typing_keys: false },
        Row { section: Section::General, gesture: "", actions: &["panel.maximisePlaylist"], description: "Maximize or restore the Playlist", typing_keys: false },
        Row { section: Section::General, gesture: "", actions: &["transport.toggleMode"], description: "Pattern / song mode", typing_keys: false },
        Row { section: Section::General, gesture: "", actions: &["view.typingPiano"], description: "Typing keyboard to piano on/off", typing_keys: false },
        Row { section: Section::General, gesture: "Z..M  Q..P", actions: &[], description: "PC keyboard as a piano (selected channels)", typing_keys: true },
        Row { section: Section::General, gesture: "", actions: &["pattern.next", "pattern.previous"], description: "Next / previous pattern", typing_keys: false },
        Row { section: Section::General, gesture: "", actions: &["pattern.insert"], description: "Insert an empty pattern before the current one", typing_keys: false },
        Row { section: Section::Workspace, gesture: "Drag a panel title", actions: &[], description: "Move (snaps; Alt: free)", typing_keys: false },
        Row { section: Section::Workspace, gesture: "Double-click a title", actions: &[], description: "Maximize / restore", typing_keys: false },
        Row { section: Section::Workspace, gesture: "Title buttons", actions: &[], description: "Detach into a window, maximize, close", typing_keys: false },
        Row { section: Section::Workspace, gesture: "View menu", actions: &[], description: "Reset, save and load layouts", typing_keys: false },
        Row { section: Section::ChannelRackMixer, gesture: "Click the name", actions: &[], description: "Open/close the editor (Alt keeps others open)", typing_keys: false },
        Row { section: Section::ChannelRackMixer, gesture: "Ctrl+click the name", actions: &[], description: "Audition the channel", typing_keys: false },
        Row { section: Section::ChannelRackMixer, gesture: "Selector", actions: &["rack.selectPrevious", "rack.selectNext"], description: "Select (Ctrl: add, Shift: range)", typing_keys: false },
        Row { section: Section::ChannelRackMixer, gesture: "", actions: &["rack.moveUp", "rack.moveDown"], description: "Move the selected channels", typing_keys: false },
        Row { section: Section::ChannelRackMixer, gesture: "", actions: &["rack.clone", "rack.deleteSelected"], description: "Clone / delete the selected channels", typing_keys: false },
        Row { section: Section::ChannelRackMixer, gesture: "", actions: &["rack.sendToInserts"], description: "Route to free mixer track", typing_keys: false },
        Row { section: Section::ChannelRackMixer, gesture: "", actions: &["rack.mute1", "rack.mute2", "rack.mute3", "rack.mute4", "rack.mute5", "rack.mute6", "rack.mute7", "rack.mute8", "rack.mute9", "rack.mute10", "rack.solo1", "rack.solo2", "rack.solo3", "rack.solo4", "rack.solo5", "rack.solo6", "rack.solo7", "rack.solo8", "rack.solo9", "rack.solo10"], description: "Mute / solo channels 1-10 (typing piano off)", typing_keys: false },
        Row { section: Section::ChannelRackMixer, gesture: "Knobs and faders", actions: &[], description: "Drag (Ctrl: fine), wheel, Alt+click or middle-click resets", typing_keys: false },
        Row { section: Section::ChannelRackMixer, gesture: "Right-click a knob/fader", actions: &[], description: "Type value, reset, automation, MIDI link", typing_keys: false },
        Row { section: Section::ChannelRackMixer, gesture: "Right-click Pattern / Song", actions: &[], description: "Show the Channel Rack / Playlist", typing_keys: false },
        Row { section: Section::ChannelRackMixer, gesture: "Double-click Stop", actions: &[], description: "All notes off", typing_keys: false },
        Row { section: Section::PianoRoll, gesture: "Click", actions: &[], description: "Create a note (or chord, via the selector)", typing_keys: false },
        Row { section: Section::PianoRoll, gesture: "Drag", actions: &[], description: "Move; the right edge changes the length", typing_keys: false },
        Row { section: Section::PianoRoll, gesture: "Right-click", actions: &[], description: "Delete", typing_keys: false },
        Row { section: Section::PianoRoll, gesture: "Ctrl+drag", actions: &[], description: "Select (Ctrl+click adds to the selection)", typing_keys: false },
        Row { section: Section::PianoRoll, gesture: "Shift+drag", actions: &[], description: "Copy", typing_keys: false },
        Row { section: Section::PianoRoll, gesture: "", actions: &["pianoRoll.selectAll", "pianoRoll.copy", "pianoRoll.cut", "pianoRoll.paste"], description: "Select all, copy, cut, paste", typing_keys: false },
        Row { section: Section::PianoRoll, gesture: "", actions: &["pianoRoll.duplicate", "pianoRoll.quickQuantize"], description: "Duplicate / quantize", typing_keys: false },
        Row { section: Section::PianoRoll, gesture: "", actions: &["pianoRoll.muteNotes", "pianoRoll.unmuteNotes"], description: "Mute / unmute", typing_keys: false },
        Row { section: Section::PianoRoll, gesture: "", actions: &["pianoRoll.portamento", "pianoRoll.deselect"], description: "Portamento / deselect", typing_keys: false },
        Row { section: Section::PianoRoll, gesture: "", actions: &["pianoRoll.transposeUp", "pianoRoll.transposeDown", "pianoRoll.shiftLeft", "pianoRoll.shiftRight"], description: "Transpose a semitone / move by the grid", typing_keys: false },
        Row { section: Section::PianoRoll, gesture: "", actions: &["pianoRoll.octaveUp", "pianoRoll.octaveDown"], description: "Transpose an octave", typing_keys: false },
        Row { section: Section::PianoRoll, gesture: "Alt / Ctrl+wheel", actions: &[], description: "Disable snap / zoom", typing_keys: false },
        Row { section: Section::Playlist, gesture: "Click", actions: &[], description: "Paint the current pattern", typing_keys: false },
        Row { section: Section::Playlist, gesture: "Drag on the ruler", actions: &[], description: "Set the loop (right-click clears)", typing_keys: false },
        Row { section: Section::Playlist, gesture: "Right-click a clip name", actions: &[], description: "Split, make unique...", typing_keys: false },
        Row { section: Section::Playlist, gesture: "Track LED", actions: &[], description: "Mute the track", typing_keys: false },
        Row { section: Section::Playlist, gesture: "Drag a track header", actions: &["playlist.moveTrackUp", "playlist.moveTrackDown"], description: "Move the track (also with the keys)", typing_keys: false },
        Row { section: Section::Playlist, gesture: "", actions: &["playlist.selectAll", "playlist.copy", "playlist.cut", "playlist.paste", "playlist.duplicate"], description: "Edit and duplicate", typing_keys: false },
        ]
    }

    pub fn section_title(section: Section) -> &'static str {
        match section {
            Section::General => "General",
            Section::Workspace => "Workspace",
            Section::ChannelRackMixer => "Channel Rack and Mixer",
            Section::PianoRoll => "Piano roll",
            Section::Playlist => "Playlist",
        }
    }

    pub fn section_context(section: Section) -> Context {
        match section {
            Section::ChannelRackMixer => Context::ChannelRack,
            Section::PianoRoll => Context::PianoRoll,
            Section::Playlist => Context::Playlist,
            Section::General | Section::Workspace => Context::Global,
        }
    }

    // Pattern layout with FL's File keys, Ctrl+N still Save new version's
    fn new_is_save_version(map: &KeyMap) -> bool {
        if !map.fl_file_keys() {
            return false;
        }
        let defaults = map.defaults_for("file.saveNewVersion");
        map.chords_for("file.saveNewVersion") == &defaults[..]
    }

    // the panels where the row's (global) action's first key runs another action
    fn key_taken_in_editors(row: &Row, map: &KeyMap) -> bool {
        if row.actions.len() != 1 || row.actions[0] != "view.typingPiano" {
            return false;
        }
        let chords = map.chords_for(row.actions[0]);
        if chords.is_empty() {
            return false;
        }
        for c in [Context::Playlist, Context::PianoRoll] {
            let other = map.find(&chords[0], c, false);
            if !other.is_empty() && other != row.actions[0] {
                return true;
            }
        }
        false
    }

    pub fn shown_actions(row: &Row, map: &KeyMap) -> Vec<String> {
        let mut out: Vec<String> = row.actions.iter().map(|s| s.to_string()).collect();
        if new_is_save_version(map) {
            for id in &mut out {
                if id == "file.new" {
                    *id = "file.saveNewVersion".to_string();
                }
            }
        }
        out
    }

    pub fn description(row: &Row, map: &KeyMap) -> &'static str {
        if new_is_save_version(map) && row.actions.contains(&"file.new") {
            return "Save new version / open";
        }
        if key_taken_in_editors(row, map) {
            return "Typing keyboard to piano on/off (with the Playlist or Piano roll focused: a time marker, as in FL)";
        }
        row.description
    }

    pub fn keys_text(row: &Row, map: &KeyMap, os: Os, gesture: Option<&str>) -> String {
        // each action's first key, grouped by modifiers in order of appearance
        let mut groups: Vec<(u8, Vec<String>)> = Vec::new();
        for id in shown_actions(row, map) {
            let chords = map.chords_for(&id);
            if chords.is_empty() {
                continue;
            }
            let c = chords[0];
            let name = keytext::key_name(c.key, os);
            match groups.iter_mut().find(|(mods, _)| *mods == c.mods) {
                Some((_, names)) => names.push(name),
                None => groups.push((c.mods, vec![name])),
            }
        }

        // the gesture with the platform's names (issue #393: macOS's ⌘ / ⌥)
        let mut out = keytext::platform_text(row.gesture, gesture.unwrap_or(row.gesture), os);
        for (mods, names) in &groups {
            let mut prefix = keytext::chord_label(&Chord::new('X' as i32, *mods), os);
            prefix.pop(); // ("Ctrl+X" -> "Ctrl+", "⌘X" -> "⌘")
            let keys = if names.len() >= 4
                && names.iter().all(|n| n.len() == 1 && n.as_bytes()[0].is_ascii_digit())
            {
                format!("{}..{}", names.first().unwrap(), names.last().unwrap()) // ("1..0")
            } else {
                // a word the names share ("Numpad +", "Numpad -"): once
                let mut common = "";
                if names.len() > 1 {
                    if let Some(space) = names[0].find(' ') {
                        common = &names[0][..space + 1];
                        if names.iter().any(|n| !n.starts_with(common)) {
                            common = "";
                        }
                    }
                }
                let mut keys = String::new();
                for (i, n) in names.iter().enumerate() {
                    if i == 0 {
                        keys += n;
                    } else {
                        keys += "/";
                        keys += &n[common.len()..];
                    }
                }
                keys
            };
            if !out.is_empty() {
                out += " / ";
            }
            out += &prefix;
            out += &keys;
        }
        out
    }
}
