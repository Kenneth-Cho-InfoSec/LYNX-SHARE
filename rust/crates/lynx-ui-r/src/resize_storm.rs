//! Stops a resizable plugin editor and its window from answering each other's size changes for ever.
//! Port of `src/core/ResizeStorm.h` (round 190rk).

use std::collections::VecDeque;

#[derive(Clone, Debug)]
pub struct ResizeStorm {
    burst: i32,
    window_ms: f64,
    times: VecDeque<f64>,
    last: f64,
    blocked: bool,
    refused: u64,
}

impl Default for ResizeStorm {
    fn default() -> Self {
        Self::new(12, 1000.0)
    }
}

impl ResizeStorm {
    pub fn new(burst_count: i32, window_milliseconds: f64) -> Self {
        Self {
            burst: burst_count,
            window_ms: window_milliseconds,
            times: VecDeque::new(),
            last: 0.0,
            blocked: false,
            refused: 0,
        }
    }

    /// The editor changed its size at `now_ms`: may the window follow it?
    pub fn allow(&mut self, now_ms: f64) -> bool {
        if self.blocked && now_ms - self.last < self.window_ms {
            self.last = now_ms;
            self.refused += 1;
            return false;
        }
        self.blocked = false;
        self.last = now_ms;
        self.times.push_back(now_ms);
        while let Some(&front) = self.times.front() {
            if now_ms - front > self.window_ms {
                self.times.pop_front();
            } else {
                break;
            }
        }
        if self.times.len() as i32 > self.burst {
            self.blocked = true;
            self.times.clear();
            self.refused += 1;
            return false;
        }
        true
    }

    pub fn is_blocked(&self) -> bool {
        self.blocked
    }

    pub fn refused_count(&self) -> u64 {
        self.refused
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn plugsweep190rk_resize_storm_stops_a_resize_loop() {
        {
            let mut storm = ResizeStorm::default(); // (12 in 1000 ms)
            let mut allowed = 0;
            for i in 0..400 {
                // a loop: a refit every 2 ms for 0.8 s
                allowed += storm.allow(1000.0 + 2.0 * i as f64) as i32;
            }
            assert_eq!(allowed, 12);
            assert!(storm.is_blocked());
            // (the last refused change was at 1798 ms)
            assert!(!storm.allow(1798.0 + 999.0)); // the editor changed again within the window: still blocked
            assert!(storm.allow(1798.0 + 999.0 + 1001.0)); // quiet for the window: the window follows again
            assert!(!storm.is_blocked());
        }
        {
            let mut storm = ResizeStorm::default();
            let mut allowed = 0;
            for i in 0..60 {
                // a page switch or a zoom choice now and then: 2 a second for 30 s
                allowed += storm.allow(500.0 * i as f64) as i32;
            }
            assert_eq!(allowed, 60);
            assert_eq!(storm.refused_count(), 0);
        }
        {
            let mut storm = ResizeStorm::default();
            let mut allowed = 0;
            for i in 0..12 {
                // a short drag that resizes the editor 12 times in 200 ms
                allowed += storm.allow(100.0 + 16.0 * i as f64) as i32;
            }
            assert_eq!(allowed, 12);
        }
    }

    #[test]
    fn plugsweep190rk_the_burst_and_the_window_boundary() {
        let mut storm = ResizeStorm::new(2, 1000.0);
        assert!(storm.allow(0.0));
        assert!(storm.allow(1.0));
        assert!(!storm.allow(2.0)); // the third in the window: blocked
        assert!(storm.is_blocked());
        assert_eq!(storm.refused_count(), 1);
        assert!(!storm.allow(1001.0)); // 999 ms after the last change: still blocked
        assert_eq!(storm.refused_count(), 2);
        // exactly the window after the last refused change (1001): the window follows again
        assert!(storm.allow(2001.0));
        assert!(!storm.is_blocked());
    }
}
