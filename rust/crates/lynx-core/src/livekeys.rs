//! Ableton Live's keyboard shortcuts in the Clip-launch layout (round 190ih, PLAN R12, owner
//! decision L1). In this layout they take Live's meaning; in the Pattern (FL) and Simple layouts
//! nothing changes: the chords fall through to LYNX's key map there.
//!
//! Port of `core/LiveKeys.h` (header-only in the C++).

use crate::keymap::{Chord, ALT, CTRL, NONE, SHIFT};
use crate::layoutstyle::Style;

// Key codes (core/KeyMap.h's `Key` enum): printable keys use their upper-case ASCII code.
pub const SPACE: i32 = ' ' as i32;
pub const F9: i32 = 0x10009;
pub const F10: i32 = 0x1000A;
pub const TAB: i32 = 0x10032;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Command {
    None,
    ToggleView,
    Metronome,
    ArrangementRecord,
    SessionRecord,
    BackToArrangement,
    ComputerKeyboard,
    Browser,
    Follow,
    Consolidate,
    /// Round 190ld (DL-66): Live's Shift+Space "Continue Play".
    ContinuePlay,
    /// Round 190vt (QW-L2): Live's H "Optimize Arrangement Height" (a toggle).
    OptimizeHeight,
    /// Round 190vm (issue #412): Ctrl+D duplicates the Playlist's selected clips.
    Duplicate,
}

/// The Live command a chord means in `style`; `None` outside the Clip-launch layout and for
/// chords Live does not claim there.
pub fn command_for(chord: &Chord, style: Style) -> Command {
    if style != Style::ClipLaunch {
        return Command::None;
    }
    let key = if ('a' as i32..='z' as i32).contains(&chord.key) {
        chord.key - 'a' as i32 + 'A' as i32
    } else {
        chord.key
    };
    match chord.mods {
        NONE => {
            if key == TAB {
                Command::ToggleView
            } else if key == 'O' as i32 {
                Command::Metronome
            } else if key == F9 {
                Command::ArrangementRecord
            } else if key == F10 {
                Command::BackToArrangement
            } else if key == 'M' as i32 {
                Command::ComputerKeyboard
            } else if key == 'H' as i32 {
                Command::OptimizeHeight
            } else {
                Command::None
            }
        }
        c if c == CTRL | SHIFT => {
            if key == F9 {
                Command::SessionRecord
            } else if key == 'F' as i32 {
                Command::Follow
            } else {
                Command::None
            }
        }
        c if c == CTRL | ALT => {
            if key == 'B' as i32 {
                Command::Browser
            } else {
                Command::None
            }
        }
        SHIFT => {
            if key == SPACE {
                Command::ContinuePlay
            } else {
                Command::None
            }
        }
        CTRL => {
            if key == 'J' as i32 {
                Command::Consolidate
            } else if key == 'D' as i32 {
                Command::Duplicate
            } else {
                Command::None
            }
        }
        _ => Command::None,
    }
}

