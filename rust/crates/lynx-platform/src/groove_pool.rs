//! The Groove Pool's layout and editing model: its title / header / rows, the value columns on the right, the row
//! under a point, the scroll clamp, a drag's one-percent-per-two-pixels law, and the clamped values a column writes.
//! Port of the JUCE-free logic of `src/ui/GroovePoolComponent.cpp`; painting, menus and file choice are host glue.
//! The groove model is `lynx_core::song::groove`.

use crate::window_places::Rect;
use lynx_core::song::groove;
use lynx_core::song::Song;

pub const TITLE_HEIGHT: i32 = 24;
pub const HEAD_HEIGHT: i32 = 18;
pub const ROW_HEIGHT: i32 = 20;
pub const BASE_WIDTH: i32 = 52;
pub const VALUE_WIDTH: i32 = 64;
pub const AMOUNT_WIDTH: i32 = 56;

/// The pool's folders, as the add menu shows them.
pub const FOLDER_NAMES: [&str; 5] = ["Swing", "Classic swing", "Feel", "Accent", "Utility"];

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Column {
    None,
    Name,
    Base,
    Quantize,
    Timing,
    Random,
    Velocity,
    Amount,
}

/// The view's geometry.
#[derive(Clone, Copy, Debug, Default)]
pub struct Layout {
    pub width: i32,
    pub height: i32,
    pub scroll_y: i32,
}

impl Layout {
    pub fn amount_box(&self) -> Rect {
        Rect::new(self.width - AMOUNT_WIDTH - 6, 3, AMOUNT_WIDTH, TITLE_HEIGHT - 6)
    }

    pub fn row_rect(&self, i: i32) -> Rect {
        Rect::new(0, TITLE_HEIGHT + HEAD_HEIGHT + i * ROW_HEIGHT - self.scroll_y, self.width, ROW_HEIGHT)
    }

    pub fn row_at(&self, p: (i32, i32)) -> i32 {
        if p.1 < TITLE_HEIGHT + HEAD_HEIGHT {
            return -1;
        }
        (p.1 - TITLE_HEIGHT - HEAD_HEIGHT + self.scroll_y) / ROW_HEIGHT
    }

    pub fn clamp_scroll(&mut self, rows: i32) {
        let max = (rows * ROW_HEIGHT - (self.height - TITLE_HEIGHT - HEAD_HEIGHT)).max(0);
        self.scroll_y = self.scroll_y.clamp(0, max);
    }

    /// The value columns sit on the right, the name takes the rest.
    pub fn column_rect(&self, col: Column, row: Rect) -> Rect {
        let right = self.width - 6;
        let values = right - 4 * VALUE_WIDTH;
        match col {
            Column::Name => Rect::new(row.x, row.y, (values - BASE_WIDTH).max(60) - row.x, row.h),
            Column::Base => Rect::new(values - BASE_WIDTH, row.y, BASE_WIDTH, row.h),
            Column::Quantize => Rect::new(values, row.y, VALUE_WIDTH, row.h),
            Column::Timing => Rect::new(values + VALUE_WIDTH, row.y, VALUE_WIDTH, row.h),
            Column::Random => Rect::new(values + 2 * VALUE_WIDTH, row.y, VALUE_WIDTH, row.h),
            Column::Velocity => Rect::new(values + 3 * VALUE_WIDTH, row.y, VALUE_WIDTH, row.h),
            _ => Rect::default(),
        }
    }

    pub fn column_at(&self, x: i32) -> Column {
        let row = Rect::new(0, 0, self.width, 1);
        for col in [Column::Name, Column::Base, Column::Quantize, Column::Timing, Column::Random, Column::Velocity] {
            let r = self.column_rect(col, row);
            if x >= r.x && x < r.x + r.w {
                return col;
            }
        }
        Column::None
    }
}

/// The height of the pool section for at most `max_rows` rows.
pub fn groove_pool_height(rows: i32, max_rows: i32) -> i32 {
    let rows = rows.clamp(1, max_rows.max(1));
    TITLE_HEIGHT + HEAD_HEIGHT + rows * ROW_HEIGHT + 2
}

/// A drag's value: one percent per two pixels, up is more.
pub fn drag_value(drag_start: f32, distance_from_start_y: i32) -> f32 {
    drag_start + ((distance_from_start_y as f32) * -0.5).round() / 100.0
}

/// Writes a column's value into the pool (row -1: the pool's amount), clamped as the column allows.
/// Returns whether anything changed.
pub fn set_value(song: &mut Song, col: Column, row: i32, value: f32) -> bool {
    if col == Column::Amount {
        let v = value.clamp(0.0, groove::MAX_AMOUNT);
        let changed = song.grooves.amount != v;
        song.grooves.amount = v;
        return changed;
    }
    let id = if row >= 0 && (row as usize) < song.grooves.grooves.len() { song.grooves.grooves[row as usize].id } else { 0 };
    let Some(g) = groove::find(&song.grooves, id) else {
        return false;
    };
    let before = (g.quantize, g.timing, g.random, g.velocity);
    let g = groove::find_mut(&mut song.grooves, id).unwrap();
    match col {
        Column::Quantize => g.quantize = value.clamp(0.0, 1.0),
        Column::Timing => g.timing = value.clamp(0.0, 1.0),
        Column::Random => g.random = value.clamp(0.0, 1.0),
        Column::Velocity => g.velocity = value.clamp(-1.0, 1.0),
        _ => {}
    }
    before != (g.quantize, g.timing, g.random, g.velocity)
}

/// A double click on a column: the value a new groove has (None: the column has no default, e.g. the name).
pub fn double_click_value(col: Column) -> Option<f32> {
    match col {
        Column::Timing => Some(1.0),
        Column::Quantize | Column::Random | Column::Velocity => Some(0.0),
        _ => None,
    }
}

