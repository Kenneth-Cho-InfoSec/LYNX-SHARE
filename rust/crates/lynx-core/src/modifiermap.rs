//! FL Studio's mouse / key modifiers on each platform, without JUCE (unit-tested in tests/Sel168tTests.inc).
//!
//! FL's gestures are written for Windows: Ctrl+drag selects, right-drag deletes, and so on. FL Studio for Mac uses
//! Cmd where Windows uses Ctrl and Opt where it uses Alt (FL manual, "Shortcuts": "Ctrl -> command (Cmd), Alt ->
//! option (Opt)"), and in FL Studio 2026 for Mac a Control+click is NOT a right click (Image-Line forum, 2026-07:
//! "FL Studio 2026 does not respect [macOS's Ctrl+click = right click], and instead left clicks").
//!
//! JUCE, on the other hand, reports a Control+left click on macOS as a popup-menu click (ModifierKeys::isPopupMenu()
//! is "right button or Ctrl" there), so a LYNX editor that asked isPopupMenu() opened a menu where the user wanted
//! FL's Ctrl gesture, and nothing ever looked at Cmd (round 168d).
//!
//! The editors ask this map instead:
//!   ctrl  = FL's Ctrl role: Ctrl on Windows / Linux; Cmd or Control on macOS (Control kept so a Mac user who reads
//!           "Ctrl" in a hint and presses Control still gets the gesture instead of a menu);
//!   popup = the right button only, on every platform (Control+click on a Mac is a left click with FL's Ctrl role,
//!           as in FL 2026 for Mac; a two-finger click / right button stays the right click).
//! On Windows and Linux the result is exactly JUCE's isCtrlDown() / isPopupMenu().
//!
//! Port of `core/ModifierMap.h` (header-only in the C++).

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Os {
    Windows,
    LinuxOs, // not "linux": GNU mode predefines linux as a macro
    Mac,
}

/// The host OS (the C++ `hostOs()` preprocessor choice).
pub fn host_os() -> Os {
    if cfg!(target_os = "macos") {
        Os::Mac
    } else if cfg!(target_os = "windows") {
        Os::Windows
    } else {
        Os::LinuxOs
    }
}

/// What the hardware reports (JUCE: isCtrlDown() = the Control key on every platform, isCommandDown() = Cmd on a Mac).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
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
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Fl {
    pub shift: bool,
    pub ctrl: bool,
    pub alt: bool,
    pub left: bool,
    pub right: bool,
    pub middle: bool,
    pub popup: bool, // a right click (menus, the right-button gestures)
}

pub fn map(r: &Raw, os: Os) -> Fl {
    Fl {
        shift: r.shift,
        alt: r.alt,
        ctrl: if os == Os::Mac { r.command || r.control } else { r.control },
        left: r.left,
        right: r.right,
        middle: r.middle,
        popup: r.right,
    }
}

/// Hint / shortcut texts are written with Windows key names ("Ctrl+drag", "[Ctrl]", "Ctrl+B", "Alt"). On macOS they
/// show the Mac keys FL for Mac uses: Ctrl -> ⌘ (Cmd), Alt -> ⌥ (Opt). Only whole words are replaced ("Ctrl" and the
/// German "Strg", "Alt"; not "Alternate" or "Control"), after translation. Other platforms: unchanged.
///
/// Byte-based like the C++ (its `isWordChar` sees the previous byte; UTF-8 continuation bytes are non-word chars),
/// so a multi-byte letter next to a key name behaves exactly as in the C++.
pub fn key_names(text: &str, os: Os) -> String {
    if os != Os::Mac {
        return text.to_owned();
    }
    const CMD: &str = "⌘"; // U+2318
    const OPT: &str = "⌥"; // U+2325
    fn is_word_char(c: u8) -> bool {
        c.is_ascii_alphanumeric() || c == b'_'
    }
    let bytes = text.as_bytes();
    let matches = |i: usize, word: &[u8]| -> bool {
        let before = if i == 0 { b' ' } else { bytes[i - 1] };
        bytes.len() >= i + word.len()
            && &bytes[i..i + word.len()] == word
            && !is_word_char(before)
            && (i + word.len() >= bytes.len() || !is_word_char(bytes[i + word.len()]))
    };
    let mut out: Vec<u8> = Vec::with_capacity(text.len() + 8);
    let mut i = 0usize;
    while i < bytes.len() {
        if matches(i, b"Ctrl") || matches(i, b"Strg") {
            out.extend_from_slice(CMD.as_bytes());
            i += 4;
        } else if matches(i, b"Alt") {
            out.extend_from_slice(OPT.as_bytes());
            i += 3;
        } else {
            out.push(bytes[i]);
            i += 1;
        }
    }
    // Replacements are ASCII-aligned, so the byte string stays valid UTF-8.
    String::from_utf8(out).unwrap_or_else(|_| text.to_owned())
}

