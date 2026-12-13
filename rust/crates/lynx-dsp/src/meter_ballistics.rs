//! Port of `src/core/MeterBallistics.h`.
//!
//! Display ballistics of a peak meter (mixer strips): a fast-rising bar with a smooth falloff, a
//! peak-hold line that stays put for a while before it falls, and a clip latch that stays lit
//! until the user clicks the meter. Pure logic, ticked by the UI timer.

use crate::meter_scale;

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct PeakHold {
    pub level: f32,       // the bar (linear gain)
    pub peak: f32,        // the hold line (linear gain)
    pub hold_left: i32,   // ticks before the hold line starts to fall
    pub clipped: bool,
    pub hold_ms_left: f64, // advance(): the hold left, in ms
    pub held_ms: f64,      // advance_fl(): time since the hold line was set
    pub held_gain: f32,    // advance_fl(): the level it was set at
}

impl PeakHold {
    /// One display tick with the loudest sample since the previous tick (linear gain).
    /// decay: bar falloff per tick; hold_ticks: how long the hold line stays; peak_fall: its
    /// falloff per tick.
    pub fn tick(&mut self, block_peak: f32, decay: f32, hold_ticks: i32, peak_fall: f32) {
        let block_peak = block_peak.max(0.0);
        self.level = block_peak.max(self.level * decay);
        if self.level < 0.001 {
            self.level = 0.0;
        }

        if block_peak >= self.peak {
            self.peak = block_peak;
            self.hold_left = hold_ticks;
        } else if self.hold_left > 0 {
            self.hold_left -= 1;
        } else {
            self.peak = self.level.max(self.peak * peak_fall);
            if self.peak < 0.001 {
                self.peak = 0.0;
            }
        }

        if block_peak > 1.0 {
            self.clipped = true;
        }
    }

    /// The same ballistics at any frame rate: `elapsed_ms` of display time since the previous
    /// call. The bar and the hold line fall as many dB per second as tick() at 30 Hz, and the hold
    /// lasts as long (hold_ticks / 30 s).
    pub fn advance(&mut self, block_peak: f32, elapsed_ms: f64, decay: f32, hold_ticks: i32, peak_fall: f32) {
        const TICK_MS: f64 = 1000.0 / 30.0;
        let ticks = (elapsed_ms / TICK_MS).clamp(0.0, 30.0);
        let block_peak = block_peak.max(0.0);
        self.level = block_peak.max(self.level * (decay as f64).powf(ticks) as f32);
        if self.level < 0.001 {
            self.level = 0.0;
        }

        if block_peak >= self.peak {
            self.peak = block_peak;
            self.hold_ms_left = hold_ticks as f64 * TICK_MS;
        } else if self.hold_ms_left > 0.0 {
            self.hold_ms_left = (self.hold_ms_left - elapsed_ms).max(0.0);
        } else {
            self.peak = self.level.max(self.peak * (peak_fall as f64).powf(ticks) as f32);
            if self.peak < 0.001 {
                self.peak = 0.0;
            }
        }
        self.hold_left = (self.hold_ms_left / TICK_MS).ceil() as i32;

        if block_peak > 1.0 {
            self.clipped = true;
        }
    }

    /// FL's Mixer peak hold (round 190jd): advance() with the hold line held fl_peak_hold_ms after
    /// the last higher peak, then falling with a constant acceleration until it meets the bar or
    /// the floor. The bar's ballistics are advance()'s. Nothing resets on Stop: the ticks decay on.
    pub fn advance_fl(&mut self, block_peak: f32, elapsed_ms: f64, decay: f32) {
        const TICK_MS: f64 = 1000.0 / 30.0;
        let ticks = (elapsed_ms / TICK_MS).clamp(0.0, 30.0);
        let block_peak = block_peak.max(0.0);
        self.level = block_peak.max(self.level * (decay as f64).powf(ticks) as f32);
        if self.level < 0.001 {
            self.level = 0.0;
        }

        if block_peak >= self.peak {
            self.peak = block_peak;
            self.held_gain = block_peak;
            self.held_ms = 0.0;
        } else {
            self.held_ms = (self.held_ms + elapsed_ms.max(0.0)).min(600000.0);
            if self.held_ms > FL_PEAK_HOLD_MS {
                let fallen = self.held_gain * 10.0f64.powf(-fl_peak_fall_db(self.held_ms) / 20.0) as f32;
                self.peak = self.level.max(fallen);
                if self.peak < 0.001 {
                    self.peak = 0.0;
                }
            }
        }
        self.hold_ms_left = (FL_PEAK_HOLD_MS - self.held_ms).max(0.0);
        self.hold_left = (self.hold_ms_left / TICK_MS).ceil() as i32;

        if block_peak > 1.0 {
            self.clipped = true;
        }
    }

