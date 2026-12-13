//! The editor's snap steps. Port of the grid helpers of `src/core/NoteEdit.cpp` (`snapDown`, `snapRound`,
//! `snapNearest`, `screenStep`, `paintStride`) and the Snap box's choices.

use lynx_core::song::meter::{PPQ, TICKS_PER_STEP};

/// The toolbar Snap box's choices (core/GridSnap.h's kinds, as the Piano roll resolves them).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum GridKind {
    None,
    Ticks,
    Bar,
    #[default]
    Screen,
    Nearest,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct GridSetting {
    pub kind: GridKind,
    pub ticks: i64,
}

impl Default for GridSetting {
    fn default() -> Self {
        Self { kind: GridKind::Screen, ticks: TICKS_PER_STEP }
    }
}

impl GridSetting {
    pub fn ticks(ticks: i64) -> Self {
        Self { kind: GridKind::Ticks, ticks: ticks.max(1) }
    }

    /// The grid step this setting means at `pixels_per_tick` (NoteEdit's `screenStep` for Screen / Nearest).
    pub fn step(self, pixels_per_tick: f64, bar: i64) -> i64 {
        match self.kind {
            GridKind::None => 1,
            GridKind::Ticks => self.ticks.max(1),
            GridKind::Bar => bar.max(1),
            GridKind::Screen | GridKind::Nearest => screen_step(pixels_per_tick, bar, 16.0),
        }
    }
}

/// The multiple of `step` at or before `tick` (step <= 1: whole ticks).
pub fn snap_down(tick: f64, step: i64) -> i64 {
    if step <= 1 {
        return tick.floor() as i64;
    }
    (tick / step as f64).floor() as i64 * step
}

/// The multiple of `step` nearest to `tick`, a tie going to the later one.
pub fn snap_round(tick: f64, step: i64) -> i64 {
    if step <= 1 {
        return (tick + 0.5).floor() as i64;
    }
    (tick / step as f64 + 0.5).floor() as i64 * step
}

/// The candidate closest to `tick` within `max_distance`, else `snap_down(tick, fallback_step)`.
pub fn snap_nearest(tick: f64, candidates: &[i64], max_distance: f64, fallback_step: i64) -> i64 {
    let mut best = -1.0;
    let mut best_tick = 0;
    for &c in candidates {
        let d = (c as f64 - tick).abs();
        if d <= max_distance && (best < 0.0 || d < best) {
            best = d;
            best_tick = c;
        }
    }
    if best >= 0.0 {
        best_tick
    } else {
        snap_down(tick, fallback_step)
    }
}

/// The finest of the usual grid steps whose width on screen is at least `min_pixels` ("Screen" grid).
pub fn screen_step(pixels_per_tick: f64, bar: i64, min_pixels: f64) -> i64 {
    for step in [TICKS_PER_STEP / 4, TICKS_PER_STEP / 2, TICKS_PER_STEP, PPQ as i64] {
        if step as f64 * pixels_per_tick >= min_pixels && step < bar {
            return step;
        }
    }
    let mut step = bar.max(1);
    while (step as f64) * pixels_per_tick < min_pixels && step < bar * 1024 {
        step *= 2;
    }
    step
}

/// How far apart a paint brush puts its copies: the length rounded up to whole grid steps.
pub fn paint_stride(length: i64, grid: i64) -> i64 {
    let length = length.max(1);
    if grid <= 1 {
        length
    } else {
        (length + grid - 1) / grid * grid
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn snapping() {
        assert_eq!(snap_down(100.7, 40), 80);
        assert_eq!(snap_down(100.7, 1), 100);
        assert_eq!(snap_round(100.0, 40), 120); // a tie goes later
        assert_eq!(snap_round(79.9, 40), 80);
        assert_eq!(snap_nearest(101.0, &[100, 140], 10.0, 40), 100);
        assert_eq!(snap_nearest(101.0, &[100, 140], 0.5, 40), 80);
    }

    #[test]
    fn screen_step_follows_the_zoom() {
        let bar = 4 * PPQ as i64;
        assert_eq!(screen_step(0.01, bar, 16.0), bar); // very far out: whole bars
        assert_eq!(screen_step(0.05, bar, 16.0), PPQ as i64); // a beat is 48 px
        assert_eq!(screen_step(1.0, bar, 16.0), TICKS_PER_STEP / 4); // close: the finest step
        assert_eq!(paint_stride(100, 40), 120);
        assert_eq!(paint_stride(100, 1), 100);
    }

    #[test]
    fn grid_setting() {
        let bar = 4 * PPQ as i64;
        assert_eq!(GridSetting::ticks(240).step(0.1, bar), 240);
        assert_eq!(GridSetting { kind: GridKind::Bar, ticks: 0 }.step(0.1, bar), bar);
        assert_eq!(GridSetting { kind: GridKind::None, ticks: 0 }.step(0.1, bar), 1);
    }
}
