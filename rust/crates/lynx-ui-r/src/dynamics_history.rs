//! FL's scrolling dynamics displays. Port of `src/core/DynamicsHistory.h`.
//!
//! While the song plays, Fruity Limiter's analysis display and Maximus' Monitor graph
//! scroll right to left: the input level as a light fill, the part above the output
//! (what was taken off) in purple, and the gain envelope as a white line. Nothing moves
//! while stopped. The display scrolls at about 87 pixels a second at 100 % UI scale.
//!
//! The vertical axis is FL's dynamics level axis, the inverse of the plugins' law3
//! control law: 0 = silence, 0.5 = 0 dBFS, 1 = +12 dB (level 4).

/// FL's scroll speed at 100 % UI scale: one column per pixel.
pub const FL_PIXELS_PER_SECOND: f64 = 87.0;
/// The playback time one column covers.
pub const COLUMN_MS: f64 = 1000.0 / FL_PIXELS_PER_SECOND;

/// FL's level axis (0..1 from the bottom) of a linear level.
pub fn axis(level: f32) -> f32 {
    // `!(level > 0.0)` is true for negatives and NaN, as the C++ comparison is.
    if !(level > 0.0) {
        return 0.0;
    }
    let v = ((1.0 + 2.0 * level as f64).ln() / 3.0f64.ln() / 2.0) as f32;
    v.clamp(0.0, 1.0)
}

/// One column of the scrolling display.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Column {
    /// The input's peak (linear).
    pub in_peak: f32,
    /// The output's peak (linear).
    pub out_peak: f32,
    /// `out / in` while there is input, else the last one (FL's line runs on through the gaps).
    pub gain: f32,
    /// There was input at or before this column (FL's gain line starts with the first sound).
    pub started: bool,
}

impl Default for Column {
    fn default() -> Self {
        Column {
            in_peak: 0.0,
            out_peak: 0.0,
            gain: 1.0,
            started: false,
        }
    }
}

/// The rolling column ring behind one dynamics display.
#[derive(Clone, Debug)]
pub struct History {
    columns: Vec<Column>,
    head: usize,
    count: usize,
    total: u64,
    clock: f64,
    pending_in: f32,
    pending_out: f32,
    last_gain: f32,
    seen: bool,
}

impl History {
    /// A ring of `capacity_in` columns (at least two).
    pub fn new(capacity_in: usize) -> Self {
        History {
            columns: vec![Column::default(); capacity_in.max(2)],
            head: 0,
            count: 0,
            total: 0,
            clock: 0.0,
            pending_in: 0.0,
            pending_out: 0.0,
            last_gain: 1.0,
            seen: false,
        }
    }

    /// The loudest input / output since the last column (linear peaks, from the audio side's meters).
    pub fn feed(&mut self, in_peak: f32, out_peak: f32) {
        self.pending_in = self.pending_in.max(in_peak.max(0.0));
        self.pending_out = self.pending_out.max(out_peak.max(0.0));
    }

    /// `elapsed_ms` of playback: the columns it adds (one per [`COLUMN_MS`]; the fed peaks go into
    /// all of them). Call only while the transport plays: stopped, the display stands still.
    pub fn advance(&mut self, elapsed_ms: f64) -> usize {
        self.clock += elapsed_ms.clamp(0.0, 1000.0);
        let n = self.columns.len();
        let mut added = 0usize;
        while self.clock >= COLUMN_MS {
            self.clock -= COLUMN_MS;
            let mut c = Column::default();
            c.in_peak = self.pending_in;
            c.out_peak = self.pending_out;
            c.gain = if self.pending_in > 1.0e-4 {
                (self.pending_out / self.pending_in).clamp(0.0, 4.0)
            } else {
                self.last_gain
            };
            self.seen = self.seen || self.pending_in > 1.0e-4;
            c.started = self.seen;
            self.last_gain = c.gain;
            self.head = (self.head + 1) % n;
            self.columns[self.head] = c;
            self.count = (self.count + 1).min(n);
            added += 1;
        }
        if added > 0 {
            self.pending_in = 0.0;
            self.pending_out = 0.0;
        }
        self.total += added as u64;
        added
    }

    /// How many columns the ring holds.
    pub fn size(&self) -> usize {
        self.count
    }

    /// Columns ever added (the painter repaints when it changes).
    pub fn pushed(&self) -> u64 {
        self.total
    }

    /// The ring's capacity.
    pub fn capacity(&self) -> usize {
        self.columns.len()
    }

    /// The column `age` columns back (0 = the newest); only for `age < size()`.
    pub fn at(&self, age: usize) -> &Column {
        let n = self.columns.len();
        &self.columns[(self.head + n - age % n) % n]
    }

