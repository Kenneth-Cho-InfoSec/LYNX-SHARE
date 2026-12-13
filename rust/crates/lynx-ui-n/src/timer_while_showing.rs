//! A view's polling timer that runs only while the view is shown. Port of the decision in
//! `src/ui/TimerWhileShowing.h`: the view and every parent must be visible, and the top one on the desktop
//! (a minimised window still counts as shown, so its timer keeps running). The JUCE
//! `ComponentMovementWatcher` that feeds it is host glue.

/// Whether the timer should run: `visibles` from the view upward (one flag per component in the chain),
/// `top_on_desktop` = the top component's `isOnDesktop()`.
pub fn shown(visibles: &[bool], top_on_desktop: bool) -> bool {
    visibles.iter().all(|&v| v) && top_on_desktop
}

/// The timer's new state after a visibility / peer change: `was_running` and what the chain says now.
pub fn running_after(was_running: bool, visibles: &[bool], top_on_desktop: bool) -> bool {
    let _ = was_running;
    shown(visibles, top_on_desktop)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hidden_views_and_parents_stop_the_timer() {
        assert!(shown(&[true, true, true], true));
        assert!(!shown(&[true, false, true], true)); // a hidden parent
        assert!(!shown(&[false], true)); // the view itself
        assert!(!shown(&[true, true], false)); // not on the desktop
        assert!(shown(&[true, true], true)); // minimised still runs
    }
}
