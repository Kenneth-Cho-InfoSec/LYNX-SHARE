//! Port of `src/core/MuteKeys.h`: whether `Alt+M` toggles mute on an already-muted selection.
//!
//! FL's `Alt+M` only mutes and `Shift+Alt+M` only unmutes (off by default). With this extra on,
//! `Alt+M` on clips or notes that are all muted unmutes them.

use std::sync::atomic::{AtomicBool, Ordering};

pub const TOGGLES_DEFAULT: bool = false;

static TOGGLES: AtomicBool = AtomicBool::new(TOGGLES_DEFAULT);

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
    fn mute_keys_default_and_toggle() {
        let was = toggles();
        assert!(!TOGGLES_DEFAULT);
        set_toggles(true);
        assert!(toggles());
        set_toggles(false);
        assert!(!toggles());
        set_toggles(was);
    }
}