/// The key's text for a menu row (`"\tO"`), empty where the key does not act.
pub fn menu_key(command: Command, style: Style) -> &'static str {
    if style != Style::ClipLaunch {
        return "";
    }
    match command {
        Command::ToggleView => "\tTab",
        Command::Metronome => "\tO",
        Command::ArrangementRecord => "\tF9",
        Command::SessionRecord => "\tCtrl+Shift+F9",
        Command::BackToArrangement => "\tF10",
        Command::ComputerKeyboard => "\tM",
        Command::Browser => "\tCtrl+Alt+B",
        Command::Follow => "\tCtrl+Shift+F",
        Command::Consolidate => "\tCtrl+J",
        Command::ContinuePlay => "\tShift+Space",
        Command::OptimizeHeight => "\tH",
        Command::Duplicate => "\tCtrl+D",
        Command::None => "",
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn k(key: i32, mods: u8) -> Chord {
        Chord::new(key, mods)
    }

    // details190ih_live_keys_only_in_the_clip_launch_layout (Details190ihTests.inc)
    #[test]
    fn live_keys_only_in_the_clip_launch_layout() {
        let live = [
            (k(TAB, NONE), Command::ToggleView),
            (k('O' as i32, NONE), Command::Metronome),
            (k('o' as i32, NONE), Command::Metronome),
            (k(F9, NONE), Command::ArrangementRecord),
            (k(F9, CTRL | SHIFT), Command::SessionRecord),
            (k(F10, NONE), Command::BackToArrangement),
            (k('M' as i32, NONE), Command::ComputerKeyboard),
            (k('B' as i32, CTRL | ALT), Command::Browser),
            (k('F' as i32, CTRL | SHIFT), Command::Follow),
            (k('J' as i32, CTRL), Command::Consolidate),
        ];
        for (chord, command) in live {
            assert_eq!(command_for(&chord, Style::ClipLaunch), command);
            assert_eq!(command_for(&chord, Style::Pattern), Command::None);
            assert_eq!(command_for(&chord, Style::Simple), Command::None);
            assert!(menu_key(command, Style::ClipLaunch).len() > 1);
            assert!(menu_key(command, Style::Pattern).is_empty());
            assert!(menu_key(command, Style::Simple).is_empty());
        }
        // nearby chords stay free of Live's meaning
        assert_eq!(command_for(&k(TAB, SHIFT), Style::ClipLaunch), Command::None); // (Shift+Tab: detail view switch)
        assert_eq!(command_for(&k('M' as i32, CTRL), Style::ClipLaunch), Command::None); // (Ctrl+M: MIDI Map Mode)
        assert_eq!(command_for(&k('O' as i32, CTRL), Style::ClipLaunch), Command::None);
        assert_eq!(command_for(&k('X' as i32, NONE), Style::ClipLaunch), Command::None);
        assert_eq!(command_for(&k('B' as i32, CTRL), Style::ClipLaunch), Command::None);
        assert_eq!(menu_key(Command::None, Style::ClipLaunch), "");
    }

    // details190ld_live_continue_play_only_in_clip_launch (Details190ldTests.inc)
    #[test]
    fn continue_play_only_in_clip_launch() {
        assert_eq!(command_for(&k(SPACE, SHIFT), Style::ClipLaunch), Command::ContinuePlay);
        assert_eq!(command_for(&k(SPACE, SHIFT), Style::Pattern), Command::None);
        assert_eq!(command_for(&k(SPACE, SHIFT), Style::Simple), Command::None);
        assert_eq!(command_for(&k(SPACE, NONE), Style::ClipLaunch), Command::None); // (plain Space: play / stop)
        assert_eq!(menu_key(Command::ContinuePlay, Style::ClipLaunch), "\tShift+Space");
    }

    // quickwins190vt_keys_and_guide (QuickWins190vtTests.inc, the H part)
    #[test]
    fn optimize_height_only_in_clip_launch() {
        assert_eq!(command_for(&k('H' as i32, NONE), Style::ClipLaunch), Command::OptimizeHeight);
        assert_eq!(command_for(&k('h' as i32, NONE), Style::ClipLaunch), Command::OptimizeHeight);
        assert_eq!(command_for(&k('H' as i32, NONE), Style::Pattern), Command::None);
        assert_eq!(command_for(&k('H' as i32, NONE), Style::Simple), Command::None);
        assert_eq!(menu_key(Command::OptimizeHeight, Style::ClipLaunch), "\tH");
    }

    // ui190vm_live_ctrl_d_duplicates (Ui034_190vmTests.inc)
    #[test]
    fn ctrl_d_duplicates_only_in_clip_launch() {
        assert_eq!(command_for(&k('D' as i32, CTRL), Style::ClipLaunch), Command::Duplicate);
        assert_eq!(command_for(&k('d' as i32, CTRL), Style::ClipLaunch), Command::Duplicate);
        assert_eq!(command_for(&k('D' as i32, CTRL), Style::Pattern), Command::None);
        assert_eq!(command_for(&k('D' as i32, CTRL), Style::Simple), Command::None);
        assert_eq!(command_for(&k('D' as i32, CTRL | SHIFT), Style::ClipLaunch), Command::None);
        assert_eq!(menu_key(Command::Duplicate, Style::ClipLaunch), "\tCtrl+D");
    }

    #[test]
    fn menu_key_texts_match_the_cpp_table() {
        let expected = [
            (Command::ToggleView, "\tTab"),
            (Command::Metronome, "\tO"),
            (Command::ArrangementRecord, "\tF9"),
            (Command::SessionRecord, "\tCtrl+Shift+F9"),
            (Command::BackToArrangement, "\tF10"),
            (Command::ComputerKeyboard, "\tM"),
            (Command::Browser, "\tCtrl+Alt+B"),
            (Command::Follow, "\tCtrl+Shift+F"),
            (Command::Consolidate, "\tCtrl+J"),
            (Command::ContinuePlay, "\tShift+Space"),
            (Command::OptimizeHeight, "\tH"),
            (Command::Duplicate, "\tCtrl+D"),
        ];
        for (command, text) in expected {
            assert_eq!(menu_key(command, Style::ClipLaunch), text);
        }
    }
}
