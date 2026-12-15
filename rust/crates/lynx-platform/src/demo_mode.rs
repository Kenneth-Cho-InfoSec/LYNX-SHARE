//! LYNX `--demo`'s pure helpers (round 190np/190pl): the on/off switch, the Remote Control
//! operations `--demo` adds (also listed by `api.describe` while it is on), the virtual MIDI
//! keyboard's name, the Export window's take-once file target, and the loopback-only relay check
//! a demo session may use. Port of the JUCE-free logic of `src/ui/DemoMode.{h,cpp}`; running the
//! operations on components is host glue.

use std::path::PathBuf;

/// The operations `--demo` adds, in the C++'s order (the 190pl tutorial batch, then 190rb's quit).
pub const OPERATIONS: [&str; 29] = [
    "ui.window",
    "ui.find",
    "ui.click",
    "ui.hover",
    "ui.list",
    "ui.layout",
    "ui.select_track",
    "ui.show",
    "ui.welcome",
    "ui.clipmenu",
    "ui.polyeditor",
    "ui.open",
    "ui.action",
    "ui.editor",
    "ui.place",
    "ui.polynotes",
    "session.start",
    "session.status",
    "ui.export",
    "file.export",
    "file.save",
    "midi.input",
    "plugin.scan",
    "ui.drag",
    "ui.controlmenu",
    "mixer.route",
    "ui.repaint",
    "ui.type",
    "app.quit",
];

pub fn operations() -> &'static [&'static str] {
    &OPERATIONS
}

/// The name of the virtual MIDI input `--demo` adds ("LYNX demo keyboard"): listed in Options ›
/// MIDI like a plugged-in device, and `midi.input` plays it.
pub fn virtual_keyboard_name() -> &'static str {
    "LYNX demo keyboard"
}

/// A relay URL a demo session may use: loopback only - `http://127.0.0.1:port`,
/// `http://localhost:port`, `http://[::1]:port` (and the `ws://` 127.0.0.1 / localhost forms),
/// with a non-empty all-digits port in 1..65536 before any `/`. The URL is trimmed and lowered
/// first. As in the C++: `https://`, `ws://[::1]:` and anything past the port but a `/` path fail.
pub fn is_local_relay(url: &str) -> bool {
    let u = url.trim().to_lowercase();
    for prefix in ["http://127.0.0.1:", "http://localhost:", "http://[::1]:", "ws://127.0.0.1:", "ws://localhost:"] {
        if let Some(rest) = u.strip_prefix(prefix) {
            let port = rest.split('/').next().unwrap_or("");
            return !port.is_empty()
                && port.bytes().all(|b| b.is_ascii_digit())
                && port.parse::<u64>().map_or(false, |v| v > 0 && v < 65536);
        }
    }
    false
}

/// `--demo`'s switch and export target (`demo::active` / `setExportTarget` / `takeExportTarget`):
/// off by default, in no menu; the target is taken (and cleared) once.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct DemoMode {
    active: bool,
    export_target: PathBuf,
}

impl DemoMode {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn active(&self) -> bool {
        self.active
    }

    pub fn set_active(&mut self, on: bool) {
        self.active = on;
    }

    /// The file the Export window's Export... button writes instead of asking (a take shows the
    /// window, never the system's file dialog).
    pub fn set_export_target(&mut self, file: impl Into<PathBuf>) {
        self.export_target = file.into();
    }