    pub fn reset_clip(&mut self) {
        self.clipped = false;
        self.peak = self.level;
        self.hold_left = 0;
        self.hold_ms_left = 0.0;
        self.held_ms = 0.0;
        self.held_gain = self.peak;
    }
}

/// FL's hold time: the tick stays ~2.6 s after the last higher peak.
pub const FL_PEAK_HOLD_MS: f64 = 2600.0;
/// Then it falls with acceleration: a fall of a · t² dB with a = 1.9 dB/s² fits the measurements.
pub const FL_PEAK_FALL_ACCEL: f64 = 1.9; // dB / s² (half the acceleration)

/// How far (dB) FL's hold line has fallen `ms_since_set` ms after it was set: 0 during the hold.
pub fn fl_peak_fall_db(ms_since_set: f64) -> f64 {
    let t = (ms_since_set - FL_PEAK_HOLD_MS).max(0.0) / 1000.0;
    FL_PEAK_FALL_ACCEL * t * t
}

/// The rows of a meter `height_px` tall that must be redrawn when its bar goes from `before` to
/// `after`: the band between the two bar tops and around the two hold lines (2 px each), from the
/// top (0) down; empty when nothing moved by a whole pixel. `position` maps a level to 0..1 of the
/// height (the meter's scale).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct DirtyRows {
    pub top: i32,
    pub bottom: i32, // [top, bottom)
}

impl DirtyRows {
    pub fn empty(&self) -> bool {
        self.bottom <= self.top
    }

    pub fn add(&mut self, from: i32, to: i32) {
        if to <= from {
            return;
        }
        if self.empty() {
            self.top = from;
            self.bottom = to;
            return;
        }
        self.top = self.top.min(from);
        self.bottom = self.bottom.max(to);
    }
}

/// FL draws the hold tick orange above about -3 dB, in the meter's own colour below.
pub const FL_TICK_ORANGE: f32 = 0.70795; // -3 dB

pub fn dirty_rows<P: Fn(f32) -> f32>(before: &PeakHold, after: &PeakHold, height_px: i32, position: P) -> DirtyRows {
    let mut rows = DirtyRows::default();
    let bar_top = |level: f32| height_px - (position(level) * height_px as f32) as i32;
    let a = bar_top(before.level);
    let b = bar_top(after.level);
    if a != b {
        rows.add(a.min(b), a.max(b));
    }
    // the hold line: 2 px from one above its top (drawn only above 0.001)
    let line = |peak: f32| if peak > 0.001 { bar_top(peak) - 1 } else { -1000 };
    let pa = line(before.peak);
    let pb = line(after.peak);
    if pa != pb
        || (before.peak >= 0.5) != (after.peak >= 0.5)
        || (before.peak >= FL_TICK_ORANGE) != (after.peak >= FL_TICK_ORANGE)
        || (before.peak >= 1.0) != (after.peak >= 1.0)
    {
        if pa > -1000 {
            rows.add(pa.max(0), pa.max(0) + 2);
        }
        if pb > -1000 {
            rows.add(pb.max(0), pb.max(0) + 2);
        }
    }
    if before.clipped != after.clipped {
        // the clip latch: the top 4 px
        rows.add(0, 4);
    }
    rows.top = rows.top.max(0);
    rows.bottom = rows.bottom.min(height_px);
    rows
}

/// The mixer meters' dB scale, 0..1 from the bottom.
pub fn scale_position(db: f32) -> f32 {
    meter_scale::position_of_db(db, meter_scale::current())
}

