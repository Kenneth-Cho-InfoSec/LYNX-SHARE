//! Port of the pure-table part of `core/OsKeys.{h,cpp}` (round 190uk): each platform's reserved
//! keys and `platformDefaults` (FL's defaults with the keys a platform keeps moved). The rest of
//! OsKeys (desktop/platform names, raw<->chord, raw text, reserved lookup by table) is in
//! `lynx_platform::os_keys_ui`.

use crate::keymap::Context;
use lynx_platform::keys::{self, key, Chord};
use lynx_platform::modmap::Os;
use lynx_platform::os_keys_ui::{self, Desktop, Job, Platform, Raw, Reserved};

// C++ Desktop values: none=0, gnome=1, kde=2, other=3; bits are 1 << value.
const GNOME: u8 = 1 << 1;
const KDE: u8 = 1 << 2;
const ALL_LINUX: u8 = GNOME | KDE | (1 << 3);

fn bit(d: Desktop) -> u8 {
    match d {
        Desktop::None => 1 << 0,
        Desktop::Gnome => GNOME,
        Desktop::Kde => KDE,
        Desktop::Other => 1 << 3,
    }
}

fn mac_keys() -> Vec<(Reserved, u8)> {
    vec![
        (Reserved { key: Raw { key: 'Q' as i32, shift: false, control: false, alt: false, command: true, function: false }, job: Job::Quit, what: "Quit", lynx_action: None, fl_keeps: false }, 0),
        (Reserved { key: Raw { key: 'H' as i32, shift: false, control: false, alt: false, command: true, function: false }, job: Job::Hide, what: "Hide", lynx_action: None, fl_keeps: false }, 0),
        (Reserved { key: Raw { key: 'H' as i32, shift: false, control: false, alt: true, command: true, function: false }, job: Job::HideOthers, what: "Hide others", lynx_action: None, fl_keeps: false }, 0),
        (Reserved { key: Raw { key: 'M' as i32, shift: false, control: false, alt: false, command: true, function: false }, job: Job::Minimise, what: "Minimize", lynx_action: None, fl_keeps: false }, 0),
        (Reserved { key: Raw { key: 'M' as i32, shift: false, control: false, alt: true, command: true, function: false }, job: Job::MinimiseAll, what: "Minimize all", lynx_action: None, fl_keeps: false }, 0),
        (Reserved { key: Raw { key: 'W' as i32, shift: false, control: false, alt: false, command: true, function: false }, job: Job::CloseWindow, what: "Close the window", lynx_action: None, fl_keeps: false }, 0),
        (Reserved { key: Raw { key: 'W' as i32, shift: false, control: false, alt: true, command: true, function: false }, job: Job::CloseAllWindows, what: "Close all windows", lynx_action: None, fl_keeps: false }, 0),
        (Reserved { key: Raw { key: '`' as i32, shift: false, control: false, alt: false, command: true, function: false }, job: Job::CycleWindows, what: "Switch windows", lynx_action: None, fl_keeps: false }, 0),
        (Reserved { key: Raw { key: '`' as i32, shift: true, control: false, alt: false, command: true, function: false }, job: Job::CycleWindows, what: "Switch windows", lynx_action: None, fl_keeps: false }, 0),
        (Reserved { key: Raw { key: 'F' as i32, shift: false, control: true, alt: false, command: true, function: false }, job: Job::FullScreen, what: "Full screen", lynx_action: None, fl_keeps: false }, 0),
        (Reserved { key: Raw { key: 'F' as i32, shift: false, control: false, alt: false, command: false, function: true }, job: Job::FullScreen, what: "Full screen", lynx_action: None, fl_keeps: false }, 0),
        (Reserved { key: Raw { key: ',' as i32, shift: false, control: false, alt: false, command: true, function: false }, job: Job::Settings, what: "Settings", lynx_action: Some("view.settings"), fl_keeps: false }, 0),
        (Reserved { key: Raw { key: key::TAB, shift: false, control: false, alt: false, command: true, function: false }, job: Job::System, what: "Switch apps", lynx_action: None, fl_keeps: false }, 0),
        (Reserved { key: Raw { key: key::TAB, shift: true, control: false, alt: false, command: true, function: false }, job: Job::System, what: "Switch apps", lynx_action: None, fl_keeps: false }, 0),
        (Reserved { key: Raw { key: key::SPACE, shift: false, control: false, alt: false, command: true, function: false }, job: Job::System, what: "Spotlight", lynx_action: None, fl_keeps: false }, 0),
        (Reserved { key: Raw { key: key::SPACE, shift: false, control: false, alt: true, command: true, function: false }, job: Job::System, what: "Spotlight", lynx_action: None, fl_keeps: false }, 0),
        (Reserved { key: Raw { key: key::SPACE, shift: false, control: true, alt: false, command: true, function: false }, job: Job::System, what: "Emoji & symbols", lynx_action: None, fl_keeps: false }, 0),
        (Reserved { key: Raw { key: key::SPACE, shift: false, control: true, alt: false, command: false, function: false }, job: Job::System, what: "Input source", lynx_action: None, fl_keeps: false }, 0),
        (Reserved { key: Raw { key: key::ESCAPE, shift: false, control: false, alt: true, command: true, function: false }, job: Job::System, what: "Force quit", lynx_action: None, fl_keeps: false }, 0),
        (Reserved { key: Raw { key: 'Q' as i32, shift: false, control: true, alt: false, command: true, function: false }, job: Job::System, what: "Lock screen", lynx_action: None, fl_keeps: false }, 0),
        (Reserved { key: Raw { key: 'Q' as i32, shift: true, control: false, alt: false, command: true, function: false }, job: Job::System, what: "Log out", lynx_action: None, fl_keeps: false }, 0),
        (Reserved { key: Raw { key: 'Q' as i32, shift: true, control: false, alt: true, command: true, function: false }, job: Job::System, what: "Log out", lynx_action: None, fl_keeps: false }, 0),
        (Reserved { key: Raw { key: '3' as i32, shift: true, control: false, alt: false, command: true, function: false }, job: Job::System, what: "Screenshot", lynx_action: None, fl_keeps: false }, 0),
        (Reserved { key: Raw { key: '4' as i32, shift: true, control: false, alt: false, command: true, function: false }, job: Job::System, what: "Screenshot", lynx_action: None, fl_keeps: false }, 0),
        (Reserved { key: Raw { key: '5' as i32, shift: true, control: false, alt: false, command: true, function: false }, job: Job::System, what: "Screenshot", lynx_action: None, fl_keeps: false }, 0),
        (Reserved { key: Raw { key: 'D' as i32, shift: false, control: false, alt: true, command: true, function: false }, job: Job::System, what: "Show or hide the Dock", lynx_action: None, fl_keeps: false }, 0),
        (Reserved { key: Raw { key: key::UP, shift: false, control: true, alt: false, command: false, function: false }, job: Job::System, what: "Mission Control", lynx_action: None, fl_keeps: false }, 0),
        (Reserved { key: Raw { key: key::DOWN, shift: false, control: true, alt: false, command: false, function: false }, job: Job::System, what: "Mission Control", lynx_action: None, fl_keeps: false }, 0),
        (Reserved { key: Raw { key: key::LEFT, shift: false, control: true, alt: false, command: false, function: false }, job: Job::System, what: "Switch desktops", lynx_action: None, fl_keeps: false }, 0),
        (Reserved { key: Raw { key: key::RIGHT, shift: false, control: true, alt: false, command: false, function: false }, job: Job::System, what: "Switch desktops", lynx_action: None, fl_keeps: false }, 0),
        (Reserved { key: Raw { key: key::F11, shift: false, control: false, alt: false, command: false, function: false }, job: Job::System, what: "Show desktop", lynx_action: None, fl_keeps: true }, 0),
    ]
}

