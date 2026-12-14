//! Port of the non-drawing decisions of `src/ui/ChannelRackComponent.cpp`: the rack's layout and hit test, the
//! selection state machine, the filter, zipped channels, the automation clip rows, the channel button width and the
//! loop column. The JUCE component and painting stay the host (see [`crate::render`]).

use crate::geom::Rect;
use crate::render::RenderHost;
use crate::rack::{automation, filter, group, layout, loops, selection::ChannelSelection, zip};
use lynx_core::song::channel::ChannelDef;
use lynx_core::song::meter::Meter;
use lynx_core::song::rackops::{
    channel_sort_order, clear_channel_steps, clone_channel, copy_channel_steps, fill_every_steps,
    move_channels, paste_channel_steps, pattern_steps, permute_channels, remove_channels, rotate_steps,
    unused_channels, ChannelSort, ChannelStepsClipboard,
};
use lynx_core::song::Song;

pub const ROW_HEIGHT: i32 = 30;
pub const MUTE_WIDTH: i32 = 26;
pub const KNOB_WIDTH: i32 = 28;
pub const ROUTE_WIDTH: i32 = 30;
pub const SELECT_WIDTH: i32 = 12;
pub const STEP_WIDTH: i32 = 18;
pub const LANE_HEIGHT: i32 = 96;
pub const LOOP_COLUMN_WIDTH: i32 = 44;
pub const POSITION_STRIP_HEIGHT: i32 = 9;
pub const NO_DROP: i32 = -1;
pub const NEW_CHANNEL_DROP: i32 = -2;

/// The part of a row under a point (the C++ `Area`).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Area {
    #[default]
    None,
    Mute,
    Pan,
    Volume,
    Route,
    Name,
    Select,
    Grid,
    AddRow,
    LaneLevels,
    Lane,
    Loop,
    Zipped,
    AutoName,
    AutoRow,
    AutoMute,
    AutoMin,
    AutoMax,
    AutoSelect,
    AutoStep,
}

impl Area {
    pub fn is_automation(self) -> bool {
        matches!(
            self,
            Area::AutoName | Area::AutoRow | Area::AutoMute | Area::AutoMin | Area::AutoMax | Area::AutoSelect | Area::AutoStep
        )
    }
}

