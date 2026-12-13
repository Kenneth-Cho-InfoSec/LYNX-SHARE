//! Port of `src/core/ModifierMap.h`: FL Studio's mouse / key modifiers on each platform, without JUCE.
//!
//! FL's gestures are written for Windows: Ctrl+drag selects, right-drag deletes, and so on. FL Studio for Mac uses
//! Cmd where Windows uses Ctrl and Opt where it uses Alt, and in FL Studio 2026 for Mac a Control+click is NOT a right
//! click. JUCE on macOS reports a Control+left click as a popup-menu click, so the editors ask this map instead.

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Os {
    Windows,
    Linux,
    Mac,
}

pub const fn host_os() -> Os {
    #[cfg(target_os = "macos")]
    {
        Os::Mac
    }
    #[cfg(target_os = "windows")]
    {
        Os::Windows
    }
    #[cfg(not(any(target_os = "macos", target_os = "windows")))]
    {
        Os::Linux
    }
}

/// What the hardware reports (JUCE: `isCtrlDown()` = the Control key on every platform, `isCommandDown()` = Cmd on a Mac).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Raw {
    pub shift: bool,
    pub control: bool,
    pub command: bool,
    pub alt: bool,
    pub left: bool,
    pub right: bool,
    pub middle: bool,
}

/// What the gesture means in FL's (Windows) terms.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Fl {
    pub shift: bool,
    pub ctrl: bool,
    pub alt: bool,
    pub left: bool,
    pub right: bool,
    pub middle: bool,
    /// a right click (menus, the right-button gestures)
    pub popup: bool,
}

pub const fn map(r: Raw, os: Os) -> Fl {
    Fl {
        shift: r.shift,
        alt: r.alt,
        ctrl: if matches!(os, Os::Mac) { r.command || r.control } else { r.control },
        left: r.left,
        right: r.right,
        middle: r.middle,
        popup: r.right,
    }
}

fn is_word_char(c: u8) -> bool {
    c.is_ascii_alphanumeric() || c == b'_'
}

/// Hint / shortcut texts are written with Windows key names ("Ctrl+drag", "[Ctrl]", "Ctrl+B", "Alt"). On macOS they
/// show the Mac keys FL for Mac uses: Ctrl -> ⌘ (Cmd), Alt -> ⌥ (Opt). Only whole words are replaced ("Ctrl" and the
/// German "Strg", "Alt"; not "Alternate" or "Control"), after translation. Other platforms: unchanged.
pub fn key_names(text: &str, os: Os) -> String {
    if !matches!(os, Os::Mac) {
        return text.to_owned();
    }
    const CMD: &str = "\u{2318}"; // ⌘
    const OPT: &str = "\u{2325}"; // ⌥
    let bytes = text.as_bytes();
    let mut out = String::with_capacity(text.len() + 8);
    let mut i = 0;
    while i < bytes.len() {
        let before = if i == 0 { b' ' } else { bytes[i - 1] };
        let matches = |word: &str| {
            let n = word.len();
            i + n <= bytes.len()
                && &bytes[i..i + n] == word.as_bytes()
                && !is_word_char(before)
                && (i + n >= bytes.len() || !is_word_char(bytes[i + n]))
        };
        if matches("Ctrl") || matches("Strg") {
            out.push_str(CMD);
            i += 4;
        } else if matches("Alt") {
            out.push_str(OPT);
            i += 3;
        } else {
            // keep the byte as the C++ does (texts are UTF-8; this only copies bytes)
            let c = text[i..].chars().next().unwrap();
            out.push(c);
            i += c.len_utf8();
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    // tests/Sel168tTests.inc: sel168t_windows_linux_keep_juce_meaning
    #[test]
    fn windows_linux_keep_juce_meaning() {
        for os in [Os::Windows, Os::Linux] {
            let mut r = Raw { control: true, left: true, ..Raw::default() };
            assert!(map(r, os).ctrl);
            assert!(!map(r, os).popup);
            r = Raw { command: true, left: true, ..Raw::default() };
            assert!(!map(r, os).ctrl);
            r = Raw { right: true, ..Raw::default() };
            assert!(map(r, os).popup);
            assert!(!map(r, os).ctrl);
        }
    }

    // sel168t_mac_cmd_is_fl_ctrl_and_control_click_is_no_menu
    #[test]
    fn mac_cmd_is_fl_ctrl_and_control_click_is_no_menu() {
        let mut r = Raw { command: true, left: true, ..Raw::default() };
        assert!(map(r, Os::Mac).ctrl);
        assert!(!map(r, Os::Mac).popup);

        r = Raw { control: true, left: true, ..Raw::default() };
        assert!(map(r, Os::Mac).ctrl);
        assert!(!map(r, Os::Mac).popup);
        assert!(map(r, Os::Mac).left);

        r = Raw { right: true, ..Raw::default() };
        assert!(map(r, Os::Mac).popup);
        r.command = true;
        assert!(map(r, Os::Mac).ctrl && map(r, Os::Mac).right);
    }

    // sel168t_mac_key_names
    #[test]
    fn mac_key_names() {
        let cmd = "\u{2318}";
        let opt = "\u{2325}";
        assert_eq!(key_names("Ctrl+B", Os::Windows), "Ctrl+B");
        assert_eq!(key_names("Ctrl+B", Os::Linux), "Ctrl+B");
        assert_eq!(key_names("Ctrl+B", Os::Mac), format!("{cmd}+B"));
        assert_eq!(key_names("Ctrl+Alt+Z", Os::Mac), format!("{cmd}+{opt}+Z"));
        assert_eq!(key_names("Ctrl", Os::Mac), cmd);
        assert_eq!(key_names("Shift", Os::Mac), "Shift");
        assert_eq!(key_names("[Strg][LMB] Ziehen", Os::Mac), format!("[{cmd}][LMB] Ziehen"));
        assert_eq!(key_names("[Ctrl] drag: select", Os::Mac), format!("[{cmd}] drag: select"));
        assert_eq!(key_names("Alternate Control Ctrls Salt", Os::Mac), "Alternate Control Ctrls Salt");
        assert_eq!(key_names("Arraste com Ctrl: seleção", Os::Mac), format!("Arraste com {cmd}: seleção"));
    }
}
