//! Which display frames a capped animation runs on (round 174e2, `ui/FrameTicker.h`). A `Pacer` runs a frame once the
//! next due time is reached (half a display frame early counts), then moves the due time on by one interval of the cap:
//! 72 Hz on a 144 Hz display = every other frame, 60 Hz = every 2nd / 3rd frame. Every ticker with the same cap shares
//! one `Pacer` and the same vertical blank's time stamp, so they run on the same frames (one window present per frame);
//! a stamp seen again (another ticker on the same blank) gets the same answer. A cap at 0.9 of the refresh or above
//! runs every frame. Time based, it is not thrown off by a second monitor's blanks or by missed frames.
//!
//! Port of `core/FramePacing.h`.

/// Runs a capped animation on due frames; see the module docs.
#[derive(Clone, Debug, Default)]
pub struct Pacer {
    pub last_stamp_ms: f64,
    pub due_ms: f64,
    pub last_ran: bool,
}

impl Pacer {
    pub fn new() -> Self {
        Self { last_stamp_ms: -1.0, due_ms: 0.0, last_ran: false }
    }

    pub fn runs(&mut self, stamp_ms: f64, period_ms: f64, cap_hz: f64) -> bool {
        if cap_hz <= 0.0 || period_ms <= 0.0 || cap_hz * period_ms / 1000.0 >= 0.9 {
            return true;
        }
        if stamp_ms == self.last_stamp_ms {
            return self.last_ran;
        }
        self.last_stamp_ms = stamp_ms;
        let interval = 1000.0 / cap_hz;
        self.last_ran = stamp_ms + 0.5 * period_ms >= self.due_ms;
        if self.last_ran {
            // (on cadence; after a stall it starts again from now instead of catching up)
            self.due_ms = (self.due_ms + interval).max(stamp_ms + 0.5 * interval);
        }
        self.last_ran
    }
}

/// Settings › General › Animation rate (round 190ip; proposal 3 of round 190hc, Live's frame clock): a user cap runs on
/// every n-th display frame, a whole divisor of the refresh, so its frames are evenly paced (a 60 Hz cap on a 144 Hz
/// display was every 2nd or 3rd frame, 57.6-60 a second unevenly; now every 3rd, 48 evenly). `BALANCED_CAP`: the refresh
/// halved until it is at most 100 Hz (Live's rule: 72 on 144 Hz, 60 on 120 / 240 Hz, 82.5 on 165 Hz, a 60 Hz display at
/// its refresh).
pub const BALANCED_CAP: f64 = -1.0;

pub fn even_divisor(refresh_hz: f64, cap_hz: f64) -> i32 {
    if refresh_hz <= 0.0 || cap_hz == 0.0 {
        return 1;
    }
    if cap_hz < 0.0 {
        // balanced
        let mut n = 1;
        while refresh_hz / n as f64 > 100.0 * 1.02 && n < 64 {
            n *= 2;
        }
        return n;
    }
    // the smallest n whose refresh / n is at most the cap (2 % slack: a 59.94 Hz display with a 60 Hz cap runs at its refresh)
    let mut n = 1;
    while refresh_hz / n as f64 > cap_hz * 1.02 && n < 64 {
        n += 1;
    }
    n
}

/// Every n-th frame, counted from the frame it last ran on (half a frame of slack for the stamps' jitter); the same stamp
/// again (another ticker on the same blank) gets the same answer; after a stall it runs at once, without a burst.
#[derive(Clone, Debug)]
pub struct Divider {
    pub last_stamp_ms: f64,
    pub next_ms: f64,
    pub last_ran: bool,
}

impl Default for Divider {
    fn default() -> Self {
        Self { last_stamp_ms: -1.0, next_ms: 0.0, last_ran: false }
    }
}

impl Divider {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn runs(&mut self, stamp_ms: f64, period_ms: f64, n: i32) -> bool {
        if n <= 1 || period_ms <= 0.0 {
            return true;
        }
        if stamp_ms == self.last_stamp_ms {
            return self.last_ran;
        }
        self.last_stamp_ms = stamp_ms;
        self.last_ran = stamp_ms >= self.next_ms;
        if self.last_ran {
            self.next_ms = stamp_ms + (n as f64 - 0.5) * period_ms;
        }
        self.last_ran
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    // fluid174e2_frame_pacing (tests/Fluid174eTests.inc, round 174e2)
    fn count(display_hz: f64, cap_hz: f64, frames: i32) -> (i32, i32) {
        let mut pacer = Pacer::new();
        let period = 1000.0 / display_hz;
        // the C++ default jitterMs = 0.3
        let jitter_ms = 0.3;
        let (mut n, mut longest_gap, mut gap) = (0, 0, 0);
        for i in 0..frames + 200 {
            let stamp = 37_000_000.0 + i as f64 * period
                + (((i * 7919) % 11 - 5) as f64) * jitter_ms / 5.0;
            let ran = pacer.runs(stamp, period, cap_hz);
            assert_eq!(pacer.runs(stamp, period, cap_hz), ran); // another ticker on the same blank
            if i < 200 {
                continue; // settled
            }
            gap += 1;
            if ran {
                n += 1;
                longest_gap = longest_gap.max(gap);
                gap = 0;
            }
        }
        (n, longest_gap)
    }

