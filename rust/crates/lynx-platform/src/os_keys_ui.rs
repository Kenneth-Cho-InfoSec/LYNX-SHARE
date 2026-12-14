//! The keys each OS keeps for itself: the desktop name, the platform's name, a raw key from a chord (FL's Ctrl is ⌘ on
//! macOS), the chord back (invalid where the OS holds the key), their text with the platform's symbols, and the routing
//! of a reserved key to LYNX's action, the system, or nothing. Port of the JUCE-free logic of `src/ui/OsKeysUi.cpp` and
//! the rules of `src/core/OsKeys.h`; the reserved-key tables and the window/menu actions are host glue.

use crate::keys::{self, Chord};
use crate::modmap::Os;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Desktop {
    #[default]
    None,
    Gnome,
    Kde,
    Other,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Platform {
    pub os: Os,
    pub desktop: Desktop,
}

impl Default for Platform {
    fn default() -> Self {
        Self { os: Os::Windows, desktop: Desktop::None }
    }
}

impl Platform {
    /// FL Studio's own platform: the key map's reference.
    pub fn fl_reference() -> Self {
        Self { os: Os::Windows, desktop: Desktop::None }
    }
}

/// XDG_CURRENT_DESKTOP ("GNOME", "ubuntu:GNOME", "KDE"...) -> the desktop; other for an empty or unknown one.
pub fn desktop_of(xdg: &str) -> Desktop {
    let u = xdg.to_uppercase();
    let has = |name: &str| u.split(':').any(|part| part == name);
    if has("KDE") {
        return Desktop::Kde;
    }
    for g in ["GNOME", "UNITY", "PANTHEON", "BUDGIE", "X-CINNAMON", "CINNAMON", "MATE", "XFCE"] {
        if has(g) {
            return Desktop::Gnome;
        }
    }
    Desktop::Other
}

pub fn platform_name(p: Platform) -> &'static str {
    match p.os {
        Os::Mac => "macOS",
        Os::Windows => "Windows",
        Os::Linux => match p.desktop {
            Desktop::Gnome => "Linux (GNOME)",
            Desktop::Kde => "Linux (KDE Plasma)",
            _ => "Linux",
        },
    }
}

/// A key as the system sees it (`command`: ⌘ on macOS; `function`: macOS's Fn / Globe held).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Raw {
    pub key: i32,
    pub shift: bool,
    pub control: bool,
    pub alt: bool,
    pub command: bool,
    pub function: bool,
}

/// What the system does with a reserved key.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Job {
    #[default]
    None,
    Quit,
    Hide,
    HideOthers,
    Minimise,
    MinimiseAll,
    CloseWindow,
    CloseAllWindows,
    FullScreen,
    CycleWindows,
    Settings,
    /// The system or its window manager takes the key before any app.
    System,
}

/// A reserved key of a platform.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Reserved {
    pub key: Raw,
    pub job: Job,
    /// English ("Quit", "Spotlight"...).
    pub what: &'static str,
    /// The LYNX action that does this job and keeps the key as its default (None: none).
    pub lynx_action: Option<&'static str>,
    pub fl_keeps: bool,
}

/// A chord as the platform's keys: FL's Ctrl is ⌘ on macOS, Ctrl elsewhere.
pub fn raw_of(chord: &Chord, os: Os) -> Raw {
    let mut r = Raw { key: chord.key, shift: chord.mods & keys::SHIFT != 0, alt: chord.mods & keys::ALT != 0, ..Raw::default() };
    if os == Os::Mac {
        r.command = chord.mods & keys::CTRL != 0;
    } else {
        r.control = chord.mods & keys::CTRL != 0;
    }
    r
}

/// The chord a raw key is in the key map (invalid for keys it can't hold: macOS's Control or Fn held on a letter).
pub fn chord_of(r: &Raw, os: Os) -> Chord {
    if os == Os::Mac && (r.control || (r.function && (65..=90).contains(&r.key))) {
        return Chord::default();
    }
    if os != Os::Mac && r.command {
        return Chord::default();
    }
    let mods = (if r.shift { keys::SHIFT } else { 0 })
        | (if r.alt { keys::ALT } else { 0 })
        | (if if os == Os::Mac { r.command } else { r.control } { keys::CTRL } else { 0 });
    Chord { key: r.key, mods }
}

