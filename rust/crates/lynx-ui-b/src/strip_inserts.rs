//! Port of `src/core/StripInserts.h`: the Mixer view that lists each strip's insert effects, REAPER-style.
//!
//! A LYNX extra, off by default, so FL's Mixer is unchanged unless it is switched on. The list is the
//! linked track headers' one (`track_inserts`): the same rows, hit tests and edits. It sits under the
//! strip's header band.

use lynx_core::song::mixerlayout::Layout;

pub use crate::track_inserts;

pub const DEFAULT_ON: bool = false;

/// The Compact layouts (20-22 px strips) have no room for effect names: the list shows in the Wide layouts and
/// Extra large.
pub fn shown_in(layout: Layout) -> bool {
    !layout.is_compact()
}

/// How many rows the list has in a Mixer `height` px tall: 3 on a short Mixer, up to 6 on a tall one (scrolls past).
pub fn rows_for(height: i32) -> i32 {
    ((height - 240) / 70).clamp(3, 6)
}

/// The list's height with its margins (2 px above and below).
pub fn height(rows: i32) -> i32 {
    rows * track_inserts::ROW_HEIGHT + 4
}

/// A list's rows: the LYNX view's (13 px, a dot, "+ Add") or FL's Extra large list.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Geometry {
    pub row_height: i32,
    /// A "+ Add" row while a slot is free.
    pub add_row: bool,
    /// The on / off dot at a row's left.
    pub dots: bool,
}

pub const LYNX_VIEW: Geometry = Geometry { row_height: track_inserts::ROW_HEIGHT, add_row: true, dots: true };
/// FL's Extra large list: 23 px text rows, only used slots, no dot, no "add" row.
pub const FL_EXTRA_LARGE: Geometry = Geometry { row_height: 23, add_row: false, dots: false };

/// FL's list shows in Extra large unless the LYNX view (the list under the band) is on.
pub fn fl_list_shown(layout: Layout, lynx_view_on: bool) -> bool {
    layout == Layout::ExtraLarge && !lynx_view_on
}

/// The list's height with its margins (2 px above and below).
pub fn height_with(g: Geometry, rows: i32) -> i32 {
    rows * g.row_height + 4
}

/// The rows a list shows for an insert with `effects` effects (one per effect, plus "add" while a slot is free).
pub fn item_count(g: Geometry, effects: i32) -> i32 {
    effects + if g.add_row && effects < lynx_core::song::MAX_EFFECT_SLOTS as i32 { 1 } else { 0 }
}

/// How many rows fit in a column `h` px tall.
pub fn rows_that_fit(g: Geometry, h: i32) -> i32 {
    if h >= g.row_height { h / g.row_height } else { 0 }
}

/// The first row shown, kept so that the last rows fill the column.
pub fn clamp_first(g: Geometry, first: i32, effects: i32, rows: i32) -> i32 {
    first.clamp(0, (item_count(g, effects) - rows).max(0))
}

/// The item at `y` px from the column's top: an effect index, `track_inserts::ADD_ROW`, or -1 (below the list).
pub fn item_at(g: Geometry, effects: i32, first: i32, rows: i32, y: i32) -> i32 {
    if y < 0 || rows <= 0 {
        return -1;
    }
    let row = y / g.row_height;
    if row >= rows {
        return -1;
    }
    let item = clamp_first(g, first, effects, rows) + row;
    if item < effects {
        item
    } else if item == effects && g.add_row && effects < lynx_core::song::MAX_EFFECT_SLOTS as i32 {
        track_inserts::ADD_ROW
    } else {
        -1
    }
}

/// Where an effect dragged at `y` goes: the effect position it lands before (0 .. effects).
pub fn drop_position(g: Geometry, effects: i32, first: i32, rows: i32, y: i32) -> i32 {
    let top = clamp_first(g, first, effects, rows);
    let at = top + (y.max(0) + g.row_height / 2) / g.row_height;
    at.clamp(0, effects)
}

#[cfg(test)]
mod tests {
    use super::*;

    // tests/Rackmix190ioTests.inc
    #[test]
    fn rackmix190io_strip_inserts_layout() {
        assert!(!DEFAULT_ON);
        assert!(shown_in(Layout::Wide) && shown_in(Layout::ExtraLarge));
        assert!(!shown_in(Layout::Compact) && !shown_in(Layout::CompactAlt));
        // the list's height: rows that fit the strip, between 3 and 6, plus its margins
        assert!(rows_for(300) == 3 && rows_for(2000) == 6);
        assert!(height(rows_for(900)) == rows_for(900) * track_inserts::ROW_HEIGHT + 4);
        // hits as the track header list's: effects, then "add" while a slot is free
        assert!(track_inserts::item_at(2, 0, 4, 0) == 0 && track_inserts::item_at(2, 0, 4, 2 * track_inserts::ROW_HEIGHT) == track_inserts::ADD_ROW);
    }

    // tests/Livefix190jdCTests.inc
    #[test]
    fn livefix190jd_extra_large_effects_list() {
        assert!(fl_list_shown(Layout::ExtraLarge, false));
        assert!(!fl_list_shown(Layout::ExtraLarge, true)); // the LYNX view (under the band) replaces it
        assert!(!fl_list_shown(Layout::Wide, false) && !fl_list_shown(Layout::Compact, false));
        assert!(FL_EXTRA_LARGE.row_height == 23 && !FL_EXTRA_LARGE.add_row && !FL_EXTRA_LARGE.dots);
        assert!(item_count(FL_EXTRA_LARGE, 0) == 0 && item_count(FL_EXTRA_LARGE, 3) == 3); // Master with one effect: one row
        assert!(item_count(LYNX_VIEW, 3) == 4);
        assert!(rows_that_fit(FL_EXTRA_LARGE, 6 * 23) == 6);
        assert!(item_at(FL_EXTRA_LARGE, 2, 0, 6, 0) == 0 && item_at(FL_EXTRA_LARGE, 2, 0, 6, 23) == 1);
        assert!(item_at(FL_EXTRA_LARGE, 2, 0, 6, 2 * 23) == -1); // (no "add" row)
        assert!(item_at(LYNX_VIEW, 2, 0, 6, 2 * track_inserts::ROW_HEIGHT) == track_inserts::ADD_ROW);
        // more effects than rows: it scrolls, the last rows fill the column
        assert!(clamp_first(FL_EXTRA_LARGE, 9, 8, 6) == 2);
        assert!(drop_position(FL_EXTRA_LARGE, 4, 0, 6, 23 + 12) == 2);
        // the LYNX view keeps 190io's geometry
        assert!(height_with(LYNX_VIEW, 4) == height(4));
    }
}