fn windows_keys() -> Vec<(Reserved, u8)> {
    vec![
        (Reserved { key: Raw { key: key::F4, shift: false, control: false, alt: true, command: false, function: false }, job: Job::CloseWindow, what: "Close the window", lynx_action: Some("file.exit"), fl_keeps: false }, 0),
        (Reserved { key: Raw { key: key::TAB, shift: false, control: false, alt: true, command: false, function: false }, job: Job::System, what: "Switch windows", lynx_action: None, fl_keeps: false }, 0),
        (Reserved { key: Raw { key: key::TAB, shift: true, control: false, alt: true, command: false, function: false }, job: Job::System, what: "Switch windows", lynx_action: None, fl_keeps: false }, 0),
        (Reserved { key: Raw { key: key::TAB, shift: false, control: true, alt: true, command: false, function: false }, job: Job::System, what: "Switch windows", lynx_action: None, fl_keeps: false }, 0),
        (Reserved { key: Raw { key: key::ESCAPE, shift: false, control: false, alt: true, command: false, function: false }, job: Job::System, what: "Switch windows", lynx_action: None, fl_keeps: false }, 0),
        (Reserved { key: Raw { key: key::SPACE, shift: false, control: false, alt: true, command: false, function: false }, job: Job::System, what: "Window menu", lynx_action: None, fl_keeps: false }, 0),
        (Reserved { key: Raw { key: key::ESCAPE, shift: false, control: true, alt: false, command: false, function: false }, job: Job::System, what: "Start menu", lynx_action: None, fl_keeps: false }, 0),
        (Reserved { key: Raw { key: key::ESCAPE, shift: true, control: true, alt: false, command: false, function: false }, job: Job::System, what: "Task Manager", lynx_action: None, fl_keeps: false }, 0),
        (Reserved { key: Raw { key: key::DEL, shift: false, control: true, alt: true, command: false, function: false }, job: Job::System, what: "Security screen", lynx_action: None, fl_keeps: false }, 0),
    ]
}

