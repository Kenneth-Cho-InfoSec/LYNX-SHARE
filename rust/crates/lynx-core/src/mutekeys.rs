//! Issue #249 (round 190oq), a LYNX extra: "Alt+M toggles". FL's Alt+M only ever mutes the selection and
//! Shift+Alt+M only unmutes it, in the Playlist and the Piano roll alike; no key toggles a selection's mute
//! in FL. With this on, Alt+M on clips / notes that are all muted already unmutes them, so the same key
//! switches both ways; Shift+Alt+M still only unmutes. Off by default (FL). An app setting
//! (ui-options.txt "muteKeyToggles"). FL's toggles stay as they are: the Mixer's S solos / unsolos, the
//! Channel rack's 1…0 mute / unmute and Ctrl+1…0 solo / unsolo.
//!
//! Port of `core/MuteKeys.h` (header-only in the C++).

use std::sync::atomic::{AtomicBool, Ordering};

static TOGGLES: AtomicBool = AtomicBool::new(false);

pub fn toggles() -> bool {
    TOGGLES.load(Ordering::Relaxed)
}

pub fn set_toggles(on: bool) {
    TOGGLES.store(on, Ordering::Relaxed);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn off_by_default_and_switches() {
        set_toggles(false);
        assert!(!toggles()); // FL's behaviour is the default
        set_toggles(true);
        assert!(toggles());
        set_toggles(true);
        assert!(toggles());
        set_toggles(false);
        assert!(!toggles());
    }
}