/// "⌘Q", "Ctrl+Alt+Del", "⌃⌘F", "Fn+F" (the platform's names).
pub fn raw_text(r: &Raw, os: Os) -> String {
    let key_name = keys::to_string(&Chord { key: r.key, mods: keys::NONE });
    if os == Os::Mac {
        // Apple's order: Control, Option, Shift, Command
        let mut out = String::new();
        if r.function && (65..=90).contains(&r.key) {
            out += "Fn+";
        }
        if r.control {
            out += "⌃";
        }
        if r.alt {
            out += "⌥";
        }
        if r.shift {
            out += "⇧";
        }
        if r.command {
            out += "⌘";
        }
        return out + &key_name;
    }
    let mut out = String::new();
    if r.control {
        out += "Ctrl+";
    }
    if r.shift {
        out += "Shift+";
    }
    if r.alt {
        out += "Alt+";
    }
    if r.command {
        out += if os == Os::Windows { "Win+" } else { "Super+" };
    }
    out + &key_name
}

/// The reserved key a raw key is on a platform (the host's table).
pub fn reserved(key: &Raw, platform: Platform, table: &[Reserved]) -> Option<Reserved> {
    let mut probe = *key;
    if platform.os == Os::Mac && !(65..=90).contains(&probe.key) {
        probe.function = false; // macOS reports Fn with the arrows and F-keys
    }
    table.iter().find(|r| r.key == probe).cloned()
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Route {
    #[default]
    Normal,
    /// The key runs this LYNX action.
    ToAction,
    /// The system or window manager keeps it.
    ToSystem,
}

/// A key map's queries the routing needs.
pub trait KeyMapLike {
    fn user_binds(&self, chord: &Chord) -> bool;
    fn chords_for(&self, action: &str) -> Vec<Chord>;
}

/// Where a key goes: the user's own binding wins, then LYNX's action for the reserved key, else the system.
pub fn route(key: &Raw, map: &dyn KeyMapLike, platform: Platform, table: &[Reserved], action: &mut Option<String>) -> Route {
    let Some(r) = reserved(key, platform, table) else {
        return Route::Normal;
    };
    if r.fl_keeps {
        return Route::Normal;
    }
    let chord = chord_of(key, platform.os);
    if chord.is_valid() && map.user_binds(&chord) {
        return Route::Normal;
    }
    if let Some(lynx_action) = r.lynx_action {
        if chord.is_valid() && map.chords_for(lynx_action).contains(&chord) {
            *action = Some(lynx_action.to_string());
            return Route::ToAction;
        }
    }
    Route::ToSystem
}

/// The Mac's ⌘M written into a "Ctrl+M" text (the parentheses around it, ASCII or full-width) is taken out: the
/// text is about MIDI, not Minimize.
pub fn without_mac_midi_map_key(text: &str, display_os: Os) -> String {
    if display_os != Os::Mac {
        return text.to_string();
    }
    let mac_key = "⌘M";
    let at = match text.find("Ctrl+M").or_else(|| text.find("Strg+M")).or_else(|| text.find(mac_key)) {
        Some(at) => at,
        None => return text.to_string(),
    };
    let open = text[..at].rfind('(').or_else(|| text[..at].rfind('（'));
    let close = text[at..].find(')').map(|i| i + at).or_else(|| text[at..].find('）').map(|i| i + at));
    match (open, close) {
        (Some(open), Some(close)) => format!("{}{}", text[..open].trim_end(), text[close + 1..].trim_end()),
        _ => text.replace("Ctrl+M", "MIDI").replace("Strg+M", "MIDI").replace(mac_key, "MIDI"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn desktops_and_names() {
        assert_eq!(desktop_of("ubuntu:GNOME"), Desktop::Gnome);
        assert_eq!(desktop_of("KDE"), Desktop::Kde);
        assert_eq!(desktop_of("X-Cinnamon"), Desktop::Gnome);
        assert_eq!(desktop_of("sway"), Desktop::Other);
        assert_eq!(desktop_of(""), Desktop::Other);
        assert_eq!(platform_name(Platform { os: Os::Mac, desktop: Desktop::None }), "macOS");
        assert_eq!(platform_name(Platform { os: Os::Windows, desktop: Desktop::None }), "Windows");
        assert_eq!(platform_name(Platform { os: Os::Linux, desktop: Desktop::Kde }), "Linux (KDE Plasma)");
        assert_eq!(platform_name(Platform { os: Os::Linux, desktop: Desktop::None }), "Linux");
        assert_eq!(Platform::fl_reference(), Platform { os: Os::Windows, desktop: Desktop::None });
    }

    #[test]
    fn oskeys190uk_desktop_names_and_platforms() {
        // tests/OsKeys190ukTests.inc (oskeys190uk_linux_desktops)
        assert_eq!(desktop_of("GNOME"), Desktop::Gnome);
        assert_eq!(desktop_of("Budgie:GNOME"), Desktop::Gnome);
        assert_eq!(desktop_of("XFCE"), Desktop::Gnome);
        assert_eq!(desktop_of("MATE"), Desktop::Gnome);
        assert_eq!(desktop_of("kde"), Desktop::Kde);
        assert_eq!(desktop_of("GNOMEISH"), Desktop::Other);
        assert_eq!(platform_name(Platform { os: Os::Linux, desktop: Desktop::Gnome }), "Linux (GNOME)");
        assert_eq!(platform_name(Platform { os: Os::Linux, desktop: Desktop::Other }), "Linux");
    }

    #[test]
    fn oskeys190uk_reserved_table_and_names() {
        // tests/OsKeys190ukTests.inc (oskeys190uk_reserved_table_and_names)
        let mac = Platform { os: Os::Mac, desktop: Desktop::None };
        let win = Platform { os: Os::Windows, desktop: Desktop::None };
        let entry = |key: Raw, job: Job, lynx_action: Option<&'static str>| Reserved {
            key,
            job,
            what: "English name",
            lynx_action,
            fl_keeps: false,
        };
        let mac_table = vec![
            entry(Raw { key: 'Q' as i32, command: true, ..Raw::default() }, Job::Quit, Some("file.quit")),
            entry(Raw { key: 'F' as i32, control: true, command: true, ..Raw::default() }, Job::FullScreen, None),
            entry(Raw { key: 'F' as i32, function: true, ..Raw::default() }, Job::FullScreen, None),
            entry(Raw { key: keys::key::F5, function: true, ..Raw::default() }, Job::FullScreen, None),
        ];
        let win_table = vec![
            entry(Raw { key: keys::key::SPACE, alt: true, ..Raw::default() }, Job::System, None),
            entry(Raw { key: keys::key::F4, alt: true, ..Raw::default() }, Job::System, Some("file.exit")),
        ];
        assert_eq!(reserved(&Raw { key: 'Q' as i32, command: true, ..Raw::default() }, mac, &mac_table).unwrap().job, Job::Quit); // ⌘Q
        assert_eq!(reserved(&Raw { key: 'F' as i32, control: true, command: true, ..Raw::default() }, mac, &mac_table).unwrap().job, Job::FullScreen); // ⌃⌘F
        assert_eq!(reserved(&Raw { key: 'F' as i32, function: true, ..Raw::default() }, mac, &mac_table).unwrap().job, Job::FullScreen); // Fn+F
        assert!(reserved(&Raw { key: keys::key::F5, function: true, ..Raw::default() }, mac, &mac_table).is_none()); // (Fn with an F-key)
        assert!(reserved(&Raw { key: 'Q' as i32, command: true, ..Raw::default() }, win, &win_table).is_none());
        assert_eq!(reserved(&Raw { key: keys::key::SPACE, alt: true, ..Raw::default() }, win, &win_table).unwrap().job, Job::System); // Alt+Space
        assert_eq!(
            reserved(&Raw { key: keys::key::F4, alt: true, ..Raw::default() }, win, &win_table).unwrap().lynx_action,
            Some("file.exit")
        );

        // FL's Ctrl is ⌘ on a Mac
        assert_eq!(raw_of(&Chord { key: 'Q' as i32, mods: keys::CTRL }, Os::Mac), Raw { key: 'Q' as i32, command: true, ..Raw::default() });
        assert_eq!(raw_of(&Chord { key: 'Q' as i32, mods: keys::CTRL }, Os::Windows), Raw { key: 'Q' as i32, control: true, ..Raw::default() });
        // ⌃ is no chord on a Mac
        assert!(!chord_of(&Raw { key: 'F' as i32, control: true, command: true, ..Raw::default() }, Os::Mac).is_valid());
        assert_eq!(
            chord_of(&Raw { key: 'H' as i32, shift: true, command: true, ..Raw::default() }, Os::Mac),
            Chord { key: 'H' as i32, mods: keys::CTRL | keys::SHIFT }
        );
        assert_eq!(raw_text(&Raw { key: 'H' as i32, alt: true, command: true, ..Raw::default() }, Os::Mac), "⌥⌘H");
        assert_eq!(raw_text(&Raw { key: keys::key::DEL, control: true, alt: true, ..Raw::default() }, Os::Windows), "Ctrl+Alt+Delete");
    }

    #[test]
    fn raw_and_chord_map_each_platform() {
        // FL's Ctrl+Q is ⌘Q on a Mac
        let ctrl_q = Chord { key: 'Q' as i32, mods: keys::CTRL };
        assert_eq!(raw_of(&ctrl_q, Os::Mac), Raw { key: 'Q' as i32, command: true, ..Raw::default() });
        assert_eq!(raw_of(&ctrl_q, Os::Windows).control, true);
        // a Mac's Control is not a chord (the system keeps it), Fn on a letter either
        assert_eq!(chord_of(&Raw { key: 'A' as i32, control: true, ..Raw::default() }, Os::Mac), Chord::default());
        assert_eq!(chord_of(&Raw { key: 'A' as i32, function: true, ..Raw::default() }, Os::Mac), Chord::default());
        // Shift+Alt+A
        assert_eq!(chord_of(&Raw { key: 'A' as i32, shift: true, alt: true, ..Raw::default() }, Os::Linux), Chord { key: 'A' as i32, mods: keys::SHIFT | keys::ALT });
        // a Windows/Super key never reaches the map
        assert_eq!(chord_of(&Raw { key: 'A' as i32, command: true, ..Raw::default() }, Os::Windows), Chord::default());
    }

    #[test]
    fn the_raw_text_uses_the_platforms_names() {
        let r = Raw { key: 'Q' as i32, command: true, control: true, alt: true, shift: true, function: true };
        assert_eq!(raw_text(&r, Os::Mac), "Fn+⌃⌥⇧⌘Q");
        assert_eq!(raw_text(&r, Os::Windows), "Ctrl+Shift+Alt+Win+Q");
        assert_eq!(raw_text(&Raw { key: 'Q' as i32, command: true, ..Raw::default() }, Os::Linux), "Super+Q");
        assert_eq!(raw_text(&Raw { key: keys::key::SPACE, ..Raw::default() }, Os::Windows), "Space");
    }

    struct Map {
        binds: Vec<Chord>,
        action_chords: Vec<Chord>,
    }
    impl KeyMapLike for Map {
        fn user_binds(&self, chord: &Chord) -> bool {
            self.binds.contains(chord)
        }
        fn chords_for(&self, _action: &str) -> Vec<Chord> {
            self.action_chords.clone()
        }
    }

    #[test]
    fn routing_the_reserved_keys() {
        let platform = Platform { os: Os::Mac, desktop: Desktop::None };
        let quit = Reserved { key: Raw { key: 'Q' as i32, command: true, ..Raw::default() }, job: Job::Quit, what: "Quit", lynx_action: Some("file.quit"), fl_keeps: false };
        let table = vec![quit.clone()];
        let map = Map { binds: Vec::new(), action_chords: vec![Chord { key: 'Q' as i32, mods: keys::CTRL }] };
        let mut action = None;
        assert_eq!(route(&quit.key, &map, platform, &table, &mut action), Route::ToAction);
        assert_eq!(action.as_deref(), Some("file.quit"));
        // the user's own key wins
        let bound = Map { binds: vec![Chord { key: 'Q' as i32, mods: keys::CTRL }], action_chords: Vec::new() };
        let mut action = None;
        assert_eq!(route(&quit.key, &bound, platform, &table, &mut action), Route::Normal);
        assert_eq!(action, None);
        // otherwise the system keeps it
        let none = Map { binds: Vec::new(), action_chords: Vec::new() };
        assert_eq!(route(&quit.key, &none, platform, &table, &mut None), Route::ToSystem);
        // a key the app keeps
        let kept = vec![Reserved { fl_keeps: true, ..quit.clone() }];
        assert_eq!(route(&quit.key, &none, platform, &kept, &mut None), Route::Normal);
        // not reserved at all
        assert_eq!(route(&Raw { key: 'A' as i32, ..Raw::default() }, &none, platform, &table, &mut None), Route::Normal);
        // Fn is ignored for the arrows (macOS reports it)
        let arrow = Reserved { key: Raw { key: keys::key::LEFT, ..Raw::default() }, job: Job::System, what: "Switch desktops", lynx_action: None, fl_keeps: false };
        let pressed = Raw { key: keys::key::LEFT, function: true, ..Raw::default() };
        assert_eq!(reserved(&pressed, platform, &[arrow]).unwrap().job, Job::System);
    }

    #[test]
    fn the_mac_midi_text_loses_its_minimize_key() {
        assert_eq!(without_mac_midi_map_key("Open MIDI file... (Ctrl+M)", Os::Mac), "Open MIDI file...");
        assert_eq!(without_mac_midi_map_key("Open MIDI file... (Strg+M)", Os::Mac), "Open MIDI file...");
        assert_eq!(without_mac_midi_map_key("Open MIDI file... (⌘M)", Os::Mac), "Open MIDI file...");
        assert_eq!(without_mac_midi_map_key("Ctrl+M here", Os::Mac), "MIDI here");
        assert_eq!(without_mac_midi_map_key("Open (Ctrl+M)", Os::Windows), "Open (Ctrl+M)");
        assert_eq!(without_mac_midi_map_key("nothing", Os::Mac), "nothing");
    }
}