/// A groove's name for the pool row (an unnamed one is empty, as the editor shows it).
pub fn row_name(song: &Song, row: i32) -> &str {
    if row >= 0 && (row as usize) < song.grooves.grooves.len() {
        &song.grooves.grooves[row as usize].name
    } else {
        ""
    }
}

/// The pool's selection after a row click (0: nothing).
pub fn selection_after_click(song: &Song, row: i32) -> u32 {
    if row >= 0 && (row as usize) < song.grooves.grooves.len() {
        song.grooves.grooves[row as usize].id
    } else {
        0
    }
}

/// The selection after a groove was removed (0 when it was the selected one).
pub fn selection_after_remove(selected: u32, removed: u32) -> u32 {
    if selected == removed { 0 } else { selected }
}

#[cfg(test)]
mod tests {
    use super::*;
    use lynx_core::song::project::Groove;

    fn song() -> Song {
        let mut s = Song::default();
        s.grooves.grooves.push(Groove { id: 1, name: "Swing 16".into(), ..Groove::default() });
        s.grooves.grooves.push(Groove { id: 2, name: "Shuffle".into(), ..Groove::default() });
        s
    }

    #[test]
    fn rows_and_columns() {
        let l = Layout { width: 470, height: 300, scroll_y: 0 };
        assert_eq!(l.row_rect(0), Rect::new(0, 42, 470, 20));
        assert_eq!(l.row_at((10, 41)), -1);
        assert_eq!(l.row_at((10, 42)), 0);
        assert_eq!(l.row_at((10, 62)), 1);
        let scrolled = Layout { scroll_y: 20, ..l };
        assert_eq!(scrolled.row_at((10, 42)), 1);
        assert_eq!(l.amount_box(), Rect::new(470 - 62, 3, 56, 18));
        // the name takes the left, the four value columns the right
        let row = Rect::new(0, 0, 470, 20);
        let name = l.column_rect(Column::Name, row);
        assert_eq!(name.x, 0);
        assert_eq!(name.w, 470 - 6 - 4 * VALUE_WIDTH - BASE_WIDTH);
        assert_eq!(l.column_rect(Column::Base, row).x, 470 - 6 - 4 * VALUE_WIDTH - BASE_WIDTH);
        assert_eq!(l.column_rect(Column::Velocity, row).x, 470 - 6 - VALUE_WIDTH);
        assert_eq!(l.column_at(name.x + 1), Column::Name);
        assert_eq!(l.column_at(469), Column::None);
        assert_eq!(l.column_at(l.column_rect(Column::Timing, row).x), Column::Timing);
    }

    #[test]
    fn the_scroll_stays_in_its_rows() {
        let mut l = Layout { width: 470, height: 100, scroll_y: 0 };
        l.clamp_scroll(20); // 20 rows = 400 px, 100 - 42 visible
        assert_eq!(l.scroll_y, 0);
        l.scroll_y = 1000;
        l.clamp_scroll(20);
        assert_eq!(l.scroll_y, 400 - (100 - 42));
        l.clamp_scroll(0);
        assert_eq!(l.scroll_y, 0);
    }

    #[test]
    fn a_drag_moves_one_percent_per_two_pixels() {
        assert_eq!(drag_value(0.5, 0), 0.5);
        assert_eq!(drag_value(0.5, -1), 0.51); // up
        assert_eq!(drag_value(0.5, -2), 0.51);
        assert_eq!(drag_value(0.5, 1), 0.49);
        assert_eq!(drag_value(0.5, -101), 1.01); // half rounds away from zero
    }

    #[test]
    fn values_are_written_clamped() {
        let mut s = song();
        assert!(set_value(&mut s, Column::Quantize, 0, 2.0));
        assert_eq!(s.grooves.grooves[0].quantize, 1.0);
        assert!(!set_value(&mut s, Column::Quantize, 0, 1.0)); // no change
        set_value(&mut s, Column::Timing, 1, 0.25);
        assert_eq!(s.grooves.grooves[1].timing, 0.25);
        set_value(&mut s, Column::Velocity, 0, -5.0);
        assert_eq!(s.grooves.grooves[0].velocity, -1.0);
        set_value(&mut s, Column::Amount, -1, 9.0);
        assert_eq!(s.grooves.amount, groove::MAX_AMOUNT);
        assert!(!set_value(&mut s, Column::Quantize, 99, 0.5));
    }

    #[test]
    fn double_clicks_and_selection() {
        assert_eq!(double_click_value(Column::Timing), Some(1.0));
        assert_eq!(double_click_value(Column::Random), Some(0.0));
        assert_eq!(double_click_value(Column::Name), None);
        let s = song();
        assert_eq!(selection_after_click(&s, 1), 2);
        assert_eq!(selection_after_click(&s, 9), 0);
        assert_eq!(selection_after_remove(2, 2), 0);
        assert_eq!(selection_after_remove(2, 1), 2);
        assert_eq!(row_name(&s, 0), "Swing 16");
        assert_eq!(row_name(&s, 9), "");
    }

    #[test]
    fn the_height_follows_the_rows() {
        assert_eq!(groove_pool_height(3, 10), TITLE_HEIGHT + HEAD_HEIGHT + 3 * ROW_HEIGHT + 2);
        assert_eq!(groove_pool_height(0, 10), TITLE_HEIGHT + HEAD_HEIGHT + ROW_HEIGHT + 2);
        assert_eq!(groove_pool_height(50, 10), TITLE_HEIGHT + HEAD_HEIGHT + 10 * ROW_HEIGHT + 2);
    }
}