/// The dB values printed beside a meter `height_px` tall: tried in order of importance, a value is
/// kept when its label is at least `min_gap_px` from every kept one, so a short meter shows only
/// 0 / -12 / -24 and a tall one all of them. Returned from the top down.
pub fn scale_marks(height_px: f32, min_gap_px: f32) -> Vec<i32> {
    const CANDIDATES: [i32; 10] = [0, -12, -24, -48, -6, -36, 3, -3, -18, -9];
    const FL_CANDIDATES: [i32; 15] = [0, -12, -24, -6, -18, -36, 3, -3, -9, -15, -21, -30, -27, -33, -39];
    let law = meter_scale::current();
    let mut kept: Vec<i32> = Vec::new();

    let fl = law == meter_scale::Law::FlNormal;
    let list: &[i32] = if fl { &FL_CANDIDATES } else { &CANDIDATES };

    for &db in list {
        if db > 2 && law == meter_scale::Law::FlAlternate {
            // (FL's alternate scale ends at about +2.5 dB: no +3 mark)
            continue;
        }
        let y = scale_position(db as f32) * height_px;
        let fits = kept.iter().all(|&k| (scale_position(k as f32) * height_px - y).abs() >= min_gap_px);
        if fits {
            kept.push(db);
        }
    }

    kept.sort_by(|a, b| b.cmp(a));
    kept
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bar_rises_fast_and_falls_slowly() {
        let mut m = PeakHold::default();
        m.tick(1.0, 0.86, 45, 0.92);
        assert_eq!(m.level, 1.0);
        m.tick(0.0, 0.86, 45, 0.92);
        assert!((m.level - 0.86).abs() < 1e-6);
        for _ in 0..100 {
            m.tick(0.0, 0.86, 45, 0.92);
        }
        assert_eq!(m.level, 0.0);
    }

    #[test]
    fn peak_hold_stays_then_falls() {
        let mut m = PeakHold::default();
        m.tick(0.8, 0.86, 3, 0.92);
        assert_eq!(m.peak, 0.8);
        assert_eq!(m.hold_left, 3);
        m.tick(0.0, 0.86, 3, 0.92);
        m.tick(0.0, 0.86, 3, 0.92);
        m.tick(0.0, 0.86, 3, 0.92);
        assert_eq!(m.hold_left, 0);
        let before = m.peak;
        m.tick(0.0, 0.86, 3, 0.92);
        assert!(m.peak < before);
    }

    #[test]
    fn clip_latches_until_reset() {
        let mut m = PeakHold::default();
        m.tick(1.2, 0.86, 45, 0.92);
        assert!(m.clipped);
        m.tick(0.1, 0.86, 45, 0.92);
        assert!(m.clipped);
        m.reset_clip();
        assert!(!m.clipped);
    }

    #[test]
    fn advance_and_tick_agree_at_thirty_hertz() {
        let mut a = PeakHold::default();
        let mut b = PeakHold::default();
        let tick_ms = 1000.0 / 30.0;
        for x in [1.0f32, 0.5, 0.0, 0.0, 0.2, 0.0] {
            a.tick(x, 0.86, 45, 0.92);
            b.advance(x, tick_ms, 0.86, 45, 0.92);
            assert!((a.level - b.level).abs() < 1e-5);
            assert!((a.peak - b.peak).abs() < 1e-5);
            assert!((a.hold_left - b.hold_left).abs() <= 1);
        }
    }

    #[test]
    fn fl_hold_falls_after_the_hold_time() {
        assert_eq!(fl_peak_fall_db(0.0), 0.0);
        assert_eq!(fl_peak_fall_db(FL_PEAK_HOLD_MS), 0.0);
        assert!((fl_peak_fall_db(FL_PEAK_HOLD_MS + 1000.0) - FL_PEAK_FALL_ACCEL).abs() < 1e-9);
        let mut m = PeakHold::default();
        m.advance_fl(0.9, 1000.0 / 30.0, 0.86);
        assert_eq!(m.held_gain, 0.9);
        assert_eq!(m.held_ms, 0.0);
        m.advance_fl(0.0, 100.0, 0.86);
        assert!(m.held_ms > 0.0);
        assert!(m.peak > 0.0);
    }

    #[test]
    fn dirty_rows_track_the_bar() {
        let mut before = PeakHold::default();
        before.level = 0.5;
        let mut after = before;
        after.level = 0.25;
        let pos = |v: f32| v;
        let rows = dirty_rows(&before, &after, 100, pos);
        assert!(!rows.empty());
        assert_eq!(rows.top, 50);
        assert_eq!(rows.bottom, 75);
    }

    #[test]
    fn dirty_rows_clip_latch_is_the_top_four() {
        let before = PeakHold::default();
        let mut after = before;
        after.clipped = true;
        let rows = dirty_rows(&before, &after, 100, |v| v);
        assert_eq!(rows, DirtyRows { top: 0, bottom: 4 });
    }

    #[test]
    fn scale_marks_fit_the_height() {
        crate::layout_style::set_current(crate::layout_style::Style::Pattern);
        crate::meter_scale::set_alternate(false);
        let tall = scale_marks(400.0, 12.0);
        let short = scale_marks(40.0, 12.0);
        assert!(tall.contains(&0));
        assert!(tall.windows(2).all(|w| w[0] > w[1]));
        assert!(tall.len() >= short.len());
        assert!(short.contains(&0));
        crate::layout_style::set_current(crate::layout_style::Style::Simple);
        let straight = scale_marks(400.0, 12.0);
        assert!(straight.contains(&-48));
        crate::layout_style::set_current(crate::layout_style::Style::Pattern);
    }
}