    #[test]
    fn pacer_runs_at_the_caps_the_cpp_test_measures() {
        assert_eq!(count(144.0, 144.0, 144).0, 144); // the display's rate
        assert_eq!(count(144.0, 170.0, 144).0, 144); // a cap above the refresh: every frame
        assert_eq!(count(144.0, 72.0, 144), (72, 2));
        let at60 = count(144.0, 60.0, 144);
        assert!((59..=61).contains(&at60.0) && at60.1 <= 3); // 60 Hz: every 2nd or 3rd frame
        let at30 = count(144.0, 30.0, 144);
        assert!((29..=31).contains(&at30.0) && at30.1 <= 5);
        // a 60 Hz display with a 30 Hz cap: every other frame; with the toolbar's 72 Hz cap: every frame
        assert_eq!(count(60.0, 30.0, 60), (30, 2));
        assert_eq!(count(60.0, 72.0, 60).0, 60);
    }

    #[test]
    fn pacer_is_not_thrown_off_by_a_second_monitor_or_a_stall() {
        // blanks of a second monitor (60 Hz, another phase) mixed in: still at most the cap, evenly
        let mut pacer = Pacer::new();
        let mut n = 0;
        for i in 0..144 * 3 {
            let t = 1000.0 * i as f64 / 144.0;
            if pacer.runs(t, 1000.0 / 144.0, 60.0) {
                n += 1;
            }
            if i % 12 == 5 && pacer.runs(t + 3.1, 1000.0 / 144.0, 60.0) {
                n += 1; // another monitor's blank between two
            }
        }
        assert!((3 * 60 - 3..=3 * 60 + 3).contains(&n));

        // a stall of half a second: no burst of catch-up frames after it
        let mut pacer = Pacer::new();
        let period = 1000.0 / 144.0;
        for i in 0..100 {
            pacer.runs(i as f64 * period, period, 60.0);
        }
        let burst = (172..175).filter(|&i| pacer.runs(i as f64 * period, period, 60.0)).count();
        assert!(burst <= 2);
        // degenerate caps/periods run every frame and do not disturb the stamp memory
        let mut p = Pacer::new();
        assert!(p.runs(10.0, 0.0, 60.0) && p.runs(10.0, 7.0, 0.0) && p.runs(10.0, 7.0, -5.0));
        assert_eq!(p.last_stamp_ms, -1.0);
    }

    // overlay190ip_even_frame_rate (tests/Fluid174eTests.inc, round 190ip)
    #[test]
    fn even_divisor_matches_the_cpp_table() {
        assert_eq!(even_divisor(144.0, 0.0), 1);
        assert_eq!(even_divisor(144.0, 60.0), 3); // 48 a second, every 3rd frame (was every 2nd / 3rd)
        assert_eq!(even_divisor(144.0, 30.0), 5);
        assert_eq!(even_divisor(120.0, 60.0), 2);
        assert_eq!(even_divisor(60.0, 60.0), 1);
        assert_eq!(even_divisor(59.94, 60.0), 1);
        assert_eq!(even_divisor(60.0, 30.0), 2);
        assert_eq!(even_divisor(165.0, 60.0), 3);
        assert_eq!(even_divisor(144.0, BALANCED_CAP), 2); // 72
        assert_eq!(even_divisor(120.0, BALANCED_CAP), 2); // 60
        assert_eq!(even_divisor(165.0, BALANCED_CAP), 2); // 82.5
        assert_eq!(even_divisor(240.0, BALANCED_CAP), 4); // 60
        assert_eq!(even_divisor(100.0, BALANCED_CAP), 1);
        assert_eq!(even_divisor(60.0, BALANCED_CAP), 1);
        // edges from the same loops: a dead refresh, and the n < 64 bound in both arms
        assert_eq!(even_divisor(0.0, 60.0), 1);
        assert_eq!(even_divisor(-144.0, BALANCED_CAP), 1);
        assert_eq!(even_divisor(100_000.0, 1.0), 64);
        assert_eq!(even_divisor(100_000.0, BALANCED_CAP), 64);
    }

    #[test]
    fn divider_runs_every_nth_blank_and_recovers_from_a_stall() {
        // every n-th blank exactly, with jittered stamps; the same blank asked twice gets the same answer
        for n in [2, 3, 5] {
            let mut divider = Divider::new();
            let period = 1000.0 / 144.0;
            let (mut runs, mut last) = (0, -1);
            let mut even = true;
            for i in 0..144 * 4 {
                let stamp = 52_000_000.0 + i as f64 * period + (((i * 7919) % 11 - 5) as f64) * 0.06;
                let ran = divider.runs(stamp, period, n);
                assert_eq!(divider.runs(stamp, period, n), ran);
                if !ran {
                    continue;
                }
                if last >= 0 && i - last != n {
                    even = false;
                }
                last = i;
                runs += 1;
            }
            assert!(even);
            assert!((144 * 4 / n - 1..=144 * 4 / n + 1).contains(&runs));
        }
        // a stall of half a second: one frame at once, then every n-th again (no burst)
        let mut divider = Divider::new();
        let period = 1000.0 / 144.0;
        for i in 0..100 {
            divider.runs(i as f64 * period, period, 2);
        }
        assert!(divider.runs(172.0 * period, period, 2));
        assert!(!divider.runs(173.0 * period, period, 2));
        assert!(divider.runs(174.0 * period, period, 2));
        // n <= 1 or a dead period runs every frame without touching the counters
        let mut d = Divider::new();
        assert!(d.runs(5.0, 7.0, 1) && d.runs(5.0, 0.0, 9));
        assert_eq!(d.last_stamp_ms, -1.0);
    }
}
