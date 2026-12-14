//! Port of `src/core/RtStats.h`: real-time health of the audio callback (REA round 87) — how long
//! each callback took against its deadline (the buffer's duration), so a crackle can be told apart
//! as "the processing was too slow" (over budget) from "the device was late calling us" (a gap
//! between callbacks). The audio thread records with relaxed atomics (no locks, no allocation);
//! the UI, the log and `--rtstress` read snapshots.
//!
//! The block's slowest channel / effect call (`slowest`, packed by `core/Dropouts.h`; 0 = not
//! measured) is stored opaque, exactly as the C++ stores it.

use std::sync::atomic::{AtomicU32, AtomicU64, Ordering};

use crate::overload_guard::AtomicDouble;

/// Load histogram bins (10 % steps each; the last bin is >= 150 %).
pub const BINS: usize = 16;

/// A snapshot of the counters since the last reset.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Snapshot {
    pub callbacks: u64,
    pub over_budget: u64,
    pub near_budget: u64,
    pub late_calls: u64,
    pub max_load: f64,      // since the last reset (1 = the whole deadline)
    pub average_load: f64,  // processing time / deadline over everything since the last reset
    pub last_over_ms: f64,
    pub last_late_ms: f64,
    pub histogram: [u64; BINS],
    // The last block over its deadline: its slowest channel / effect and its load.
    pub last_over_slowest: u64,
    pub last_over_load: f64,
}

/// The callback counters (`RtStats`).
pub struct RtStats {
    callbacks: AtomicU64,
    over_budget: AtomicU64,
    near_budget: AtomicU64,
    late_calls: AtomicU64,
    total_used_us: AtomicU64,
    total_budget_us: AtomicU64,
    max_load_permille: AtomicU32,
    window_max_permille: AtomicU32,
    dropout_window_permille: AtomicU32,
    last_over_permille: AtomicU32,
    last_over_slowest: AtomicU64,
    last_start_ms: AtomicDouble,
    last_over_ms: AtomicDouble,
    last_late_ms: AtomicDouble,
    histogram: [AtomicU64; BINS],
}

impl Default for RtStats {
    fn default() -> Self {
        Self::new()
    }
}

impl RtStats {
    pub fn new() -> Self {
        Self {
            callbacks: AtomicU64::new(0),
            over_budget: AtomicU64::new(0),
            near_budget: AtomicU64::new(0),
            late_calls: AtomicU64::new(0),
            total_used_us: AtomicU64::new(0),
            total_budget_us: AtomicU64::new(0),
            max_load_permille: AtomicU32::new(0),
            window_max_permille: AtomicU32::new(0),
            dropout_window_permille: AtomicU32::new(0),
            last_over_permille: AtomicU32::new(0),
            last_over_slowest: AtomicU64::new(0),
            last_start_ms: AtomicDouble::new(0.0),
            last_over_ms: AtomicDouble::new(0.0),
            last_late_ms: AtomicDouble::new(0.0),
            histogram: std::array::from_fn(|_| AtomicU64::new(0)),
        }
    }

    /// Audio thread. `start_ms`: when the callback began (a monotonic clock in ms), `used_ms`:
    /// how long it took, `budget_ms`: the buffer duration (numSamples / sampleRate); `slowest`:
    /// the block's slowest channel / effect call (0 = not measured).
    pub fn record(&self, start_ms: f64, used_ms: f64, budget_ms: f64, slowest: u64) {
        self.callbacks.fetch_add(1, Ordering::Relaxed);
        let load = if budget_ms > 0.0 { used_ms / budget_ms } else { 0.0 };
        let permille = (load * 1000.0).clamp(0.0, 100_000.0) as u32;
        raise(&self.max_load_permille, permille);
        raise(&self.window_max_permille, permille);
        raise(&self.dropout_window_permille, permille);
        self.total_used_us.fetch_add((used_ms * 1000.0) as u64, Ordering::Relaxed);
        self.total_budget_us.fetch_add((budget_ms * 1000.0) as u64, Ordering::Relaxed);
        self.histogram[(permille as usize / 100).min(BINS - 1)].fetch_add(1, Ordering::Relaxed);

        if load >= 1.0 {
            self.last_over_slowest.store(slowest, Ordering::Relaxed);
            self.last_over_permille.store(permille, Ordering::Relaxed);
            self.over_budget.fetch_add(1, Ordering::Relaxed); // (after: a reader that sees the count sees these)
            self.last_over_ms.store(start_ms, Ordering::Relaxed);
        } else if load >= 0.8 {
            self.near_budget.fetch_add(1, Ordering::Relaxed);
        }

        // The device called later than one buffer after the previous call (plus a margin): it may
        // have run dry.
        let previous = self.last_start_ms.swap(start_ms, Ordering::Relaxed);
        if previous > 0.0 && budget_ms > 0.0 && start_ms - previous > budget_ms * 1.9 + 2.0 {
            self.late_calls.fetch_add(1, Ordering::Relaxed);
            self.last_late_ms.store(start_ms, Ordering::Relaxed);
        }
    }

