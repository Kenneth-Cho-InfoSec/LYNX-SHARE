//! Port of the auto-scan rules of `src/core/AutoScanPolicy.h`: when LYNX starts a full background plugin scan by
//! itself. A scan loads every plugin, and on a PC with expired licences each can open its own licence box, so LYNX only
//! scans by itself when the user asked for it.

/// At start-up: the setup wizard was finished or skipped once, and "Look for new plugins in the background at every
/// start" is on.
pub fn at_startup(persistent_window: bool, setup_done: bool, scan_at_every_start: bool) -> bool {
    persistent_window && setup_done && scan_at_every_start
}

/// When the setup wizard is finished: the same box ticked there, and "Scan now" has not already started one.
pub fn on_wizard_finish(scan_at_every_start_ticked: bool, scan_already_started: bool) -> bool {
    scan_at_every_start_ticked && !scan_already_started
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_a_finished_setup_with_the_box_ticked_scans_at_startup() {
        assert!(at_startup(true, true, true));
        assert!(!at_startup(false, true, true));
        assert!(!at_startup(true, false, true));
        assert!(!at_startup(true, true, false));
    }

    #[test]
    fn the_wizard_scans_once_when_ticked() {
        assert!(on_wizard_finish(true, false));
        assert!(!on_wizard_finish(true, true));
        assert!(!on_wizard_finish(false, false));
    }
}
