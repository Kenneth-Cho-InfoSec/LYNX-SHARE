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
}
