//! Issue #320 (round 190sr): the LYNX extra "mixer.altClickDeletes" (Settings › LYNX extras,
//! ui-options.txt "slotAltClickDeletes", off by default): Alt+click on a filled insert slot (the Mixer's
//! slot list, a linked Playlist track's effects list) deletes its effect, with FL's "The selected plugin is
//! about to be deleted." confirmation (unless "Remember my choice" was ticked). FL Studio 2026 opens the
//! plugin on an Alt+click as on a click, so it stays off in FL-exact. Alt+click on a slot's mix knob still
//! resets the knob, and on its LED nothing changes.
//!
//! Port of `core/SlotAltClick.h` (header-only in the C++).

use std::sync::atomic::{AtomicBool, Ordering};

static DELETES: AtomicBool = AtomicBool::new(false);

pub fn deletes() -> bool {
    DELETES.load(Ordering::Relaxed)
}

pub fn set_deletes(on: bool) {
    DELETES.store(on, Ordering::Relaxed);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn off_by_default_and_switches() {
        set_deletes(false);
        assert!(!deletes()); // FL opens the plugin, as on a click
        set_deletes(true);
        assert!(deletes());
        set_deletes(false);
        assert!(!deletes());
    }
}