fn linux_keys() -> Vec<(Reserved, u8)> {
    vec![
        (Reserved { key: Raw { key: key::F4, shift: false, control: false, alt: true, command: false, function: false }, job: Job::CloseWindow, what: "Close the window", lynx_action: Some("file.exit"), fl_keeps: false }, ALL_LINUX),
        (Reserved { key: Raw { key: key::TAB, shift: false, control: false, alt: true, command: false, function: false }, job: Job::System, what: "Switch windows", lynx_action: None, fl_keeps: false }, ALL_LINUX),
        (Reserved { key: Raw { key: key::TAB, shift: true, control: false, alt: true, command: false, function: false }, job: Job::System, what: "Switch windows", lynx_action: None, fl_keeps: false }, ALL_LINUX),
        (Reserved { key: Raw { key: key::DEL, shift: false, control: true, alt: true, command: false, function: false }, job: Job::System, what: "Log out", lynx_action: None, fl_keeps: false }, ALL_LINUX),
        (Reserved { key: Raw { key: '`' as i32, shift: false, control: false, alt: true, command: false, function: false }, job: Job::System, what: "Switch windows", lynx_action: None, fl_keeps: false }, (GNOME | KDE)),
        (Reserved { key: Raw { key: '`' as i32, shift: true, control: false, alt: true, command: false, function: false }, job: Job::System, what: "Switch windows", lynx_action: None, fl_keeps: false }, (GNOME | KDE)),
        (Reserved { key: Raw { key: key::ESCAPE, shift: false, control: false, alt: true, command: false, function: false }, job: Job::System, what: "Switch windows", lynx_action: None, fl_keeps: false }, GNOME),
        (Reserved { key: Raw { key: key::ESCAPE, shift: true, control: false, alt: true, command: false, function: false }, job: Job::System, what: "Switch windows", lynx_action: None, fl_keeps: false }, GNOME),
        (Reserved { key: Raw { key: key::TAB, shift: false, control: true, alt: true, command: false, function: false }, job: Job::System, what: "Switch windows", lynx_action: None, fl_keeps: false }, GNOME),
        (Reserved { key: Raw { key: key::TAB, shift: true, control: true, alt: true, command: false, function: false }, job: Job::System, what: "Switch windows", lynx_action: None, fl_keeps: false }, GNOME),
        (Reserved { key: Raw { key: key::ESCAPE, shift: false, control: true, alt: true, command: false, function: false }, job: Job::System, what: "Switch windows", lynx_action: None, fl_keeps: false }, GNOME),
        (Reserved { key: Raw { key: key::ESCAPE, shift: true, control: true, alt: true, command: false, function: false }, job: Job::System, what: "Switch windows", lynx_action: None, fl_keeps: false }, GNOME),
        (Reserved { key: Raw { key: key::F2, shift: false, control: false, alt: true, command: false, function: false }, job: Job::System, what: "Run a command", lynx_action: None, fl_keeps: false }, (GNOME | KDE)),
        (Reserved { key: Raw { key: key::SPACE, shift: false, control: false, alt: true, command: false, function: false }, job: Job::System, what: "Window menu", lynx_action: None, fl_keeps: false }, GNOME),
        (Reserved { key: Raw { key: key::F5, shift: false, control: false, alt: true, command: false, function: false }, job: Job::System, what: "Restore the window", lynx_action: None, fl_keeps: false }, GNOME),
        (Reserved { key: Raw { key: key::F6, shift: false, control: false, alt: true, command: false, function: false }, job: Job::System, what: "Switch windows", lynx_action: None, fl_keeps: false }, GNOME),
        (Reserved { key: Raw { key: key::F6, shift: true, control: false, alt: true, command: false, function: false }, job: Job::System, what: "Switch windows", lynx_action: None, fl_keeps: false }, GNOME),
        (Reserved { key: Raw { key: key::F7, shift: false, control: false, alt: true, command: false, function: false }, job: Job::System, what: "Move the window", lynx_action: None, fl_keeps: false }, GNOME),
        (Reserved { key: Raw { key: key::F8, shift: false, control: false, alt: true, command: false, function: false }, job: Job::System, what: "Resize the window", lynx_action: None, fl_keeps: false }, GNOME),
        (Reserved { key: Raw { key: key::F10, shift: false, control: false, alt: true, command: false, function: false }, job: Job::System, what: "Maximize or restore", lynx_action: None, fl_keeps: false }, GNOME),
        (Reserved { key: Raw { key: key::LEFT, shift: false, control: true, alt: true, command: false, function: false }, job: Job::System, what: "Switch desktops", lynx_action: None, fl_keeps: false }, GNOME),
        (Reserved { key: Raw { key: key::RIGHT, shift: false, control: true, alt: true, command: false, function: false }, job: Job::System, what: "Switch desktops", lynx_action: None, fl_keeps: false }, GNOME),
        (Reserved { key: Raw { key: key::UP, shift: false, control: true, alt: true, command: false, function: false }, job: Job::System, what: "Switch desktops", lynx_action: None, fl_keeps: false }, GNOME),
        (Reserved { key: Raw { key: key::DOWN, shift: false, control: true, alt: true, command: false, function: false }, job: Job::System, what: "Switch desktops", lynx_action: None, fl_keeps: false }, GNOME),
        (Reserved { key: Raw { key: key::LEFT, shift: true, control: true, alt: true, command: false, function: false }, job: Job::System, what: "Switch desktops", lynx_action: None, fl_keeps: false }, GNOME),
        (Reserved { key: Raw { key: key::RIGHT, shift: true, control: true, alt: true, command: false, function: false }, job: Job::System, what: "Switch desktops", lynx_action: None, fl_keeps: false }, GNOME),
        (Reserved { key: Raw { key: key::UP, shift: true, control: true, alt: true, command: false, function: false }, job: Job::System, what: "Switch desktops", lynx_action: None, fl_keeps: false }, GNOME),
        (Reserved { key: Raw { key: key::DOWN, shift: true, control: true, alt: true, command: false, function: false }, job: Job::System, what: "Switch desktops", lynx_action: None, fl_keeps: false }, GNOME),
        (Reserved { key: Raw { key: 'R' as i32, shift: true, control: true, alt: true, command: false, function: false }, job: Job::System, what: "Screen recording", lynx_action: None, fl_keeps: false }, GNOME),
        (Reserved { key: Raw { key: key::F3, shift: false, control: false, alt: true, command: false, function: false }, job: Job::System, what: "Window menu", lynx_action: None, fl_keeps: false }, KDE),
        (Reserved { key: Raw { key: key::SPACE, shift: false, control: false, alt: true, command: false, function: false }, job: Job::System, what: "Run a command", lynx_action: None, fl_keeps: false }, KDE),
        (Reserved { key: Raw { key: key::ESCAPE, shift: false, control: true, alt: true, command: false, function: false }, job: Job::System, what: "Force quit", lynx_action: None, fl_keeps: false }, KDE),
        (Reserved { key: Raw { key: key::F1, shift: false, control: true, alt: false, command: false, function: false }, job: Job::System, what: "Switch desktops", lynx_action: None, fl_keeps: false }, KDE),
        (Reserved { key: Raw { key: key::F2, shift: false, control: true, alt: false, command: false, function: false }, job: Job::System, what: "Switch desktops", lynx_action: None, fl_keeps: false }, KDE),
        (Reserved { key: Raw { key: key::F3, shift: false, control: true, alt: false, command: false, function: false }, job: Job::System, what: "Switch desktops", lynx_action: None, fl_keeps: false }, KDE),
        (Reserved { key: Raw { key: key::F4, shift: false, control: true, alt: false, command: false, function: false }, job: Job::System, what: "Switch desktops", lynx_action: None, fl_keeps: false }, KDE),
        (Reserved { key: Raw { key: key::F7, shift: false, control: true, alt: false, command: false, function: false }, job: Job::System, what: "Switch windows", lynx_action: None, fl_keeps: false }, KDE),
        (Reserved { key: Raw { key: key::F9, shift: false, control: true, alt: false, command: false, function: false }, job: Job::System, what: "Switch windows", lynx_action: None, fl_keeps: false }, KDE),
        (Reserved { key: Raw { key: key::F10, shift: false, control: true, alt: false, command: false, function: false }, job: Job::System, what: "Switch windows", lynx_action: None, fl_keeps: false }, KDE),
        (Reserved { key: Raw { key: key::F12, shift: false, control: true, alt: false, command: false, function: false }, job: Job::System, what: "Show desktop", lynx_action: None, fl_keeps: false }, KDE),
        (Reserved { key: Raw { key: key::ESCAPE, shift: false, control: true, alt: false, command: false, function: false }, job: Job::System, what: "System activity", lynx_action: None, fl_keeps: false }, KDE),
        (Reserved { key: Raw { key: 'L' as i32, shift: false, control: true, alt: true, command: false, function: false }, job: Job::System, what: "Lock screen", lynx_action: None, fl_keeps: false }, KDE),
        (Reserved { key: Raw { key: 'A' as i32, shift: false, control: true, alt: true, command: false, function: false }, job: Job::System, what: "Switch windows", lynx_action: None, fl_keeps: false }, KDE),
    ]
}
/// The platform's reserved keys (Linux: every desktop's ones plus `p.desktop`'s).
pub fn reserved_keys(p: Platform) -> Vec<Reserved> {
    if p.os == Os::Mac {
        return mac_keys().into_iter().map(|(r, _)| r).collect();
    }
    if p.os == Os::Windows {
        return windows_keys().into_iter().map(|(r, _)| r).collect();
    }
    let d = if p.desktop == Desktop::None { Desktop::Other } else { p.desktop };
    linux_keys().into_iter().filter(|(_, desktops)| desktops & bit(d) != 0).map(|(r, _)| r).collect()
}