    /// FL's "%d underruns" in the CPU panel: the driver's own count when it reports one (>= 0),
    /// else the estimate (blocks over the deadline + late calls).
    pub fn underrun_count(over_budget: u64, late_calls: u64, device_xruns: i32) -> u64 {
        if device_xruns >= 0 { device_xruns as u64 } else { over_budget + late_calls }
    }

    /// A pause in the calls that is not a glitch (device restarted, stopped): forget the previous start.
    pub fn device_restarted(&self) {
        self.last_start_ms.store(0.0, Ordering::Relaxed);
    }

    pub fn snapshot(&self) -> Snapshot {
        let budget = self.total_budget_us.load(Ordering::Relaxed) as f64;
        Snapshot {
            callbacks: self.callbacks.load(Ordering::Relaxed),
            over_budget: self.over_budget.load(Ordering::Relaxed),
            near_budget: self.near_budget.load(Ordering::Relaxed),
            late_calls: self.late_calls.load(Ordering::Relaxed),
            max_load: self.max_load_permille.load(Ordering::Relaxed) as f64 / 1000.0,
            average_load: if budget > 0.0 { self.total_used_us.load(Ordering::Relaxed) as f64 / budget } else { 0.0 },
            last_over_ms: self.last_over_ms.load(Ordering::Relaxed),
            last_late_ms: self.last_late_ms.load(Ordering::Relaxed),
            histogram: std::array::from_fn(|i| self.histogram[i].load(Ordering::Relaxed)),
            last_over_slowest: self.last_over_slowest.load(Ordering::Relaxed),
            last_over_load: self.last_over_permille.load(Ordering::Relaxed) as f64 / 1000.0,
        }
    }

    /// The highest load since the previous call, for the dropout log (its own window: the CPU
    /// meter takes `take_window_max_load`). Message thread.
    pub fn take_dropout_window_max_load(&self) -> f64 {
        self.dropout_window_permille.swap(0, Ordering::Relaxed) as f64 / 1000.0
    }

    /// The highest load since the previous call (for a meter that shows peaks between UI frames).
    pub fn take_window_max_load(&self) -> f64 {
        self.window_max_permille.swap(0, Ordering::Relaxed) as f64 / 1000.0
    }

    /// Any thread (the counters are restarted, not synchronised with a callback in flight). The
    /// previous callback's start is kept, as in the C++.
    pub fn reset(&self) {
        self.callbacks.store(0, Ordering::Relaxed);
        self.over_budget.store(0, Ordering::Relaxed);
        self.near_budget.store(0, Ordering::Relaxed);
        self.late_calls.store(0, Ordering::Relaxed);
        self.total_used_us.store(0, Ordering::Relaxed);
        self.total_budget_us.store(0, Ordering::Relaxed);
        self.max_load_permille.store(0, Ordering::Relaxed);
        self.window_max_permille.store(0, Ordering::Relaxed);
        self.dropout_window_permille.store(0, Ordering::Relaxed);
        self.last_over_slowest.store(0, Ordering::Relaxed);
        self.last_over_permille.store(0, Ordering::Relaxed);
        self.last_over_ms.store(0.0, Ordering::Relaxed);
        self.last_late_ms.store(0.0, Ordering::Relaxed);
        for h in &self.histogram {
            h.store(0, Ordering::Relaxed);
        }
    }
}

fn raise(slot: &AtomicU32, v: u32) {
    let mut current = slot.load(Ordering::Relaxed);
    while v > current {
        match slot.compare_exchange_weak(current, v, Ordering::Relaxed, Ordering::Relaxed) {
            Ok(_) => break,
            Err(seen) => current = seen,
        }
    }
}
