//! Port of `src/core/TrackInserts.h`: the compact insert-effect list in a linked Playlist track's header - its rows,
//! scrolling, hit testing, drop position and next free slot. No JUCE.

use lynx_core::song::{EffectSlot, MAX_EFFECT_SLOTS};

/// `Song.h`'s slot count as the C++ `int`.
pub const MAX_SLOTS: i32 = MAX_EFFECT_SLOTS as i32;

pub const ROW_HEIGHT: i32 = 13;
/// The "add" row's item.
pub const ADD_ROW: i32 = -2;
/// A row's on/off dot at its left.
pub const LED_WIDTH: i32 = 11;
/// The insert's effects switch at the right end of the "add" row.
pub const FX_SWITCH_WIDTH: i32 = 28;

/// One row per effect, plus "add" while a slot is free.
pub fn item_count(effects: i32) -> i32 {
    effects + if effects < MAX_SLOTS { 1 } else { 0 }
}

/// How many rows fit in a column `height` px tall (0: the list isn't drawn).
pub fn rows_that_fit(height: i32) -> i32 {
    if height >= ROW_HEIGHT { height / ROW_HEIGHT } else { 0 }
}

/// The first row shown, kept so that the last rows fill the column.
pub fn clamp_first(first: i32, effects: i32, rows: i32) -> i32 {
    first.clamp(0, (item_count(effects) - rows).max(0))
}

/// The item at `y` px from the column's top: an effect index, [`ADD_ROW`], or -1.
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
    } else if item == effects && effects < MAX_SLOTS {
        ADD_ROW
    } else {
        -1
    }
}

/// Where an effect dragged at `y` goes: the effect position it lands before (0..effects).
pub fn drop_position(effects: i32, first: i32, rows: i32, y: i32) -> i32 {
    let top = clamp_first(first, effects, rows);
    let at = top + (y.max(0) + ROW_HEIGHT / 2) / ROW_HEIGHT;
    at.clamp(0, effects)
}

/// The rows of the effects, in chain order: each effect's own row, kept increasing and squeezed below the last slot.
pub fn effect_rows(effects: &[EffectSlot]) -> Vec<i32> {
    let n = effects.len();
    let mut rows = vec![0; n];
    let mut previous = -1;
    for i in 0..n {
        let wanted = effects[i].row;
        previous = if wanted > previous { wanted } else { previous + 1 };
        rows[i] = previous;
    }
    for i in (0..n).rev() {
        rows[i] = rows[i].min(if i == n - 1 { MAX_SLOTS - 1 } else { rows[i + 1] - 1 });
    }
    rows
}

/// The effect in `row`, or -1.
pub fn effect_at_row(effects: &[EffectSlot], row: i32) -> i32 {
    effect_rows(effects).iter().position(|r| *r == row).map(|i| i as i32).unwrap_or(-1)
}

/// The slot a new effect added from the list goes into: the first free slot after the last effect, else the first free.
pub fn next_free_row(effects: &[EffectSlot]) -> i32 {
    let rows = effect_rows(effects);
    let from = rows.last().map(|r| r + 1).unwrap_or(0);
    for r in from..MAX_SLOTS {
        if effect_at_row(effects, r) < 0 {
            return r;
        }
    }
    for r in 0..MAX_SLOTS {
        if effect_at_row(effects, r) < 0 {
            return r;
        }
    }
    0
}

#[cfg(test)]
mod tests {
    use super::*;