/// The reserved key a raw key is on a platform.
pub fn reserved(key: &Raw, p: Platform) -> Option<Reserved> {
    os_keys_ui::reserved(key, p, &reserved_keys(p))
}

/// The reserved key a chord is on a platform.
pub fn reserved_chord(c: &Chord, p: Platform) -> Option<Reserved> {
    if c.is_valid() {
        reserved(&os_keys_ui::raw_of(c, p.os), p)
    } else {
        None
    }
}

// FL Studio for Mac's own keys where Windows' collide with macOS (FL manual, "Shortcuts"):
const FL_MAC_KEYS: [(&str, Chord, Chord); 2] = [
    ("pianoRoll.quickQuantize", Chord::new('Q' as i32, keys::CTRL), Chord::new('Q' as i32, keys::CTRL | keys::ALT)),
    ("playlist.quantizeStarts", Chord::new('Q' as i32, keys::CTRL), Chord::new('Q' as i32, keys::CTRL | keys::ALT)),
];

/// The default keys of every action on `p`: FL's (`all`'s chords) with every key the platform keeps
/// moved (FL for Mac's key, else Shift added when free, else none).
pub fn platform_defaults(all: &[(&str, Context, &[Chord])], p: Platform) -> Vec<Vec<Chord>> {
    let mut out: Vec<Vec<Chord>> = all.iter().map(|a| a.2.to_vec()).collect();
    if p == Platform::fl_reference() {
        return out;
    }
    let contexts_meet = |a: Context, b: Context| a == b || a == Context::Global || b == Context::Global;
    for i in 0..all.len() {
        let mut kept: Vec<Chord> = Vec::new();
        for &c in all[i].2 {
            let r = reserved_chord(&c, p);
            let keep = match &r {
                None => true,
                Some(r) => r.fl_keeps || r.lynx_action == Some(all[i].0),
            };
            if keep {
                kept.push(c);
                continue;
            }
            let mut to: Option<Chord> = None;
            if p.os == Os::Mac {
                for (id, from, dest) in FL_MAC_KEYS {
                    if id == all[i].0 && from == c {
                        to = Some(dest);
                    }
                }
            }
            if to.is_none() && c.mods & keys::SHIFT == 0 {
                to = Some(Chord::new(c.key, c.mods | keys::SHIFT));
            }
            if let Some(to) = to {
                let taken = (0..all.len()).any(|j| j != i && contexts_meet(all[j].1, all[i].1) && out[j].contains(&to));
                if reserved_chord(&to, p).is_none() && !taken && !kept.contains(&to) {
                    kept.push(to);
                }
            }
        }
        out[i] = kept;
    }
    out
}
