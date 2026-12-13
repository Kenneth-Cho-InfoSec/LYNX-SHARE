//! Port of `src/ui/KeyText.h`: the UI side of `core/KeyText.h`. A text that names a key-map action takes the key
//! from the live key map, written as the platform's menus write it. The key map itself is the host's; only the
//! formatting decisions are here.

use lynx_platform::keys::{self, Chord};
use lynx_platform::keytext::{self, ChordsFor};
use lynx_platform::modmap::Os;

pub use lynx_platform::keytext::{display_os, set_display_os};

/// The live key map, owned by the host (MainComponent's, or the platform defaults). A fake in tests is enough to
/// drive the texts.
pub trait LiveKeyMap {
    fn chords_for(&self, action_id: &str) -> &[Chord];
}

/// The first key of `action_id` in the host's live key map, as the platform writes it.
pub fn action_live<M: LiveKeyMap>(map: &M, action_id: &str) -> String {
    action_live_for(map, action_id, display_os())
}

/// [`action_live`] for a chosen platform.
pub fn action_live_for<M: LiveKeyMap>(map: &M, action_id: &str, os: Os) -> String {
    match map.chords_for(action_id).first() {
        Some(c) => chord_for(c, os),
        None => String::new(),
    }
}

/// The first key of `action_id` in `map`, as the platform writes it ("Ctrl+F"; macOS "⌘F"); "" when it has none.
pub fn action<M: ChordsFor>(map: &M, action_id: &str) -> String {
    action_for(map, action_id, display_os())
}

/// [`action`] for a chosen platform (tests format every platform on any machine).
pub fn action_for<M: ChordsFor>(map: &M, action_id: &str, os: Os) -> String {
    keytext::action_label(map, action_id, os)
}

/// A chord as the platform writes it.
pub fn chord(c: &Chord) -> String {
    chord_for(c, display_os())
}

/// [`chord`] for a chosen platform.
pub fn chord_for(c: &Chord, os: Os) -> String {
    keytext::chord_label(c, os)
}

/// A key text written with Windows names ("Ctrl+Shift+J", a menu's shortcut column) as the platform writes it; a
/// text that is not one key keeps its meaning through [`keytext::platform_text`].
pub fn chord_text(windows_text: &str) -> String {
    chord_text_for(windows_text, display_os())
}

/// [`chord_text`] for a chosen platform.
pub fn chord_text_for(windows_text: &str, os: Os) -> String {
    if os != Os::Mac || windows_text.is_empty() {
        return windows_text.to_owned();
    }
    if let Some(c) = keys::parse_chord(windows_text.trim()) {
        if c.is_valid() {
            return chord_for(&c, Os::Mac);
        }
    }
    keytext::platform_text_en(windows_text, Os::Mac)
}

#[cfg(test)]
mod tests {
    use super::*;
    use lynx_platform::keys::key;

    struct Map;

    impl LiveKeyMap for Map {
        fn chords_for(&self, action_id: &str) -> &[Chord] {
            static SEARCH: [Chord; 1] = [Chord::new('F' as i32, keys::CTRL)];
            match action_id {
                "browser.search" => &SEARCH,
                _ => &[],
            }
        }
    }

    // tests/KeyText190uvTests.inc: keytext190uv_chord_labels_per_platform
    #[test]
    fn chord_labels_follow_the_platform() {
        let c = Chord::new('F' as i32, keys::CTRL);
        assert_eq!(chord_for(&c, Os::Windows), "Ctrl+F");
        assert_eq!(chord_for(&c, Os::Linux), "Ctrl+F");
        assert_eq!(chord_for(&c, Os::Mac), "\u{2318}F"); // ⌘F
        let space = Chord::new(key::SPACE, keys::CTRL | keys::SHIFT);
        assert_eq!(chord_for(&space, Os::Mac), "\u{21e7}\u{2318}Space"); // ⇧⌘Space
        let up = Chord::new(key::UP, keys::ALT);
        assert_eq!(chord_for(&up, Os::Mac), "\u{2325}\u{2191}"); // ⌥↑
        assert_eq!(chord_for(&Chord::new(key::BACKSPACE, keys::NONE), Os::Mac), "\u{232b}"); // ⌫
    }

    #[test]
    fn actions_take_their_first_key() {
        assert_eq!(action_live_for(&Map, "browser.search", Os::Windows), "Ctrl+F");
        assert_eq!(action_live_for(&Map, "browser.search", Os::Mac), "\u{2318}F");
        assert_eq!(action_live_for(&Map, "unknown.action", Os::Mac), "");
        assert_eq!(action_live(&Map, "browser.search"), action_live_for(&Map, "browser.search", display_os()));
    }

    #[test]
    fn chord_text_is_rewritten_only_for_mac() {
        assert_eq!(chord_text_for("Ctrl+Shift+J", Os::Windows), "Ctrl+Shift+J");
        assert_eq!(chord_text_for("Ctrl+Shift+J", Os::Linux), "Ctrl+Shift+J");
        assert_eq!(chord_text_for("Ctrl+Shift+J", Os::Mac), "\u{21e7}\u{2318}J"); // ⇧⌘J
        assert_eq!(chord_text_for("Alt+Up", Os::Mac), "\u{2325}\u{2191}"); // ⌥↑
        // not one key: platformText's modifier names
        assert_eq!(chord_text_for("Ctrl+click", Os::Mac), "\u{2318}+click");
        assert_eq!(chord_text_for("", Os::Mac), "");
    }
}
