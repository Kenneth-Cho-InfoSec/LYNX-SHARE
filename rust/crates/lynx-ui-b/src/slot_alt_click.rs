//! Port of `src/core/SlotAltClick.h`: whether `Alt+click` on a filled insert slot deletes its effect.
//!
//! Off by default (FL Studio 2026 opens the plugin on `Alt+click` as on a normal click).

use std::sync::atomic::{AtomicBool, Ordering};

pub const DELETES_DEFAULT: bool = false;

static DELETES: AtomicBool = AtomicBool::new(DELETES_DEFAULT);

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
    fn slot_alt_click_default_and_toggle() {
        let was = deletes();
        assert!(!DELETES_DEFAULT);
        set_deletes(true);
        assert!(deletes());
        set_deletes(false);
        assert!(!deletes());
        set_deletes(was);
    }
}
