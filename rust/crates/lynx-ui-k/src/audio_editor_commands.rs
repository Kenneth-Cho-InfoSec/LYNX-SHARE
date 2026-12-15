//! The audio editor's wheel and key commands.
//!
//! Port of the pure decisions of `mouseWheelMove` and `keyPressed` in `src/ui/AudioEditor.cpp`. The JUCE event, the
//! document edits and the commands' effects stay with the host; this module decides which command a wheel or key
//! means. `sessionkeys::defaultKeyActs` is passed in as a flag, and so are the editor's modes.

use crate::audio_editor_view::View;
use lynx_platform::keys::{key, letter_of_key_code};

/// What a wheel event over the waveform does.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum WheelAction {
    /// Zoom around `x` by `factor` (`zoomAround`).
    Zoom { x: f32, factor: f32 },
    /// Scroll the view by `delta` half-widths (`viewStart -= delta * width * fpp * 0.5`).
    Scroll { delta: f32 },
}

/// `mouseWheelMove`'s choice: FL's mapping (the wheel zooms around the mouse, Shift or a sideways swipe scrolls), or
/// LYNX's with `wheel_scrolls_lynx` (the wheel scrolls, Ctrl or Cmd zooms). The empty-audio and scrub-button guards are
/// the host's.
pub fn wheel_action(x: f32, delta_x: f32, delta_y: f32, shift: bool, ctrl_or_cmd: bool, wheel_scrolls_lynx: bool) -> WheelAction {
    let delta = if delta_y.abs() > delta_x.abs() { delta_y } else { delta_x };
    let zoom = if wheel_scrolls_lynx {
        ctrl_or_cmd
    } else {
        delta_y.abs() >= delta_x.abs() && !shift
    };
    if zoom {
        WheelAction::Zoom { x, factor: if delta > 0.0 { 0.8 } else { 1.25 } }
    } else {
        WheelAction::Scroll { delta }
    }
}

/// The scrolled view: half the visible width a wheel unit, then clamped to the file.
pub fn wheel_scroll(view: View, delta: f32, width: i32, frames: i64) -> View {
    View { start: view.start - delta as f64 * width as f64 * view.fpp * 0.5, fpp: view.fpp }.clamped(frames, width)
}

/// What `keyPressed` does with a key.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum KeyCommand {
    RemoveWarpMarker,
    /// A selected loop brace's arrow key: a grid step, or its length for Up / Down.
    NudgeBrace { by_length: bool, steps: i32 },
    InsertWarpMarkers,
    QuantizeWarp,
    ToggleClickFree,
    ShowSampleProperties,
    Undo,
    Redo,
    Cut,
    Copy,
    Paste,
    SelectAll,
    SaveAs,
    TogglePlay,
    DeleteSelection,
    Escape,
    CursorStart,
    CursorEnd,
    ToggleRecording,
    ToggleLoop,
    ToggleView,
    AddMarker,
    NextEnvMode,
    ZoomToFit,
    ToggleSlave,
    ToggleMuteInput,
    ToggleFollow,
    /// FL's Snap menu key 1…5 (0-based).
    SetSnapMode(i32),
    ZoomIn,
    ZoomOut,
}

/// The editor state `keyPressed` reads, besides the key and its modifiers.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct KeyContext {
    /// JUCE's key code.
    pub key_code: i32,
    /// JUCE's `getTextCharacter()` (on X11, Ctrl+letter gives a control character here).
    pub text_char: i32,
    pub ctrl: bool,
    pub shift: bool,
    pub alt: bool,
    pub warp_mode: bool,
    /// A warp marker is selected (`warpSelected > 0`).
    pub warp_selected: bool,
    /// The loop brace is selected (its arrow keys act).
    pub brace_selected: bool,
    /// The edited source is a channel's audio (`Source::Kind::channel`).
    pub source_channel: bool,
    pub selection_empty: bool,
    /// The Clip View's slot mode.
    pub slot_mode: bool,
    pub playing: bool,
    /// `sessionkeys::defaultKeyActs (Command::audioInsertWarpMarkers)`.
    pub insert_warp_markers_key: bool,
    /// `sessionkeys::defaultKeyActs (Command::audioQuantize)`.
    pub quantize_key: bool,
}

fn lower_ascii(c: i32) -> i32 {
    if (b'A' as i32..=b'Z' as i32).contains(&c) {
        c + 32
    } else {
        c
    }
}