#[cfg(test)]
mod tests {
    use super::*;

    // sel168t_windows_linux_keep_juce_meaning (Sel168tTests.inc)
    #[test]
    fn windows_linux_keep_juce_meaning() {
        for os in [Os::Windows, Os::LinuxOs] {
            let mut r = Raw { control: true, left: true, ..Default::default() };
            assert!(map(&r, os).ctrl);
            assert!(!map(&r, os).popup);
            r = Raw { command: true, left: true, ..Default::default() };
            // no Command key there (JUCE: isCommandDown() == isCtrlDown()), never set alone
            assert!(!map(&r, os).ctrl);
            r = Raw { right: true, ..Default::default() };
            assert!(map(&r, os).popup);
            assert!(!map(&r, os).ctrl);
        }
    }

    // sel168t_mac_cmd_is_fl_ctrl_and_control_click_is_no_menu (Sel168tTests.inc)
    #[test]
    fn mac_cmd_is_fl_ctrl_and_control_click_is_no_menu() {
        let mut r = Raw { command: true, left: true, ..Default::default() };
        assert!(map(&r, Os::Mac).ctrl); // FL for Mac: Cmd where Windows has Ctrl
        assert!(!map(&r, Os::Mac).popup);

        r = Raw { control: true, left: true, ..Default::default() };
        assert!(map(&r, Os::Mac).ctrl); // still FL's Ctrl gesture (the hint said "Ctrl")
        assert!(!map(&r, Os::Mac).popup); // FL 2026 for Mac: Control+click is a left click
        assert!(map(&r, Os::Mac).left);

        r = Raw { right: true, ..Default::default() };
        assert!(map(&r, Os::Mac).popup);
        r.command = true;
        let f = map(&r, Os::Mac);
        assert!(f.ctrl && f.right); // Cmd+right = FL's Ctrl+right (zoom on the ruler)
    }

    // sel168t_mac_key_names (Sel168tTests.inc)
    #[test]
    fn mac_key_names() {
        let (cmd, opt) = ("⌘", "⌥");
        assert_eq!(key_names("Ctrl+B", Os::Windows), "Ctrl+B");
        assert_eq!(key_names("Ctrl+B", Os::LinuxOs), "Ctrl+B");
        assert_eq!(key_names("Ctrl+B", Os::Mac), format!("{cmd}+B"));
        assert_eq!(key_names("Ctrl+Alt+Z", Os::Mac), format!("{cmd}+{opt}+Z"));
        assert_eq!(key_names("Ctrl", Os::Mac), cmd); // a hint key cap
        assert_eq!(key_names("Shift", Os::Mac), "Shift");
        assert_eq!(key_names("[Strg][LMB] Ziehen", Os::Mac), format!("[{cmd}][LMB] Ziehen"));
        assert_eq!(key_names("[Ctrl] drag: select", Os::Mac), format!("[{cmd}] drag: select"));
        // whole words only
        assert_eq!(key_names("Alternate Control Ctrls Salt", Os::Mac), "Alternate Control Ctrls Salt");
        assert_eq!(key_names("Arraste com Ctrl: seleção", Os::Mac), format!("Arraste com {cmd}: seleção"));
    }

    #[test]
    fn pass_through_fields_and_word_edges() {
        let r = Raw { shift: true, alt: true, middle: true, ..Default::default() };
        let f = map(&r, Os::Windows);
        assert!(f.shift && f.alt && f.middle && !f.left && !f.right && !f.popup);
        // '_' and digits are word chars, so these are not whole words
        assert_eq!(key_names("_Ctrl Ctrl1 1Alt Alt_", Os::Mac), "_Ctrl Ctrl1 1Alt Alt_");
        assert_eq!(key_names("Strg", Os::Mac), "⌘");
        assert_eq!(key_names("", Os::Mac), "");
        assert_eq!(host_os(), if cfg!(target_os = "macos") { Os::Mac } else if cfg!(target_os = "windows") { Os::Windows } else { Os::LinuxOs });
    }
}
