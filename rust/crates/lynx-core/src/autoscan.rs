//! When LYNX starts a full background plugin scan by itself (round 190fp): only when the user
//! asked for it. Port of `core/AutoScanPolicy.h`.

// Start-up: only a persistent window, after the setup wizard, with "Look for new plugins in the
// background at every start" on.
pub const fn at_startup(persistent_window: bool, setup_done: bool, scan_at_every_start: bool) -> bool {
    persistent_window && setup_done && scan_at_every_start
}

// The wizard's Finish: only when its box is ticked there and "Scan now" has not already started one.
pub const fn on_wizard_finish(scan_at_every_start_ticked: bool, scan_already_started: bool) -> bool {
    scan_at_every_start_ticked && !scan_already_started
}

#[cfg(test)]
mod tests {
    use super::*;

    // relfix190fp_wizard_finish_scans_only_when_asked
    #[test]
    fn wizard_finish_scans_only_when_asked() {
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
        const _: () = assert!(!on_wizard_finish(false, false) && at_startup(true, true, true));
    }
}
