//! Port of `src/ui/GroovePoolComponent.cpp`: the Groove Pool's column layout, row hit testing, scroll clamp, the
//! value drag state machine, double-click defaults, the delete key, and the "add a groove" menu data. The row painting
//! is host glue over [`Paint`]; the groove model itself lives in `lynx_core::song::groove`.

use crate::render::{Paint, Rect};
use lynx_core::song::groove::{self, MAX_AMOUNT};
use lynx_core::song::project::{GrooveBase, GroovePool as Pool};

pub const TITLE_HEIGHT: i32 = 24;
pub const HEAD_HEIGHT: i32 = 18;
pub const ROW_HEIGHT: i32 = 20;
pub const BASE_WIDTH: i32 = 52;
pub const VALUE_WIDTH: i32 = 64;
pub const AMOUNT_WIDTH: i32 = 56;

/// The folders of LYNX's own grooves, as shown.
pub const FOLDER_NAMES: [&str; 5] = ["Swing", "Classic swing", "Feel", "Accent", "Utility"];

pub fn percent(v: f32) -> String {
    format!("{} %", (v * 100.0).round() as i32)
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Column {
    #[default]
    None,
    Name,
    Base,
    Quantize,
    Timing,
    Random,
    Velocity,
    Amount,
}

/// What a mouse press asks the host to do (the menus, the rename dialog).
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum MouseAction {
    None,
    Select(u32),
    BeginDrag,
    BaseMenu(u32, GrooveBase),
    RowMenu(u32),
    Rename(u32),
    /// a direct value change (a double-click default)
    Edit { column: Column, row: i32, value: f32 },
}

/// The pool's interaction state (the C++ component's fields).
#[derive(Clone, Debug)]
pub struct GroovePool {
    pub selected: u32,
    pub scroll_y: i32,
    pub dragging: Column,
    pub drag_row: i32,
    pub drag_start: f32,
    pub drag_edited: bool,
    pub width: i32,
    pub height: i32,
}

impl GroovePool {
    pub fn new(width: i32, height: i32) -> Self {
        Self {
            selected: 0,
            scroll_y: 0,
            dragging: Column::None,
            drag_row: -1,
            drag_start: 0.0,
            drag_edited: false,
            width,
            height,
        }
    }

    pub fn resize(&mut self, width: i32, height: i32) {
        self.width = width;
        self.height = height;
    }

    pub fn amount_box(&self) -> Rect {
        Rect::new(self.width - AMOUNT_WIDTH - 6, 3, AMOUNT_WIDTH, TITLE_HEIGHT - 6)
    }

    pub fn row_rect(&self, i: i32) -> Rect {
        Rect::new(0, TITLE_HEIGHT + HEAD_HEIGHT + i * ROW_HEIGHT - self.scroll_y, self.width, ROW_HEIGHT)
    }

    pub fn row_at(&self, y: i32) -> i32 {
        if y < TITLE_HEIGHT + HEAD_HEIGHT {
            return -1;
        }
        (y - TITLE_HEIGHT - HEAD_HEIGHT + self.scroll_y) / ROW_HEIGHT
    }

    pub fn clamp_scroll(&mut self, pool: &Pool) {
        let rows = pool.grooves.len() as i32;
        let visible = self.height - TITLE_HEIGHT - HEAD_HEIGHT;
        self.scroll_y = self.scroll_y.clamp(0, (rows * ROW_HEIGHT - visible).max(0));
    }

    /// The value columns sit on the right, the name takes the rest.
    pub fn column_rect(&self, col: Column, row: Rect) -> Rect {
        let right = self.width - 6;
        let values = right - 4 * VALUE_WIDTH;
        match col {
            Column::Name => Rect::new(row.x, row.y, (values - BASE_WIDTH).max(60), row.h),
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
            if x >= r.x && x < r.right() {
                return col;
            }
        }
        Column::None
    }

    pub fn begin_drag(&mut self, col: Column, row: i32, value: f32) {
        self.dragging = col;
        self.drag_row = row;
        self.drag_start = value;
        self.drag_edited = false;
    }

    /// `mouseDown`: returns what the host should do.
    pub fn mouse_down(&mut self, x: i32, y: i32, popup: bool, pool: &Pool) -> MouseAction {
        self.dragging = Column::None;
        if self.amount_box().contains(x, y) {
            if !popup {
                self.begin_drag(Column::Amount, -1, pool.amount);
                return MouseAction::BeginDrag;
            }
            return MouseAction::None;
        }
        let row = self.row_at(y);
        if row < 0 || row as usize >= pool.grooves.len() {
            return MouseAction::None;
        }
        let gr = &pool.grooves[row as usize];
        self.selected = gr.id;
        if popup {
            return MouseAction::RowMenu(gr.id);
        }
        match self.column_at(x) {
            Column::Base => MouseAction::BaseMenu(gr.id, gr.base),
            col @ (Column::Quantize | Column::Timing | Column::Random | Column::Velocity) => {
                let value = match col {
                    Column::Quantize => gr.quantize,
                    Column::Timing => gr.timing,
                    Column::Random => gr.random,
                    _ => gr.velocity,
                };
                self.begin_drag(col, row, value);
                MouseAction::BeginDrag
            }
            _ => MouseAction::Select(gr.id),
        }
    }

    /// `mouseDrag`: one percent per two pixels, up is more. Returns the value to apply.
    pub fn drag_value(&self, distance_y: i32) -> Option<f32> {
        if self.dragging == Column::None {
            return None;
        }
        Some(self.drag_start + (-distance_y as f32 / 2.0).round() / 100.0)
    }

    pub fn mouse_up(&mut self) {
        self.dragging = Column::None;
    }

    /// `mouseDoubleClick`: the value a new groove has (timing 1, the rest 0), or a rename.
    pub fn double_click(&mut self, x: i32, y: i32, pool: &Pool) -> MouseAction {
        if self.amount_box().contains(x, y) {
            self.drag_edited = false;
            return MouseAction::Edit { column: Column::Amount, row: -1, value: 1.0 };
        }
        let row = self.row_at(y);
        if row < 0 || row as usize >= pool.grooves.len() {
            return MouseAction::None;
        }
        self.drag_edited = false;
        match self.column_at(x) {
            Column::Name => MouseAction::Rename(pool.grooves[row as usize].id),
            Column::Timing => MouseAction::Edit { column: Column::Timing, row, value: 1.0 },
            col @ (Column::Quantize | Column::Random | Column::Velocity) => MouseAction::Edit { column: col, row, value: 0.0 },
            _ => MouseAction::None,
        }
    }

    pub fn wheel(&mut self, delta_y: f32, pool: &Pool) {
        self.scroll_y -= (delta_y * 120.0).round() as i32;
        self.clamp_scroll(pool);
    }

    /// The delete / backspace key: removes the selected groove. Returns whether a key was handled.
    pub fn key_delete(&mut self, song: &mut lynx_core::song::Song) -> bool {
        let id = self.selected;
        if groove::find(&song.grooves, id).is_none() {
            return false;
        }
        groove::remove(song, id);
        if self.selected == id {
            self.selected = 0;
        }
        true
    }

    /// Applies a dragged / double-clicked value. Returns whether this change made the undo step (the drag's first
    /// change does, the rest follow silently).
    pub fn set_value(&mut self, pool: &mut Pool, col: Column, row: i32, value: f32) -> bool {
        let id = if row >= 0 && (row as usize) < pool.grooves.len() { pool.grooves[row as usize].id } else { 0 };
        let undo_step = !self.drag_edited;
        if col == Column::Amount {
            pool.amount = value.clamp(0.0, MAX_AMOUNT);
        } else if let Some(gr) = groove::find_mut(pool, id) {
            match col {
                Column::Quantize => gr.quantize = value.clamp(0.0, 1.0),
                Column::Timing => gr.timing = value.clamp(0.0, 1.0),
                Column::Random => gr.random = value.clamp(0.0, 1.0),
                Column::Velocity => gr.velocity = value.clamp(-1.0, 1.0),
                _ => {}
            }
        }
        self.drag_edited = true;
        undo_step
    }

    pub fn set_base(&self, pool: &mut Pool, id: u32, base: GrooveBase) {
        if let Some(gr) = groove::find_mut(pool, id) {
            gr.base = base;
        }
    }

    pub fn remove(&mut self, song: &mut lynx_core::song::Song, id: u32) {
        if groove::find(&song.grooves, id).is_none() {
            return;
        }
        groove::remove(song, id);
        if self.selected == id {
            self.selected = 0;
        }
    }

    pub fn rename(&self, pool: &mut Pool, id: u32, name: &str) {
        if name.is_empty() {
            return;
        }
        if let Some(g) = groove::find_mut(pool, id) {
            g.name = name.into();
        }
    }

    /// The row menu's entries: Rename, and Remove (naming the clip count when the groove is in use).
    pub fn row_menu_items(&self, song: &lynx_core::song::Song, id: u32) -> Vec<String> {
        let users = groove::users(song, id);
        vec![
            "Rename...".into(),
            if users > 0 { format!("Remove (used by {users} clips)") } else { "Remove".into() },
        ]
    }

    /// `paint`: the title row, the column heads and the rows (values on the right).
    pub fn paint(&self, p: &mut impl Paint, pool: &Pool, bg2: u32, bg3: u32, bg1: u32, border: u32, text: u32, text_primary: u32, accent: u32, accent_muted: u32, text_disabled: u32) {
        p.fill_rect(Rect::new(0, 0, self.width, self.height), bg2);
        let title = Rect::new(0, 0, self.width, TITLE_HEIGHT);
        p.fill_rect(title, bg3);
        p.fill_rect(Rect::new(0, 0, self.width, 1), border);
        p.draw_text(Rect::new(8, 0, 86, TITLE_HEIGHT), "Groove Pool", text_primary, false);
        let amount = self.amount_box();
        p.draw_text(Rect::new(124, 0, (amount.x - 6 - 124).max(0), TITLE_HEIGHT), "Global Amount", text, false);
        self.paint_value(p, amount, &percent(pool.amount), self.dragging == Column::Amount, 0xff000000, border, text_primary, accent);

        let head = Rect::new(0, TITLE_HEIGHT, self.width, HEAD_HEIGHT);
        p.draw_text(Rect::new(8, head.y, (self.column_rect(Column::Name, head).w - 8).max(0), head.h), "Groove Name", text, false);
        for (col, label) in [(Column::Base, "Base"), (Column::Quantize, "Quantize"), (Column::Timing, "Timing"), (Column::Random, "Random"), (Column::Velocity, "Velocity")] {
            p.draw_text(self.column_rect(col, head), label, text, false);
        }
        p.fill_rect(Rect::new(0, head.bottom() - 1, self.width, 1), border);

        let area = Rect::new(0, TITLE_HEIGHT + HEAD_HEIGHT, self.width, self.height - TITLE_HEIGHT - HEAD_HEIGHT);
        if pool.grooves.is_empty() {
            p.draw_text(Rect::new(8, area.y, area.w - 8, area.h), "No grooves in this project: add one with +", text_disabled, false);
            return;
        }
        for (i, gr) in pool.grooves.iter().enumerate() {
            let i = i as i32;
            let row = self.row_rect(i);
            if row.bottom() <= area.y || row.y >= area.bottom() {
                continue;
            }
            p.fill_rect(row, if gr.id == self.selected { accent_muted } else if i % 2 == 0 { bg2 } else { bg1 });
            p.draw_text(Rect::new(row.x + 8, row.y, (self.column_rect(Column::Name, row).w - 8).max(0), row.h), &gr.name, text_primary, false);
            let hot = |col| self.dragging == col && self.drag_row == i;
            self.paint_value(p, self.column_rect(Column::Base, row).reduced(3, 2), groove::base_name(gr.base), false, 0xff000000, border, text_primary, accent);
            for (col, v) in [(Column::Quantize, gr.quantize), (Column::Timing, gr.timing), (Column::Random, gr.random), (Column::Velocity, gr.velocity)] {
                self.paint_value(p, self.column_rect(col, row).reduced(3, 2), &percent(v), hot(col), 0xff000000, border, text_primary, accent);
            }
        }
    }

    fn paint_value(&self, p: &mut impl Paint, box_: Rect, text: &str, hot: bool, bg0: u32, border_strong: u32, text_primary: u32, accent: u32) {
        p.fill_rect(box_, bg0);
        p.stroke_rect(box_, if hot { accent } else { border_strong });
        p.draw_text(box_, text, text_primary, true);
    }
}

/// The height the pool wants for its rows (title and column heads included), at most `max_rows`.
pub fn groove_pool_height(pool: &Pool, max_rows: i32) -> i32 {
    let rows = (pool.grooves.len() as i32).clamp(1, max_rows);
    TITLE_HEIGHT + HEAD_HEIGHT + rows * ROW_HEIGHT + 2
}

/// One entry of the "add a groove" menu: a folder's grooves by bank index.
pub fn factory_menu() -> Vec<(&'static str, Vec<(usize, String)>)> {
    let bank = groove::factory_bank();
    FOLDER_NAMES
        .iter()
        .map(|&folder| {
            let items: Vec<(usize, String)> = bank.iter().enumerate().filter(|(_, e)| e.folder == folder).map(|(i, e)| (i, e.groove.name.clone())).collect();
            (folder, items)
        })
        .filter(|(_, items)| !items.is_empty())
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::render::NullPaint;
    use lynx_core::song::Song;

    fn pool_with(n: usize) -> Pool {
        let mut pool = Pool::default();
        for i in 0..n {
            let mut g = lynx_core::song::project::Groove::default();
            g.name = format!("G{i}");
            groove::add(&mut pool, g);
        }
        pool
    }

    #[test]
    fn columns_sit_on_the_right() {
        let p = GroovePool::new(500, 200);
        let row = Rect::new(0, 0, 500, 20);
        assert_eq!(p.column_rect(Column::Name, row).right(), 500 - 6 - 4 * VALUE_WIDTH - BASE_WIDTH);
        assert_eq!(p.column_rect(Column::Base, row).x, 500 - 6 - 4 * VALUE_WIDTH - BASE_WIDTH);
        assert_eq!(p.column_rect(Column::Velocity, row).right(), 494);
        assert_eq!(p.column_at(493), Column::Velocity);
        assert_eq!(p.column_at(0), Column::Name);
        assert_eq!(p.column_at(-1), Column::None);
        assert_eq!(p.amount_box(), Rect::new(500 - 56 - 6, 3, 56, 18));
    }

    #[test]
    fn rows_follow_scroll() {
        let mut p = GroovePool::new(400, 24 + 18 + 20 * 3);
        let pool = pool_with(10);
        assert_eq!(p.row_at(42), 0);
        assert_eq!(p.row_at(41), -1);
        assert_eq!(p.row_at(62), 1);
        p.scroll_y = 40;
        assert_eq!(p.row_at(42), 2);
        p.scroll_y = 999;
        p.clamp_scroll(&pool);
        assert_eq!(p.scroll_y, 10 * 20 - 60);
        p.wheel(10.0, &pool);
        assert_eq!(p.scroll_y, 0);
        p.wheel(-10.0, &pool);
        assert_eq!(p.scroll_y, 140);
    }

    #[test]
    fn drag_is_two_pixels_per_percent() {
        let mut p = GroovePool::new(400, 300);
        p.begin_drag(Column::Timing, 0, 0.5);
        assert_eq!(p.drag_value(-10), Some(0.55));
        assert_eq!(p.drag_value(10), Some(0.45));
        p.mouse_up();
        assert_eq!(p.drag_value(10), None);
    }

    #[test]
    fn mouse_down_picks_the_column_action() {
        let mut p = GroovePool::new(500, 300);
        let pool = pool_with(2);
        let row_y = TITLE_HEIGHT + HEAD_HEIGHT + 5;
        let name = p.column_rect(Column::Name, Rect::new(0, 0, 500, 1));
        assert_eq!(p.mouse_down(name.x + 5, row_y, false, &pool), MouseAction::Select(pool.grooves[0].id));
        let timing = p.column_rect(Column::Timing, Rect::new(0, 0, 500, 1));
        assert_eq!(p.mouse_down(timing.x + 5, row_y, false, &pool), MouseAction::BeginDrag);
        assert_eq!(p.dragging, Column::Timing);
        assert_eq!(p.mouse_down(timing.x + 5, row_y, true, &pool), MouseAction::RowMenu(pool.grooves[0].id));
        let base = p.column_rect(Column::Base, Rect::new(0, 0, 500, 1));
        assert!(matches!(p.mouse_down(base.x + 5, row_y, false, &pool), MouseAction::BaseMenu(_, _)));
        assert_eq!(p.mouse_down(10, 5, false, &pool), MouseAction::None);
    }

    #[test]
    fn double_click_defaults() {
        let mut p = GroovePool::new(500, 300);
        let pool = pool_with(1);
        let row_y = TITLE_HEIGHT + HEAD_HEIGHT + 5;
        let timing = p.column_rect(Column::Timing, Rect::new(0, 0, 500, 1));
        assert_eq!(p.double_click(timing.x + 5, row_y, &pool), MouseAction::Edit { column: Column::Timing, row: 0, value: 1.0 });
        let random = p.column_rect(Column::Random, Rect::new(0, 0, 500, 1));
        assert_eq!(p.double_click(random.x + 5, row_y, &pool), MouseAction::Edit { column: Column::Random, row: 0, value: 0.0 });
        let name = p.column_rect(Column::Name, Rect::new(0, 0, 500, 1));
        assert_eq!(p.double_click(name.x + 5, row_y, &pool), MouseAction::Rename(pool.grooves[0].id));
        let amount = p.amount_box();
        assert_eq!(p.double_click(amount.x + 2, amount.y + 2, &pool), MouseAction::Edit { column: Column::Amount, row: -1, value: 1.0 });
    }

    #[test]
    fn values_clamp_and_the_first_change_is_the_undo_step() {
        let mut p = GroovePool::new(400, 300);
        let mut pool = pool_with(1);
        let first = p.set_value(&mut pool, Column::Quantize, 0, 1.7);
        assert!(first);
        assert_eq!(pool.grooves[0].quantize, 1.0);
        let second = p.set_value(&mut pool, Column::Velocity, 0, -2.0);
        assert!(!second);
        assert_eq!(pool.grooves[0].velocity, -1.0);
        p.set_value(&mut pool, Column::Amount, -1, 5.0);
        assert_eq!(pool.amount, MAX_AMOUNT);
    }

    #[test]
    fn delete_key_removes_the_selected_groove() {
        let mut p = GroovePool::new(400, 300);
        let mut song = Song::default();
        song.grooves = pool_with(2);
        p.selected = song.grooves.grooves[0].id;
        assert!(p.key_delete(&mut song));
        assert_eq!(song.grooves.grooves.len(), 1);
        assert_eq!(p.selected, 0);
        assert!(!p.key_delete(&mut song));
    }

    #[test]
    fn height_counts_rows() {
        let pool = pool_with(3);
        assert_eq!(groove_pool_height(&pool, 5), TITLE_HEIGHT + HEAD_HEIGHT + 3 * ROW_HEIGHT + 2);
        let empty = Pool::default();
        assert_eq!(groove_pool_height(&empty, 5), TITLE_HEIGHT + HEAD_HEIGHT + ROW_HEIGHT + 2);
        assert_eq!(groove_pool_height(&pool_with(9), 5), TITLE_HEIGHT + HEAD_HEIGHT + 5 * ROW_HEIGHT + 2);
    }

    #[test]
    fn row_menu_names_the_users() {
        let p = GroovePool::new(400, 300);
        let song = Song::default();
        assert_eq!(p.row_menu_items(&song, 1)[1], "Remove");
    }

    #[test]
    fn factory_menu_groups_by_folder() {
        let menu = factory_menu();
        assert!(!menu.is_empty());
        assert!(menu.iter().all(|(_, items)| !items.is_empty()));
    }

    #[test]
    fn paint_runs_headless() {
        let p = GroovePool::new(400, 300);
        let pool = pool_with(2);
        p.paint(&mut NullPaint, &pool, 0xff111111, 0xff222222, 0xff333333, 0xff444444, 0xffaaaaaa, 0xffffffff, 0xffff0000, 0xff550000, 0xff777777);
    }
}