    /// Forget the shown columns. The ring's total pushed count keeps running, as in the C++.
    pub fn clear(&mut self) {
        self.count = 0;
        self.clock = 0.0;
        self.pending_in = 0.0;
        self.pending_out = 0.0;
        self.last_gain = 1.0;
        self.seen = false;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn axis_is_fls_dynamics_level_axis() {
        assert!((axis(1.0) - 0.5).abs() < 1.0e-5); // 0 dBFS at half height
        assert!((axis(4.0) - 1.0).abs() < 1.0e-5); // +12 dB at the top (the Limiter's ceiling range)
        assert_eq!(axis(0.0), 0.0);
        assert_eq!(axis(-1.0), 0.0);
        assert_eq!(axis(f32::NAN), 0.0);
        // The inverse of FL's law3 control law: raw x/1000 -> (3^x - 1) / 2 sits at x / 2.
        for x in [0.25f64, 0.8, 1.5] {
            let raw = ((3.0f64.powf(x) - 1.0) / 2.0) as f32;
            assert!((axis(raw) - (x / 2.0) as f32).abs() < 1.0e-4, "x = {x}");
        }
    }

    #[test]
    fn history_advances_one_column_per_column_ms() {
        let mut h = History::new(64);
        let n = h.advance(1000.0); // one second: 87 columns
        assert!(n == 86 || n == 87, "n = {n}");
        assert_eq!(h.size(), 64); // a ring of 64
        assert_eq!(h.pushed(), n as u64);
        assert!(!h.at(0).started); // silence before the first sound: no gain line

        h.clear();
        h.feed(0.5, 0.25);
        assert_eq!(h.advance(COLUMN_MS * 0.5), 0); // not a whole column yet
        assert_eq!(h.advance(COLUMN_MS * 0.5 + 0.01), 1);
        let c = h.at(0);
        assert_eq!(c.in_peak, 0.5);
        assert_eq!(c.out_peak, 0.25);
        assert!((c.gain - 0.5).abs() < 1.0e-6);
        assert!(c.started);

        assert_eq!(h.advance(COLUMN_MS), 1); // a gap: no input, the gain line runs on at its last value
        let c = h.at(0);
        assert_eq!(c.in_peak, 0.0);
        assert!((c.gain - 0.5).abs() < 1.0e-6);
        assert!(c.started);
        assert_eq!(h.at(1).in_peak, 0.5);

        h.clear();
        assert_eq!(h.size(), 0);
    }

    #[test]
    fn fed_peaks_go_into_every_column_and_then_reset() {
        let mut h = History::new(64);
        h.feed(0.2, 0.1);
        h.feed(0.4, 0.2); // the loudest since the last column wins
        assert_eq!(h.advance(COLUMN_MS * 3.0 + 0.01), 3);
        for age in 0..3 {
            assert_eq!(h.at(age).in_peak, 0.4);
            assert_eq!(h.at(age).out_peak, 0.2);
        }
        h.advance(COLUMN_MS);
        assert_eq!(h.at(0).in_peak, 0.0); // consumed
    }

    #[test]
    fn elapsed_is_clamped_and_negative_time_adds_nothing() {
        let mut h = History::new(256);
        assert_eq!(h.advance(-5.0), 0);
        let one_second = h.advance(1000.0);
        assert!(one_second == 86 || one_second == 87, "n = {one_second}");
        // 1000 ms is the most one call can add, so 5000 ms adds one second's columns.
        let mut h = History::new(256);
        assert_eq!(h.advance(5000.0), one_second);
    }

    #[test]
    fn gain_is_clamped_and_keeps_its_last_value_in_gaps() {
        let mut h = History::new(16);
        h.feed(0.01, 0.5); // 50x, clamped to 4
        h.advance(COLUMN_MS);
        assert_eq!(h.at(0).gain, 4.0);
        h.advance(COLUMN_MS); // no input: the last gain runs on
        assert_eq!(h.at(0).gain, 4.0);
        assert!(h.at(0).started);
    }

    #[test]
    fn capacity_has_a_floor_of_two_and_at_wraps() {
        let mut h = History::new(0);
        assert_eq!(h.capacity(), 2);
        for peak in [0.1f32, 0.2, 0.3] {
            h.feed(peak, peak);
            assert_eq!(h.advance(COLUMN_MS + 0.01), 1);
        }
        assert_eq!(h.size(), 2);
        assert_eq!(h.at(0).in_peak, 0.3); // newest
        assert_eq!(h.at(1).in_peak, 0.2); // the oldest was overwritten
    }

    #[test]
    fn clear_keeps_the_pushed_total() {
        let mut h = History::new(8);
        h.advance(COLUMN_MS * 4.0 + 0.01);
        let total = h.pushed();
        assert_eq!(total, 4);
        h.clear();
        assert_eq!(h.size(), 0);
        assert_eq!(h.pushed(), total); // the painter still sees a change only when new columns come
        assert_eq!(h.advance(COLUMN_MS), 1);
        assert_eq!(h.pushed(), total + 1);
    }
}
