//! Ported from `tests/Details190ihTests.inc`, `tests/Details190ldTests.inc`,
//! `tests/Ui034_190vmTests.inc` and `tests/QuickWins190vtTests.inc`: the `LiveKeys.h` parts.

use lynx_core::layoutstyle::Style;
use lynx_core_h::live_keys::{command_for, menu_key, Command};
use lynx_platform::keys::{self, key, Chord};

fn chord(k: i32, mods: u8) -> Chord {
    Chord::new(k, mods)
}

// R12 (owner decision L1, DL-C): Live's keys act only in the Clip-launch layout; Pattern and Simple keep LYNX's keys
#[test]
fn details190ih_live_keys_only_in_the_clip_launch_layout() {
    let live = [
        (chord(key::TAB, keys::NONE), Command::ToggleView),
        (chord('O' as i32, keys::NONE), Command::Metronome),
        (chord('o' as i32, keys::NONE), Command::Metronome),
        (chord(key::F9, keys::NONE), Command::ArrangementRecord),
        (chord(key::F9, keys::CTRL | keys::SHIFT), Command::SessionRecord),
        (chord(key::F10, keys::NONE), Command::BackToArrangement),
        (chord('M' as i32, keys::NONE), Command::ComputerKeyboard),
        (chord('B' as i32, keys::CTRL | keys::ALT), Command::Browser),
        (chord('F' as i32, keys::CTRL | keys::SHIFT), Command::Follow),
        (chord('J' as i32, keys::CTRL), Command::Consolidate),
    ];
    for (c, command) in live {
        assert_eq!(command_for(c, Style::ClipLaunch), command);
        assert_eq!(command_for(c, Style::Pattern), Command::None);
        assert_eq!(command_for(c, Style::Simple), Command::None);
        assert!(menu_key(command, Style::ClipLaunch).len() > 1);
        assert!(menu_key(command, Style::Pattern).is_empty());
    }
    // nearby chords stay free of Live's meaning
    assert_eq!(command_for(chord(key::TAB, keys::SHIFT), Style::ClipLaunch), Command::None); // (Shift+Tab: detail view switch)
    assert_eq!(command_for(chord('M' as i32, keys::CTRL), Style::ClipLaunch), Command::None); // (Ctrl+M: MIDI Map Mode)
    assert_eq!(command_for(chord('O' as i32, keys::CTRL), Style::ClipLaunch), Command::None);
}

// Live's Shift+Space ("Continue Play") acts only in the Clip-launch layout; FL's Shift+Space stays in the others
#[test]
fn details190ld_live_continue_play_only_in_clip_launch() {
    assert_eq!(
        command_for(chord(key::SPACE, keys::SHIFT), Style::ClipLaunch),
        Command::ContinuePlay
    );
    assert_eq!(command_for(chord(key::SPACE, keys::SHIFT), Style::Pattern), Command::None);
    assert_eq!(command_for(chord(key::SPACE, keys::SHIFT), Style::Simple), Command::None);
    assert_eq!(command_for(chord(key::SPACE, keys::NONE), Style::ClipLaunch), Command::None); // (plain Space: play / stop)
    assert_eq!(menu_key(Command::ContinuePlay, Style::ClipLaunch), "\tShift+Space");
}

// #412: Live's Ctrl+D (Duplicate) in the Clip-launch layout; FL's Ctrl+D (Deselect) and Ctrl+B elsewhere
#[test]
fn ui190vm_live_ctrl_d_duplicates() {
    assert_eq!(command_for(chord('D' as i32, keys::CTRL), Style::ClipLaunch), Command::Duplicate);
    assert_eq!(command_for(chord('d' as i32, keys::CTRL), Style::ClipLaunch), Command::Duplicate);
    assert_eq!(command_for(chord('D' as i32, keys::CTRL), Style::Pattern), Command::None);
    assert_eq!(command_for(chord('D' as i32, keys::CTRL), Style::Simple), Command::None);
    assert_eq!(
        command_for(chord('D' as i32, keys::CTRL | keys::SHIFT), Style::ClipLaunch),
        Command::None
    );
    assert_eq!(menu_key(Command::Duplicate, Style::ClipLaunch), "\tCtrl+D");
}

