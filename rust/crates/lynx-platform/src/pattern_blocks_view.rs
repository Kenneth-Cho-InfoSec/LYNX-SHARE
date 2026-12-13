//! FL's legacy Pattern Blocks section: one row per pattern, the geometry and hit testing of its rows, and the tool
//! state machine of a gesture (pencil / brush / eraser / mute / select / slice / zoom / listen / slip), including the
//! move of one block or a selection and the mute sweep. Port of the JUCE-free logic of `src/ui/PatternBlocksView.cpp`;
//! painting is host glue. The block model is `lynx_core::song::patternblocks`.

use crate::value_control::Mods;
use crate::window_places::Rect;
use lynx_core::song::patternblocks;
use lynx_core::song::project::PatternBlock;
use lynx_core::song::Song;

pub const ROW_HEIGHT: i32 = 18;
pub const DIVIDER_HEIGHT: i32 = 6;
/// The Playlist's scroll bar column, which the rows leave free.
pub const SCROLL_BAR_SIZE: i32 = 12;

/// The Playlist's edit tools (the ones the block section reads).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Tool {
    Pencil,
    Brush,
    Eraser,
    Mute,
    Lasso,
    Knife,
    Zoom,
    Listen,
    Slip,
    #[default]
    Other,
}

/// What the section needs from the Playlist view around it.
pub trait Host {
    fn width(&self) -> i32;
    fn height(&self) -> i32;
    fn header_width(&self) -> i32;
    fn pixels_per_tick(&self) -> f64;
    fn x_to_tick(&self, x: i32) -> f64;
    fn tick_to_x(&self, tick: f64) -> f64;
    fn snap(&self, tick: f64, snap: bool) -> i64;
    fn current_tool(&self) -> Tool;
    fn playhead_tick(&self) -> f64;
    fn scroll_ticks_by(&mut self, ticks: f64);
    fn set_blocks_height(&mut self, height: i32);
    fn seek_to(&mut self, x: i32, snap: bool);
    fn zoom_to_ticks(&mut self, from: f64, to: f64);
    fn zoom_out(&mut self, x: i32);
    fn update_scroll_bars(&mut self);
    fn on_rename_pattern(&mut self, _row: i32) {}
    fn on_open_pattern(&mut self) {}
    fn play(&mut self) {}
    fn stop(&mut self) {}
    fn repaint(&mut self) {}
}

fn contains(r: Rect, p: (i32, i32)) -> bool {
    p.0 >= r.x && p.0 < r.x + r.w && p.1 >= r.y && p.1 < r.y + r.h
}

fn intersection(a: Rect, b: Rect) -> Rect {
    let x0 = a.x.max(b.x);
    let y0 = a.y.max(b.y);
    let x1 = (a.x + a.w).min(b.x + b.w);
    let y1 = (a.y + a.h).min(b.y + b.h);
    Rect::new(x0, y0, (x1 - x0).max(0), (y1 - y0).max(0))
}

