//! Port of `src/core/LatencyTransport.h` (round 190te, issue #356): latency-compensated transport for effects later
//! in a chain, a LYNX extra.
//!
//! A tempo-synced effect (ShaperBox, LFOTool, MUVMNT-LFO, Gross Beat…) placed after an effect that reports latency (a
//! linear-phase EQ, a look-ahead limiter) on the same insert gets audio the delay compensation holds back by that
//! latency, but is told the song position of the insert's input: its LFO / volume shape runs early by the latency.
//! FL Studio does the same. With the extra on, every effect slot is told the position of its own audio: the song
//! position delayed by the PDC plan's lag of that slot (`PdcPlan::slot_input`: the insert's input alignment, which
//! counts the instruments' latency, plus the active slots before it). Without automatic PDC, the latency of the
//! active slots before it on the insert.
//!
//! An FL project played with the extra on can sound different from FL's own render, so it is off in the Pattern (FL)
//! layout and on in the Clip-launch and Simple layouts, each with its own switch ("plugins.latencyTransport",
//! "plugins.latencyTransportOther"). Not saved in projects. Read on the audio thread.
//!
//! The renderer that sets the lag around each slot, and the hosted play head (`host_latency_shift` /
//! `host_play_head_tick` in `lynx-instruments::host`), stay the engine's; the switches and the lag decision are here.

use std::sync::atomic::{AtomicBool, Ordering};

use lynx_core::layoutstyle::Style;

/// "plugins.latencyTransport": the Pattern (FL) layout, off by default.
pub const PATTERN_ON_DEFAULT: bool = false;
/// "plugins.latencyTransportOther": the Clip-launch and Simple layouts, on by default.
pub const OTHER_ON_DEFAULT: bool = true;

/// The two switches (`latencytransport::patternOn` / `otherOn`).
#[derive(Debug)]
pub struct LatencyTransport {
    pub pattern_on: AtomicBool,
    pub other_on: AtomicBool,
}

impl Default for LatencyTransport {
    fn default() -> Self {
        Self {
            pattern_on: AtomicBool::new(PATTERN_ON_DEFAULT),
            other_on: AtomicBool::new(OTHER_ON_DEFAULT),
        }
    }
}

impl LatencyTransport {
    /// `latencytransport::enabled`: on for the layout shown now (the renderer asks once per chunk).
    pub fn enabled(&self, style: Style) -> bool {
        let switch = if style == Style::Pattern { &self.pattern_on } else { &self.other_on };
        switch.load(Ordering::Relaxed)
    }
}

/// `latencytransport::slotLate`: the lag of a slot (samples) when the plan has one. `slot_input` is
/// `PdcPlan::slot_input[track][slot]` (automatic PDC), else `chain_before` is the latency of the active slots before
/// it on its insert.
pub fn slot_late(automatic_pdc: bool, slot_input: i32, chain_before: i32) -> i32 {
    let late = if automatic_pdc { slot_input } else { chain_before };
    late.max(0)
}

/// What one effect slot is told while it processes.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct SlotPosition {
    /// Samples the slot's audio is behind the song (`hostLatencyShift`).
    pub late: i32,
    /// The song position LYNX's own synced effects get (`Effect::setSongPosition`), never below the song's start.
    pub tick: f64,
}

