//! Port of `src/core/AutoScanPolicy.h`: when LYNX starts a full background plugin scan by itself.
//!
//! A scan loads every plugin, and each one with an expired licence can open its own licence box, so
//! LYNX scans by itself only when the user asked for it: at start-up after the setup wizard, and on
//! the wizard's Finish when its box is ticked.

/// Start-up: only a persistent window, after the setup wizard, with "scan at every start" on.
pub const fn at_startup(persistent_window: bool, setup_done: bool, scan_at_every_start: bool) -> bool {
    persistent_window && setup_done && scan_at_every_start
}

/// Finishing the setup wizard: scans when its box is ticked, unless "Scan now" already started one.
pub const fn on_wizard_finish(scan_at_every_start_ticked: bool, scan_already_started: bool) -> bool {
    scan_at_every_start_ticked && !scan_already_started
}

#[cfg(test)]
mod tests {
    use super::*;

    // tests/Relfix190fpTests.inc
    #[test]
    fn relfix190fp_wizard_finish_scans_only_when_asked() {
        // ticked (the default): Finish starts the scan, unless "Scan now" already did
        assert!(on_wizard_finish(true, false));
        assert!(!on_wizard_finish(true, true));
        // unticked: no scan on Finish, whether or not one already ran
        assert!(!on_wizard_finish(false, false));
        assert!(!on_wizard_finish(false, true));
        // start-up: only a persistent window, after the wizard, with the box on
        assert!(at_startup(true, true, true));
        assert!(!at_startup(true, true, false));
        assert!(!at_startup(true, false, true));
        assert!(!at_startup(false, true, true));
    }
}
