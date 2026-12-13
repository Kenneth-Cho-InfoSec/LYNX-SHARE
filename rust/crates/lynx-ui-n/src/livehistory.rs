//! The history behind a scrolling live display, advanced by the time that passed, not by the number of
//! timer calls. Port of `src/core/LiveHistory.h`: columns sit on a fixed 33 ms clock, and a late call adds
//! every column it missed, drawn as a straight line from the last value to the new one.
//! Test from `tests/U190klTests.inc`.

pub const COLUMN_MS: f64 = 33.0;

#[derive(Clone, Debug)]
pub struct History<const CHANNELS: usize, const LENGTH: usize> {
    pub values: [[f32; CHANNELS]; LENGTH],
    pub pos: usize,
    pub count: usize,
    /// The clock's column of the newest value (-1 = none yet).
    pub column: i64,
    /// Where the clock's columns start: half a column before the first call.
    pub origin_ms: f64,
}

impl<const CHANNELS: usize, const LENGTH: usize> Default for History<CHANNELS, LENGTH> {
    fn default() -> Self {
        Self { values: [[0.0; CHANNELS]; LENGTH], pos: 0, count: 0, column: -1, origin_ms: 0.0 }
    }
}

impl<const CHANNELS: usize, const LENGTH: usize> History<CHANNELS, LENGTH> {
    pub fn push(&mut self, v: &[f32; CHANNELS]) {
        self.values[self.pos] = *v;
        self.pos = (self.pos + 1) % LENGTH;
        self.count = if self.count < LENGTH { self.count + 1 } else { LENGTH };
    }

    pub fn newest(&self) -> &[f32; CHANNELS] {
        &self.values[(self.pos + LENGTH - 1) % LENGTH]
    }

    /// The columns up to `now_ms` with `v` as the newest value; how many were added (0 = the picture did
    /// not move). The first call adds one. A clock that went back starts the history's clock again.
    pub fn advance(&mut self, now_ms: f64, v: &[f32; CHANNELS]) -> usize {
        if self.column < 0 || self.count == 0 || now_ms < self.origin_ms + self.column as f64 * COLUMN_MS {
            self.origin_ms = now_ms - COLUMN_MS * 0.5;
            self.column = 0;
            self.push(v);
            return 1;
        }
        let now = ((now_ms - self.origin_ms) / COLUMN_MS).floor() as i64;
        let due = now - self.column;
        if due <= 0 {
            return 0;
        }
        self.column = now;
        let n = due.min(LENGTH as i64) as usize;
        let from = *self.newest();
        for k in 1..=n {
            // (a gap longer than the picture: only its end is seen, still the straight line towards `v`)
            let t = (due - n as i64 + k as i64) as f32 / due as f32;
            let mut x = [0.0; CHANNELS];
            for c in 0..CHANNELS {
                x[c] = from[c] + (v[c] - from[c]) * t;
            }
            self.push(&x);
        }
        n
    }

    /// Value `i` (0 = the oldest of the `count` held), channel `c`.
    pub fn at(&self, i: usize, c: usize) -> f32 {
        self.values[(self.pos + 2 * LENGTH - self.count + i) % LENGTH][c]
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    type H = History<3, 240>;

    fn columns_for(times: &[f64]) -> usize {
        let mut h = H::default();
        times.iter().map(|&t| h.advance(t, &[0.5; 3])).sum()
    }

    #[test]
    fn live_display_scrolls_by_the_clock_whatever_the_timer_does() {
        // 10 s of calls: a steady 30 Hz timer, a jittery one, and one starved while a knob is dragged
        let mut steady = Vec::new();
        let mut t = 1000.0;
        while t <= 11000.0 {
            steady.push(t);
            t += 33.0;
        }
        let mut jitter = Vec::new();
        let mut i = 0;
        while 1000.0 + i as f64 * 33.0 <= 11000.0 {
            jitter.push(1000.0 + i as f64 * 33.0 + (((i * 7919) % 17) as f64 - 8.0));
            i += 1;
        }
        let mut starved = Vec::new();
        let mut t = 1000.0;
        while t < 4000.0 {
            starved.push(t);
            t += 33.0;
        }
        while t < 8000.0 {
            starved.push(t);
            t += 120.0 + t % 130.0;
        }
        while t <= 11000.0 {
            starved.push(t);
            t += 33.0;
        }
        let expected = 1 + (((11000.0f64 - 1000.0 + 16.5) / 33.0).floor() as i64);
        for added in [columns_for(&steady), columns_for(&jitter), columns_for(&starved)] {
            assert!((added as i64 - expected).abs() <= 1);
        }
        let mut h = H::default();
        for &time in &jitter {
            assert_eq!(h.advance(time, &[0.0; 3]), 1);
        }
    }

    #[test]
    fn live_display_fills_a_late_call_with_a_straight_line() {
        let mut h = H::default();
        assert_eq!(h.advance(0.0, &[0.0; 3]), 1);
        assert_eq!(h.advance(33.0, &[0.0; 3]), 1);
        assert_eq!(h.advance(33.0 * 5.0, &[1.0, 0.5, 0.0]), 4);
        assert_eq!(h.count, 6);
        for k in 1..=4 {
            assert!((h.at(1 + k, 0) - 0.25 * k as f32).abs() < 1e-6);
            assert!((h.at(1 + k, 1) - 0.125 * k as f32).abs() < 1e-6);
            assert_eq!(h.at(1 + k, 2), 0.0);
        }
        assert_eq!(h.advance(33.0 * 5.0 + 10.0, &[0.3; 3]), 0);
        assert_eq!(h.advance(33.0 * 5.0 + 60000.0, &[0.9; 3]), 240);
        assert_eq!(h.count, 240);
        assert!((h.at(239, 0) - 0.9).abs() < 1e-6);
        assert_eq!(h.advance(10.0, &[0.1; 3]), 1);
    }
}