/// The colours a rack row is painted in (the theme's, from the host).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct RowLook {
    pub background: u32,
    pub control: u32,
    pub step_on: u32,
    pub step_off: u32,
    pub text: u32,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Mods {
    pub ctrl: bool,
    pub shift: bool,
    pub popup: bool,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum PaintMode {
    #[default]
    None,
    Add,
    Remove,
}

/// The rack's state that outlives a frame.
#[derive(Clone, Debug)]
pub struct ChannelRack {
    pub filter_group: i32,
    /// How far the viewport scrolled the rack sideways (the controls column stays in view).
    pub sticky_x: i32,
    pub ghost_steps: i32,
    pub button_width_percent: i32,
    pub name_width: i32,
    pub show_mixer_selectors: bool,
    pub graph_lanes: bool,
    pub piano_roll_view: bool,
    pub graph_level: i32,
    pub hover_area: Area,
    pub hover_row: i32,
    pub hover_step: i32,
    pub paint_mode: PaintMode,
    pub last_painted_row: i32,
    pub last_painted_step: i32,
    pub select_down_row: i32,
    pub select_drag_adds: bool,
    pub select_drag_base: Vec<i32>,
    pub name_down_row: i32,
    pub name_dragged: bool,
    pub name_down_alt: bool,
    pub name_drag_y: f32,
    pub loop_drag_row: i32,
    pub loop_drag_start: i32,
    pub loop_drag_y: f32,
    pub selection: ChannelSelection,
    /// The keyboard / MIDI target (the C++ engine.getSelectedChannel()).
    pub primary: i32,
    pub auto_selected: Vec<i32>,
    pub auto_only: bool,
    pub keep_auto_selection: bool,
    pub auto_paint_row: i32,
    pub auto_name_down: i32,
    pub auto_name_dragged: bool,
    pub file_drop_row: i32,
    pub zip_layout: zip::Layout,
    pub auto_rows: Vec<automation::Row>,
    pub auto_before: Vec<i32>,
    pub width: i32,
    pub height: i32,
    /// Ctrl+C / Ctrl+X on the selected channels' steps, pasted with Ctrl+V.
    pub step_clipboard: ChannelStepsClipboard,
    /// The graph lane's row, cached by `update_size` (row_y runs without the song).
    graph_lane_row: i32,
    /// Row -> its place among the shown rows, cached by `update_size`.
    visible_index_of: Vec<i32>,
    loop_column: bool,
}

impl Default for ChannelRack {
    fn default() -> Self {
        Self {
            filter_group: filter::ALL,
            sticky_x: 0,
            ghost_steps: 0,
            button_width_percent: 100,
            name_width: 150,
            show_mixer_selectors: true,
            graph_lanes: false,
            piano_roll_view: false,
            graph_level: 0,
            hover_area: Area::None,
            hover_row: -1,
            hover_step: -1,
            paint_mode: PaintMode::None,
            last_painted_row: -1,
            last_painted_step: -1,
            select_down_row: -1,
            select_drag_adds: false,
            select_drag_base: Vec::new(),
            name_down_row: -1,
            name_dragged: false,
            name_down_alt: false,
            name_drag_y: 0.0,
            loop_drag_row: -1,
            loop_drag_start: 0,
            loop_drag_y: 0.0,
            selection: ChannelSelection::default(),
            primary: 0,
            auto_selected: Vec::new(),
            auto_only: false,
            keep_auto_selection: false,
            auto_paint_row: -1,
            auto_name_down: -1,
            auto_name_dragged: false,
            file_drop_row: NO_DROP,
            zip_layout: zip::Layout::default(),
            auto_rows: Vec::new(),
            auto_before: Vec::new(),
            width: 0,
            height: 0,
            step_clipboard: ChannelStepsClipboard::default(),
            graph_lane_row: -1,
            visible_index_of: Vec::new(),
            loop_column: false,
        }
    }
}

impl ChannelRack {
    pub fn new() -> Self {
        Self::default()
    }

    // --- steps and filter -----------------------------------------------------------------------------------------

    pub fn num_steps(&self, song: &Song) -> i32 {
        if song.patterns.is_empty() {
            return 16;
        }
        let steps = (song.active_pattern().effective_length(song.meter()) / lynx_core::song::meter::TICKS_PER_STEP) as i32;
        steps.clamp(1, 512)
    }

    pub fn step_group(&self, song: &Song) -> i32 {
        (16 / lynx_core::song::meter::meter_unit(song.beat_unit)).max(1)
    }

    pub fn shown_steps(&self, song: &Song) -> i32 {
        (self.num_steps(song) + self.ghost_steps).min(512)
    }

    pub fn is_shown(&self, song: &Song, row: i32) -> bool {
        filter::shows(song, row, self.filter_group)
    }

    pub fn visible_index(&self, song: &Song, row: i32) -> i32 {
        if self.filter_group == filter::ALL {
            return row;
        }
        let count = song.channels.size() as i32;
        let mut index = 0;
        for r in 0..row.min(count) {
            index += if self.is_shown(song, r) { 1 } else { 0 };
        }
        index + (row - count).max(0)
    }

    pub fn shown_count(&self, song: &Song) -> i32 {
        self.visible_index(song, song.channels.size() as i32)
    }

    pub fn set_filter_group(&mut self, song: &Song, group: i32) {
        let group = filter::clamp(song, group);
        if group == self.filter_group {
            return;
        }
        self.filter_group = group;
        let rows = self.selection.rows.clone();
        let primary = self.selection.rows.first().copied().unwrap_or(0);
        self.select_rows(song, rows, primary);
    }

    pub fn step_filter_group(&mut self, song: &Song, direction: i32) {
        let mut order = vec![filter::ALL, filter::UNSORTED, filter::AUDIO_CLIPS];
        for g in 0..song.channel_groups.len() as i32 {
            if !filter::is_builtin_name(&song.channel_groups[g as usize]) {
                order.push(g);
            }
        }
        let i = order.iter().position(|&g| g == self.filter_group).unwrap_or(0) as i32;
        let n = order.len() as i32;
        let next = ((i + if direction < 0 { -1 } else { 1 }) % n + n) % n;
        self.set_filter_group(song, order[next as usize]);
    }

    pub fn filter_name(&self, song: &Song) -> String {
        match self.filter_group {
            filter::AUDIO_CLIPS => "Audio".into(),
            filter::UNSORTED => "Unsorted".into(),
            g if g >= 0 && (g as usize) < song.channel_groups.len() => filter::shown_name(&song.channel_groups[g as usize]),
            _ => "All".into(),
        }
    }

    // --- layout ---------------------------------------------------------------------------------------------------

    pub fn name_left(&self) -> i32 {
        MUTE_WIDTH + 2 * KNOB_WIDTH + if self.show_mixer_selectors { ROUTE_WIDTH } else { 0 } + 2
    }

    pub fn select_left(&self) -> i32 {
        self.name_left() + self.name_width + 4
    }

    pub fn grid_left(&self) -> i32 {
        self.select_left() + SELECT_WIDTH + 8
    }

    pub fn width_for_steps(&self, song: &Song, max_steps: i32) -> i32 {
        self.grid_left() + self.num_steps(song).min(max_steps) * STEP_WIDTH + 8
    }

    pub fn natural_width(&self, song: &Song) -> i32 {
        self.grid_left() + self.num_steps(song) * STEP_WIDTH + 8
    }

    /// FL's Channel button width: 150 px at 100 %, growing 1.05 of the excess per percent.
    pub fn width_for_percent(percent: i32) -> i32 {
        let p = percent.clamp(100, 400) as f64;
        (150.0 * (1.0 + 1.05 * (p / 100.0 - 1.0))).round() as i32
    }

    /// `percent` 0 = size to fit the longest name (measured by `text_width`, the host's font).
    pub fn set_button_width(&mut self, song: &Song, percent: i32, text_width: impl Fn(&str) -> i32) {
        self.button_width_percent = if percent <= 0 { 0 } else { percent.clamp(100, 400) };
        if self.button_width_percent > 0 {
            self.name_width = Self::width_for_percent(self.button_width_percent);
        } else {
            let widest = song.channels.iter().map(|c| text_width(&c.name)).max().unwrap_or(0);
            self.name_width = (widest + 34).clamp(Self::width_for_percent(100), Self::width_for_percent(400));
        }
    }

    pub fn refresh_zip_layout(&mut self, song: &Song) {
        let channels = &song.channels;
        if !channels.iter().any(|c| c.zipped) {
            self.zip_layout = zip::Layout::default();
            return;
        }
        let zipped: Vec<bool> = channels.iter().map(|c| c.zipped).collect();
        let shown: Vec<bool> = (0..channels.size() as i32).map(|r| self.is_shown(song, r)).collect();
        self.zip_layout = zip::layout(&zipped, &shown, ROW_HEIGHT, 4);
    }

    fn is_zipped(&self, row: i32) -> bool {
        !self.zip_layout.slot.is_empty() && row >= 0 && (row as usize) < self.zip_layout.slot.len() && self.zip_layout.slot[row as usize] >= 0
    }

    pub fn zip_bar(&self, row: i32) -> Rect {
        if !self.is_zipped(row) {
            return Rect::default();
        }
        let slot = self.zip_layout.slot[row as usize];
        let top = self.row_y(row);
        let height = ROW_HEIGHT / 2;
        Rect::new(
            self.sticky_x + self.name_left() + slot * (self.name_width + zip::BAR_GAP),
            top + (height - zip::BAR_HEIGHT) / 2,
            self.name_width,
            zip::BAR_HEIGHT,
        )
    }

    pub fn zip_bar_at(&self, row: i32, x: i32) -> i32 {
        if !self.is_zipped(row) {
            return -1;
        }
        zip::bar_at(&self.zip_layout, self.zip_layout.first[row as usize], x, self.sticky_x + self.name_left(), self.name_width)
    }

    pub fn zip_strip_for_snapshot(&self, row: i32) -> Option<Rect> {
        if !self.is_zipped(row) {
            return None;
        }
        Some(Rect::new(0, self.row_y(row), self.width, ROW_HEIGHT / 2))
    }

    pub fn zip_selected(&mut self, song: &mut Song) {
        let rows = self.selection.rows.clone();
        if rows.is_empty() {
            return;
        }
        for r in rows {
            if r >= 0 && (r as usize) < song.channels.size() {
                song.channels[r as usize].zipped = true;
            }
        }
        self.update_size(song);
    }

    pub fn unzip_all(&mut self, song: &mut Song) {
        if !song.channels.iter().any(|c| c.zipped) {
            return;
        }
        for c in song.channels.edit().iter_mut() {
            c.zipped = false;
        }
        self.update_size(song);
    }

    pub fn unzip(&mut self, song: &mut Song, row: i32) {
        if row < 0 || row as usize >= song.channels.size() || !song.channels[row as usize].zipped {
            return;
        }
        song.channels[row as usize].zipped = false;
        self.update_size(song);
    }

    pub fn refresh_automation_rows(&mut self, song: &Song) {
        self.auto_rows = if automation::shown_under(song, self.filter_group) { automation::rows(song) } else { Vec::new() };
        self.auto_before = automation::rows_before(song, &self.auto_rows);
        self.auto_selected.retain(|a| self.auto_rows.iter().any(|r| r.automation == *a));
        if self.auto_selected.is_empty() {
            self.auto_only = false;
        }
    }

    /// The row the graph lane belongs to (the primary selection), -1 when hidden.
    pub fn graph_row(&self, song: &Song) -> i32 {
        let count = song.channels.size() as i32;
        let row = if self.graph_lanes && count > 0 {
            self.selection.rows.first().copied().unwrap_or(0).clamp(0, count - 1)
        } else {
            -1
        };
        if row >= 0 && self.is_shown(song, row) && !self.is_zipped(row) { row } else { -1 }
    }

    pub fn row_y(&self, row: i32) -> i32 {
        let base = self.base_row_y(row);
        if self.auto_before.is_empty() || row < 0 {
            return base;
        }
        base + self.auto_before[row.min(self.auto_before.len() as i32 - 1) as usize] * ROW_HEIGHT
    }

    fn base_row_y(&self, row: i32) -> i32 {
        // (the graph lane needs the song; callers refresh it in update_size)
        let offset = if self.graph_lane_row >= 0 && row > self.graph_lane_row { LANE_HEIGHT } else { 0 };
        let count = self.zip_layout.top.len() as i32 - 1;
        if count >= 0 && row >= 0 {
            if row <= count {
                return self.zip_layout.top[row as usize] + offset;
            }
            return self.zip_layout.top[count as usize] + (row - count) * ROW_HEIGHT + offset;
        }
        let index = self.visible_index_of.get(row.max(0) as usize).copied().unwrap_or(row.max(0));
        4 + index * ROW_HEIGHT + offset
    }

    pub fn row_at_y(&self, song: &Song, y: i32) -> i32 {
        if y < 4 {
            return -1;
        }
        let mut y = y;
        if !self.auto_rows.is_empty() {
            let mut above = 0;
            for i in 0..self.auto_rows.len() {
                let top = self.automation_row_top(i as i32);
                if y >= top + ROW_HEIGHT {
                    above += 1;
                } else {
                    if y >= top {
                        return self.auto_rows[i].gap;
                    }
                    break;
                }
            }
            y -= above * ROW_HEIGHT;
        }
        let lane = self.graph_lane_row;
        if lane >= 0 {
            let lane_top = self.base_row_y(lane) + ROW_HEIGHT;
            if y >= lane_top && y < lane_top + LANE_HEIGHT {
                return lane;
            }
            if y >= lane_top + LANE_HEIGHT {
                y -= LANE_HEIGHT;
            }
        }
        if !self.zip_layout.top.is_empty() {
            return zip::row_at(&self.zip_layout, y, ROW_HEIGHT);
        }
        let index = (y - 4) / ROW_HEIGHT;
        if self.filter_group == filter::ALL {
            return index;
        }
        let count = song.channels.size() as i32;
        let mut seen = 0;
        for r in 0..count {
            if self.is_shown(song, r) && seen == index {
                return r;
            }
            if self.is_shown(song, r) {
                seen += 1;
            }
        }
        count + (index - seen)
    }

    pub fn lane_bounds(&self) -> Rect {
        if self.graph_lane_row < 0 {
            return Rect::default();
        }
        Rect::new(0, self.row_y(self.graph_lane_row) + ROW_HEIGHT, self.width, LANE_HEIGHT)
    }

    pub fn row_bounds(&self, row: i32) -> Rect {
        Rect::new(0, self.row_y(row), self.width, ROW_HEIGHT)
    }

    pub fn step_bounds(&self, row: i32, step: i32) -> Rect {
        Rect::new(self.grid_left() + step * STEP_WIDTH + 1, self.row_y(row) + 5, STEP_WIDTH - 3, ROW_HEIGHT - 10)
    }

    pub fn preview_mute_bounds(&self, row: i32) -> Rect {
        let y = self.row_y(row) + ROW_HEIGHT / 2 - 5;
        Rect::new(self.select_left() - 18, y, 10, 10)
    }

    // --- loop column ----------------------------------------------------------------------------------------------

    pub fn loop_steps_of(&self, song: &Song, row: i32) -> i32 {
        if song.patterns.is_empty() || row < 0 || row as usize >= song.channels.size() {
            return 0;
        }
        let p = song.active_pattern();
        if !p.loop_on {
            return 0;
        }
        let length = p.effective_length(song.meter());
        let loop_len = loops::loop_length(p, row, loops::effective_setting(p, row), length, song.meter());
        if loop_len > 0 && loop_len < length { (loop_len / lynx_core::song::meter::TICKS_PER_STEP) as i32 } else { 0 }
    }

    pub fn advanced_loop_shown(&self) -> bool {
        // (the C++ asks the song's loop type; advanced looping shows the column)
        self.loop_column
    }

    pub fn loop_box_bounds(&self, row: i32) -> Rect {
        Rect::new(self.width - LOOP_COLUMN_WIDTH, self.row_y(row) + 4, LOOP_COLUMN_WIDTH - 6, ROW_HEIGHT - 8)
    }

    pub fn set_loop_point(&mut self, song: &mut Song, row: i32, setting: i32) {
        if row < 0 || row as usize >= song.channels.size() || song.patterns.is_empty() {
            return;
        }
        let p = &mut song.patterns[song.current_pattern.max(0) as usize];
        loops::set_setting(p, row, setting);
    }

    // --- hit test -------------------------------------------------------------------------------------------------

    pub fn automation_row_top(&self, i: i32) -> i32 {
        // the channel rows above its gap (the graph lane and the zipped strips included) and the automation rows before it
        self.base_row_y(self.auto_rows[i as usize].gap) + i * ROW_HEIGHT
    }

    pub fn automation_row_at(&self, y: i32) -> i32 {
        for i in 0..self.auto_rows.len() as i32 {
            let top = self.automation_row_top(i as i32);
            if y < top {
                return -1;
            }
            if y < top + ROW_HEIGHT {
                return i;
            }
        }
        -1
    }

    pub fn automation_row_bounds(&self, automation: i32) -> Rect {
        for i in 0..self.auto_rows.len() as i32 {
            if self.auto_rows[i as usize].automation == automation {
                return Rect::new(0, self.automation_row_top(i), self.width, ROW_HEIGHT);
            }
        }
        Rect::default()
    }

    pub fn area_at(&self, song: &Song, x: i32, y: i32) -> (Area, i32) {
        let channels = song.channels.size() as i32;
        let rack_x = x;
        let mut x = x;
        if x < self.sticky_x + self.grid_left() {
            x -= self.sticky_x;
        }
        let auto_row = if self.auto_rows.is_empty() { -1 } else { self.automation_row_at(y) };
        if auto_row >= 0 {
            let row = self.auto_rows[auto_row as usize].automation;
            if x < MUTE_WIDTH {
                return (Area::AutoMute, row);
            }
            if x < MUTE_WIDTH + KNOB_WIDTH {
                return (Area::AutoMin, row);
            }
            if x < MUTE_WIDTH + 2 * KNOB_WIDTH {
                return (Area::AutoMax, row);
            }
            if x < self.name_left() {
                return (Area::AutoRow, row);
            }
            if x < self.select_left() {
                return (Area::AutoName, row);
            }
            if x < self.grid_left() {
                return (Area::AutoSelect, row);
            }
            let step = (x - self.grid_left()) / STEP_WIDTH;
            return (if step >= 0 && step < self.shown_steps(song) && !self.piano_roll_view { Area::AutoStep } else { Area::AutoRow }, row);
        }
        let mut row = self.row_at_y(song, y);
        if row < 0 || row > channels {
            return (Area::None, row);
        }
        if self.is_zipped(row) {
            let bar = self.zip_bar_at(row, rack_x);
            if bar >= 0 {
                row = bar;
                return (Area::Zipped, row);
            }
            return (Area::None, row);
        }
        if self.lane_bounds().contains(x, y) {
            return (if x < self.grid_left() { Area::LaneLevels } else { Area::Lane }, row);
        }
        if row == channels {
            let box_ = layout::add_channel_box(self.name_left(), self.name_width, self.row_y(row), ROW_HEIGHT);
            return (if box_.contains(x, y) { Area::AddRow } else { Area::None }, row);
        }
        if self.advanced_loop_shown() && x >= self.loop_box_bounds(row).x - 3 {
            return (if self.loop_box_bounds(row).expanded(2, 3).contains(x, y) { Area::Loop } else { Area::None }, row);
        }
        let area = if x < MUTE_WIDTH {
            Area::Mute
        } else if x < MUTE_WIDTH + KNOB_WIDTH {
            Area::Pan
        } else if x < MUTE_WIDTH + 2 * KNOB_WIDTH {
            Area::Volume
        } else if x < self.name_left() {
            Area::Route
        } else if x < self.select_left() {
            Area::Name
        } else if x < self.grid_left() {
            Area::Select
        } else {
            Area::Grid
        };
        (area, row)
    }

    /// The knob / route box under the mouse (value tip).
    pub fn control_bounds(&self, area: Area, row: i32) -> Rect {
        let y = self.row_y(row);
        match area {
            Area::Mute | Area::AutoMute => Rect::new(2, y + 7, MUTE_WIDTH - 6, ROW_HEIGHT - 14),
            Area::Pan | Area::AutoMin => Rect::new(MUTE_WIDTH, y + 4, KNOB_WIDTH, ROW_HEIGHT - 8),
            Area::Volume | Area::AutoMax => Rect::new(MUTE_WIDTH + KNOB_WIDTH, y + 4, KNOB_WIDTH, ROW_HEIGHT - 8),
            Area::Route => Rect::new(MUTE_WIDTH + 2 * KNOB_WIDTH, y + 5, ROUTE_WIDTH, ROW_HEIGHT - 10),
            _ => Rect::default(),
        }
    }

    pub fn selector_bounds(&self, row: i32) -> Rect {
        Rect::new(self.select_left(), self.row_y(row) + 4, SELECT_WIDTH, ROW_HEIGHT - 8)
    }

    pub fn set_hover(&mut self, area: Area, row: i32, step: i32) {
        self.hover_area = area;
        self.hover_row = row;
        self.hover_step = step;
    }

    // --- selection state machine ----------------------------------------------------------------------------------

    pub fn select_rows(&mut self, song: &Song, mut rows: Vec<i32>, mut primary: i32) {
        if !self.keep_auto_selection {
            self.auto_selected.clear();
        }
        self.auto_only = false;
        filter::keep_shown(song, self.filter_group, &mut rows, &mut primary);
        self.selection.rows = rows;
        self.primary = primary;
    }

    pub fn click_selector(&mut self, song: &Song, row: i32, mods: Mods) {
        let mut selection = self.selection.clone();
        let adds = mods.ctrl || mods.popup;
        if adds && self.auto_only {
            selection.select_only(row);
        } else if mods.shift {
            selection.extend_to(row);
        } else if adds {
            selection.toggle(row);
        } else {
            selection.select_only(row);
        }
        let primary = if selection.contains(row) { row } else { selection.rows.first().copied().unwrap_or(row) };
        self.keep_auto_selection = adds;
        self.selection = selection;
        self.select_rows(song, self.selection.rows.clone(), primary);
        self.keep_auto_selection = false;
    }

    pub fn select_relative(&mut self, song: &Song, delta: i32, extend: bool) {
        let count = song.channels.size() as i32;
        if count == 0 {
            return;
        }
        let mut row = (self.primary + delta).clamp(0, count - 1);
        while !self.is_shown(song, row) && row + if delta < 0 { -1 } else { 1 } >= 0 && row + if delta < 0 { -1 } else { 1 } < count {
            row += if delta < 0 { -1 } else { 1 };
        }
        if !self.is_shown(song, row) {
            return;
        }
        if extend {
            let mut selection = self.selection.clone();
            selection.extend_to(row);
            self.select_rows(song, selection.rows, row);
        } else {
            self.selection.anchor = row;
            self.select_rows(song, vec![row], row);
        }
    }

    pub fn select_all(&mut self, song: &Song) {
        let mut selection = ChannelSelection::default();
        selection.select_all(song.channels.size() as i32);
        let primary = self.selection.rows.first().copied().unwrap_or(0);
        self.select_rows(song, selection.rows, primary);
    }

    pub fn click_automation_selector(&mut self, automation: i32, mods: Mods) {
        if mods.ctrl || mods.popup || mods.shift {
            match self.auto_selected.binary_search(&automation) {
                Ok(i) => {
                    self.auto_selected.remove(i);
                }
                Err(i) => self.auto_selected.insert(i, automation),
            }
            if self.auto_selected.is_empty() {
                self.auto_only = false;
            }
        } else {
            self.auto_selected = vec![automation];
            self.auto_only = true;
        }
    }

    pub fn move_selected(&mut self, song: &mut Song, delta: i32) -> bool {
        if self.auto_only && !self.auto_selected.is_empty() {
            return self.move_selected_automations(song, delta);
        }
        let rows = self.selection.rows.clone();
        let primary = self.primary;
        let primary_index = rows.iter().position(|&r| r == primary).unwrap_or(0) as i32;
        if !self.auto_rows.is_empty() {
            let pass = automation::pass_for(song, &rows, delta);
            if pass.0 >= 0 {
                if (pass.0 as usize) < song.automations.size() {
                    song.automations[pass.0 as usize].rack_slot = pass.1;
                }
                self.update_size(song);
                return true;
            }
        }
        let mut after = rows;
        let moved = move_channels(song, &mut after, delta);
        if !moved {
            return false;
        }
        let new_primary = after.get(primary_index as usize).copied().unwrap_or_else(|| after.first().copied().unwrap_or(0));
        self.selection.anchor = (self.selection.anchor + delta).clamp(0, (song.channels.size() as i32 - 1).max(0));
        self.select_rows(song, after, new_primary);
        true
    }

    fn move_selected_automations(&mut self, song: &mut Song, delta: i32) -> bool {
        let count = song.channels.size() as i32;
        for &a in &self.auto_selected {
            if a < 0 || a as usize >= song.automations.size() {
                return false;
            }
            let gap = automation::gap_of(song, &song.automations[a as usize]);
            if (delta < 0 && gap <= 0) || (delta > 0 && gap >= count) {
                return false;
            }
        }
        for &a in &self.auto_selected {
            automation::move_row(song, a, delta);
        }
        self.update_size(song);
        true
    }

    pub fn clone_selected(&mut self, song: &mut Song) {
        let rows = self.selection.rows.clone();
        let mut clones = Vec::new();
        for &r in rows.iter().rev() {
            clone_channel(song, r);
        }
        for (i, &r) in rows.iter().enumerate() {
            clones.push(r + i as i32 + 1);
        }
        if !clones.is_empty() {
            let first = clones[0];
            self.select_rows(song, clones, first);
        }
    }

    pub fn delete_selected(&mut self, song: &mut Song) {
        let only_automations = self.auto_only;
        if !self.auto_selected.is_empty() {
            for &a in self.auto_selected.iter().rev() {
                song.remove_automation(a);
            }
            self.auto_selected.clear();
            self.auto_only = false;
            self.update_size(song);
        }
        if only_automations {
            return;
        }
        let rows = self.selection.rows.clone();
        let count = song.channels.size() as i32;
        if rows.is_empty() || rows.len() as i32 >= count {
            return;
        }
        let first = rows[0];
        remove_channels(song, rows);
        let row = first.clamp(0, (song.channels.size() as i32 - 1).max(0));
        self.select_rows(song, vec![row], row);
    }

    pub fn toggle_mute(&self, song: &mut Song, channel: i32) {
        if channel >= 0 && (channel as usize) < song.channels.size() {
            let c = &mut song.channels[channel as usize];
            c.muted = !c.muted;
        }
    }

    pub fn toggle_solo_lock(&self, song: &mut Song, channel: i32) {
        if channel >= 0 && (channel as usize) < song.channels.size() {
            let c = &mut song.channels[channel as usize];
            c.solo_lock = !c.solo_lock;
        }
    }

    pub fn set_swing_mix_of_selected(&self, song: &mut Song, channel: i32) {
        if channel < 0 || channel as usize >= song.channels.size() {
            return;
        }
        let mix = song.channels[channel as usize].swing_mix;
        let rows = self.selection.rows.clone();
        for r in rows {
            if r >= 0 && (r as usize) < song.channels.size() {
                song.channels[r as usize].swing_mix = mix;
            }
        }
    }

    /// Ctrl+C: the selected channels' steps (from the first selected channel).
    pub fn copy_selected(&mut self, song: &Song) {
        if song.patterns.is_empty() {
            self.step_clipboard = ChannelStepsClipboard::default();
            return;
        }
        let rows = self.selection.rows.clone();
        self.step_clipboard = copy_channel_steps(song.active_pattern(), &rows, song.channels.size() as i32);
    }

    /// Ctrl+X: copy, then take the notes away (the loop points stay). False when there was nothing to cut.
    pub fn cut_selected(&mut self, song: &mut Song) -> bool {
        self.copy_selected(song);
        if song.patterns.is_empty() {
            return false;
        }
        let rows = self.selection.rows.clone();
        clear_channel_steps(song.active_pattern_mut(), &rows)
    }

    /// Ctrl+V: the clipboard from the first selected channel; a copied-but-empty slot clears its target.
    pub fn paste_selected(&mut self, song: &mut Song) -> bool {
        if self.step_clipboard.empty() || self.selection.rows.is_empty() || song.patterns.is_empty() {
            return false;
        }
        let rows = self.selection.rows.clone();
        let clipboard = self.step_clipboard.clone();
        let count = song.channels.size() as i32;
        paste_channel_steps(song.active_pattern_mut(), &clipboard, &rows, count)
    }

    /// Rotates every selected channel's steps inside the pattern.
    pub fn rotate_selected(&mut self, song: &mut Song, steps: i32) {
        if song.patterns.is_empty() {
            return;
        }
        let rows = self.selection.rows.clone();
        let length = pattern_steps(song, song.active_pattern());
        let pattern = song.active_pattern_mut();
        for row in rows {
            rotate_steps(pattern, row, steps, length);
        }
    }

    /// Fills every selected channel every `every` steps.
    pub fn fill_selected(&mut self, song: &mut Song, every: i32) {
        if song.patterns.is_empty() {
            return;
        }
        let rows = self.selection.rows.clone();
        let count = song.channels.size() as i32;
        let length = pattern_steps(song, song.active_pattern());
        let pattern = song.active_pattern_mut();
        for row in rows {
            if row >= 0 && row < count {
                fill_every_steps(pattern, row, every, length, 0);
            }
        }
    }

    /// Sorts the channels and selects the first row (FL's Sort by name / colour / insert / type).
    pub fn sort_channels(&mut self, song: &mut Song, by: ChannelSort) {
        let order = channel_sort_order(song, by);
        permute_channels(song, &order);
        self.select_rows(song, vec![0], 0);
    }

    /// Selects the channels no pattern or audio clip uses; empty when every channel is used.
    pub fn select_unused(&mut self, song: &Song) -> Vec<i32> {
        let unused = unused_channels(song);
        if let Some(&first) = unused.first() {
            self.select_rows(song, unused.clone(), first);
        }
        unused
    }

    /// Whether a gesture on `row` acts on every selected channel.
    pub fn acts_on_selection(&self, row: i32, control: group::Control, shift: bool) -> bool {
        group::acts(&self.selection.rows, row, control, shift)
    }

    // --- update / size --------------------------------------------------------------------------------------------

    pub fn update_size(&mut self, song: &Song) {
        self.refresh_zip_layout(song);
        self.refresh_automation_rows(song);
        self.graph_lane_row = self.graph_row(song);
        self.visible_index_of = (0..=song.channels.size() as i32).map(|r| self.visible_index(song, r)).collect();
        self.loop_column = song.patterns.first().map(|p| p.loop_on).unwrap_or(false);
        let rows = self.shown_count(song) + 1;
        self.ghost_steps = 0;
        let loop_column = if self.advanced_loop_shown() { LOOP_COLUMN_WIDTH } else { 0 };
        if self.width > 0 {
            self.ghost_steps = ((self.width - self.grid_left() - 8 - loop_column) / STEP_WIDTH - self.num_steps(song)).max(0);
        }
        self.width = self.grid_left() + self.shown_steps(song) * STEP_WIDTH + 8 + loop_column;
        self.height = (if self.zip_layout.top.is_empty() { rows * ROW_HEIGHT } else { self.zip_layout.total })
            + self.auto_rows.len() as i32 * ROW_HEIGHT
            + 8
            + if self.graph_lane_row >= 0 { LANE_HEIGHT } else { 0 };
    }

    /// Sets the visible width (the viewport's), then lays out.
    pub fn set_width(&mut self, song: &Song, width: i32) {
        self.width = width;
        self.update_size(song);
    }

    // --- paint mode -----------------------------------------------------------------------------------------------

    pub fn begin_paint(&mut self, row: i32, step: i32, add: bool) {
        self.paint_mode = if add { PaintMode::Add } else { PaintMode::Remove };
        self.last_painted_row = row;
        self.last_painted_step = step;
    }

    pub fn end_paint(&mut self) {
        self.paint_mode = PaintMode::None;
        self.last_painted_row = -1;
        self.last_painted_step = -1;
    }

    /// A drag over the steps: (row, step) when it is a new cell, else None.
    pub fn paint_to(&mut self, row: i32, step: i32) -> Option<(i32, i32)> {
        if self.paint_mode == PaintMode::None || step == self.last_painted_step && row == self.last_painted_row {
            return None;
        }
        self.last_painted_row = row;
        self.last_painted_step = step;
        Some((row, step))
    }

    pub fn cell_has_note(song: &Song, channel: i32, step: i32) -> bool {
        let p = song.active_pattern();
        let from = step as i64 * lynx_core::song::meter::TICKS_PER_STEP;
        let to = from + lynx_core::song::meter::TICKS_PER_STEP;
        p.notes.iter().any(|n| n.channel == channel && n.start >= from && n.start < to && !n.muted)
    }

    pub fn channel_hits_now(&self, song: &Song, row: i32, playhead_step: i32) -> bool {
        if playhead_step < 0 || playhead_step >= self.num_steps(song) {
            return false;
        }
        let p = song.active_pattern();
        let loop_steps = self.loop_steps_of(song, row);
        let step = if loop_steps > 0 && playhead_step >= loop_steps { playhead_step % loop_steps } else { playhead_step };
        p.has_step(row, step) || Self::cell_has_note(song, row, step)
    }

    /// The channel under a file drag: the row's channel, or a new channel below the last one.
    pub fn file_drop_at(&self, song: &Song, y: i32) -> i32 {
        let row = self.row_at_y(song, y);
        let count = song.channels.size() as i32;
        if row < 0 {
            NO_DROP
        } else if row >= count {
            NEW_CHANNEL_DROP
        } else {
            row
        }
    }

    /// The drawing commands of one channel row: its background, the controls, the name, the selector and its step
    /// keycaps (lit where the pattern has a step or a note). The host runs them.
    pub fn paint_row(&self, song: &Song, row: i32, look: &RowLook, host: &mut dyn RenderHost) -> Rect {
        let bounds = self.row_bounds(row);
        host.fill_rect(bounds, look.background);
        for (area, w) in [(Area::Mute, MUTE_WIDTH), (Area::Pan, KNOB_WIDTH), (Area::Volume, KNOB_WIDTH), (Area::Route, ROUTE_WIDTH)] {
            if area == Area::Route && !self.show_mixer_selectors {
                continue;
            }
            let _ = w;
            host.fill_rect(self.control_bounds(area, row), look.control);
        }
        host.draw_text(self.name_left() + 4, bounds.y + ROW_HEIGHT / 2, Self::channel_name(song, row), look.text);
        host.fill_rect(self.selector_bounds(row), look.control);
        let pattern = song.active_pattern();
        for step in 0..self.num_steps(song) {
            let lit = pattern.has_step(row, step) || Self::cell_has_note(song, row, step);
            host.fill_rect(self.step_bounds(row, step), if lit { look.step_on } else { look.step_off });
        }
        bounds
    }

    pub fn channel_name(song: &Song, row: i32) -> &str {
        if row >= 0 && (row as usize) < song.channels.size() { &song.channels[row as usize].name } else { "" }
    }

    pub fn add_channel(&mut self, song: &mut Song, channel: ChannelDef, insert: i32) -> i32 {
        let index = lynx_core::song::rackops::add_channel_routed(song, channel, insert);
        self.select_rows(song, vec![index], index);
        index
    }

    /// The meter the rack's steps use.
    pub fn meter(song: &Song) -> Meter {
        song.meter()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use lynx_core::song::ChannelDef;

    fn song_with(names: &[&str]) -> Song {
        let mut s = Song::default();
        for n in names {
            s.channels.push(ChannelDef { name: (*n).into(), ..Default::default() });
        }
        s
    }

    #[test]
    fn layout_columns_follow_the_visible_controls() {
        let mut r = ChannelRack::default();
        assert_eq!(r.name_left(), 26 + 56 + 30 + 2);
        assert_eq!(r.select_left(), r.name_left() + 150 + 4);
        assert_eq!(r.grid_left(), r.select_left() + 12 + 8);
        r.show_mixer_selectors = false;
        assert_eq!(r.name_left(), 26 + 56 + 2);
    }

    #[test]
    fn button_width_percent_matches_fl() {
        assert_eq!(ChannelRack::width_for_percent(100), 150);
        assert_eq!(ChannelRack::width_for_percent(200), 308);
        assert_eq!(ChannelRack::width_for_percent(400), 623);
        assert_eq!(ChannelRack::width_for_percent(50), 150);
        assert_eq!(ChannelRack::width_for_percent(999), 623);
        let song = song_with(&["Kick", "A very long channel name"]);
        let mut r = ChannelRack::default();
        r.set_button_width(&song, 0, |s| s.len() as i32 * 8);
        assert_eq!(r.name_width, (24 * 8 + 34).clamp(150, 623));
        r.set_button_width(&song, 300, |_| 0);
        assert_eq!(r.name_width, ChannelRack::width_for_percent(300));
    }

    #[test]
    fn row_hit_testing_walks_the_shown_channels() {
        let mut r = ChannelRack::default();
        let song = song_with(&["A", "B", "C"]);
        r.set_width(&song, 800);
        assert_eq!(r.row_at_y(&song, 0), -1);
        assert_eq!(r.row_at_y(&song, 4), 0);
        assert_eq!(r.row_at_y(&song, 33), 0);
        assert_eq!(r.row_at_y(&song, 34), 1);
        assert_eq!(r.row_at_y(&song, 94), 3); // the add row
        assert_eq!((r.area_at(&song, 0, 4).0, r.area_at(&song, 0, 4).1), (Area::Mute, 0));
        assert_eq!(r.area_at(&song, MUTE_WIDTH, 4).0, Area::Pan);
        assert_eq!(r.area_at(&song, MUTE_WIDTH + KNOB_WIDTH, 4).0, Area::Volume);
        assert_eq!(r.area_at(&song, MUTE_WIDTH + 2 * KNOB_WIDTH, 4).0, Area::Route);
        assert_eq!(r.area_at(&song, r.name_left(), 4).0, Area::Name);
        assert_eq!(r.area_at(&song, r.select_left(), 4).0, Area::Select);
        assert_eq!(r.area_at(&song, r.grid_left(), 4).0, Area::Grid);
    }

    #[test]
    fn filter_hides_rows_from_the_hit_test_and_selection() {
        let mut r = ChannelRack::default();
        let mut song = song_with(&["A", "B", "C"]);
        song.channel_groups = vec!["Grp".into()];
        song.channels[1].group = 0;
        r.set_filter_group(&song, 0);
        assert_eq!(r.filter_name(&song), "Grp");
        assert_eq!(r.shown_count(&song), 1);
        assert_eq!(r.row_at_y(&song, 4), 1);
        r.select_rows(&song, vec![0, 1, 2], 0);
        assert_eq!(r.selection.rows, vec![1]);
        r.set_filter_group(&song, filter::ALL);
        assert_eq!(r.shown_count(&song), 3);
    }

    #[test]
    fn selector_clicks_follow_fl() {
        let mut r = ChannelRack::default();
        let song = song_with(&["A", "B", "C"]);
        r.click_selector(&song, 1, Mods::default());
        assert_eq!((r.selection.rows.clone(), r.selection.anchor), (vec![1], 1));
        r.click_selector(&song, 2, Mods { ctrl: true, ..Default::default() });
        assert_eq!(r.selection.rows, vec![1, 2]);
        r.click_selector(&song, 0, Mods { shift: true, ..Default::default() });
        assert_eq!(r.selection.rows, vec![0, 1, 2]);
        r.select_all(&song);
        assert_eq!(r.selection.rows, vec![0, 1, 2]);
        r.select_relative(&song, 1, false);
        assert_eq!(r.selection.rows, vec![1]);
    }

    #[test]
    fn zip_layout_and_bars() {
        let mut r = ChannelRack::default();
        let mut song = song_with(&["A", "B", "C"]);
        r.set_width(&song, 800);
        r.selection.rows = vec![1, 2];
        r.zip_selected(&mut song);
        assert!(song.channels[1].zipped && song.channels[2].zipped);
        assert_eq!(r.zip_layout.first[2], 1);
        let bar = r.zip_bar(1);
        assert_eq!(bar.w, r.name_width);
        assert_eq!(r.zip_bar_at(1, bar.x), 1);
        assert_eq!(r.zip_bar_at(1, bar.x + r.name_width + zip::BAR_GAP), 2);
        r.unzip(&mut song, 1);
        assert!(!song.channels[1].zipped);
        r.unzip_all(&mut song);
        assert!(r.zip_layout.top.is_empty());
    }

    #[test]
    fn automation_rows_sit_between_the_channels() {
        let mut r = ChannelRack::default();
        let mut song = song_with(&["A", "B"]);
        let mut a = lynx_core::song::automation::Automation::default();
        a.points = vec![Default::default()].into();
        a.rack_slot = 1;
        song.automations.push(a);
        r.set_width(&song, 800);
        assert_eq!(r.auto_rows.len(), 1);
        assert_eq!(r.auto_before, vec![0, 1, 1]);
        assert_eq!(r.row_y(1), 4 + ROW_HEIGHT + ROW_HEIGHT);
        assert_eq!(r.area_at(&song, 0, r.automation_row_top(0) + 2).0, Area::AutoMute);
        assert_eq!(r.area_at(&song, r.select_left(), r.automation_row_top(0) + 2).0, Area::AutoSelect);
    }

    #[test]
    fn a_row_paints_as_data() {
        use crate::render::{DisplayList, Draw};
        let mut song = song_with(&["Kick"]);
        let mut p = lynx_core::song::pattern::Pattern::default();
        p.notes.push(lynx_core::song::Note { channel: 0, start: 0, length: 240, key: 60, ..Default::default() });
        song.patterns.push(p);
        let r = ChannelRack::default();
        let look = RowLook { background: 0xff000000, control: 0xff111111, step_on: 0xffff0000, step_off: 0xff222222, text: 0xffffffff };
        let mut list = DisplayList::new(7);
        let bounds = r.paint_row(&song, 0, &look, &mut list);
        assert_eq!(bounds, Rect::new(0, 4, 0, ROW_HEIGHT));
        assert!(matches!(list.commands[0], Draw::FillRect(_, 0xff000000)));
        assert!(list.commands.iter().any(|c| matches!(c, Draw::Text { text, .. } if text == "Kick")));
        assert!(list.commands.iter().any(|c| matches!(c, Draw::FillRect(_, 0xffff0000))));
        assert!(list.commands.iter().filter(|c| matches!(c, Draw::FillRect(_, 0xff222222))).count() > 0);
    }

    #[test]
    fn paint_drag_paints_each_cell_once() {
        let mut r = ChannelRack::default();
        r.begin_paint(0, 2, true);
        assert_eq!(r.paint_to(0, 3), Some((0, 3)));
        assert_eq!(r.paint_to(0, 3), None);
        assert_eq!(r.paint_to(0, 4), Some((0, 4)));
        r.end_paint();
        assert_eq!(r.paint_to(0, 5), None);
    }

    #[test]
    fn rack170a_cut_copy_paste_selected_channels() {
        use lynx_core::song::pattern::{ChannelLoop, Pattern};

        let mut p = Pattern::default();
        let add = |p: &mut Pattern, channel: i32, start: i64, key: i32| {
            p.notes.push(lynx_core::song::Note { channel, start, key, ..Default::default() });
        };
        add(&mut p, 0, 0, 60);
        add(&mut p, 1, 96, 60);
        add(&mut p, 1, 192, 62);
        add(&mut p, 2, 48, 60);
        add(&mut p, 3, 0, 60);
        p.channel_loops.push(ChannelLoop { channel: 1, setting: ChannelLoop::NEXT_BEAT });
        p.sort_notes();

        let mut song = song_with(&["A", "B", "C", "D", "E"]);
        song.patterns.clear();
        song.patterns.push(p.clone());
        let mut r = ChannelRack::default();
        r.selection.rows = vec![3, 1];

        // the clipboard runs from the first selected channel; channel 2 was not selected: a gap
        r.copy_selected(&song);
        assert_eq!(r.step_clipboard.slots.len(), 4);
        assert!(r.step_clipboard.slots[0].copied && r.step_clipboard.slots[0].notes.len() == 2);
        assert!(r.step_clipboard.slots[0].loops && r.step_clipboard.slots[0].loop_setting == ChannelLoop::NEXT_BEAT);
        assert!(!r.step_clipboard.slots[1].copied && r.step_clipboard.slots[1].notes.is_empty());
        assert!(r.step_clipboard.slots[2].copied && r.step_clipboard.slots[2].notes.len() == 1);
        assert!(!r.step_clipboard.slots[3].copied);
        r.selection.rows.clear();
        r.copy_selected(&song);
        assert!(r.step_clipboard.empty());

        // a cut takes the notes away (the loop points stay)
        let mut cut = song.clone();
        r.selection.rows = vec![1, 3];
        assert!(r.cut_selected(&mut cut));
        assert_eq!(cut.active_pattern().notes.size(), 2);
        assert_eq!(cut.active_pattern().channel_loops.len(), 1);
        r.selection.rows = vec![4];
        assert!(!r.cut_selected(&mut cut));

        // paste at channel 2: slot 0 → channel 2 (its own note replaced, loop added), slot 1 (gap) leaves channel 3,
        // slot 2 → channel 4; nothing past the last channel
        r.selection.rows = vec![3, 1];
        r.copy_selected(&song);
        let mut pasted = song.clone();
        r.selection.rows = vec![2];
        assert!(r.paste_selected(&mut pasted));
        let count = |p: &Pattern, channel: i32| p.notes.iter().filter(|n| n.channel == channel).count();
        assert_eq!(count(pasted.active_pattern(), 2), 2);
        assert_eq!(count(pasted.active_pattern(), 3), 1);
        assert_eq!(count(pasted.active_pattern(), 4), 1);
        assert!(pasted.active_pattern().channel_loops.iter().any(|l| l.channel == 2 && l.setting == ChannelLoop::NEXT_BEAT));
        let starts: Vec<i64> = pasted.active_pattern().notes.iter().map(|n| n.start).collect();
        assert!(starts.windows(2).all(|w| w[0] <= w[1]));

        // an empty copied slot clears the target; no selection or no clipboard: nothing happens
        let mut cleared = song.clone();
        r.selection.rows = vec![4];
        r.copy_selected(&song);
        r.selection.rows = vec![0];
        assert!(r.paste_selected(&mut cleared));
        assert_eq!(count(cleared.active_pattern(), 0), 0);

        r.selection.rows = vec![3, 1];
        r.copy_selected(&song);
        let before = song.clone();
        r.selection.rows.clear();
        assert!(!r.paste_selected(&mut song));
        r.selection.rows = vec![0];
        r.step_clipboard = ChannelStepsClipboard::default();
        assert!(!r.paste_selected(&mut song));
        assert_eq!(song.active_pattern().notes.size(), before.active_pattern().notes.size());
    }

    #[test]
    fn rack170a_fill_rotate_sort_and_unused() {
        use lynx_core::song::pattern::Pattern;

        let mut song = song_with(&["kick", "Bass", "clap", "Arp"]);
        song.patterns.clear();
        song.patterns.push(Pattern::default());
        song.current_pattern = 0;
        let mut r = ChannelRack::default();

        // fill and rotate act on the selected rows only
        r.selection.rows = vec![1];
        r.fill_selected(&mut song, 4);
        let steps = |p: &Pattern, c: i32| {
            p.notes.iter().filter(|n| n.channel == c).map(|n| n.start / lynx_core::song::meter::TICKS_PER_STEP).collect::<Vec<_>>()
        };
        assert_eq!(steps(song.active_pattern(), 1), vec![0, 4, 8, 12]);
        assert!(steps(song.active_pattern(), 0).is_empty());
        r.rotate_selected(&mut song, 1);
        assert_eq!(steps(song.active_pattern(), 1), vec![1, 5, 9, 13]);

        // sort by name and select the first row
        song.channels[0].name = "kick".into();
        song.channels[1].name = "Bass".into();
        song.channels[2].name = "clap".into();
        song.channels[3].name = "Arp".into();
        r.selection.rows = vec![2, 3];
        r.sort_channels(&mut song, ChannelSort::Name);
        let names: Vec<&str> = song.channels.iter().map(|c| c.name.as_str()).collect();
        assert_eq!(names, vec!["Arp", "Bass", "clap", "kick"]);
        assert_eq!((r.selection.rows.clone(), r.primary), (vec![0], 0));

        // select unused: a pattern note and an audio clip use channels 1 and 3
        song.patterns[0].notes.clear();
        song.patterns[0].notes.push(lynx_core::song::Note { channel: 1, ..Default::default() });
        let mut clip = lynx_core::song::Clip::default();
        clip.kind = lynx_core::song::ClipKind::Audio;
        clip.channel = 3;
        song.playlist.clear();
        song.playlist.push(clip);
        assert_eq!(r.select_unused(&song), vec![0, 2]);
        assert_eq!((r.selection.rows.clone(), r.primary), (vec![0, 2], 0));
    }

    #[test]
    fn loop_steps_follow_the_pattern_loop() {
        let r = ChannelRack::default();
        let mut song = song_with(&["A"]);
        let mut p = lynx_core::song::pattern::Pattern::default();
        p.length_ticks = 4 * 960;
        p.loop_on = true;
        p.loop_mode = lynx_core::song::pattern::RackLoopMode::Advanced;
        p.notes.push(lynx_core::song::Note { channel: 0, start: 0, length: 240, key: 60, ..Default::default() });
        p.notes.push(lynx_core::song::Note { channel: 0, start: 480, length: 240, key: 60, ..Default::default() });
        loops::set_setting(&mut p, 0, 4);
        song.patterns.push(p);
        assert_eq!(r.loop_steps_of(&song, 0), 4);
        assert!(r.channel_hits_now(&song, 0, 0));
        assert!(r.channel_hits_now(&song, 0, 6)); // 6 % 4 = 2, the note at 480
    }
}