// Every command's exact menu text (the C++ header's switch), and empty in both non-Clip-launch layouts
#[test]
fn live_keys_menu_key_exact_for_every_command() {
    let keys = [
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
    for (c, text) in keys {
        assert_eq!(menu_key(c, Style::ClipLaunch), text);
        assert_eq!(menu_key(c, Style::Pattern), "");
        assert_eq!(menu_key(c, Style::Simple), "");
    }
    assert_eq!(menu_key(Command::None, Style::ClipLaunch), "");
    assert_eq!(menu_key(Command::None, Style::Pattern), "");
    assert_eq!(menu_key(Command::None, Style::Simple), "");
}

// The C++ folds 'a'..'z' to upper case before matching, in every modifier group (upper case covered above)
#[test]
fn live_keys_lowercase_folds_in_every_group() {
    let live = [
        (chord('m' as i32, keys::NONE), Command::ComputerKeyboard),
        (chord('b' as i32, keys::CTRL | keys::ALT), Command::Browser),
        (chord('f' as i32, keys::CTRL | keys::SHIFT), Command::Follow),
        (chord('j' as i32, keys::CTRL), Command::Consolidate),
    ];
    for (c, command) in live {
        assert_eq!(command_for(c, Style::ClipLaunch), command);
        assert_eq!(command_for(c, Style::Pattern), Command::None);
        assert_eq!(command_for(c, Style::Simple), Command::None);
    }
}

// The C++ switch matches the modifier set exactly: nearby keys and supersets (Ctrl+Shift+Alt+…) stay free
#[test]
fn live_keys_nearby_and_superset_chords_stay_none() {
    let none = [
        // plain keys that are not Live's
        chord('A' as i32, keys::NONE),
        chord('P' as i32, keys::NONE),
        chord('X' as i32, keys::NONE),
        chord('0' as i32, keys::NONE), // (0 deactivate is SessionKeys, not LiveKeys)
        chord(key::ENTER, keys::NONE),
        chord(key::F1, keys::NONE),
        chord(key::F12, keys::NONE),
        chord(0, keys::NONE),
        // Ctrl alone: only J and D act
        chord('B' as i32, keys::CTRL),
        chord('F' as i32, keys::CTRL),
        chord('H' as i32, keys::CTRL),
        chord(key::TAB, keys::CTRL),
        chord(key::F9, keys::CTRL),
        chord(key::SPACE, keys::CTRL),
        // Shift alone: only Space acts
        chord('O' as i32, keys::SHIFT),
        chord('M' as i32, keys::SHIFT),
        chord('H' as i32, keys::SHIFT),
        chord(key::F9, keys::SHIFT),
        chord(key::F10, keys::SHIFT),
        // Alt alone: nothing acts
        chord(key::TAB, keys::ALT),
        chord('O' as i32, keys::ALT),
        chord('B' as i32, keys::ALT),
        chord(key::SPACE, keys::ALT),
        // Ctrl+Alt: only B acts
        chord('J' as i32, keys::CTRL | keys::ALT),
        chord('D' as i32, keys::CTRL | keys::ALT),
        chord('F' as i32, keys::CTRL | keys::ALT),
        chord(key::TAB, keys::CTRL | keys::ALT),
        chord(key::F9, keys::CTRL | keys::ALT),
        // Ctrl+Shift: only F9 and F act
        chord('J' as i32, keys::CTRL | keys::SHIFT),
        chord('B' as i32, keys::CTRL | keys::SHIFT),
        chord('M' as i32, keys::CTRL | keys::SHIFT),
        chord(key::TAB, keys::CTRL | keys::SHIFT),
        chord(key::F10, keys::CTRL | keys::SHIFT),
        chord(key::SPACE, keys::CTRL | keys::SHIFT),
        // supersets match no case of the switch
        chord(key::F9, keys::CTRL | keys::SHIFT | keys::ALT),
        chord('B' as i32, keys::CTRL | keys::SHIFT | keys::ALT),
        chord('F' as i32, keys::CTRL | keys::SHIFT | keys::ALT),
        chord('J' as i32, keys::CTRL | keys::SHIFT | keys::ALT),
        chord('D' as i32, keys::CTRL | keys::SHIFT | keys::ALT),
        chord(key::SPACE, keys::SHIFT | keys::ALT),
        chord('O' as i32, keys::CTRL | keys::SHIFT | keys::ALT),
        chord(0, keys::CTRL),
    ];
    for c in none {
        assert_eq!(command_for(c, Style::ClipLaunch), Command::None, "key={} mods={}", c.key, c.mods);
    }
}

// QW-L2: Live's H in the Clip-launch layout only
#[test]
fn quickwins190vt_live_h_optimizes_height() {
    assert_eq!(command_for(chord('H' as i32, keys::NONE), Style::ClipLaunch), Command::OptimizeHeight);
    assert_eq!(command_for(chord('h' as i32, keys::NONE), Style::ClipLaunch), Command::OptimizeHeight);
    assert_eq!(command_for(chord('H' as i32, keys::NONE), Style::Pattern), Command::None);
    assert_eq!(command_for(chord('H' as i32, keys::NONE), Style::Simple), Command::None);
    assert_eq!(menu_key(Command::OptimizeHeight, Style::ClipLaunch), "\tH");
}
