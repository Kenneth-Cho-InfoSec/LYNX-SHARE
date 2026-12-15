//! Translation of
//! `keys117_typing_piano_plays_from_lynx_windows_unless_a_text_field_types` from
//! `tests/Keys117Tests.inc`, against the public `KeyMap::secondary_window_plays_note` and the
//! typing-piano layout in `lynx-core-h`. The owning crate's keymap tests pin two of the predicate
//! rows; the piano-off row and the 'z'/'a' layout handover are not pinned there.

use lynx_core_h::keymap::KeyMap;
use lynx_core_h::typing_piano::{piano_layout, typing_piano_key};

#[test]
fn keys117_typing_piano_plays_from_lynx_windows_unless_a_text_field_types() {
    // issue #117: with "Typing keyboard to piano" on, Z..M sounded only while the Channel rack
    // had the focus, not over Sytrus's window. A key the piano takes plays from any LYNX window;
    // a focused text field keeps typing.
    assert!(KeyMap::secondary_window_plays_note(true, false));
    assert!(!KeyMap::secondary_window_plays_note(true, true));
    assert!(!KeyMap::secondary_window_plays_note(false, false)); // piano off, or a key its layout doesn't take
    // what is handed over: the keys the layout takes ('z' plays a note), not FL's FREE ones
    // ('a' stays a shortcut)
    let piano = piano_layout();
    assert!(KeyMap::secondary_window_plays_note(typing_piano_key('z' as i32, 4, 0, piano).taken, false));
    assert!(!KeyMap::secondary_window_plays_note(typing_piano_key('a' as i32, 4, 0, piano).taken, false));
}
