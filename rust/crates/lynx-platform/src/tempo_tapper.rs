//! Port of the pure decisions of `src/ui/TempoTapper.cpp`: the remembered "Apply tempo" switch and the mute beats a tap
//! asks for. The window itself is JUCE; the tap maths is in [`crate::value_math::TapTempo`].

use std::sync::atomic::{AtomicBool, Ordering};

static APPLY_TEMPO: AtomicBool = AtomicBool::new(true);

/// "Apply tempo" on (kept in ui-options.txt `tapperApplyTempo`; on at first).
pub fn apply_tempo() -> bool {
    APPLY_TEMPO.load(Ordering::Relaxed)
}

pub fn set_apply_tempo(on: bool) {
    APPLY_TEMPO.store(on, Ordering::Relaxed);
}

/// Beats muted by "now" or by ticking Mute during playback.
pub const MUTE_NOW_BEATS: f64 = 8.0;

/// FL's rule: with Mute ticked and Apply tempo on, the 2nd to 5th taps of a run each mute for 7 beats, so the old
/// tempo is not heard while the new one is found. None otherwise.
pub fn mute_beats_after_tap(mute_on: bool, apply_on: bool, tap_count: usize) -> Option<f64> {
    if mute_on && apply_on && (2..=5).contains(&tap_count) { Some(7.0) } else { None }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn apply_tempo_is_remembered() {
        let before = apply_tempo();
        set_apply_tempo(false);
        assert!(!apply_tempo());
        set_apply_tempo(true);
        assert!(apply_tempo());
        set_apply_tempo(before);
    }

    #[test]
    fn mute_during_the_taps() {
        assert_eq!(mute_beats_after_tap(true, true, 1), None);
        assert_eq!(mute_beats_after_tap(true, true, 2), Some(7.0));
        assert_eq!(mute_beats_after_tap(true, true, 5), Some(7.0));
        assert_eq!(mute_beats_after_tap(true, true, 6), None);
        assert_eq!(mute_beats_after_tap(false, true, 3), None);
        assert_eq!(mute_beats_after_tap(true, false, 3), None);
        assert_eq!(MUTE_NOW_BEATS, 8.0);
    }
}
