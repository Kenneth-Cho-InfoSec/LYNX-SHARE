//! Port of `src/core/TrackInserts.h`: a linked Playlist track header's compact insert-effects list.
//!
//! The list shows the insert's effects in chain order (the Mixer's slots top to bottom, empty slots
//! left out), then an "add" row while the insert has a free slot. A row is `ROW_HEIGHT` px; when there
//! are more rows than fit, the list scrolls (the wheel), one row at a time.

use lynx_core::cowvector::CowVector;
use lynx_core::song::mixerops;
use lynx_core::song::{EffectSlot, MAX_EFFECT_SLOTS};

pub const ROW_HEIGHT: i32 = 13;
pub const ADD_ROW: i32 = -2; // the "add" row's item
pub const LED_WIDTH: i32 = 11; // a row's on/off dot at its left
/// The insert's effects switch (the Mixer panel's "FX") at the right end of the "add" row.
pub const FX_SWITCH_WIDTH: i32 = 28;

/// How many rows the list has for an insert with `effects` effects: one per effect, plus "add" while a slot is free.
pub fn item_count(effects: i32) -> i32 {
    effects + if effects < MAX_EFFECT_SLOTS as i32 { 1 } else { 0 }
}

/// How many rows fit in a column `height` px tall (0: the list isn't drawn).
pub fn rows_that_fit(height: i32) -> i32 {
    if height >= ROW_HEIGHT { height / ROW_HEIGHT } else { 0 }
}

/// The first row shown, kept so that the last rows fill the column (never a blank tail while rows are hidden above).
pub fn clamp_first(first: i32, effects: i32, rows: i32) -> i32 {
    first.clamp(0, (item_count(effects) - rows).max(0))
}

/// The item at `y` px from the column's top: an effect index, `ADD_ROW`, or -1 (below the list).
pub fn item_at(effects: i32, first: i32, rows: i32, y: i32) -> i32 {
    if y < 0 || rows <= 0 {
        return -1;
    }
    let row = y / ROW_HEIGHT;
    if row >= rows {
        return -1;
    }
    let item = clamp_first(first, effects, rows) + row;
    if item < effects {
        item
    } else if item == effects && effects < MAX_EFFECT_SLOTS as i32 {
        ADD_ROW
    } else {
        -1
    }
}

/// Where an effect dragged (or dropped) at `y` goes: the effect position it lands before (0 .. effects), by the
/// nearer edge of the row under it.
pub fn drop_position(effects: i32, first: i32, rows: i32, y: i32) -> i32 {
    let top = clamp_first(first, effects, rows);
    let at = top + (y.max(0) + ROW_HEIGHT / 2) / ROW_HEIGHT;
    at.clamp(0, effects)
}

/// The Mixer slot a new effect added from the list goes into: the first free slot after the last effect, else the
/// first free one (as the Device View's "+").
pub fn next_free_row(effects: &CowVector<EffectSlot>) -> i32 {
    let rows = mixerops::effect_rows(effects);
    let start = rows.last().map_or(0, |r| r + 1);
    for r in start..MAX_EFFECT_SLOTS as i32 {
        if mixerops::effect_at_row(effects, r) < 0 {
            return r;
        }
    }
    for r in 0..MAX_EFFECT_SLOTS as i32 {
        if mixerops::effect_at_row(effects, r) < 0 {
            return r;
        }
    }
    0
}

#[cfg(test)]
mod tests {
    use super::*;

    // tests/Issues190htTests.inc
    #[test]
    fn iss190ht_track_inserts_list_layout() {
        // rows: one per effect, then "add" while a slot is free
        assert!(item_count(0) == 1 && item_count(3) == 4 && item_count(MAX_EFFECT_SLOTS as i32) == MAX_EFFECT_SLOTS as i32);
        assert!(rows_that_fit(12) == 0 && rows_that_fit(13) == 1 && rows_that_fit(43) == 3);
        // 3 effects in 3 rows: the list scrolls by one (the "add" row is the 4th); never a blank tail
        assert!(clamp_first(5, 3, 3) == 1 && clamp_first(-2, 3, 3) == 0 && clamp_first(1, 1, 3) == 0);
        assert!(item_at(3, 0, 3, 0) == 0 && item_at(3, 0, 3, 14) == 1 && item_at(3, 0, 3, 38) == 2);
        assert!(item_at(3, 1, 3, 38) == ADD_ROW && item_at(3, 0, 3, 39) == -1 && item_at(3, 0, 3, -1) == -1);
        assert!(item_at(MAX_EFFECT_SLOTS as i32, 9, 1, 0) == 9 && item_at(0, 0, 2, 13) == -1);
        // a drop goes before the row whose upper half it is on
        assert!(drop_position(3, 0, 4, 2) == 0 && drop_position(3, 0, 4, 8) == 1 && drop_position(3, 0, 4, 200) == 3);
        assert!(drop_position(3, 1, 3, 2) == 1);
        // a new effect: after the last one, else the first free slot
        let mut fx = CowVector::from_vec(vec![EffectSlot::default(), EffectSlot::default()]);
        fx[0].row = 0;
        fx[1].row = 4;
        assert!(next_free_row(&fx) == 5);
        fx[1].row = MAX_EFFECT_SLOTS as i32 - 1;
        assert!(next_free_row(&fx) == 1);
    }

