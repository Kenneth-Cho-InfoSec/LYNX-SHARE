//! Port of `src/core/StripInserts.h`: the Mixer strips' insert-effect list (the same rows as the Playlist headers').
//! No JUCE; the Mixer's painting is the host.

use crate::mixer_layout::Layout;
use crate::track_inserts::{self, ADD_ROW, MAX_SLOTS};

/// A LYNX extra, off by default.
pub const DEFAULT_ON: bool = false;

/// The Compact layouts (20-22 px strips) have no room for effect names.
pub fn shown_in(layout: Layout) -> bool {
    !layout.is_compact()
}

/// How many rows a Mixer `height` px tall shows: 3 on a short Mixer, up to 6 on a tall one.
pub fn rows_for(height: i32) -> i32 {
    ((height - 240) / 70).clamp(3, 6)
}

/// The list's height with its margins.
pub fn height(rows: i32) -> i32 {
    rows * track_inserts::ROW_HEIGHT + 4
}

/// A list's row metrics: the LYNX view's (13 px, a dot, "+ Add") or FL's Extra-large one.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Geometry {
    pub row_height: i32,
    pub add_row: bool,
    pub dots: bool,
}

pub const LYNX_VIEW: Geometry = Geometry { row_height: track_inserts::ROW_HEIGHT, add_row: true, dots: true };
pub const FL_EXTRA_LARGE: Geometry = Geometry { row_height: 23, add_row: false, dots: false };

/// FL's list shows in Extra large unless the LYNX view is on.
pub fn fl_list_shown(layout: Layout, lynx_view_on: bool) -> bool {
    layout == Layout::ExtraLarge && !lynx_view_on
}

pub fn height_of(g: Geometry, rows: i32) -> i32 {
    rows * g.row_height + 4
}

pub fn item_count(g: Geometry, effects: i32) -> i32 {
    effects + if g.add_row && effects < MAX_SLOTS { 1 } else { 0 }
}

pub fn rows_that_fit(g: Geometry, height: i32) -> i32 {
    if height >= g.row_height { height / g.row_height } else { 0 }
}

pub fn clamp_first(g: Geometry, first: i32, effects: i32, rows: i32) -> i32 {
    first.clamp(0, (item_count(g, effects) - rows).max(0))
}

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
    } else if item == effects && g.add_row && effects < MAX_SLOTS {
        ADD_ROW
    } else {
        -1
    }
}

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
    fn rackmix190io_strip_inserts() {
        assert!(!DEFAULT_ON);
        assert!(shown_in(Layout::Wide) && shown_in(Layout::ExtraLarge));
        assert!(!shown_in(Layout::Compact) && !shown_in(Layout::CompactAlt));
        // the list's height: rows that fit the strip, between 3 and 6, plus its margins
        assert_eq!(rows_for(300), 3);
        assert_eq!(rows_for(2000), 6);
        assert_eq!(height(rows_for(900)), rows_for(900) * track_inserts::ROW_HEIGHT + 4);
        assert_eq!(rows_for(0), 3);
        assert_eq!(rows_for(400), 3);
        assert_eq!(rows_for(600), 5);
        assert_eq!(rows_for(9999), 6);
        assert_eq!(height(3), 3 * 13 + 4);
        // hits as the track header list's: effects, then "add" while a slot is free
        assert_eq!(track_inserts::item_at(2, 0, 4, 0), 0);
        assert_eq!(track_inserts::item_at(2, 0, 4, 2 * track_inserts::ROW_HEIGHT), ADD_ROW);
        assert_eq!(height_of(LYNX_VIEW, 2), 30);
        assert_eq!(height_of(FL_EXTRA_LARGE, 2), 50);
        assert!(fl_list_shown(Layout::ExtraLarge, false));
        assert!(!fl_list_shown(Layout::ExtraLarge, true));
        assert!(!fl_list_shown(Layout::Wide, false) && !fl_list_shown(Layout::Compact, false));
        assert_eq!(item_count(LYNX_VIEW, 2), 3);
        assert_eq!(item_count(FL_EXTRA_LARGE, 2), 2);
        assert_eq!(item_count(LYNX_VIEW, MAX_SLOTS), MAX_SLOTS);
        assert_eq!(rows_that_fit(FL_EXTRA_LARGE, 22), 0);
        assert_eq!(rows_that_fit(FL_EXTRA_LARGE, 46), 2);
        assert_eq!(clamp_first(LYNX_VIEW, -1, 5, 3), 0);
        assert_eq!(clamp_first(LYNX_VIEW, 99, 5, 3), 3);
        assert_eq!(item_at(LYNX_VIEW, 5, 3, 3, 0), 3);
        assert_eq!(item_at(LYNX_VIEW, 5, 3, 3, 26), ADD_ROW);
        assert_eq!(item_at(LYNX_VIEW, 2, 0, 3, 2 * 13), ADD_ROW);
        assert_eq!(item_at(FL_EXTRA_LARGE, 2, 0, 3, 2 * 23), -1); // no add row
        assert_eq!(drop_position(LYNX_VIEW, 5, 3, 3, 0), 3);
        assert_eq!(drop_position(LYNX_VIEW, 5, 0, 3, 999), 5);
    }
}