    // tests/Issues190htTests.inc: iss190ht_track_inserts_list_layout
    #[test]
    fn rows_and_items() {
        assert_eq!(ROW_HEIGHT, 13);
        // rows: one per effect, then "add" while a slot is free
        assert_eq!(item_count(0), 1);
        assert_eq!(item_count(3), 4);
        assert_eq!(item_count(MAX_SLOTS), MAX_SLOTS);
        assert_eq!(rows_that_fit(12), 0);
        assert_eq!(rows_that_fit(13), 1);
        assert_eq!(rows_that_fit(43), 3);
        assert_eq!(rows_that_fit(40), 3);
        // 3 effects in 3 rows: the list scrolls by one (the "add" row is the 4th); never a blank tail
        assert_eq!(clamp_first(5, 3, 3), 1);
        assert_eq!(clamp_first(-2, 3, 3), 0);
        assert_eq!(clamp_first(1, 1, 3), 0);
        assert_eq!(clamp_first(-2, 10, 3), 0);
        assert_eq!(clamp_first(99, 10, 3), 8); // the last rows fill the column
        assert_eq!(item_at(3, 0, 3, 0), 0);
        assert_eq!(item_at(3, 0, 3, 14), 1);
        assert_eq!(item_at(3, 0, 3, 38), 2);
        assert_eq!(item_at(3, 1, 3, 38), ADD_ROW);
        assert_eq!(item_at(3, 0, 3, 39), -1);
        assert_eq!(item_at(3, 0, 3, -1), -1);
        assert_eq!(item_at(MAX_SLOTS, 9, 1, 0), 9);
        assert_eq!(item_at(0, 0, 2, 13), -1);
        assert_eq!(item_at(5, 0, 3, -1), -1);
        assert_eq!(item_at(5, 0, 0, 5), -1);
        assert_eq!(item_at(5, 0, 3, 0), 0);
        assert_eq!(item_at(5, 0, 3, 13), 1);
        assert_eq!(item_at(5, 0, 3, 13 * 3), -1); // below the rows
        assert_eq!(item_at(5, 3, 3, 13 * 2), ADD_ROW); // scrolled to the end: the add row
        assert_eq!(item_at(MAX_SLOTS, 0, 3, 13 * 3), -1); // no add row when full
        // a drop goes before the row whose upper half it is on
        assert_eq!(drop_position(3, 0, 4, 2), 0);
        assert_eq!(drop_position(3, 0, 4, 8), 1);
        assert_eq!(drop_position(3, 0, 4, 200), 3);
        assert_eq!(drop_position(3, 1, 3, 2), 1);
        assert_eq!(drop_position(5, 0, 3, 0), 0);
        assert_eq!(drop_position(5, 0, 3, 13 * 2 + 1), 2); // past the middle of row 2
        assert_eq!(drop_position(5, 0, 3, 999), 5); // never past the last effect
    }

    #[test]
    fn effect_rows_are_ordered_and_compact() {
        let mut a = EffectSlot::default();
        let mut b = EffectSlot::default();
        a.row = 4;
        b.row = 2; // out of order: it goes after a
        assert_eq!(effect_rows(&[a.clone(), b.clone()]), vec![4, 5]);
        assert_eq!(effect_at_row(&[a.clone(), b.clone()], 4), 0);
        assert_eq!(effect_at_row(&[a.clone(), b.clone()], 5), 1);
        assert_eq!(effect_at_row(&[a.clone(), b.clone()], 2), -1);
        // empty slots before the effects are kept
        let c = EffectSlot { row: 0, ..Default::default() };
        assert_eq!(effect_rows(&[c]), vec![0]);
        // never past the last slot
        let mut last = EffectSlot::default();
        last.row = 10_000;
        let rows = effect_rows(&[last]);
        assert_eq!(rows, vec![MAX_SLOTS - 1]);
    }

    #[test]
    fn the_next_free_slot() {
        // no effects: slot 0
        assert_eq!(next_free_row(&[]), 0);
        // after the last effect
        let a = EffectSlot { row: 3, ..Default::default() };
        assert_eq!(next_free_row(&[a]), 4);
        // a new effect: after the last one, else the first free slot
        let a = EffectSlot { row: 0, ..Default::default() };
        let b = EffectSlot { row: 4, ..Default::default() };
        assert_eq!(next_free_row(&[a.clone(), b.clone()]), 5);
        let b = EffectSlot { row: MAX_SLOTS - 1, ..Default::default() };
        assert_eq!(next_free_row(&[a, b]), 1);
        // a gap before the last effect: the first free after it is taken, else the first free anywhere
        let a = EffectSlot { row: 1, ..Default::default() };
        let b = EffectSlot { row: 5, ..Default::default() };
        assert_eq!(next_free_row(&[a.clone(), b.clone()]), 6);
        let full: Vec<EffectSlot> = (0..MAX_SLOTS as usize).map(|i| EffectSlot { row: i as i32, ..Default::default() }).collect();
        assert_eq!(next_free_row(&full), 0);
    }
}