fn rect_from_points(a: (i32, i32), b: (i32, i32)) -> Rect {
    let x0 = a.0.min(b.0);
    let y0 = a.1.min(b.1);
    Rect::new(x0, y0, (a.0 - b.0).abs(), (a.1 - b.1).abs())
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Drag {
    None,
    Divider,
    Paint,
    Erase,
    Move,
    GroupMove,
    Mute,
    Select,
    Zoom,
    Slice,
    Listen,
}

/// The section's state across a gesture.
#[derive(Clone, Debug)]
pub struct PatternBlocks {
    pub scroll_y: i32,
    pub drag: Drag,
    pub band: Rect,
    pub selected: Vec<PatternBlock>,
    pub selected_before: Vec<PatternBlock>,
    pub grabbed: PatternBlock,
    pub mute_decided: bool,
    pub mute_target: bool,
    pub slice_tick: i64,
    pub zoom_back_pixels: f64,
    pub zoom_back_scroll: f64,
    pub drag_row: i32,
    pub last_tick: i64,
    pub move_start: i64,
    pub grab_offset: i64,
    pub divider_start_height: i32,
    pub hover_row: i32,
    pub hover_header: bool,
    pub hover_divider: bool,
    pub press_position: (i32, i32),
}

impl Default for PatternBlocks {
    fn default() -> Self {
        Self {
            scroll_y: 0,
            drag: Drag::None,
            band: Rect::default(),
            selected: Vec::new(),
            selected_before: Vec::new(),
            grabbed: PatternBlock::default(),
            mute_decided: false,
            mute_target: true,
            slice_tick: -1,
            zoom_back_pixels: 0.0,
            zoom_back_scroll: 0.0,
            drag_row: -1,
            last_tick: 0,
            move_start: 0,
            grab_offset: 0,
            divider_start_height: 0,
            hover_row: -1,
            hover_header: false,
            hover_divider: false,
            press_position: (0, 0),
        }
    }
}

impl PatternBlocks {
    pub fn content_height(song: &Song) -> i32 {
        song.patterns.len() as i32 * ROW_HEIGHT
    }

    pub fn rows_area(h: &dyn Host) -> Rect {
        Rect::new(0, DIVIDER_HEIGHT, h.width() - SCROLL_BAR_SIZE, (h.height() - DIVIDER_HEIGHT).max(0))
    }

    pub fn row_top(h: &dyn Host, scroll_y: i32, row: i32) -> i32 {
        Self::rows_area(h).y + row * ROW_HEIGHT - scroll_y
    }

    pub fn row_at(h: &dyn Host, song: &Song, scroll_y: i32, y: i32) -> i32 {
        let area = Self::rows_area(h);
        if y < area.y || y >= area.y + area.h {
            return -1;
        }
        let row = (y - area.y + scroll_y) / ROW_HEIGHT;
        if row >= 0 && row < song.patterns.len() as i32 { row } else { -1 }
    }

    pub fn tick_at(h: &dyn Host, x: i32) -> i64 {
        h.x_to_tick(x).max(0.0).floor() as i64
    }

    pub fn in_grid(h: &dyn Host, song: &Song, _scroll_y: i32, p: (i32, i32)) -> bool {
        let _ = song;
        p.0 >= h.header_width() && contains(Self::rows_area(h), p)
    }

    pub fn point_for_snapshot(h: &dyn Host, scroll_y: i32, row: i32, tick: i64) -> (i32, i32) {
        (h.tick_to_x(tick as f64).round() as i32 + 2, Self::row_top(h, scroll_y, row) + ROW_HEIGHT / 2)
    }

    /// The selection holds only blocks that still exist (undo, a pattern deleted, another project).
    pub fn refresh(&mut self, song: &Song) {
        self.selected.retain(|b| patternblocks::index_of(song, b) >= 0);
    }

    fn any_tool_uses_either_button(tool: Tool) -> bool {
        matches!(tool, Tool::Lasso | Tool::Knife | Tool::Zoom)
    }

    fn erase_under(&mut self, song: &mut Song, row: i32, from_tick: i64, to_tick: i64) {
        if row >= 0 && patternblocks::any_in_range(song, row, from_tick, to_tick) {
            patternblocks::erase_range(song, row, from_tick, to_tick);
        }
    }

    fn mute_under(&mut self, song: &mut Song, row: i32, from_tick: i64, to_tick: i64) {
        if row < 0 {
            return;
        }
        let mut change = Vec::new();
        for i in patternblocks::blocks_in_range(song, row, from_tick, to_tick) {
            if !self.mute_decided {
                self.mute_target = !song.blocks[i].muted;
                self.mute_decided = true;
            }
            if song.blocks[i].muted != self.mute_target {
                change.push(i);
            }
        }
        for i in change {
            patternblocks::set_muted(song, i, self.mute_target);
        }
    }

    fn select_band(&mut self, h: &dyn Host, song: &Song, from: (i32, i32), to: (i32, i32), add: bool) {
        let area = Self::rows_area(h);
        let clamp_y = |y: i32| y.clamp(area.y, area.y + area.h - 1);
        let band = intersection(rect_from_points(from, to), Rect::new(area.x + h.header_width(), area.y, area.w - h.header_width(), area.h));
        self.band = band;
        let rows = song.patterns.len() as i32;
        let mut r0 = Self::row_at(h, song, self.scroll_y, clamp_y(from.1.min(to.1)));
        let mut r1 = Self::row_at(h, song, self.scroll_y, clamp_y(from.1.max(to.1)));
        if r0 < 0 {
            r0 = 0;
        }
        if r1 < 0 {
            r1 = rows - 1;
        }
        let found = patternblocks::in_area(song, r0, r1, Self::tick_at(h, from.0.min(to.0)), Self::tick_at(h, from.0.max(to.0)));
        self.selected = if add { self.selected_before.clone() } else { Vec::new() };
        for b in found {
            if !patternblocks::contains(&self.selected, &b) {
                self.selected.push(b);
            }
        }
    }

    fn begin_move(&mut self, song: &Song, row: i32, tick: i64, index: i32) {
        let block = song.blocks[index as usize].clone();
        self.grab_offset = patternblocks::grab_offset(song, row, tick);
        if self.selected.len() > 1 && patternblocks::contains(&self.selected, &block) {
            self.drag = Drag::GroupMove;
            self.grabbed = block;
            return;
        }
        self.selected.clear();
        self.drag = Drag::Move;
        self.move_start = block.start;
    }

    /// A press at `p`: starts the gesture the current tool makes.
    pub fn press(&mut self, h: &mut dyn Host, song: &mut Song, p: (i32, i32), mods: Mods) {
        self.press_position = p;
        self.drag = Drag::None;
        self.move_start = 0;
        self.grab_offset = 0;
        if p.1 < DIVIDER_HEIGHT {
            self.drag = Drag::Divider;
            self.divider_start_height = h.height();
            return;
        }
        let row = Self::row_at(h, song, self.scroll_y, p.1);
        if row < 0 {
            return;
        }
        if p.0 < h.header_width() {
            song.current_pattern = row;
            if mods.popup {
                h.on_rename_pattern(row);
            }
            return;
        }
        if !Self::in_grid(h, song, self.scroll_y, p) {
            return;
        }
        self.drag_row = row;
        self.last_tick = Self::tick_at(h, p.0);
        let tool = h.current_tool();
        if mods.popup && !Self::any_tool_uses_either_button(tool) {
            self.drag = Drag::Erase;
            let t = self.last_tick;
            self.erase_under(song, row, t, t);
            return;
        }
        match tool {
            Tool::Eraser => {
                self.drag = Drag::Erase;
                let t = self.last_tick;
                self.erase_under(song, row, t, t);
            }
            Tool::Mute => {
                self.drag = Drag::Mute;
                self.mute_decided = false;
                self.mute_target = true;
                let t = self.last_tick;
                self.mute_under(song, row, t, t);
            }
            Tool::Lasso => {
                self.drag = Drag::Select;
                self.selected_before = if mods.shift { self.selected.clone() } else { Vec::new() };
                self.band = Rect::default();
            }
            Tool::Knife => {
                self.drag = Drag::Slice;
                self.slice_tick = h.snap(h.x_to_tick(p.0), !mods.alt).max(0);
            }
            Tool::Zoom => {
                self.drag = Drag::Zoom;
                self.band = Rect::default();
            }
            Tool::Listen => {
                self.drag = Drag::Listen;
                h.seek_to(p.0, !mods.alt);
                h.play();
            }
            Tool::Pencil => {
                song.current_pattern = row;
                let at = patternblocks::block_at(song, row, self.last_tick);
                if at >= 0 {
                    self.begin_move(song, row, self.last_tick, at);
                } else if !patternblocks::fits(song, row, patternblocks::snap_to_bar(song, self.last_tick)) {
                    self.drag = Drag::None;
                } else if patternblocks::place(song, row, self.last_tick) {
                    self.drag = Drag::Move;
                    self.move_start = patternblocks::snap_to_bar(song, self.last_tick);
                } else {
                    self.drag = Drag::None;
                }
            }
            Tool::Brush => {
                song.current_pattern = row;
                let at = patternblocks::block_at(song, row, self.last_tick);
                if at >= 0 {
                    self.begin_move(song, row, self.last_tick, at);
                } else {
                    self.selected.clear();
                    self.drag = Drag::Paint;
                    if patternblocks::fits(song, row, patternblocks::snap_to_bar(song, self.last_tick))
                        && patternblocks::block_at(song, row, self.last_tick) < 0
                    {
                        patternblocks::place(song, row, self.last_tick);
                    }
                }
            }
            Tool::Slip | Tool::Other => {
                self.drag = Drag::Paint;
                song.current_pattern = row;
                if patternblocks::block_at(song, row, self.last_tick) < 0 {
                    patternblocks::place(song, row, self.last_tick);
                }
            }
        }
    }

    /// A drag at `p`: updates the gesture (and the song for the editing tools).
    pub fn drag(&mut self, h: &mut dyn Host, song: &mut Song, p: (i32, i32), mods: Mods, drag_start: (i32, i32), press_mods: Mods) {
        if self.drag == Drag::Divider {
            h.set_blocks_height(self.divider_start_height - (p.1 - drag_start.1));
            return;
        }
        if self.drag == Drag::None {
            return;
        }
        let tick = Self::tick_at(h, p.0);
        let from = self.last_tick;
        self.last_tick = tick;
        let row = self.drag_row;
        let _ = press_mods;
        match self.drag {
            Drag::Select => {
                if (p.0 - drag_start.0).abs().max((p.1 - drag_start.1).abs()) >= 3 || self.band.w > 0 {
                    self.select_band(h, song, drag_start, p, true);
                }
            }
            Drag::Zoom => {
                let grid = Rect::new(h.header_width(), Self::rows_area(h).y, Self::rows_area(h).w - h.header_width(), Self::rows_area(h).h);
                let x0 = drag_start.0.clamp(grid.x, grid.x + grid.w).min(p.0.clamp(grid.x, grid.x + grid.w));
                let x1 = drag_start.0.clamp(grid.x, grid.x + grid.w).max(p.0.clamp(grid.x, grid.x + grid.w));
                self.band = Rect::new(x0, grid.y, x1 - x0, grid.h);
            }
            Drag::Slice => {}
            Drag::Listen => h.seek_to(p.0, !mods.alt),
            Drag::Mute => {
                let r = Self::row_at(h, song, self.scroll_y, p.1);
                self.mute_under(song, r, from.min(tick), from.max(tick));
            }
            Drag::GroupMove => {
                let target = patternblocks::drag_target(song, tick, self.grab_offset);
                if target != self.grabbed.start {
                    let group = self.selected.clone();
                    let delta = target - self.grabbed.start;
                    if let Some(moved) = patternblocks::move_group(song, &group, delta) {
                        for i in 0..self.selected.len() {
                            if self.selected[i].pattern == self.grabbed.pattern && self.selected[i].start == self.grabbed.start {
                                self.grabbed = moved[i].clone();
                            }
                        }
                        self.selected = moved;
                    }
                }
            }
            Drag::Move => {
                let target = patternblocks::drag_target(song, tick, self.grab_offset);
                if target != self.move_start {
                    let at = patternblocks::block_at(song, row, self.move_start);
                    let own_end = if at >= 0 { patternblocks::played_end(song, &song.blocks, at as usize) } else { self.move_start };
                    let overlaps_own = target < own_end && self.move_start < target + patternblocks::length_of(song, row);
                    if overlaps_own || patternblocks::fits(song, row, target) {
                        let at_tick = patternblocks::move_block(song, row, self.move_start, target);
                        if at_tick >= 0 {
                            self.move_start = at_tick;
                        } else {
                            self.drag = Drag::None;
                        }
                    }
                }
            }
            Drag::Paint => {
                let mut fits = false;
                let mut bar = song.bar_at(from.min(tick));
                while bar.tick <= from.max(tick) && bar.length > 0 && !fits {
                    fits = patternblocks::fits(song, row, bar.tick);
                    bar = song.bar_at(bar.tick + bar.length);
                }
                if fits {
                    patternblocks::paint_range(song, row, from, tick);
                }
            }
            Drag::Erase => {
                let r = Self::row_at(h, song, self.scroll_y, p.1);
                self.erase_under(song, r, from.min(tick), from.max(tick));
            }
            _ => {}
        }
        // the view follows a drag past its edges (not a zoom range or a held Listen)
        let grid = Self::rows_area(h);
        let right = grid.x + grid.w;
        if !matches!(self.drag, Drag::Zoom | Drag::Listen | Drag::Slice) && (p.0 > right - 4 || p.0 < h.header_width() + 4) {
            let ppt = h.pixels_per_tick();
            h.scroll_ticks_by(if p.0 > right - 4 { 24.0 / ppt } else { -24.0 / ppt });
        }
    }

    /// A release at `p`: ends the gesture (a lasso click selects one block, a zoom click goes back, a slice cuts).
    pub fn release(&mut self, h: &mut dyn Host, song: &mut Song, p: (i32, i32), mods: Mods) {
        let ended = self.drag;
        self.drag = Drag::None;
        match ended {
            Drag::Select if self.band.w == 0 && self.band.h == 0 => {
                let row = Self::row_at(h, song, self.scroll_y, self.press_position.1);
                let at = if row >= 0 { patternblocks::block_at(song, row, Self::tick_at(h, self.press_position.0)) } else { -1 };
                if at < 0 {
                    self.selected = self.selected_before.clone();
                } else {
                    let b = song.blocks[at as usize].clone();
                    self.selected = self.selected_before.clone();
                    if patternblocks::contains(&self.selected, &b) {
                        self.selected.retain(|x| !(x.pattern == b.pattern && x.start == b.start));
                    } else {
                        self.selected.push(b);
                    }
                }
            }
            Drag::Zoom => {
                if self.band.w > 4 {
                    self.zoom_back_pixels = h.pixels_per_tick();
                    self.zoom_back_scroll = 0.0;
                    let (a, b) = (h.x_to_tick(self.band.x), h.x_to_tick(self.band.x + self.band.w));
                    h.zoom_to_ticks(a, b);
                } else if self.zoom_back_pixels > 0.0 {
                    self.zoom_back_pixels = 0.0;
                    h.update_scroll_bars();
                } else {
                    h.zoom_out(p.0);
                }
            }
            Drag::Slice => {
                let mut row = Self::row_at(h, song, self.scroll_y, p.1);
                if row < 0 {
                    row = self.drag_row;
                }
                let at = if row >= 0 { patternblocks::block_at(song, row, self.slice_tick) } else { -1 };
                if at >= 0 {
                    let cut = self.slice_tick - song.blocks[at as usize].start;
                    if cut > 0 && cut < patternblocks::length_of(song, row) {
                        slice_pattern(song, row, cut);
                    }
                }
            }
            Drag::Listen => h.stop(),
            _ => {}
        }
        self.band = Rect::default();
        self.slice_tick = -1;
        self.drag_row = -1;
        self.move_start = 0;
        self.grab_offset = 0;
        let _ = mods;
    }

    /// A double click: the divider fits every row, a header opens the pattern.
    pub fn double_click(&mut self, h: &mut dyn Host, song: &Song, p: (i32, i32), popup: bool) {
        if p.1 < DIVIDER_HEIGHT {
            h.set_blocks_height(Self::content_height(song) + DIVIDER_HEIGHT);
            return;
        }
        let row = Self::row_at(h, song, self.scroll_y, p.1);
        if row >= 0 && p.0 < h.header_width() && !popup {
            h.on_open_pattern();
        }
    }

    /// The row under the mouse for the hover repaint.
    pub fn hover(&mut self, h: &dyn Host, song: &Song, p: (i32, i32)) -> bool {
        let divider = p.1 < DIVIDER_HEIGHT;
        let row = if divider { -1 } else { Self::row_at(h, song, self.scroll_y, p.1) };
        let header = p.0 < h.header_width();
        if divider != self.hover_divider || row != self.hover_row || header != self.hover_header {
            self.hover_divider = divider;
            self.hover_row = row;
            self.hover_header = header;
            return true;
        }
        false
    }

    pub fn mouse_exit(&mut self) {
        self.hover_divider = false;
        self.hover_header = false;
        self.hover_row = -1;
    }

    /// The wheel over the rows scrolls them (the Playlist handles the modifiers).
    pub fn wheel(&mut self, delta_y: f64, reversed: bool, rows: i32) {
        let step = ((if reversed { -delta_y } else { delta_y }) * ROW_HEIGHT as f64 * 6.0).round() as i32;
        let step = if step != 0 { step } else if delta_y > 0.0 { ROW_HEIGHT } else { -ROW_HEIGHT };
        let max = (rows * ROW_HEIGHT).max(0);
        self.scroll_y = (self.scroll_y - step).clamp(0, max);
    }
}

/// FL 10's destructive slice of a block's pattern: the pattern keeps what is before `cut`, a clone takes the rest.
pub fn slice_pattern(song: &mut Song, pattern: i32, cut: i64) -> i32 {
    use lynx_core::song::rackops;
    if pattern < 0 || pattern as usize >= song.patterns.len() || cut <= 0 || cut >= patternblocks::length_of(song, pattern) {
        return -1;
    }
    let current = song.current_pattern;
    let added = rackops::clone_pattern(song, pattern, true);
    if added != pattern + 1 {
        return -1;
    }
    song.current_pattern = if current > pattern { current + 1 } else { current };
    let mut head = song.patterns[pattern as usize].clone();
    let mut tail = song.patterns[added as usize].clone();
    head.notes.edit().retain(|n| n.start < cut);
    for n in head.notes.edit() {
        n.length = n.length.min(cut - n.start);
    }
    tail.notes.edit().retain(|n| n.start >= cut);
    for n in tail.notes.edit() {
        n.start -= cut;
    }
    for lane in &mut head.events {
        lane.events.retain(|e| e.tick < cut);
    }
    for lane in &mut tail.events {
        lane.events.retain(|e| e.tick >= cut);
        for e in &mut lane.events {
            e.tick -= cut;
        }
    }
    tail.events.retain(|l| !l.events.is_empty());
    head.events.retain(|l| !l.events.is_empty());
    head.markers.retain(|m| m.tick < cut);
    tail.markers.retain(|m| m.tick >= cut);
    for m in &mut tail.markers {
        m.tick -= cut;
    }
    if head.set_length() > 0 {
        tail.length_ticks = head.length_ticks - cut;
        head.length_ticks = cut;
    }
    song.patterns[pattern as usize] = head;
    song.patterns[added as usize] = tail;
    added
}

#[cfg(test)]
mod tests {
    use super::*;
    use lynx_core::song::meter::PPQ;

    struct View {
        tool: Tool,
        scroll: f64,
        blocks_height: i32,
        sought: i32,
        zoom: Option<(f64, f64)>,
        played: bool,
        stopped: bool,
        opened: bool,
    }
    impl Default for View {
        fn default() -> Self {
            Self { tool: Tool::Pencil, scroll: 0.0, blocks_height: 0, sought: -1, zoom: None, played: false, stopped: false, opened: false }
        }
    }
    impl Host for View {
        fn width(&self) -> i32 {
            500
        }
        fn height(&self) -> i32 {
            300
        }
        fn header_width(&self) -> i32 {
            100
        }
        fn pixels_per_tick(&self) -> f64 {
            0.1
        }
        fn x_to_tick(&self, x: i32) -> f64 {
            (x - 100) as f64 / 0.1 + self.scroll
        }
        fn tick_to_x(&self, tick: f64) -> f64 {
            100.0 + (tick - self.scroll) * 0.1
        }
        fn snap(&self, tick: f64, _snap: bool) -> i64 {
            tick.round() as i64
        }
        fn current_tool(&self) -> Tool {
            self.tool
        }
        fn playhead_tick(&self) -> f64 {
            0.0
        }
        fn scroll_ticks_by(&mut self, ticks: f64) {
            self.scroll += ticks;
        }
        fn set_blocks_height(&mut self, height: i32) {
            self.blocks_height = height;
        }
        fn seek_to(&mut self, x: i32, _snap: bool) {
            self.sought = x;
        }
        fn zoom_to_ticks(&mut self, from: f64, to: f64) {
            self.zoom = Some((from, to));
        }
        fn zoom_out(&mut self, _x: i32) {}
        fn update_scroll_bars(&mut self) {}
        fn on_open_pattern(&mut self) {
            self.opened = true;
        }
        fn play(&mut self) {
            self.played = true;
        }
        fn stop(&mut self) {
            self.stopped = true;
        }
    }

    fn song() -> Song {
        let mut s = Song::default();
        s.patterns.resize(4, Default::default());
        for i in 0..4 {
            s.patterns[i].name = format!("P{}", i + 1);
        }
        s
    }

    #[test]
    fn rows_and_hits() {
        let h = View::default();
        let s = song();
        assert_eq!(PatternBlocks::content_height(&s), 4 * ROW_HEIGHT);
        assert_eq!(PatternBlocks::rows_area(&h), Rect::new(0, 6, 488, 294));
        assert_eq!(PatternBlocks::row_at(&h, &s, 0, 6), 0);
        assert_eq!(PatternBlocks::row_at(&h, &s, 0, 6 + ROW_HEIGHT), 1);
        assert_eq!(PatternBlocks::row_at(&h, &s, 0, 5), -1);
        assert_eq!(PatternBlocks::row_at(&h, &s, 0, 6 + 4 * ROW_HEIGHT), -1);
        // scrolled by one row
        assert_eq!(PatternBlocks::row_at(&h, &s, ROW_HEIGHT, 6), 1);
        assert_eq!(PatternBlocks::row_at(&h, &s, ROW_HEIGHT, 6 + 2 * ROW_HEIGHT), 3); // the last row
        assert!(PatternBlocks::in_grid(&h, &s, 0, (120, 20)));
        assert!(!PatternBlocks::in_grid(&h, &s, 0, (90, 20)));
        assert_eq!(PatternBlocks::tick_at(&h, 150), 500);
        assert_eq!(PatternBlocks::tick_at(&h, 50), 0); // clamped
        assert_eq!(PatternBlocks::point_for_snapshot(&h, 0, 2, 1000), (202, 6 + 2 * ROW_HEIGHT + 9));
    }

    #[test]
    fn pencil_places_and_moves_a_block() {
        let mut h = View::default();
        let mut s = song();
        let bar = s.bar_ticks();
        let mut v = PatternBlocks::default();
        v.press(&mut h, &mut s, (110, 10), Mods::default());
        assert_eq!(s.blocks.len(), 1);
        assert_eq!(v.drag, Drag::Move);
        // drag it one bar along its row (0.1 px per tick)
        let target_x = 486; // inside the block now at bar 2, before the rows' right edge
        v.drag(&mut h, &mut s, (target_x, 10), Mods::default(), (110, 10), Mods::default());
        assert_eq!(s.blocks[0].start, bar);
        v.release(&mut h, &mut s, (target_x, 10), Mods::default());
        // a second press on the block starts a move, not a new block
        let before = s.blocks.len();
        assert_eq!(patternblocks::block_at(&s, 0, PatternBlocks::tick_at(&h, target_x)), 0);
        v.press(&mut h, &mut s, (target_x, 10), Mods::default());
        assert_eq!(s.blocks.len(), before);
        assert_eq!(v.drag, Drag::Move);
    }

    #[test]
    fn paint_whole_blocks_and_erase_any_row() {
        let mut h = View { tool: Tool::Brush, ..View::default() };
        let mut s = song();
        let bar = s.bar_ticks();
        let mut v = PatternBlocks::default();
        v.press(&mut h, &mut s, (100, 10), Mods::default());
        assert_eq!(v.drag, Drag::Paint);
        let three_bars_x = 100 + (3.0 * bar as f64 * 0.1) as i32;
        v.drag(&mut h, &mut s, (three_bars_x, 10), Mods::default(), (100, 10), Mods::default());
        assert_eq!(s.blocks.len(), 4); // one per bar
        // right-drag erases whatever the tool
        h.tool = Tool::Brush;
        v.press(&mut h, &mut s, (100, 10), Mods { popup: true, ..Mods::default() });
        assert_eq!(v.drag, Drag::Erase);
        assert_eq!(s.blocks.len(), 3);
        v.drag(&mut h, &mut s, (100 + (2.0 * bar as f64 * 0.1) as i32, 10), Mods::default(), (100, 10), Mods::default());
        assert_eq!(s.blocks.len(), 1); // the block after the swept span stays
    }

    #[test]
    fn mute_sweep_is_decided_by_the_first_block() {
        let mut h = View { tool: Tool::Mute, ..View::default() };
        let mut s = song();
        let bar = s.bar_ticks();
        patternblocks::place(&mut s, 0, 0);
        patternblocks::place(&mut s, 0, bar);
        let mut v = PatternBlocks::default();
        v.press(&mut h, &mut s, (100, 10), Mods::default());
        assert!(v.mute_decided && v.mute_target);
        assert!(s.blocks[0].muted);
        // a sweep that starts on a muted block unmutes
        v.mute_decided = false;
        v.press(&mut h, &mut s, (100, 10), Mods::default());
        assert!(!v.mute_target);
        assert!(!s.blocks[0].muted);
        v.drag(&mut h, &mut s, (100 + (bar as f64 * 0.1) as i32, 10), Mods::default(), (100, 10), Mods::default());
        assert!(s.blocks.iter().all(|b| !b.muted));
    }

    #[test]
    fn lasso_selects_and_shift_adds() {
        let mut h = View { tool: Tool::Lasso, ..View::default() };
        let mut s = song();
        let bar = s.bar_ticks();
        patternblocks::place(&mut s, 0, 0);
        patternblocks::place(&mut s, 1, 0);
        let mut v = PatternBlocks::default();
        v.press(&mut h, &mut s, (100, 10), Mods::default());
        v.drag(&mut h, &mut s, (100 + bar as i32, 2 * ROW_HEIGHT + 10), Mods::default(), (100, 10), Mods::default());
        assert_eq!(v.selected.len(), 2);
        v.release(&mut h, &mut s, (100 + bar as i32, 2 * ROW_HEIGHT + 10), Mods::default());
        v.press(&mut h, &mut s, (100, 10), Mods { shift: true, ..Mods::default() });
        v.drag(&mut h, &mut s, (100, 10 + ROW_HEIGHT), Mods { shift: true, ..Mods::default() }, (100, 10), Mods::default());
        v.release(&mut h, &mut s, (100, 10 + ROW_HEIGHT), Mods { shift: true, ..Mods::default() });
        assert_eq!(v.selected.len(), 2);
    }

    #[test]
    fn group_move_moves_the_selection() {
        let mut h = View { tool: Tool::Lasso, ..View::default() };
        let mut s = song();
        let bar = s.bar_ticks();
        patternblocks::place(&mut s, 0, 0);
        patternblocks::place(&mut s, 1, 0);
        let mut v = PatternBlocks::default();
        v.press(&mut h, &mut s, (100, 10), Mods::default());
        v.drag(&mut h, &mut s, (100 + bar as i32, ROW_HEIGHT + 10), Mods::default(), (100, 10), Mods::default());
        v.release(&mut h, &mut s, (100 + bar as i32, ROW_HEIGHT + 10), Mods::default());
        assert_eq!(v.selected.len(), 2);
        h.tool = Tool::Pencil;
        v.press(&mut h, &mut s, (100, 10), Mods::default());
        assert_eq!(v.drag, Drag::GroupMove);
        v.drag(&mut h, &mut s, (486, 10), Mods::default(), (100, 10), Mods::default());
        assert!(s.blocks.iter().all(|b| b.start == bar));
    }

    #[test]
    fn slice_divides_a_pattern() {
        let mut h = View { tool: Tool::Knife, ..View::default() };
        let mut s = song();
        s.patterns[0].length_ticks = 2 * PPQ as i64;
        patternblocks::place(&mut s, 0, 0);
        let mut v = PatternBlocks::default();
        v.press(&mut h, &mut s, (100 + 20, 10), Mods::default());
        assert_eq!(v.drag, Drag::Slice);
        assert!(v.slice_tick > 0);
        v.release(&mut h, &mut s, (100 + 20, 10), Mods::default());
        assert!(s.patterns.len() > 4);
    }

    #[test]
    fn zoom_range_and_click_back() {
        let mut h = View { tool: Tool::Zoom, ..View::default() };
        let mut s = song();
        let mut v = PatternBlocks::default();
        v.press(&mut h, &mut s, (100, 10), Mods::default());
        v.drag(&mut h, &mut s, (300, 10), Mods::default(), (100, 10), Mods::default());
        v.release(&mut h, &mut s, (300, 10), Mods::default());
        assert!(h.zoom.is_some());
        assert!(v.zoom_back_pixels > 0.0);
    }

    #[test]
    fn listen_plays_while_held_and_stops() {
        let mut h = View { tool: Tool::Listen, ..View::default() };
        let mut s = song();
        let mut v = PatternBlocks::default();
        v.press(&mut h, &mut s, (150, 10), Mods::default());
        assert!(h.played && h.sought == 150);
        v.drag(&mut h, &mut s, (200, 10), Mods::default(), (150, 10), Mods::default());
        assert_eq!(h.sought, 200);
        v.release(&mut h, &mut s, (200, 10), Mods::default());
        assert!(h.stopped);
    }

    #[test]
    fn divider_and_double_click() {
        let mut h = View::default();
        let mut s = song();
        let mut v = PatternBlocks::default();
        v.press(&mut h, &mut s, (10, 2), Mods::default());
        assert_eq!(v.drag, Drag::Divider);
        v.drag(&mut h, &mut s, (10, 20), Mods::default(), (10, 2), Mods::default());
        assert_eq!(h.blocks_height, 300 - 18);
        v.double_click(&mut h, &s, (10, 2), false);
        assert_eq!(h.blocks_height, PatternBlocks::content_height(&s) + DIVIDER_HEIGHT);
        v.double_click(&mut h, &s, (10, 10), false);
        assert!(h.opened);
    }

    #[test]
    fn wheel_scrolls_and_hover_changes() {
        let h = View::default();
        let s = song();
        let mut v = PatternBlocks::default();
        v.wheel(-0.2, false, 4);
        assert!(v.scroll_y > 0);
        v.wheel(0.2, false, 4);
        assert_eq!(v.scroll_y, 0);
        assert!(v.hover(&h, &s, (10, 10)));
        assert_eq!(v.hover_row, 0);
        assert!(!v.hover(&h, &s, (10, 10)));
        v.mouse_exit();
        assert_eq!(v.hover_row, -1);
    }
}