    // itemCount / rowsThatFit / clampFirst at their bounds.
    #[test]
    fn row_metrics_edges() {
        let max = MAX_EFFECT_SLOTS as i32;
        assert_eq!(item_count(24), max);
        assert_eq!(item_count(max), max); // no "add" row when full
        assert_eq!(item_count(-1), 0); // the C++ arithmetic has no guard
        assert_eq!(rows_that_fit(-13), 0);
        assert_eq!(rows_that_fit(0), 0);
        assert_eq!(rows_that_fit(12), 0);
        assert_eq!(rows_that_fit(13), 1);
        assert_eq!(rows_that_fit(26), 2);
        assert_eq!(rows_that_fit(27), 2);
        // never below 0, never past the last rows filling the column
        assert_eq!(clamp_first(-5, 0, 0), 0);
        assert_eq!(clamp_first(100, 3, 3), 1);
        assert_eq!(clamp_first(100, 3, 10), 0); // more rows than items
        assert_eq!(clamp_first(max, max, 1), max - 1);
        assert_eq!(clamp_first(1, 1, 3), 0);
    }

    // itemAt's row window / add row, dropPosition's rounding and clamping.
    #[test]
    fn item_at_and_drop_edges() {
        let max = MAX_EFFECT_SLOTS as i32;
        assert_eq!(item_at(3, 0, 3, -1), -1);
        assert_eq!(item_at(3, 0, 0, 0), -1);
        assert_eq!(item_at(3, 0, 3, 13), 1); // the exact row boundary
        assert_eq!(item_at(3, 0, 3, 26), 2);
        assert_eq!(item_at(3, 0, 3, 38), 2);
        assert_eq!(item_at(3, 0, 3, 39), -1); // past the rows
        assert_eq!(item_at(3, 99, 3, 0), 1); // `first` is clamped first
        assert_eq!(item_at(0, 0, 2, 0), ADD_ROW);
        assert_eq!(item_at(0, 0, 2, 13), -1); // only one item, so no "add" at row 1
        assert_eq!(item_at(max, 0, max, (max - 1) * ROW_HEIGHT), max - 1);
        assert_eq!(item_at(max, 0, max, max * ROW_HEIGHT), -1); // full: no add row

        assert_eq!(drop_position(3, 0, 4, -5), 0);
        assert_eq!(drop_position(3, 0, 4, 6), 0); // the upper half stays on the row
        assert_eq!(drop_position(3, 0, 4, 7), 1);
        assert_eq!(drop_position(3, 0, 4, 19), 1);
        assert_eq!(drop_position(3, 0, 4, 20), 2);
        assert_eq!(drop_position(3, 0, 4, 200), 3);
        assert_eq!(drop_position(0, 0, 4, 200), 0);
        assert_eq!(drop_position(3, 1, 3, 2), 1);
        assert_eq!(drop_position(3, 1, 3, 20), 3);
    }

    // nextFreeRow: empty, dense rows, a last slot at the end, a full insert.
    #[test]
    fn next_free_row_edges() {
        let max = MAX_EFFECT_SLOTS as usize;
        let empty: CowVector<EffectSlot> = CowVector::from_vec(Vec::new());
        assert_eq!(next_free_row(&empty), 0);

        // explicit rows out of order / overlapping are normalised by effectRows: 0 then 1
        let mut fx = CowVector::from_vec(vec![EffectSlot::default(), EffectSlot::default()]);
        fx[0].row = 0;
        fx[1].row = 0;
        assert_eq!(next_free_row(&fx), 2);

        fx[1].row = MAX_EFFECT_SLOTS as i32 - 1;
        assert_eq!(next_free_row(&fx), 1); // nothing after the last: the first free slot
        let all = CowVector::from_vec(
            (0..max).map(|r| EffectSlot { row: r as i32, ..Default::default() }).collect(),
        );
        assert_eq!(next_free_row(&all), 0); // full: the C++ fallback
    }
}