    /// Taken (and cleared) once: a second take is empty.
    pub fn take_export_target(&mut self) -> PathBuf {
        std::mem::take(&mut self.export_target)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn operations_are_the_demo_api_in_order() {
        // DemoMode.cpp operations(): the round-190np set, the 190pl tutorial batch, 190rb's quit
        assert_eq!(operations().len(), 29);
        assert_eq!(operations()[0], "ui.window");
        assert_eq!(operations()[16], "session.start");
        assert_eq!(operations()[17], "session.status");
        assert_eq!(operations()[18], "ui.export"); // first of the 190pl batch
        assert_eq!(operations()[27], "ui.type");
        assert_eq!(operations()[28], "app.quit");
        for op in ["ui.find", "ui.click", "ui.hover", "ui.list", "ui.layout", "ui.select_track", "ui.show", "ui.welcome", "ui.clipmenu", "ui.polyeditor", "ui.open", "ui.action", "ui.editor", "ui.place", "ui.polynotes", "file.export", "file.save", "midi.input", "plugin.scan", "ui.drag", "ui.controlmenu", "mixer.route", "ui.repaint"] {
            assert!(operations().contains(&op), "{op} missing");
        }
    }

    #[test]
    fn local_relay_accepts_loopback_ports() {
        // DemoMode.h: loopback only (http://127.0.0.1:port, http://localhost:port, http://[::1]:port);
        // docs/DEMO_MODE.md's example is http://127.0.0.1:8765
        assert!(is_local_relay("http://127.0.0.1:8765"));
        assert!(is_local_relay("http://localhost:8765"));
        assert!(is_local_relay("http://[::1]:8765"));
        assert!(is_local_relay("ws://127.0.0.1:8765"));
        assert!(is_local_relay("ws://localhost:8765"));
        assert!(is_local_relay("http://127.0.0.1:8765/room")); // a path after the port
        assert!(is_local_relay("http://127.0.0.1:8765/"));
        assert!(is_local_relay("  HTTP://LOCALHOST:8765 ")); // trimmed and lowered first
        assert!(is_local_relay("http://127.0.0.1:1"));
        assert!(is_local_relay("http://127.0.0.1:65535"));
        assert!(is_local_relay("http://127.0.0.1:008765")); // leading zeros: getIntValue
    }

    #[test]
    fn local_relay_refuses_everything_else() {
        // DemoMode.cpp isLocalRelay: the port must be non-empty, digits only, 0 < port < 65536
        assert!(!is_local_relay(""));
        assert!(!is_local_relay("http://127.0.0.1:")); // [missing port] (empty)
        assert!(!is_local_relay("http://127.0.0.1:/room"));
        assert!(!is_local_relay("http://127.0.0.1:0"));
        assert!(!is_local_relay("http://127.0.0.1:65536"));
        assert!(!is_local_relay("http://127.0.0.1:99999"));
        assert!(!is_local_relay("http://127.0.0.1:8765a"));
        assert!(!is_local_relay("http://127.0.0.1:87 65"));
        assert!(!is_local_relay("http://127.0.0.1:8765?room=1")); // only a '/' may follow the port
        assert!(!is_local_relay("http://127.0.0.1:99999999999999999999")); // digits, but out of range
        // not one of the five loopback prefixes
        assert!(!is_local_relay("https://127.0.0.1:8765")); // https is not listed
        assert!(!is_local_relay("ws://[::1]:8765")); // no ws IPv6 form in the C++ list
        assert!(!is_local_relay("http://192.168.0.1:8765"));
        assert!(!is_local_relay("http://localhost.evil.com:8765"));
        assert!(!is_local_relay("http://127.0.0.1.evil.com:8765"));
        assert!(!is_local_relay("http://localhost8765")); // the colon is part of the prefix
        assert!(!is_local_relay("http://user@127.0.0.1:8765"));
        assert!(!is_local_relay("127.0.0.1:8765"));
        assert!(!is_local_relay("http://relay.example.com:8765"));
    }

    #[test]
    fn switch_and_take_once_export_target() {
        // DemoMode.cpp: atomic<bool> on { false }; takeExportTarget ex-changes with an empty File
        let mut demo = DemoMode::new();
        assert!(!demo.active());
        demo.set_active(true);
        assert!(demo.active());
        demo.set_active(false);
        assert!(!demo.active());

        assert_eq!(virtual_keyboard_name(), "LYNX demo keyboard");

        assert!(demo.take_export_target().as_os_str().is_empty());
        demo.set_export_target("/tmp/take.wav");
        assert_eq!(demo.take_export_target(), PathBuf::from("/tmp/take.wav"));
        assert!(demo.take_export_target().as_os_str().is_empty()); // taken once: cleared
        demo.set_export_target("/tmp/a.wav");
        demo.set_export_target("/tmp/b.wav"); // overwritten before any take
        assert_eq!(demo.take_export_target(), PathBuf::from("/tmp/b.wav"));
    }
}
