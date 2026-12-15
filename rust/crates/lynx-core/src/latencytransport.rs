//! Issue #356 (round 190te): latency-compensated transport for effects later in a chain, a LYNX
//! extra. With it on, every effect slot is told the position of its own audio: the song
//! position delayed by the PDC plan's lag of that slot. Port of `core/LatencyTransport.h`.

use std::sync::atomic::{AtomicBool, Ordering};

use crate::layoutstyle::{self, Style};

// "plugins.latencyTransport": the Pattern (FL) layout
static PATTERN_ON: AtomicBool = AtomicBool::new(false);
// "plugins.latencyTransportOther": the Clip-launch and Simple layouts
static OTHER_ON: AtomicBool = AtomicBool::new(true);

pub fn pattern_on() -> bool {
    PATTERN_ON.load(Ordering::Relaxed)
}

pub fn set_pattern_on(on: bool) {
    PATTERN_ON.store(on, Ordering::Relaxed);
}

pub fn other_on() -> bool {
    OTHER_ON.load(Ordering::Relaxed)
}

pub fn set_other_on(on: bool) {
    OTHER_ON.store(on, Ordering::Relaxed);
}

// On for the layout shown now (the renderer asks once per chunk).
pub fn enabled() -> bool {
    if layoutstyle::current() == Style::Pattern { pattern_on() } else { other_on() }
}

// The lag of slot `slot` (samples) when the plan has one: `slot_input` = PdcPlan::slotInput
// (automatic PDC), else `chain_before` = the latency of the active slots before it on its insert.
pub fn slot_late(automatic_pdc: bool, slot_input: i32, chain_before: i32) -> i32 {
    let late = if automatic_pdc { slot_input } else { chain_before };
    late.max(0)
}

#[cfg(test)]
mod tests {
    use super::*;

    // latency356te_slots_told_their_audio_position (the pure lines) + latency356te_extras_defaults
    #[test]
    fn slots_told_their_audio_position() {
        let keep_style = layoutstyle::current();
        layoutstyle::set_current(Style::Pattern);
        // defaults: off in the Pattern (FL) layout, on in Clip-launch and Simple
        assert!(!pattern_on() && other_on() && !enabled());
        assert!(slot_late(true, 300, 7) == 300 && slot_late(false, 300, 7) == 7 && slot_late(true, -20, 0) == 0);
        // the extras' defaults
        use crate::extrasdefaults::default_on;
        assert!(!default_on("plugins.latencyTransport"));
        assert!(default_on("plugins.latencyTransportOther"));
        layoutstyle::set_current(Style::ClipLaunch);
        assert!(enabled());
        layoutstyle::set_current(keep_style);
    }
}