/// The per-slot lag walk of `RackRenderer::runEffects` (issue #356): for each slot in order, `slotLate` with the plan's
/// `slot_lags` (`PdcPlan::slot_input[track]`, only read with automatic PDC) or the latency of the active slots before
/// it, then the position of its audio (`chunk_tick` back by `late` ticks, floored at 0). A bypassed / inactive slot
/// adds nothing to the chain.
pub fn slot_positions(
    automatic_pdc: bool,
    slot_lags: &[i32],
    active: &[bool],
    latencies: &[i32],
    chunk_tick: f64,
    chunk_tps: f64,
) -> Vec<SlotPosition> {
    let mut out = Vec::with_capacity(active.len());
    let mut chain_before = 0i32;
    for (i, &on) in active.iter().enumerate() {
        let plan_lag = slot_lags.get(i).copied().unwrap_or(0);
        let late = slot_late(automatic_pdc, plan_lag, chain_before);
        if !automatic_pdc && on {
            chain_before += latencies.get(i).copied().unwrap_or(0).max(0);
        }
        let tick = if late > 0 { (chunk_tick - late as f64 * chunk_tps).max(0.0) } else { chunk_tick };
        out.push(SlotPosition { late, tick });
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use lynx_core::{extrasdefaults, lynxextras};

    // tests/Latency356teTests.inc: latency356te_slots_told_their_audio_position (the switches and slotLate parts)
    #[test]
    fn the_layout_picks_the_switch() {
        let transport = LatencyTransport::default();
        // defaults: off in the Pattern (FL) layout, on in Clip-launch and Simple
        assert!(!transport.enabled(Style::Pattern));
        assert!(transport.enabled(Style::ClipLaunch));
        assert!(transport.enabled(Style::Simple));

        transport.pattern_on.store(true, Ordering::Relaxed);
        transport.other_on.store(false, Ordering::Relaxed);
        assert!(transport.enabled(Style::Pattern));
        assert!(!transport.enabled(Style::ClipLaunch));
        assert!(!transport.enabled(Style::Simple));
    }

    #[test]
    fn the_cpp_defaults_are_off_for_pattern_and_on_elsewhere() {
        // LatencyTransport.h: patternOn { false }, otherOn { true }
        assert!(!PATTERN_ON_DEFAULT);
        assert!(OTHER_ON_DEFAULT);
        let transport = LatencyTransport::default();
        assert!(!transport.pattern_on.load(Ordering::Relaxed));
        assert!(transport.other_on.load(Ordering::Relaxed));
    }

    #[test]
    fn a_slot_is_told_the_position_of_its_own_audio() {
        // automatic PDC: the plan's slot input; without it: the active slots before it on the insert
        assert_eq!(slot_late(true, 300, 7), 300);
        assert_eq!(slot_late(false, 300, 7), 7);
        // a lag below 0 is no lag
        assert_eq!(slot_late(true, -20, 0), 0);
        assert_eq!(slot_late(false, 300, -20), 0);
        assert_eq!(slot_late(true, 0, 0), 0);
    }

    #[test]
    fn each_slot_is_told_the_lag_in_front_of_it() {
        // tests/Latency356teTests.inc: a 100-sample latent effect then the probe: the probe's audio is 100 late
        let lates = |p: &[SlotPosition]| p.iter().map(|s| s.late).collect::<Vec<_>>();
        assert_eq!(lates(&slot_positions(true, &[0, 100], &[true, true], &[100, 0], 0.0, 0.04)), vec![0, 100]);
        // two latent slots in front: their sum
        assert_eq!(lates(&slot_positions(true, &[0, 100, 130], &[true, true, true], &[100, 30, 0], 0.0, 0.04)), vec![0, 100, 130]);
        // the probe first: nothing
        assert_eq!(lates(&slot_positions(true, &[0, 0], &[true, true], &[0, 100], 0.0, 0.04)), vec![0, 0]);
        // a bypassed latent slot adds nothing (the PDC leaves it out too)
        assert_eq!(lates(&slot_positions(true, &[0, 0], &[false, true], &[100, 0], 0.0, 0.04)), vec![0, 0]);

        // FL's automatic PDC off: the active slots before it on the insert still count
        assert_eq!(lates(&slot_positions(false, &[], &[true, true], &[100, 0], 0.0, 0.04)), vec![0, 100]);
        assert_eq!(lates(&slot_positions(false, &[], &[true, true, true], &[100, 30, 0], 0.0, 0.04)), vec![0, 100, 130]);
        assert_eq!(lates(&slot_positions(false, &[], &[false, true], &[100, 0], 0.0, 0.04)), vec![0, 0]);
    }

    #[test]
    fn a_synced_effect_position_never_goes_below_the_song_start() {
        // chunk at tick 1000, 0.04 ticks a sample
        let p = slot_positions(true, &[0, 100, 25000], &[true; 3], &[0; 3], 1000.0, 0.04);
        assert_eq!(p[0].tick, 1000.0);
        assert!((p[1].tick - 996.0).abs() < 1e-9);
        // a lag longer than the position: the song's start
        assert_eq!(p[2].tick, 0.0);
    }

    #[test]
    fn a_missing_slot_lag_is_no_lag() {
        // runEffects: the plan's entry or 0 when the track has no plan / the slot none
        let lates = |p: &[SlotPosition]| p.iter().map(|s| s.late).collect::<Vec<_>>();
        assert_eq!(lates(&slot_positions(true, &[], &[true, true], &[100, 100], 0.0, 0.04)), vec![0, 0]);
        assert_eq!(lates(&slot_positions(true, &[50], &[true, true], &[100, 100], 0.0, 0.04)), vec![50, 0]);
        // no slots at all
        assert!(slot_positions(true, &[50], &[], &[], 0.0, 0.04).is_empty());
    }

    #[test]
    fn without_automatic_pdc_the_plan_is_ignored() {
        // the same state: the plan's lags only count with automatic PDC
        let auto = slot_positions(true, &[7, 9], &[true, true], &[100, 30], 0.0, 0.04);
        assert_eq!(auto.iter().map(|s| s.late).collect::<Vec<_>>(), vec![7, 9]);
        let manual = slot_positions(false, &[7, 9], &[true, true], &[100, 30], 0.0, 0.04);
        assert_eq!(manual.iter().map(|s| s.late).collect::<Vec<_>>(), vec![0, 100]);
    }

    #[test]
    fn a_bypassed_slot_still_gets_the_lag_before_it() {
        // with automatic PDC the plan already leaves the slot out of its own input, but the slot still runs and is told
        // where its input is; without it, an inactive slot adds nothing to the chain
        let p = slot_positions(true, &[0, 100], &[false, true], &[100, 0], 0.0, 0.04);
        assert_eq!(p.iter().map(|s| s.late).collect::<Vec<_>>(), vec![0, 100]);
        let p = slot_positions(false, &[], &[false, true], &[100, 0], 0.0, 0.04);
        assert_eq!(p.iter().map(|s| s.late).collect::<Vec<_>>(), vec![0, 0]);
    }

    #[test]
    fn a_lag_floors_the_position_but_no_lag_keeps_it() {
        // runEffects: late > 0 ? max(0, chunkTick - late * tps) : chunkTick (a count-in position may be below 0)
        let p = slot_positions(true, &[0, 10], &[true, true], &[0, 0], -5.0, 0.04);
        assert_eq!(p[0].tick, -5.0);
        assert_eq!(p[1].tick, 0.0);
    }

    // tests/Latency356teTests.inc: latency356te_extras_defaults
    #[test]
    fn the_extras_defaults_match_the_cpp_test() {
        // an FL project can sound different with it on: off in the Pattern layout (and FL-exact), on in the other two
        assert!(!extrasdefaults::default_on("plugins.latencyTransport"));
        assert!(!extrasdefaults::fl_exact_on("plugins.latencyTransport"));
        assert!(extrasdefaults::default_on("plugins.latencyTransportOther"));
        assert!(!extrasdefaults::fl_exact_on("plugins.latencyTransportOther"));
        assert!(!extrasdefaults::default_on_before_0132("plugins.latencyTransportOther"));
        let listed = lynxextras::ITEMS
            .iter()
            .filter(|item| item.id == "plugins.latencyTransport" || item.id == "plugins.latencyTransportOther")
            .filter(|item| item.section == "Plugins")
            .count();
        assert_eq!(listed, 2);
    }
}
