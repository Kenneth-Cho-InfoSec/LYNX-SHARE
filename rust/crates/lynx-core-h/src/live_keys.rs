//! Port of `core/LiveKeys.h`.
//!
//! Round 190ih (PLAN R12, owner decision L1): Ableton Live's keyboard shortcuts in the Clip-launch layout. Live's
//! manual (Keyboard Shortcuts; Live Concepts 3.6; Arrangement View 6.13) gives them; in this layout they take Live's
//! meaning, as round 190cm did for Ctrl+I / Ctrl+R (core/SessionKeys.h). In the Pattern (FL) and Simple layouts
//! nothing changes: the chords fall through to LYNX's key map there.
//!
//!   Tab           toggle Session ↔ Arrangement view       (LYNX: the clip grid ↔ the Playlist; from "Both", the grid)
//!   O             metronome on / off                      (FL layout: Ctrl+M, which is MIDI Map Mode here)
//!   F9            Arrangement Record (recording on / off)  (FL layout: F9 = Mixer)
//!   Ctrl+Shift+F9 Session Record (the selected scene)
//!   F10           Back to Arrangement                     (FL layout: F10 = MIDI settings)
//!   M             Computer MIDI Keyboard on / off          (FL layout: Ctrl+T)
//!   Ctrl+Alt+B    show / hide the Browser                 (FL layout: Alt+F8)
//!   Ctrl+Shift+F  Follow on / off                         (the Playlist's follow)
//!   Ctrl+J        Consolidate (LYNX's consolidate of the Playlist selection, which renders it to audio)
//!   Ctrl+D        Duplicate the Playlist's selected clips (issue #412, round 190vm; FL's Ctrl+D is Deselect, its Duplicate
//!                 Ctrl+B, both kept in the Pattern layout). Only with the Playlist focused and clips selected; elsewhere the
//!                 key goes on (the clip grid's own Ctrl+D, Deselect)
//! Not here yet (they need the clip grid or the Playlist, edited by another round): 0 = deactivate the selected clip,
//! Ctrl+E = split, Shift+? = Info View.

use lynx_core::layoutstyle;
use lynx_platform::keys::{self, Chord};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum Command {
    #[default]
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
    // round 190ld (DL-66): Live's Shift+Space "Continue Play" from where the song stopped
    ContinuePlay,
    // round 190vt (QW-L2): Live's H "Optimize Arrangement Height" (a toggle; the typing keyboard keeps H when on)
    OptimizeHeight,
    // round 190vm (issue #412): Ctrl+D duplicates the Playlist's selected clips
    Duplicate,
}

pub fn command_for(chord: Chord, style: layoutstyle::Style) -> Command {
    use keys::key;
    if style != layoutstyle::Style::ClipLaunch {
        return Command::None;
    }
    let k = if chord.key >= 'a' as i32 && chord.key <= 'z' as i32 {
        chord.key - 'a' as i32 + 'A' as i32
    } else {
        chord.key
    };
    match chord.mods {
        keys::NONE => match k {
            key::TAB => Command::ToggleView,
            k if k == 'O' as i32 => Command::Metronome,
            key::F9 => Command::ArrangementRecord,
            key::F10 => Command::BackToArrangement,
            k if k == 'M' as i32 => Command::ComputerKeyboard,
            k if k == 'H' as i32 => Command::OptimizeHeight,
            _ => Command::None,
        },
        m if m == (keys::CTRL | keys::SHIFT) => match k {
            key::F9 => Command::SessionRecord,
            k if k == 'F' as i32 => Command::Follow,
            _ => Command::None,
        },
        m if m == (keys::CTRL | keys::ALT) => {
            if k == 'B' as i32 {
                Command::Browser
            } else {
                Command::None
            }
        }
        m if m == keys::SHIFT => {
            if k == key::SPACE {
                Command::ContinuePlay
            } else {
                Command::None
            }
        }
        m if m == keys::CTRL => match k {
            k if k == 'J' as i32 => Command::Consolidate,
            k if k == 'D' as i32 => Command::Duplicate,
            _ => Command::None,
        },
        _ => Command::None,
    }
}

/// The key's text for a menu row ("\tO"), empty where the key does not act.
pub fn menu_key(c: Command, style: layoutstyle::Style) -> &'static str {
    if style != layoutstyle::Style::ClipLaunch {
        return "";
    }
    match c {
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