/// `keyPressed`: the command for a key, in the C++ order (the modes' keys first, then the edit keys).
pub fn key_command(k: &KeyContext) -> Option<KeyCommand> {
    let ctrl = k.ctrl;
    let shift = k.shift;
    let c = lower_ascii(k.text_char);
    // X11 hands a Ctrl+letter as the lower-case key with a control character as its text, so the key code's letter
    // is read upper-case, as the key map reads it.
    let letter = letter_of_key_code(k.key_code);
    let code = if letter != 0 { letter } else { k.key_code };

    if k.warp_mode && k.warp_selected && (code == key::DEL || code == key::BACKSPACE) {
        return Some(KeyCommand::RemoveWarpMarker);
    }
    if k.brace_selected
        && !ctrl
        && !shift
        && (code == key::LEFT || code == key::RIGHT || code == key::UP || code == key::DOWN)
    {
        let by_length = code == key::UP || code == key::DOWN;
        let steps = if code == key::RIGHT || code == key::UP { 1 } else { -1 };
        return Some(KeyCommand::NudgeBrace { by_length, steps });
    }
    if ctrl
        && !shift
        && k.source_channel
        && (code == 'I' as i32 || c == 'i' as i32)
        && !k.selection_empty
        && k.insert_warp_markers_key
    {
        return Some(KeyCommand::InsertWarpMarkers);
    }
    if ctrl && !shift && k.source_channel && k.warp_mode && (code == 'U' as i32 || c == 'u' as i32) && k.quantize_key {
        return Some(KeyCommand::QuantizeWarp);
    }
    if !ctrl && !shift && !k.alt && c == 'c' as i32 {
        return Some(KeyCommand::ToggleClickFree);
    }
    if code == key::F2 && !ctrl && !shift {
        return Some(KeyCommand::ShowSampleProperties);
    }
    let command = if ctrl && (code == 'Z' as i32 || c == 'z' as i32) {
        if shift {
            KeyCommand::Redo
        } else {
            KeyCommand::Undo
        }
    } else if ctrl && (code == 'Y' as i32 || c == 'y' as i32) {
        KeyCommand::Redo
    } else if ctrl && (code == 'X' as i32 || c == 'x' as i32) {
        KeyCommand::Cut
    } else if ctrl && (code == 'C' as i32 || c == 'c' as i32) {
        KeyCommand::Copy
    } else if ctrl && (code == 'V' as i32 || c == 'v' as i32) {
        KeyCommand::Paste
    } else if ctrl && (code == 'A' as i32 || c == 'a' as i32) {
        KeyCommand::SelectAll
    } else if ctrl && (code == 'S' as i32 || c == 's' as i32) {
        KeyCommand::SaveAs
    } else if code == key::SPACE {
        KeyCommand::TogglePlay
    } else if code == key::DEL || code == key::BACKSPACE {
        KeyCommand::DeleteSelection
    } else if code == key::ESCAPE {
        KeyCommand::Escape
    } else if code == key::HOME {
        KeyCommand::CursorStart
    } else if code == key::END {
        KeyCommand::CursorEnd
    } else if !ctrl && c == 'r' as i32 {
        KeyCommand::ToggleRecording
    } else if !ctrl && c == 'l' as i32 {
        KeyCommand::ToggleLoop
    } else if !ctrl && c == 's' as i32 {
        KeyCommand::ToggleView
    } else if !ctrl && c == 'm' as i32 {
        KeyCommand::AddMarker
    } else if !ctrl && c == 'e' as i32 {
        KeyCommand::NextEnvMode
    } else if !ctrl && c == 'f' as i32 {
        KeyCommand::ZoomToFit
    } else if k.slot_mode && !ctrl && c == 'h' as i32 {
        KeyCommand::ToggleSlave
    } else if k.slot_mode && !ctrl && c == 'i' as i32 {
        KeyCommand::ToggleMuteInput
    } else if k.slot_mode && !ctrl && c == 'a' as i32 {
        KeyCommand::ToggleFollow
    } else if !ctrl && ('1' as i32..='5' as i32).contains(&c) {
        KeyCommand::SetSnapMode(c - '1' as i32)
    } else if c == '+' as i32 || c == '=' as i32 {
        KeyCommand::ZoomIn
    } else if c == '-' as i32 {
        KeyCommand::ZoomOut
    } else {
        return None;
    };
    Some(command)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn key(code: i32, text: char) -> KeyContext {
        KeyContext { key_code: code, text_char: text as i32, ..KeyContext::default() }
    }

    #[test]
    fn the_wheel_zooms_or_scrolls_by_the_mapping() {
        // FL's: the wheel zooms around the mouse, up is closer
        assert_eq!(wheel_action(50.0, 0.0, 1.0, false, false, false), WheelAction::Zoom { x: 50.0, factor: 0.8 });
        assert_eq!(wheel_action(50.0, 0.0, -1.0, false, false, false), WheelAction::Zoom { x: 50.0, factor: 1.25 });
        // Shift scrolls, a sideways swipe scrolls
        assert_eq!(wheel_action(50.0, 0.0, 1.0, true, false, false), WheelAction::Scroll { delta: 1.0 });
        assert_eq!(wheel_action(50.0, 2.0, 1.0, false, false, false), WheelAction::Scroll { delta: 2.0 });
        // LYNX's: the wheel scrolls, Ctrl zooms
        assert_eq!(wheel_action(50.0, 0.0, 1.0, false, false, true), WheelAction::Scroll { delta: 1.0 });
        assert_eq!(wheel_action(50.0, 0.0, -1.0, false, true, true), WheelAction::Zoom { x: 50.0, factor: 1.25 });
        // the larger delta wins
        assert_eq!(wheel_action(0.0, -3.0, 1.0, false, false, false), WheelAction::Scroll { delta: -3.0 });
    }

    #[test]
    fn the_wheel_scroll_moves_half_the_view_and_clamps() {
        let v = View::new(500.0, 2.0); // 100 px shows 200 frames
        assert_eq!(wheel_scroll(v, 1.0, 100, 1000), View::new(400.0, 2.0), "half the width a unit");
        assert_eq!(wheel_scroll(v, -2.0, 100, 1000), View::new(700.0, 2.0), "two units right");
        assert_eq!(wheel_scroll(v, -10.0, 100, 1000), View::new(800.0, 2.0), "held to the file's end");
        assert_eq!(wheel_scroll(v, 10.0, 100, 1000), View::new(0.0, 2.0), "held to the file's start");
    }

    #[test]
    fn warp_keys_come_first() {
        // a selected warp marker: Delete removes it instead of deleting the selection
        let mut k = key(key::DEL, '\u{7f}');
        k.warp_mode = true;
        k.warp_selected = true;
        assert_eq!(key_command(&k), Some(KeyCommand::RemoveWarpMarker));
        k.warp_selected = false;
        assert_eq!(key_command(&k), Some(KeyCommand::DeleteSelection));
        // a selected brace: the arrows nudge it a grid step, Up / Down by its length
        let mut k = key(key::RIGHT, '\0');
        k.brace_selected = true;
        assert_eq!(key_command(&k), Some(KeyCommand::NudgeBrace { by_length: false, steps: 1 }));
        k.key_code = key::UP;
        assert_eq!(key_command(&k), Some(KeyCommand::NudgeBrace { by_length: true, steps: 1 }));
        k.key_code = key::LEFT;
        assert_eq!(key_command(&k), Some(KeyCommand::NudgeBrace { by_length: false, steps: -1 }));
        k.key_code = key::DOWN;
        assert_eq!(key_command(&k), Some(KeyCommand::NudgeBrace { by_length: true, steps: -1 }));
        // Ctrl or Shift lets the arrows through
        k.key_code = key::RIGHT;
        k.ctrl = true;
        assert_eq!(key_command(&k), None);
        // Insert Warp Markers: channel audio, a selection, the default key
        let mut k = key('i' as i32, 'i');
        k.ctrl = true;
        k.source_channel = true;
        k.insert_warp_markers_key = true;
        assert_eq!(key_command(&k), Some(KeyCommand::InsertWarpMarkers));
        k.selection_empty = true;
        assert_eq!(key_command(&k), None, "no selection");
        k.selection_empty = false;
        k.source_channel = false;
        assert_eq!(key_command(&k), None, "not a channel");
        // Quantize: warp mode, the channel, the default key
        let mut k = key('u' as i32, 'u');
        k.ctrl = true;
        k.source_channel = true;
        k.warp_mode = true;
        k.quantize_key = true;
        assert_eq!(key_command(&k), Some(KeyCommand::QuantizeWarp));
        k.warp_mode = false;
        assert_eq!(key_command(&k), None);
    }

    #[test]
    fn the_plain_letter_keys() {
        assert_eq!(key_command(&key('c' as i32, 'c')), Some(KeyCommand::ToggleClickFree));
        // with Ctrl it is Copy, not the click-free switch
        let mut k = key('c' as i32, 'c');
        k.ctrl = true;
        assert_eq!(key_command(&k), Some(KeyCommand::Copy));
        // Alt+letter is not the click-free switch (but the Ctrl map ignores Alt, as the C++ does)
        let mut k = key('c' as i32, 'c');
        k.alt = true;
        assert_eq!(key_command(&k), None);
        assert_eq!(key_command(&key(key::F2, '\0')), Some(KeyCommand::ShowSampleProperties));
        let mut k = key(key::F2, '\0');
        k.ctrl = true;
        assert_eq!(key_command(&k), None);
        // FL's keys
        assert_eq!(key_command(&key('r' as i32, 'r')), Some(KeyCommand::ToggleRecording));
        assert_eq!(key_command(&key('l' as i32, 'l')), Some(KeyCommand::ToggleLoop));
        assert_eq!(key_command(&key('s' as i32, 's')), Some(KeyCommand::ToggleView));
        assert_eq!(key_command(&key('m' as i32, 'm')), Some(KeyCommand::AddMarker));
        assert_eq!(key_command(&key('e' as i32, 'e')), Some(KeyCommand::NextEnvMode));
        assert_eq!(key_command(&key('f' as i32, 'f')), Some(KeyCommand::ZoomToFit));
        // slot mode only
        assert_eq!(key_command(&key('h' as i32, 'h')), None);
        let mut k = key('h' as i32, 'h');
        k.slot_mode = true;
        assert_eq!(key_command(&k), Some(KeyCommand::ToggleSlave));
        k = key('i' as i32, 'i');
        k.slot_mode = true;
        assert_eq!(key_command(&k), Some(KeyCommand::ToggleMuteInput));
        k = key('a' as i32, 'a');
        k.slot_mode = true;
        assert_eq!(key_command(&k), Some(KeyCommand::ToggleFollow));
        // the snap menu keys
        assert_eq!(key_command(&key('1' as i32, '1')), Some(KeyCommand::SetSnapMode(0)));
        assert_eq!(key_command(&key('5' as i32, '5')), Some(KeyCommand::SetSnapMode(4)));
        let mut k = key('3' as i32, '3');
        k.ctrl = true;
        assert_eq!(key_command(&k), None);
        // zoom
        assert_eq!(key_command(&key('=' as i32, '=')), Some(KeyCommand::ZoomIn));
        assert_eq!(key_command(&key('+' as i32, '+')), Some(KeyCommand::ZoomIn));
        assert_eq!(key_command(&key('-' as i32, '-')), Some(KeyCommand::ZoomOut));
        assert_eq!(key_command(&key('q' as i32, 'q')), None);
    }

    #[test]
    fn the_edit_keys() {
        let ctrl = |c: char| {
            let mut k = key(c as i32, c);
            k.ctrl = true;
            k
        };
        assert_eq!(key_command(&ctrl('z')), Some(KeyCommand::Undo));
        let mut k = ctrl('z');
        k.shift = true;
        assert_eq!(key_command(&k), Some(KeyCommand::Redo));
        assert_eq!(key_command(&ctrl('y')), Some(KeyCommand::Redo));
        assert_eq!(key_command(&ctrl('x')), Some(KeyCommand::Cut));
        assert_eq!(key_command(&ctrl('v')), Some(KeyCommand::Paste));
        assert_eq!(key_command(&ctrl('a')), Some(KeyCommand::SelectAll));
        assert_eq!(key_command(&ctrl('s')), Some(KeyCommand::SaveAs));
        // X11: Ctrl+Z arrives as the lower-case key with a control character as its text
        let mut k = key('z' as i32, '\u{1a}');
        k.ctrl = true;
        assert_eq!(key_command(&k), Some(KeyCommand::Undo));
        // the plain keys
        assert_eq!(key_command(&key(key::SPACE, ' ')), Some(KeyCommand::TogglePlay));
        assert_eq!(key_command(&key(key::DEL, '\u{7f}')), Some(KeyCommand::DeleteSelection));
        assert_eq!(key_command(&key(key::BACKSPACE, '\0')), Some(KeyCommand::DeleteSelection));
        assert_eq!(key_command(&key(key::ESCAPE, '\0')), Some(KeyCommand::Escape));
        assert_eq!(key_command(&key(key::HOME, '\0')), Some(KeyCommand::CursorStart));
        assert_eq!(key_command(&key(key::END, '\0')), Some(KeyCommand::CursorEnd));
        assert_eq!(key_command(&key(0, '\0')), None);
    }
}
