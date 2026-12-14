//! Slice of `src/ui/PianoRollComponent.cpp` (with the parts of `core/NoteTools.h` and `core/NoteEdit.h` it needs):
//! the key rows (scales, folding, Drum Rack pads), the grid / snap laws, the roll's geometry and hit testing, selection,
//! mute / porta edits, the note-property lanes and the zoom / scroll maths. The pattern edits go through
//! `lynx-core`'s real `Pattern` / `Note` types; the final drawing stays host glue.

use crate::render::Rect;
use lynx_core::song::meter::{PPQ, TICKS_PER_STEP};
use lynx_core::song::note::Note;
use lynx_core::song::nolength;
use lynx_core::song::pattern::Pattern;
use lynx_core::pianokeys;
use lynx_platform::playlist_view::{zone_at, EdgeRules, Zone};

// --- scales and key rows (core/NoteTools.h) ---------------------------------------------------------------------------

pub struct ScaleInfo {
    pub name: &'static str,
    pub intervals: &'static [i32],
}

/// [0] = no scale.
pub const SCALES: [ScaleInfo; 9] = [
    ScaleInfo { name: "No scale", intervals: &[] },
    ScaleInfo { name: "Major", intervals: &[0, 2, 4, 5, 7, 9, 11] },
    ScaleInfo { name: "Natural minor", intervals: &[0, 2, 3, 5, 7, 8, 10] },
    ScaleInfo { name: "Harmonic minor", intervals: &[0, 2, 3, 5, 7, 8, 11] },
    ScaleInfo { name: "Major pentatonic", intervals: &[0, 2, 4, 7, 9] },
    ScaleInfo { name: "Minor pentatonic", intervals: &[0, 3, 5, 7, 10] },
    ScaleInfo { name: "Blues", intervals: &[0, 3, 5, 6, 7, 10] },
    ScaleInfo { name: "Dorian", intervals: &[0, 2, 3, 5, 7, 9, 10] },
    ScaleInfo { name: "Phrygian", intervals: &[0, 1, 3, 5, 7, 8, 10] },
];

pub fn in_scale(key: i32, root: i32, scale: i32) -> bool {
    if scale <= 0 || scale as usize >= SCALES.len() {
        return true;
    }
    let degree = ((key - root) % 12 + 12) % 12;
    SCALES[scale as usize].intervals.contains(&degree)
}

/// The in-scale key nearest to `key` (a tie goes down); `key` itself without a scale. Stays in 0..127.
pub fn snap_to_scale(key: i32, root: i32, scale: i32) -> i32 {
    let key = key.clamp(0, 127);
    if scale <= 0 || scale as usize >= SCALES.len() {
        return key;
    }
    for d in 0..12 {
        if key - d >= 0 && in_scale(key - d, root, scale) {
            return key - d;
        }
    }
    key
}

/// FL's Piano Roll key rows, top to bottom. "Fold to scale" keeps only the in-scale keys.
#[derive(Clone, Debug)]
pub struct KeyRows {
    pub key_of_row: [i32; 128],
    /// -1 = folded away
    pub row_of_key: [i32; 128],
    pub count: i32,
}

impl Default for KeyRows {
    fn default() -> Self {
        let mut r = Self { key_of_row: [0; 128], row_of_key: [-1; 128], count: 128 };
        for key in (0..128).rev() {
            r.row_of_key[key as usize] = 127 - key;
            r.key_of_row[(127 - key) as usize] = key;
        }
        r
    }
}

impl KeyRows {
    pub fn shown(&self, key: i32) -> bool {
        (0..128).contains(&key) && self.row_of_key[key as usize] >= 0
    }

    /// The key `rows` rows above (+) or below (−) `key` (the nearest shown key for a folded one), clamped to the rows.
    pub fn step(&self, key: i32, rows: i32) -> i32 {
        let key = key.clamp(0, 127);
        if self.count <= 0 {
            return key;
        }
        let mut row = self.row_of_key[key as usize];
        let mut rows = rows;
        if row < 0 {
            // a folded key sits between two rows: one step reaches the shown key above or below it
            let mut above = key;
            while above < 127 && self.row_of_key[above as usize] < 0 {
                above += 1;
            }
            row = if self.row_of_key[above as usize] >= 0 { self.row_of_key[above as usize] } else { -1 };
            if rows > 0 {
                rows -= 1;
            } else if rows == 0 {
                row = row.max(0);
            }
        }
        self.key_of_row[(row - rows).clamp(0, self.count - 1) as usize]
    }
}

pub fn key_rows(root: i32, scale: i32, fold: bool) -> KeyRows {
    let mut rows = KeyRows { count: 0, ..KeyRows::default() };
    for key in (0..128).rev() {
        let shown = !fold || scale <= 0 || in_scale(key, root, scale);
        rows.row_of_key[key as usize] = if shown { rows.count } else { -1 };
        if shown {
            rows.key_of_row[rows.count as usize] = key;
            rows.count += 1;
        }
    }
    rows
}

/// Rows of these keys only, highest at the top; every key when `keys` is empty.
pub fn key_rows_of(keys: &[i32]) -> KeyRows {
    if keys.is_empty() {
        return key_rows(0, 0, false);
    }
    let mut shown = [false; 128];
    for &k in keys {
        if (0..128).contains(&k) {
            shown[k as usize] = true;
        }
    }
    let mut rows = KeyRows { count: 0, ..KeyRows::default() };
    for key in (0..128).rev() {
        rows.row_of_key[key as usize] = if shown[key as usize] { rows.count } else { -1 };
        if shown[key as usize] {
            rows.key_of_row[rows.count as usize] = key;
            rows.count += 1;
        }
    }
    rows
}

// --- grid (core/NoteEdit.h) -------------------------------------------------------------------------------------------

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

/// The finest usual grid step whose width is at least `min_pixels` (the "Screen" grid).
pub fn screen_step(pixels_per_tick: f64, bar: i64, min_pixels: f64) -> i64 {
    for step in [TICKS_PER_STEP / 4, TICKS_PER_STEP / 2, TICKS_PER_STEP, PPQ] {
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

// --- gestures (core/EditorGestures.h) ---------------------------------------------------------------------------------

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum EditTool {
    Pencil,
    Brush,
    DrumPaint,
    Lasso,
    Eraser,
    Mute,
    Knife,
    Zoom,
    Listen,
    Slip,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Target {
    #[default]
    Empty,
    Item,
    LeftEdge,
    RightEdge,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Action {
    None,
    Create,
    Paint,
    Move,
    CopyMove,
    ResizeRight,
    ResizeLeft,
    ToggleSelect,
    BoxSelect,
    Erase,
    ToggleMute,
    Slice,
    ZoomRange,
    Listen,
}

#[derive(Clone, Copy, Debug, Default)]
pub struct Mods {
    pub shift: bool,
    pub ctrl: bool,
    pub alt: bool,
}

pub fn target_for(zone: Zone) -> Target {
    match zone {
        Zone::Body => Target::Item,
        Zone::LeftEdge => Target::LeftEdge,
        Zone::RightEdge => Target::RightEdge,
        Zone::Outside => Target::Empty,
    }
}

/// The action of a left press with `tool` on `target` (the Piano roll's half of FL's laws; the Playlist's extras are
/// not here).
pub fn left_action(tool: EditTool, target: Target, mods: Mods) -> Action {
    let on_item = target != Target::Empty;
    if mods.ctrl {
        return if on_item && mods.shift { Action::ToggleSelect } else { Action::BoxSelect };
    }
    let painter = matches!(tool, EditTool::Brush | EditTool::DrumPaint);
    if tool == EditTool::Lasso || (!on_item && mods.shift && !painter) {
        return Action::BoxSelect;
    }
    match tool {
        EditTool::Eraser => return Action::Erase,
        EditTool::Mute => return Action::ToggleMute,
        EditTool::Knife => return Action::Slice,
        EditTool::Zoom => return Action::ZoomRange,
        EditTool::Listen => return Action::Listen,
        EditTool::Slip => return Action::None,
        _ => {}
    }
    match target {
        Target::Item => {
            if mods.shift {
                Action::CopyMove
            } else {
                Action::Move
            }
        }
        Target::RightEdge => Action::ResizeRight,
        Target::LeftEdge => Action::ResizeLeft,
        Target::Empty => {
            if painter {
                Action::Paint
            } else {
                Action::Create
            }
        }
    }
}

/// FL's Piano roll keyboard: where a key is clicked sets the velocity, soft at its base and full at its tip.
pub fn key_click_velocity(along: f64, length: f64) -> f32 {
    if length <= 0.0 {
        return 0.8;
    }
    ((along + 1.0) / length).clamp(1.0 / 127.0, 1.0) as f32
}

/// The key the zoom wheel zooms around: the middle of the notes in view, or the middle of the view.
pub fn zoom_wheel_anchor(keys_in_view: &[i32], top: i32, bottom: i32) -> i32 {
    let (mut lo, mut hi) = (128, -1);
    for &key in keys_in_view {
        lo = lo.min(key);
        hi = hi.max(key);
    }
    if hi < 0 {
        (top + bottom) / 2
    } else {
        (lo + hi) / 2
    }
}

/// Whether the roll sounds a note the mouse edits (not while playing, unless preview-while-playing is on).
pub fn previews_edited_note(playing: bool, preview_while_playing: bool) -> bool {
    !playing || preview_while_playing
}

pub const MIN_KEY_HEIGHT: i32 = 6;
pub const MAX_KEY_HEIGHT: i32 = 48;

// --- the roll ---------------------------------------------------------------------------------------------------------

pub const KEYBOARD_WIDTH: i32 = 72;
pub const BLACK_KEY_WIDTH: i32 = KEYBOARD_WIDTH * 16 / 25;
pub const TOOLBAR_HEIGHT: i32 = 32;
pub const OVERVIEW_HEIGHT: i32 = 16;
pub const TIMELINE_HEIGHT: i32 = 22;
pub const HEADER_HEIGHT: i32 = TOOLBAR_HEIGHT + OVERVIEW_HEIGHT + TIMELINE_HEIGHT;
pub const SCROLL_BAR_SIZE: i32 = 12;
pub const ZOOM_WHEEL_SIZE: i32 = 16;

/// The grid step the snap box asks for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum GridKind {
    None,
    Ticks(i64),
    Bar,
    Screen,
    Nearest,
}

/// The note-property lanes this slice edits (the condition / MPE-pitch curve lanes are left to the host for now).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Lane {
    #[default]
    Velocity,
    Pan,
    FinePitch,
    Release,
    ModX,
    ModY,
    Chance,
    VelocityRange,
    Ratchets,
    RatchetVelocity,
    Condition,
    MpePitch,
    MpeSlide,
    MpePressure,
}

pub const MAX_RATCHETS: i32 = 8;

impl Lane {
    pub fn is_bipolar(self) -> bool {
        matches!(self, Lane::Pan | Lane::FinePitch | Lane::VelocityRange | Lane::RatchetVelocity)
    }

    pub fn is_chance(self) -> bool {
        self == Lane::Chance
    }

    /// The lane's 0..1 value for a note.
    pub fn value(self, n: &Note) -> f32 {
        match self {
            Lane::Velocity => n.velocity,
            Lane::Pan => (n.pan + 1.0) * 0.5,
            Lane::FinePitch => (n.fine_pitch + 120.0) / 240.0,
            Lane::Release => n.release,
            Lane::ModX => n.mod_x,
            Lane::ModY => n.mod_y,
            Lane::Chance => n.chance,
            Lane::VelocityRange => (n.velocity_range + 1.0) * 0.5,
            Lane::Ratchets => (ratchet_count(n) - 1) as f32 / (MAX_RATCHETS - 1) as f32,
            Lane::RatchetVelocity => (n.ratchet_velocity + 1.0) * 0.5,
            Lane::MpePitch => 0.5,
            Lane::MpeSlide => n.mod_x,
            Lane::MpePressure => n.mod_y,
            Lane::Condition => {
                let p = preset_of(n);
                if p < 0 { 1.0 } else { p as f32 / (PRESET_COUNT - 1) as f32 }
            }
        }
    }

    /// Sets the lane's value on a note (clamped to 0..1), with each lane's own rounding and snapping.
    pub fn set_value(self, n: &mut Note, v: f32) {
        let v = v.clamp(0.0, 1.0);
        match self {
            Lane::Velocity => n.velocity = v,
            Lane::Pan => n.pan = if (v - 0.5).abs() < 0.02 { 0.0 } else { v * 2.0 - 1.0 },
            Lane::FinePitch => n.fine_pitch = (v * 240.0 - 120.0).round(),
            Lane::Release => n.release = v,
            Lane::ModX => n.mod_x = v,
            Lane::ModY => n.mod_y = v,
            Lane::Chance => n.chance = (v * 100.0).round() / 100.0,
            Lane::VelocityRange => {
                n.velocity_range = if (v - 0.5).abs() < 0.02 { 0.0 } else { ((v * 2.0 - 1.0) * 127.0).round() / 127.0 }
            }
            Lane::Ratchets => {
                let strikes = 1 + (v * (MAX_RATCHETS - 1) as f32).round() as i32;
                n.ratchets = if strikes > 1 { strikes } else { 0 };
            }
            Lane::RatchetVelocity => {
                n.ratchet_velocity = if (v - 0.5).abs() < 0.02 { 0.0 } else { ((v * 2.0 - 1.0) * 100.0).round() / 100.0 }
            }
            Lane::Condition => apply_preset(n, preset((v * (PRESET_COUNT - 1) as f32).round() as i32)),
            Lane::MpePitch | Lane::MpeSlide | Lane::MpePressure => {} // curves: their own gestures edit them
        }
    }

    /// What the lane value reads as in the hint bar ("" = a percent).
    pub fn value_text(self, v: f32) -> String {
        let v = v.clamp(0.0, 1.0);
        let mut n = Note::default();
        match self {
            Lane::Ratchets => {
                self.set_value(&mut n, v);
                let strikes = ratchet_count(&n);
                if strikes <= 1 {
                    "No ratchets".into()
                } else {
                    format!("{strikes} strikes")
                }
            }
            Lane::RatchetVelocity => {
                self.set_value(&mut n, v);
                format!("{}{}%", if n.ratchet_velocity > 0.0 { "+" } else { "" }, (n.ratchet_velocity * 100.0).round() as i32)
            }
            _ => String::new(),
        }
    }
}

pub fn ratchet_count(n: &Note) -> i32 {
    if n.repeat == 0 && n.ratchets > 1 {
        n.ratchets.min(MAX_RATCHETS)
    } else {
        1
    }
}

/// What is under the mouse in the roll's grid.
#[derive(Clone, Copy, Debug)]
pub struct Hover {
    /// the key (also on the keyboard)
    pub key: i32,
    /// the note index, -1 = none
    pub note: i32,
    pub zone: Option<Zone>,
    pub stretch: bool,
    pub ghost: i32,
}

impl Default for Hover {
    fn default() -> Self {
        Self { key: 0, note: -1, zone: None, stretch: false, ghost: -1 }
    }
}

#[derive(Clone, Debug)]
pub struct PianoRollView {
    pub row_height: i32,
    pub scroll_y: i32,
    pub scroll_ticks: f64,
    pub pixels_per_tick: f64,
    pub rows: KeyRows,
    pub scale_root: i32,
    pub scale_index: i32,
    pub fold_to_scale: bool,
    pub pad_rows: Vec<i32>,
    pub selection: Vec<i32>,
    pub drag_indices: Vec<i32>,
    pub drag_note: i32,
    pub last_length: i64,
    pub grid_area: Rect,
}

impl Default for PianoRollView {
    fn default() -> Self {
        Self {
            row_height: 18,
            scroll_y: (127 - 84) * 18,
            scroll_ticks: 0.0,
            pixels_per_tick: 24.0 / TICKS_PER_STEP as f64,
            rows: KeyRows::default(),
            scale_root: 0,
            scale_index: 0,
            fold_to_scale: false,
            pad_rows: Vec::new(),
            selection: Vec::new(),
            drag_indices: Vec::new(),
            drag_note: -1,
            last_length: TICKS_PER_STEP,
            grid_area: Rect::default(),
        }
    }
}

impl PianoRollView {
    /// The grid area from the roll's bounds, the velocity lane and the bars under it.
    pub fn grid_area(&self) -> Rect {
        self.grid_area
    }

    pub fn set_bounds(&mut self, width: i32, height: i32, velocity_height: i32, event_pane_bar_height: i32, live_footer_height: i32) {
        self.grid_area = Rect::new(
            KEYBOARD_WIDTH,
            HEADER_HEIGHT,
            (width - KEYBOARD_WIDTH - SCROLL_BAR_SIZE).max(0),
            (height - HEADER_HEIGHT - velocity_height - event_pane_bar_height - live_footer_height).max(0),
        );
    }

    pub fn tick_to_x(&self, tick: f64) -> f64 {
        KEYBOARD_WIDTH as f64 + (tick - self.scroll_ticks) * self.pixels_per_tick
    }

    pub fn x_to_tick(&self, x: i32) -> f64 {
        (x - KEYBOARD_WIDTH) as f64 / self.pixels_per_tick + self.scroll_ticks
    }

    pub fn row_for(&self, key: i32) -> i32 {
        let key = key.clamp(0, 127);
        let row = self.rows.row_of_key[key as usize];
        if row >= 0 {
            row
        } else {
            self.rows.row_of_key[self.rows.step(key, 0) as usize]
        }
    }

    pub fn key_to_y(&self, key: i32) -> i32 {
        HEADER_HEIGHT + self.row_for(key) * self.row_height - self.scroll_y
    }

    pub fn y_to_key(&self, y: i32) -> i32 {
        let row = ((y - HEADER_HEIGHT + self.scroll_y) / self.row_height).clamp(0, (self.rows.count - 1).max(0));
        self.rows.key_of_row[row as usize]
    }

    /// The key clicked on the keyboard: on "piano keys" styles, right of a black key, the white keys above and below
    /// it meet in the middle of its row.
    pub fn keyboard_key_at(&self, x: i32, y: i32, style: pianokeys::Style) -> i32 {
        let key = self.y_to_key(y);
        if !pianokeys::white_keys_meet(style) || self.fold_to_scale {
            return key;
        }
        let next = pianokeys::key_at(style, key, y - self.key_to_y(key), self.row_height, x, BLACK_KEY_WIDTH);
        if (0..128).contains(&next) && self.rows.shown(next) {
            next
        } else {
            key
        }
    }

    /// FL: a click near the left of a key plays it softly, at its right end at full velocity.
    pub fn key_velocity_at(&self, x: i32, key: i32) -> f32 {
        let length = if pianokeys::is_black(key) { KEYBOARD_WIDTH * 3 / 5 } else { KEYBOARD_WIDTH - 1 };
        key_click_velocity(x as f64, length as f64)
    }

    /// The grid step, from the snap box, the zoom and the pattern's bar.
    pub fn grid_ticks(&self, bar: i64, kind: GridKind) -> i64 {
        match kind {
            GridKind::None => 1,
            GridKind::Ticks(t) => t.max(1),
            GridKind::Bar => bar,
            GridKind::Screen | GridKind::Nearest => screen_step(self.pixels_per_tick, bar, 16.0),
        }
    }

    /// The snapped tick: nearest note edge when the snap is "Nearest", else the grid line below.
    pub fn snap(&self, tick: f64, enabled: bool, kind: GridKind, candidates: &[i64], bar: i64) -> i64 {
        if !enabled {
            return tick.floor() as i64;
        }
        let grid = self.grid_ticks(bar, kind);
        if kind == GridKind::Nearest {
            return snap_nearest(tick, candidates, 10.0 / self.pixels_per_tick, grid);
        }
        snap_down(tick, grid)
    }

    pub fn new_note_length(&self, default_length: i64) -> i64 {
        if default_length > 0 {
            default_length
        } else {
            self.last_length
        }
    }

    /// Pattern length plus 4 bars of headroom to grow.
    pub fn view_length_ticks(pattern: &Pattern, song_bar: i64, meter: lynx_core::song::meter::Meter) -> i64 {
        pattern.effective_length(meter) + 4 * song_bar
    }

    /// The scroll positions after a resize, a fold or a zoom: both held in range.
    pub fn clamp_scroll(&mut self, total_ticks: i64, grid: Rect) {
        let max_x = (total_ticks as f64 - grid.w as f64 / self.pixels_per_tick).max(0.0);
        self.scroll_ticks = self.scroll_ticks.clamp(0.0, max_x);
        let max_y = (self.rows.count * self.row_height - grid.h).max(0);
        self.scroll_y = self.scroll_y.clamp(0, max_y);
    }

    /// Keeps the key at the top of the view where it is when the rows change (fold on/off, another scale).
    pub fn update_key_rows(&mut self, grid: Rect) {
        let top_key = self.y_to_key(HEADER_HEIGHT);
        self.rows = if !self.pad_rows.is_empty() { key_rows_of(&self.pad_rows) } else { key_rows(self.scale_root, self.scale_index, self.fold_to_scale) };
        let max_y = (self.rows.count * self.row_height - grid.h).max(0);
        self.scroll_y = (self.row_for(top_key) * self.row_height).clamp(0, max_y);
    }

    pub fn set_fold_to_scale(&mut self, on: bool, grid: Rect) {
        self.fold_to_scale = on;
        self.update_key_rows(grid);
    }

    pub fn sync_pad_rows(&mut self, wanted: Vec<i32>, grid: Rect) {
        if wanted != self.pad_rows {
            self.pad_rows = wanted;
            self.update_key_rows(grid);
        }
    }

    /// The note's rectangle (x from its start, y from its key), at least a 4x2 px body.
    pub fn note_rect(&self, n: &Note) -> Rect {
        let x = self.tick_to_x(n.start as f64) as i32;
        let y = self.key_to_y(n.key);
        let w = ((n.length as f64 * self.pixels_per_tick) as f32 - 1.0).max(4.0) as i32;
        Rect::new(x, y, w, (self.row_height - 1).max(2))
    }

    pub fn is_selected(&self, index: i32) -> bool {
        self.selection.binary_search(&index).is_ok()
    }

    /// The indices of the current channel's notes that the roll edits (folded-away notes are left alone).
    pub fn channel_notes(&self, notes: &[Note], channel: i32, all_channels: bool) -> Vec<i32> {
        notes
            .iter()
            .enumerate()
            .filter(|(_, n)| (all_channels || n.channel == channel) && self.rows.shown(n.key))
            .map(|(i, _)| i as i32)
            .collect()
    }

    pub fn selection_or_all(&self, notes: &[Note], channel: i32, all_channels: bool) -> Vec<i32> {
        if self.selection.is_empty() {
            self.channel_notes(notes, channel, all_channels)
        } else {
            self.selection.clone()
        }
    }

    pub fn set_selection(&mut self, mut indices: Vec<i32>) {
        indices.sort();
        indices.dedup();
        self.selection = indices;
    }

    pub fn select_all(&mut self, notes: &[Note], channel: i32, all_channels: bool) {
        self.set_selection(self.channel_notes(notes, channel, all_channels));
    }

    /// The note under the mouse, with the zone its edges give (the same test as the hover, so a click does what the
    /// cursor showed). `-1` outside the grid.
    pub fn note_at(&self, x: i32, y: i32, notes: &[Note], channel: i32, all_channels: bool, allow_left: bool) -> (i32, bool, bool) {
        if !self.grid_area.contains(x, y) {
            return (-1, false, false);
        }
        let h = self.hover_at(x, y, notes, channel, all_channels, allow_left);
        (h.note, h.zone == Some(Zone::RightEdge), h.zone == Some(Zone::LeftEdge))
    }

    pub fn ghost_at(&self, x: i32, y: i32, notes: &[Note], channel: i32, ghost_shown: impl Fn(i32) -> bool) -> i32 {
        let key = self.y_to_key(y);
        for i in (0..notes.len()).rev() {
            let n = &notes[i];
            if n.channel != channel
                && n.key == key
                && ghost_shown(n.channel)
                && (nolength::is(n) || (x as f64 >= self.tick_to_x(n.start as f64) && (x as f64) < self.tick_to_x((n.start + n.length) as f64)))
            {
                return i as i32;
            }
        }
        -1
    }

    pub fn hover_at(&self, x: i32, y: i32, notes: &[Note], channel: i32, all_channels: bool, allow_left: bool) -> Hover {
        let mut h = Hover::default();
        if x < KEYBOARD_WIDTH && y >= HEADER_HEIGHT && y < self.grid_area.bottom() {
            h.key = self.y_to_key(y);
            return h;
        }
        if !self.grid_area.contains(x, y) {
            return h;
        }
        h.key = self.y_to_key(y);
        if let Some(stretch) = self.stretch_handle(notes, channel, all_channels) {
            if stretch.expanded(2, 2).contains(x, y) {
                h.stretch = true;
                return h;
            }
        }
        let rules = EdgeRules { allow_left, ..EdgeRules::default() };
        // back to front: the note drawn on top wins
        for i in (0..notes.len()).rev() {
            let n = &notes[i];
            if !(all_channels || n.channel == channel) || n.key != h.key {
                continue;
            }
            if nolength::is(n) {
                if self.note_rect(n).contains(x, y) {
                    h.note = i as i32;
                    h.zone = Some(Zone::Body);
                    return h;
                }
                continue;
            }
            let zone = zone_at(x as f64, self.tick_to_x(n.start as f64), self.tick_to_x((n.start + n.length) as f64), rules);
            if zone != Zone::Outside {
                h.note = i as i32;
                h.zone = Some(zone);
                return h;
            }
        }
        h.ghost = self.ghost_at(x, y, notes, channel, |_| true);
        h
    }

    /// A tab on the right end of the selection, vertically centred on it (clamped into the grid).
    pub fn stretch_handle(&self, notes: &[Note], channel: i32, all_channels: bool) -> Option<Rect> {
        let mut start = 0;
        let mut end = 0;
        let mut top = -1;
        let mut bottom = 128;
        let mut any = false;
        for &i in &self.selection {
            let Some(n) = usize::try_from(i).ok().and_then(|i| notes.get(i)) else { continue };
            if !(all_channels || n.channel == channel) {
                continue;
            }
            start = if any { start.min(n.start) } else { n.start };
            end = if any { end.max(n.start + n.length) } else { n.start + n.length };
            top = top.max(n.key);
            bottom = bottom.min(n.key);
            any = true;
        }
        if !any || end <= start {
            return None;
        }
        let grid = self.grid_area;
        let x = self.tick_to_x(end as f64) as i32;
        let y0 = self.key_to_y(top);
        let y1 = self.key_to_y(bottom) + self.row_height;
        let cy = ((y0 + y1) / 2).clamp(grid.y + 10, (grid.bottom() - 10).max(grid.y + 10));
        let r = Rect::new(x + 2, cy - 9, 9, 18);
        if grid.intersects(r) {
            Some(r)
        } else {
            None
        }
    }

    /// Mutes the selection (or every note when none is selected). The indices it changed.
    pub fn set_notes_muted(&mut self, pattern: &mut Pattern, channel: i32, all_channels: bool, mute: bool) -> Vec<i32> {
        let target = self.selection_or_all(pattern.notes.as_slice(), channel, all_channels);
        for &i in &target {
            pattern.notes.edit()[i as usize].muted = mute;
        }
        target
    }

    /// Porta on the selection: if any note lacks it, all get it; otherwise all lose it.
    pub fn toggle_porta(&mut self, pattern: &mut Pattern, channel: i32, all_channels: bool) -> Option<bool> {
        let target = self.selection_or_all(pattern.notes.as_slice(), channel, all_channels);
        if target.is_empty() {
            return None;
        }
        let porta = target.iter().any(|&i| !pattern.notes[i as usize].porta);
        for &i in &target {
            pattern.notes.edit()[i as usize].porta = porta;
        }
        Some(porta)
    }

    /// Applies a lane value to the notes whose start lies within ±3 px of the mouse.
    pub fn apply_lane_value(&mut self, pattern: &mut Pattern, lane: Lane, to_x: i32, value: f32, from_x: i32, channel: i32, all_channels: bool) -> Vec<i32> {
        let lo = from_x.min(to_x) - 3;
        let hi = from_x.max(to_x) + 3;
        let hits: Vec<i32> = self
            .selection_or_all(pattern.notes.as_slice(), channel, all_channels)
            .into_iter()
            .filter(|&i| {
                let x = self.tick_to_x(pattern.notes[i as usize].start as f64) as i32;
                (lo..=hi).contains(&x)
            })
            .collect();
        for &i in &hits {
            lane.set_value(&mut pattern.notes.edit()[i as usize], value);
        }
        hits
    }

    /// The velocity lane's value for a y in a lane of `height`: 0 at the bottom, 1 at the top.
    pub fn velocity_from_y(lane: Rect, y: i32) -> f32 {
        ((lane.bottom() - 2 - y) as f32 / (lane.h - 8) as f32).clamp(0.0, 1.0)
    }

    pub fn zoom_to_ticks(&mut self, from: f64, to: f64, grid_width: i32) {
        if to <= from || grid_width <= 0 {
            return;
        }
        self.pixels_per_tick = grid_width as f64 / (to - from);
        self.scroll_ticks = from;
    }

    /// Zooms in around an x, keeping the tick under it in place.
    pub fn zoom_in(&mut self, anchor_x: i32, factor: f64, grid: Rect, total: i64) {
        let anchor = self.x_to_tick(anchor_x);
        self.pixels_per_tick *= factor;
        self.scroll_ticks = anchor - (anchor_x - KEYBOARD_WIDTH) as f64 / self.pixels_per_tick;
        self.clamp_scroll(total, grid);
    }

    pub fn zoom_out(&mut self, anchor_x: i32, factor: f64, grid: Rect, total: i64) {
        self.zoom_in(anchor_x, 1.0 / factor, grid, total);
    }

    /// The vertical zoom drag: the row height around a key, keeping it under `centre_y`.
    pub fn set_row_height_around(&mut self, height: i32, key: i32, centre_y: i32, grid: Rect) {
        self.row_height = height.clamp(MIN_KEY_HEIGHT, MAX_KEY_HEIGHT);
        let max_y = (self.rows.count * self.row_height - grid.h).max(0);
        self.scroll_y = (self.row_for(key) * self.row_height + self.row_height / 2 - (centre_y - HEADER_HEIGHT)).clamp(0, max_y);
    }

    /// FL's zoom-wheel anchor: the middle of the notes in view, or of the view.
    pub fn zoom_anchor_key(&self, notes: &[Note], channel: i32, all_channels: bool) -> i32 {
        let grid = self.grid_area;
        let top = self.y_to_key(grid.y);
        let bottom = self.y_to_key(grid.bottom() - 1);
        let keys: Vec<i32> = self
            .channel_notes(notes, channel, all_channels)
            .into_iter()
            .map(|i| notes[i as usize].key)
            .filter(|&key| key <= top && key >= bottom)
            .collect();
        zoom_wheel_anchor(&keys, top, bottom)
    }
}


// --- second slice: note splitting, channel stepping, menus, conditions ----------------------------------------------

pub const MAX_CYCLE: i32 = 16;
pub const MAX_PRESET_CYCLE: i32 = 8;
pub const PRESET_COUNT: i32 = 5 + (MAX_PRESET_CYCLE * (MAX_PRESET_CYCLE + 1)) / 2 - 1; // 40

pub const CONDITION_ALWAYS: u8 = 0;
pub const CONDITION_FIRST: u8 = 1;
pub const CONDITION_NOT_FIRST: u8 = 2;
pub const CONDITION_FILL: u8 = 3;
pub const CONDITION_NOT_FILL: u8 = 4;
pub const CONDITION_COUNT: u8 = 5;

/// A condition preset: an occurrence condition, or an Elektron-style A:B cycle.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Preset {
    pub condition: u8,
    pub cycle: u8,
    pub mask: u16,
}

/// The preset at `index` (0 = Always, 1..4 = the occurrence conditions, then 2:2 … 8:8).
pub fn preset(index: i32) -> Preset {
    if index <= 0 {
        return Preset::default();
    }
    if index < 5 {
        return Preset { condition: index as u8, cycle: 0, mask: 0 };
    }
    let mut i = index - 5;
    for b in 2..=MAX_PRESET_CYCLE {
        if i < b {
            return Preset { condition: CONDITION_ALWAYS, cycle: b as u8, mask: 1u16 << i };
        }
        i -= b;
    }
    Preset::default()
}

pub fn has_condition(n: &Note) -> bool {
    n.condition != CONDITION_ALWAYS || n.cycle > 1
}

/// The preset a note's condition is; -1 = none (several passes, or a condition with a cycle).
pub fn preset_of(n: &Note) -> i32 {
    if !has_condition(n) {
        return 0;
    }
    for i in 1..PRESET_COUNT {
        let p = preset(i);
        if p.condition == n.condition
            && (if p.cycle > 1 { p.cycle == n.cycle && p.mask == (n.cycle_mask & ((1u16 << n.cycle) - 1)) } else { n.cycle <= 1 })
        {
            return i;
        }
    }
    -1
}

pub fn apply_preset(n: &mut Note, p: Preset) {
    n.condition = p.condition;
    n.cycle = p.cycle;
    n.cycle_mask = if p.cycle > 1 { p.mask } else { 0 };
}

/// "2:4", "2+4:4" (the passes of the cycle a note plays on); "" without a cycle.
pub fn cycle_text(cycle: i32, mask: u16) -> String {
    if cycle <= 1 {
        return String::new();
    }
    let mut passes = String::new();
    for i in 0..cycle.min(MAX_CYCLE) {
        if (mask >> i) & 1 != 0 {
            if !passes.is_empty() {
                passes.push('+');
            }
            passes.push_str(&(i + 1).to_string());
        }
    }
    format!("{}:{cycle}", if passes.is_empty() { "-".to_string() } else { passes })
}

/// "2:4", "2+4:4", "1,3/4", "2 4 of 4" -> the cycle and its mask. `Some((0, 0))` for an empty text, `None` when it is not
/// a cycle.
pub fn parse_cycle(text: &str) -> Option<(u8, u16)> {
    let mut numbers = Vec::new();
    let mut value: i32 = -1;
    for c in text.chars().chain(std::iter::once(' ')) {
        if c.is_ascii_digit() {
            value = if value < 0 { 0 } else { value * 10 } + c.to_digit(10).unwrap() as i32;
        } else if value >= 0 {
            numbers.push(value);
            value = -1;
        }
        if value > 999 {
            return None;
        }
    }
    if numbers.is_empty() {
        return if text.chars().all(|c| c == ' ' || c == '\t') { Some((0, 0)) } else { None };
    }
    if numbers.len() < 2 {
        return None;
    }
    let length = *numbers.last().unwrap();
    if !(2..=MAX_CYCLE).contains(&length) {
        return None;
    }
    let mut bits = 0u16;
    for &n in &numbers[..numbers.len() - 1] {
        if n < 1 || n > length {
            return None;
        }
        bits |= 1u16 << (n - 1);
    }
    Some((length as u8, bits))
}

/// The English name of a condition.
pub fn occurrence_name(condition: u8) -> &'static str {
    match condition {
        CONDITION_FIRST => "First pass",
        CONDITION_NOT_FIRST => "Not first",
        CONDITION_FILL => "Fill",
        CONDITION_NOT_FILL => "Not fill",
        _ => "Always",
    }
}

pub fn has_ratchets(n: &Note) -> bool {
    ratchet_count(n) > 1
}

/// Splits the note at `tick` into head and tail (the tail does not glide again). Returns the tail's index, or -1.
pub fn split_note(pattern: &mut Pattern, index: i32, tick: i64) -> i32 {
    let Some(i) = usize::try_from(index).ok() else { return -1 };
    if i >= pattern.notes.size() {
        return -1;
    }
    let n = pattern.notes[i].clone();
    if tick <= n.start || tick >= n.start + n.length {
        return -1;
    }
    let mut tail = n.clone();
    tail.start = tick;
    tail.length = n.start + n.length - tick;
    tail.slide = false;
    tail.porta = false;
    pattern.notes.edit()[i].length = tick - n.start;
    pattern.notes.edit().push(tail);
    pattern.notes.size() as i32 - 1
}

/// The knife: a click cuts the note under it, a line cuts every note row it crosses. Returns the cuts made.
pub fn cut_with_knife(view: &PianoRollView, from: (i32, i32), to: (i32, i32), snap_on: bool, notes: &[Note], channel: i32, all_channels: bool, bar: i64, kind: GridKind) -> Vec<(i32, i64)> {
    let mut cuts = Vec::new();
    let grid = view.grid_ticks(bar, kind);
    if ((from.0 - to.0).pow(2) + (from.1 - to.1).pow(2)) < 9 {
        let (hit, _, _) = view.note_at(from.0, from.1, notes, channel, all_channels, true);
        if hit >= 0 {
            cuts.push((hit, view.snap(view.x_to_tick(from.0) + if snap_on { grid as f64 / 2.0 } else { 0.0 }, snap_on, kind, &[], bar)));
        }
    } else {
        let top = from.1.min(to.1);
        let bottom = from.1.max(to.1);
        for (i, n) in notes.iter().enumerate() {
            if !(all_channels || n.channel == channel) {
                continue;
            }
            let row_y = view.key_to_y(n.key) + view.row_height / 2;
            if row_y < top - view.row_height / 2 || row_y > bottom + view.row_height / 2 {
                continue;
            }
            let y = row_y.clamp(top, bottom);
            let x = if from.1 == to.1 {
                from.0 as f64
            } else {
                from.0 as f64 + (y - from.1) as f64 * (to.0 - from.0) as f64 / (to.1 - from.1) as f64
            };
            let tick = view.snap(view.x_to_tick(x.round() as i32) + if snap_on { grid as f64 / 2.0 } else { 0.0 }, snap_on, kind, &[], bar);
            if tick > n.start && tick < n.start + n.length {
                cuts.push((i as i32, tick));
            }
        }
    }
    cuts
}

/// The channel a step moves to, or None at the ends. `has_notes`: one flag per channel.
pub fn step_channel(has_notes: &[bool], current: i32, direction: i32, with_notes_only: bool) -> Option<i32> {
    let count = has_notes.len() as i32;
    if count == 0 {
        return None;
    }
    let mut channel = current;
    for _ in 0..count {
        channel += direction;
        if channel < 0 || channel >= count {
            return None; // stops at the ends
        }
        if !with_notes_only || has_notes[channel as usize] {
            return Some(channel);
        }
    }
    None
}

/// One item of the repeats / condition menus, with its ticked state.
#[derive(Clone, Debug, PartialEq)]
pub struct MenuItem {
    pub label: String,
    pub ticked: bool,
    pub action: RepeatAction,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum RepeatAction {
    SetRatchets(i32),
    SetRatchetVelocity(f32),
    SetCondition(u8),
    SetCycle(i32, u16),
    NoCycle,
    ToggleFill,
    Reset,
    ShowLane(Lane),
}

/// The Ratchets, Condition and tail items of the repeats menu (the submenu grouping is the host's).
pub fn repeats_menu_items(notes: &[Note], target: &[i32], fill_on: bool, lane: Lane) -> (Vec<MenuItem>, Vec<MenuItem>, Vec<MenuItem>) {
    let all = |test: &dyn Fn(&Note) -> bool| {
        !target.is_empty() && target.iter().all(|&i| usize::try_from(i).ok().and_then(|i| notes.get(i)).is_some_and(test))
    };
    let mut ratchets = vec![MenuItem { label: "No ratchets".into(), ticked: all(&|n| !has_ratchets(n)), action: RepeatAction::SetRatchets(0) }];
    for count in 2..=MAX_RATCHETS {
        ratchets.push(MenuItem {
            label: format!("{count} strikes"),
            ticked: all(&|n| n.ratchets == count),
            action: RepeatAction::SetRatchets(count),
        });
    }
    for (name, bend) in [("Even velocity", 0.0f32), ("Fade out (to 30%)", -0.7), ("Fade in (from 50%)", 1.0)] {
        ratchets.push(MenuItem {
            label: name.into(),
            ticked: all(&|n| n.ratchet_velocity == bend),
            action: RepeatAction::SetRatchetVelocity(bend),
        });
    }
    let mut condition = Vec::new();
    for c in CONDITION_ALWAYS..CONDITION_COUNT {
        condition.push(MenuItem {
            label: occurrence_name(c).into(),
            ticked: all(&|n| n.condition == c && n.cycle <= 1),
            action: RepeatAction::SetCondition(c),
        });
    }
    for length in 2..=MAX_PRESET_CYCLE {
        for pass in 1..=length {
            let mask = 1u16 << (pass - 1);
            condition.push(MenuItem {
                label: cycle_text(length, mask),
                ticked: all(&|n| n.cycle as i32 == length && n.cycle_mask == mask),
                action: RepeatAction::SetCycle(length, mask),
            });
        }
    }
    condition.push(MenuItem { label: "No cycle".into(), ticked: all(&|n| n.cycle <= 1), action: RepeatAction::NoCycle });
    let tail = vec![
        MenuItem { label: "Fill (the notes with a Fill condition play)".into(), ticked: fill_on, action: RepeatAction::ToggleFill },
        MenuItem { label: "Reset ratchets and conditions".into(), ticked: false, action: RepeatAction::Reset },
        MenuItem { label: "Show the ratchets lane".into(), ticked: lane == Lane::Ratchets, action: RepeatAction::ShowLane(Lane::Ratchets) },
        MenuItem { label: "Show the condition lane".into(), ticked: lane == Lane::Condition, action: RepeatAction::ShowLane(Lane::Condition) },
    ];
    (ratchets, condition, tail)
}

/// Runs an operation over the selection (or every note), keeping the selection only if there was one.
pub fn run_operation(
    pattern: &mut Pattern,
    selection: &mut Vec<i32>,
    channel: i32,
    all_channels: bool,
    rows: &KeyRows,
    op: impl FnOnce(&mut Pattern, &[i32]) -> Vec<i32>,
) -> Vec<i32> {
    let notes: Vec<Note> = pattern.notes.vec().to_vec();
    let target: Vec<i32> = if selection.is_empty() {
        notes
            .iter()
            .enumerate()
            .filter(|(_, n)| (all_channels || n.channel == channel) && rows.shown(n.key))
            .map(|(i, _)| i as i32)
            .collect()
    } else {
        selection.clone()
    };
    if target.is_empty() {
        return Vec::new();
    }
    let had_selection = !selection.is_empty();
    let result = op(pattern, &target);
    *selection = if had_selection { result.clone() } else { Vec::new() };
    pattern.sort_notes();
    result
}

/// "Discard lengths": the target notes become notes of no length.
pub fn discard_lengths(pattern: &mut Pattern, target: &[i32]) -> Vec<i32> {
    for &i in target {
        if let Some(n) = usize::try_from(i).ok().and_then(|i| pattern.notes.edit().get_mut(i)) {
            nolength::make(n);
        }
    }
    target.to_vec()
}


// --- third slice: the mouse state machine and holds (the press / drag / release core) -------------------------------

pub const HOLD_MS: i32 = 750;
pub const HOLD_RING_FROM_MS: i32 = 390;

/// A click-and-hold on a note (FL's copy), between two touching notes (glue) or on a new note (its slide / porta cycle).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Hold {
    Copy,
    Glue,
    Cycle,
}

/// The gesture in progress (the subset of the C++ `Drag` this slice drives).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Drag {
    #[default]
    None,
    Move,
    Resize,
    ResizeLeft,
    Select,
    Velocity,
    VelocityLine,
    VelocitySet,
    Erase,
    Muting,
    Knife,
    ZoomRange,
    Listen,
    Seek,
    Paint,
    DrumPaint,
    Stretch,
    Keyboard,
    KeySelect,
    RulerSelect,
    Pan,
    KeyZoom,
}

/// What a command asks the host to do after the edit.
#[derive(Clone, Debug, PartialEq)]
pub enum EditCommand {
    /// the new selection
    Select(Vec<i32>),
    /// move these indices by a tick / key amount from their originals
    Move { indices: Vec<i32>, originals: Vec<Note>, delta_ticks: i64, delta_keys: i32 },
    /// set the end of these notes to original length + delta
    Resize { indices: Vec<i32>, originals: Vec<Note>, delta: i64 },
    /// move the start by delta, keeping the end
    ResizeLeft { indices: Vec<i32>, originals: Vec<Note>, delta: i64 },
    Delete(Vec<i32>),
    Mute { indices: Vec<i32>, muted: bool },
    /// the notes a brush stroke lays
    Paint(Vec<Note>),
    /// a lane value on the notes under the x
    Lane { indices: Vec<i32>, lane: Lane, value: f32 },
    /// the ruler's time range or the position
    Seek(i64),
    TimeRange(i64, i64),
    /// the note to preview
    Preview(i32),
    /// switch to this channel (an editable ghost)
    Channel(i32),
    /// a menu at the mouse
    Menu(MenuKind),
    /// the view scrolled or zoomed (the host repaints)
    View,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MenuKind {
    Key,
    PatternMarker,
    ToolMode,
}

/// The press / drag state the C++ keeps in the component's fields.
#[derive(Clone, Debug)]
pub struct MouseState {
    pub drag: Drag,
    pub drag_note: i32,
    pub drag_indices: Vec<i32>,
    pub drag_originals: Vec<Note>,
    pub grab_offset: i64,
    pub selection_before: Vec<i32>,
    pub box_mode: i32,
    pub rubber_band: Rect,
    pub down_mods: Mods,
    pub started_on_empty: bool,
    pub erased_something: bool,
    pub hold_expired: bool,
    pub pressed_at_ms: f64,
    pub down_y: i32,
    pub down_x: i32,
    pub armed_hold: Option<Hold>,
    pub hold_step: i32,
    pub last_velocity_x: i32,
    pub lane_set_value: f32,
    pub last_drum_cell: i64,
    pub last_drum_key: i32,
    pub paint_length: i64,
    pub next_paint_tick: i64,
    pub pan_start_ticks: f64,
    pub pan_start_y: i32,
    pub key_zoom_key: i32,
    pub key_zoom_start_row: i32,
    pub knife_from: (i32, i32),
    pub knife_to: (i32, i32),
    pub stretch_anchor: i64,
    pub stretch_end: i64,
}

impl Default for MouseState {
    fn default() -> Self {
        Self {
            drag: Drag::None,
            drag_note: -1,
            drag_indices: Vec::new(),
            drag_originals: Vec::new(),
            grab_offset: 0,
            selection_before: Vec::new(),
            box_mode: 0,
            rubber_band: Rect::default(),
            down_mods: Mods::default(),
            started_on_empty: false,
            erased_something: false,
            hold_expired: false,
            pressed_at_ms: 0.0,
            down_y: 0,
            down_x: 0,
            armed_hold: None,
            hold_step: 0,
            last_velocity_x: 0,
            lane_set_value: 0.0,
            last_drum_cell: -1,
            last_drum_key: -1,
            paint_length: 0,
            next_paint_tick: 0,
            pan_start_ticks: 0.0,
            pan_start_y: 0,
            key_zoom_key: 60,
            key_zoom_start_row: 18,
            knife_from: (0, 0),
            knife_to: (0, 0),
            stretch_anchor: 0,
            stretch_end: 0,
        }
    }
}

/// Where a press lands.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PressArea {
    Keyboard,
    ZoomWheel,
    EventPaneBar,
    Ruler,
    Velocity,
    Grid,
    Outside,
}

/// Classifies a press by the areas the component has laid out.
pub fn press_area(view: &PianoRollView, x: i32, y: i32, velocity: Rect, zoom_wheel: Rect, event_pane_bar: Rect) -> PressArea {
    let grid = view.grid_area;
    if zoom_wheel.contains(x, y) {
        return PressArea::ZoomWheel;
    }
    if event_pane_bar.contains(x, y) {
        return PressArea::EventPaneBar;
    }
    if x < KEYBOARD_WIDTH && y >= HEADER_HEIGHT && y < grid.bottom() {
        return PressArea::Keyboard;
    }
    if (TOOLBAR_HEIGHT + OVERVIEW_HEIGHT..HEADER_HEIGHT).contains(&y) && x >= KEYBOARD_WIDTH {
        return PressArea::Ruler;
    }
    if velocity.contains(x, y) {
        return PressArea::Velocity;
    }
    if grid.contains(x, y) {
        return PressArea::Grid;
    }
    PressArea::Outside
}

/// The hold's ring shows from 390 ms, it fires at 750 ms.
pub fn hold_ring(elapsed_ms: i32) -> bool {
    elapsed_ms >= HOLD_RING_FROM_MS
}

pub fn hold_fires(elapsed_ms: i32) -> bool {
    elapsed_ms >= HOLD_MS
}

/// The move drag's deltas: the grabbed note follows the mouse, snapped unless Alt.
#[allow(clippy::too_many_arguments)]
pub fn move_delta(
    grabbed: &Note,
    x_tick: f64,
    y_key: i32,
    snap_on: bool,
    grid: i64,
    grab_offset: i64,
    snap_key: impl Fn(i32) -> i32,
    mods: Mods,
    down_mods: Mods,
) -> (i64, i32, i32) {
    let snapped = if snap_on { snap_down(x_tick, grid) } else { x_tick.floor() as i64 };
    let mut delta_ticks = (snapped + grab_offset).max(0) - grabbed.start;
    let mut delta_keys = snap_key(y_key) - grabbed.key;
    let mut raw_keys = y_key - grabbed.key;
    // locks: Shift pressed after the click keeps the pitch, Ctrl keeps the time
    if mods.shift && !down_mods.shift {
        delta_keys = 0;
        raw_keys = 0;
    }
    if mods.ctrl && !down_mods.ctrl {
        delta_ticks = 0;
    }
    (delta_ticks, delta_keys, raw_keys)
}

/// The right-edge resize's delta (at least one grid step, or 10 ticks free).
pub fn resize_delta(grabbed: &Note, x_tick: f64, snap_on: bool, grid: i64) -> i64 {
    let minimum = if snap_on { grid } else { 10 };
    let end = if snap_on { snap_down(x_tick + grid as f64 / 2.0, grid) } else { x_tick.floor() as i64 };
    (end - grabbed.start).max(minimum) - grabbed.length
}

/// The left-edge resize's delta: the start moves, no note of the group loses more than its length keeps.
pub fn resize_left_delta(originals: &[Note], grabbed: &Note, x_tick: f64, snap_on: bool, grid: i64) -> i64 {
    let minimum = if snap_on { grid } else { 10 };
    let snapped = if snap_on { snap_down(x_tick + grid as f64 / 2.0, grid) } else { x_tick.floor() as i64 };
    let mut delta = snapped.max(0) - grabbed.start;
    for o in originals {
        delta = delta.clamp(-o.start, o.length - minimum.min(o.length));
    }
    delta
}

/// A selection box dragged over the notes.
#[allow(clippy::too_many_arguments)]
pub fn box_select(
    selection_before: &[i32],
    channel_notes: &[i32],
    notes: &[Note],
    t0: f64,
    t1: f64,
    k_top: i32,
    k_bottom: i32,
    shift: bool,
    ctrl: bool,
    shift_selects_in_draw: bool,
    box_mode: &mut i32,
) -> Vec<i32> {
    let in_box: Vec<i32> = channel_notes
        .iter()
        .copied()
        .filter(|&i| {
            let n = &notes[i as usize];
            (n.start + n.length) as f64 > t0 && (n.start as f64) < t1 && n.key <= k_top && n.key >= k_bottom
        })
        .collect();
    let only_adds = shift_selects_in_draw && shift && !ctrl;
    if *box_mode == 0 && !in_box.is_empty() {
        *box_mode = if !only_adds && selection_before.contains(&in_box[0]) { -1 } else { 1 };
    }
    let mut s = selection_before.to_vec();
    for i in in_box {
        if *box_mode < 0 {
            s.retain(|&x| x != i);
        } else if !s.contains(&i) {
            s.push(i);
        }
    }
    s
}

/// The ruler's time-range selection: the notes that start inside it, added to the shift-held selection.
pub fn ruler_select(selection_before: &[i32], channel_notes: &[i32], notes: &[Note], t0: i64, t1: i64) -> Vec<i32> {
    let mut s = selection_before.to_vec();
    for &i in channel_notes {
        let n = &notes[i as usize];
        if n.start >= t0 && n.start < t1 {
            s.push(i);
        }
    }
    s
}

/// Ctrl+click / drag on the keyboard: the notes of the keys between the press and the mouse.
pub fn key_select(selection_before: &[i32], channel_notes: &[i32], notes: &[Note], k0: i32, k1: i32) -> Vec<i32> {
    let mut s = selection_before.to_vec();
    for &i in channel_notes {
        let k = notes[i as usize].key;
        if k >= k0.min(k1) && k <= k0.max(k1) {
            s.push(i);
        }
    }
    s
}

/// A value along the line from (x0, v0) to (x1, v1), clamped to 0..1.
pub fn line_value(x0: i32, v0: f32, x1: i32, v1: f32, x: i32) -> f32 {
    if x1 == x0 {
        return v1.clamp(0.0, 1.0);
    }
    let t = (x - x0) as f32 / (x1 - x0) as f32;
    (v0 + (v1 - v0) * t).clamp(0.0, 1.0)
}

/// A right press-and-hold on empty grid turns into a temporary knife after 350 ms.
pub fn right_hold_becomes_knife(started_on_empty: bool, erased_something: bool, hold_expired: bool, length_of_press_ms: i64, distance: i32) -> bool {
    started_on_empty && !erased_something && !hold_expired && length_of_press_ms >= 350 && distance <= 3
}

/// The velocity lane's value at a y.
pub fn lane_value_at(lane: Rect, y: i32) -> f32 {
    ((lane.bottom() - 2 - y) as f32 / (lane.h - 8) as f32).clamp(0.0, 1.0)
}

impl MouseState {
    /// The press: sets the drag and returns the immediate commands (selection, menu, edits).
    #[allow(clippy::too_many_arguments)]
    pub fn press(
        &mut self,
        view: &mut PianoRollView,
        pattern: &mut Pattern,
        channel: i32,
        all_channels: bool,
        x: i32,
        y: i32,
        mods: Mods,
        tool: EditTool,
        snap_on: bool,
        bar: i64,
        kind: GridKind,
        velocity: Rect,
        zoom_wheel: Rect,
        event_pane_bar: Rect,
        now_ms: f64,
    ) -> Vec<EditCommand> {
        let mut out = Vec::new();
        self.down_mods = mods;
        self.started_on_empty = false;
        self.erased_something = false;
        self.hold_expired = false;
        self.pressed_at_ms = now_ms;
        self.down_y = y;
        self.down_x = x;
        self.armed_hold = None;
        self.box_mode = 0;
        let area = press_area(view, x, y, velocity, zoom_wheel, event_pane_bar);
        let notes = pattern.notes.vec().to_vec();
        let grid = view.grid_ticks(bar, kind);

        match area {
            PressArea::ZoomWheel => {
                self.drag = Drag::KeyZoom;
                self.key_zoom_key = view.zoom_anchor_key(&notes, channel, all_channels);
                self.key_zoom_start_row = view.row_height;
                return out;
            }
            PressArea::EventPaneBar => {
                return out;
            }
            PressArea::Keyboard => {
                if mods.ctrl {
                    self.drag = Drag::KeySelect;
                    self.selection_before = if mods.shift { view.selection.clone() } else { Vec::new() };
                    out.extend(self.drag_key_select(view, &notes, channel, all_channels, y));
                    return out;
                }
                self.drag = Drag::Keyboard;
                out.push(EditCommand::Preview(view.keyboard_key_at(x, y, pianokeys::default_style())));
                return out;
            }
            PressArea::Ruler => {
                if mods.ctrl || mods.shift || tool == EditTool::Lasso {
                    self.drag = Drag::RulerSelect;
                    self.selection_before = if mods.shift { view.selection.clone() } else { Vec::new() };
                    return out;
                }
                let tick = if snap_on { view.snap(view.x_to_tick(x), true, kind, &[], bar) } else { view.x_to_tick(x) as i64 }.max(0);
                self.drag = Drag::Seek;
                out.push(EditCommand::Seek(tick));
                return out;
            }
            PressArea::Velocity => {
                self.last_velocity_x = x;
                let value = lane_value_at(velocity, y);
                self.lane_set_value = value;
                let hits = lane_hits(view, pattern, channel, all_channels, x, x);
                if mods.alt {
                    out.push(EditCommand::Lane { indices: hits, lane: Lane::Velocity, value: Lane::Velocity.value(&Note::default()) });
                    self.drag = Drag::None;
                } else if mods.ctrl {
                    self.drag = Drag::VelocityLine;
                } else if mods.shift {
                    self.drag = Drag::VelocitySet;
                    out.push(EditCommand::Lane { indices: hits, lane: Lane::Velocity, value });
                } else {
                    self.drag = Drag::Velocity;
                    out.push(EditCommand::Lane { indices: hits, lane: Lane::Velocity, value });
                }
                return out;
            }
            PressArea::Outside => {
                self.drag = Drag::None;
                return out;
            }
            PressArea::Grid => {}
        }

        let (hit, right_edge, left_edge) = view.note_at(x, y, &notes, channel, all_channels, true);

        if mods.ctrl {
            self.drag = Drag::Select;
            self.selection_before = if mods.shift { view.selection.clone() } else { Vec::new() };
            view.set_selection(self.selection_before.clone());
            return out;
        }
        if tool == EditTool::Lasso || (hit < 0 && mods.shift && !matches!(tool, EditTool::Brush | EditTool::DrumPaint | EditTool::Pencil)) {
            self.drag = Drag::Select;
            self.selection_before = if mods.shift { view.selection.clone() } else { Vec::new() };
            view.set_selection(self.selection_before.clone());
            return out;
        }

        match tool {
            EditTool::Eraser => {
                self.drag = Drag::Erase;
                view.set_selection(Vec::new());
                if hit >= 0 {
                    out.push(EditCommand::Delete(vec![hit]));
                }
                return out;
            }
            EditTool::Mute => {
                self.drag = Drag::Muting;
                if hit >= 0 {
                    let muted = !notes[hit as usize].muted;
                    out.push(EditCommand::Mute { indices: vec![hit], muted });
                }
                return out;
            }
            EditTool::Knife => {
                self.drag = Drag::Knife;
                self.knife_from = (x, y);
                self.knife_to = (x, y);
                return out;
            }
            EditTool::Zoom => {
                self.drag = Drag::ZoomRange;
                return out;
            }
            EditTool::Listen => {
                self.drag = Drag::Listen;
                return out;
            }
            _ => {}
        }

        if hit >= 0 {
            let was_selected = view.is_selected(hit);
            if !was_selected {
                let members = super::note_tools::group_of(pattern, hit);
                view.set_selection(if members.len() > 1 { members } else { Vec::new() });
            }
            self.drag_note = hit;
            self.drag_indices = if view.selection.is_empty() { vec![hit] } else { view.selection.clone() };
            self.drag_originals = self.drag_indices.iter().map(|&i| notes[i as usize].clone()).collect();
            self.drag = if right_edge {
                Drag::Resize
            } else if left_edge {
                Drag::ResizeLeft
            } else {
                Drag::Move
            };
            let snapped = if snap_on { snap_down(view.x_to_tick(x), grid) } else { view.x_to_tick(x).floor() as i64 };
            self.grab_offset = notes[hit as usize].start - snapped;
            view.last_length = notes[hit as usize].length;
            if !mods.shift && !mods.alt && matches!(tool, EditTool::Pencil | EditTool::Brush) && self.drag == Drag::Move {
                self.armed_hold = Some(Hold::Copy);
            }
            out.push(EditCommand::Preview(notes[hit as usize].key));
            return out;
        }

        // empty grid
        view.set_selection(Vec::new());
        if tool == EditTool::DrumPaint {
            self.drag = Drag::DrumPaint;
            self.last_drum_cell = -1;
            self.last_drum_key = -1;
            return out;
        }
        if tool == EditTool::Brush {
            self.drag = Drag::Paint;
            self.paint_length = view.new_note_length(pattern.set_length()).max(1);
            let start = snap_down(view.x_to_tick(x), if snap_on { grid } else { 1 }).max(0);
            self.next_paint_tick = start + self.paint_length;
            out.push(EditCommand::Paint(vec![Note { start, length: self.paint_length, key: view.y_to_key(y), channel, ..Note::default() }]));
            return out;
        }
        self.drag = Drag::Select;
        self.selection_before = Vec::new();
        out
    }

    /// The drag: the commands follow the mouse.
    #[allow(clippy::too_many_arguments)]
    pub fn drag(
        &mut self,
        view: &mut PianoRollView,
        pattern: &Pattern,
        channel: i32,
        all_channels: bool,
        x: i32,
        y: i32,
        mods: Mods,
        snap_on: bool,
        bar: i64,
        kind: GridKind,
        down_x: i32,
        down_y: i32,
    ) -> Vec<EditCommand> {
        let mut out = Vec::new();
        if self.drag == Drag::None {
            return out;
        }
        let notes = pattern.notes.vec().to_vec();
        let grid = view.grid_ticks(bar, kind);
        let snap_key = |k: i32| k;
        match self.drag {
            Drag::Select | Drag::ZoomRange => {
                if (x - down_x).abs() + (y - down_y).abs() < 3 && self.rubber_band.is_empty() {
                    return out;
                }
                let area = view.grid_area;
                self.rubber_band = Rect::new(down_x.min(x), down_y.min(y), (x - down_x).abs(), (y - down_y).abs());
                self.rubber_band = intersect(self.rubber_band, area);
                if self.drag == Drag::ZoomRange {
                    view.zoom_to_ticks(view.x_to_tick(self.rubber_band.x), view.x_to_tick(self.rubber_band.right()), area.w);
                    out.push(EditCommand::View);
                    return out;
                }
                let down_tick = view.x_to_tick(down_x);
                let t0 = down_tick.min(view.x_to_tick(x));
                let t1 = down_tick.max(view.x_to_tick(x));
                let k_top = view.y_to_key(down_y.min(y));
                let k_bottom = view.y_to_key(down_y.max(y));
                let mut box_mode = self.box_mode;
                let s = box_select(
                    &self.selection_before,
                    &view.channel_notes(&notes, channel, all_channels),
                    &notes,
                    t0,
                    t1,
                    k_top,
                    k_bottom,
                    self.down_mods.shift,
                    self.down_mods.ctrl,
                    false,
                    &mut box_mode,
                );
                self.box_mode = box_mode;
                view.set_selection(s.clone());
                out.push(EditCommand::Select(s));
            }
            Drag::Move => {
                let Some(grabbed) = self.drag_indices.iter().position(|&i| i == self.drag_note).and_then(|j| self.drag_originals.get(j).cloned()) else {
                    return out;
                };
                let (d_ticks, d_keys, _) = move_delta(&grabbed, view.x_to_tick(x), view.y_to_key(y), snap_on, grid, self.grab_offset, snap_key, mods, self.down_mods);
                out.push(EditCommand::Move { indices: self.drag_indices.clone(), originals: self.drag_originals.clone(), delta_ticks: d_ticks, delta_keys: d_keys });
            }
            Drag::Resize => {
                let Some(grabbed) = self.drag_indices.iter().position(|&i| i == self.drag_note).map(|j| self.drag_originals[j].clone()) else { return out };
                let delta = resize_delta(&grabbed, view.x_to_tick(x), snap_on, grid);
                view.last_length = grabbed.length + delta;
                out.push(EditCommand::Resize { indices: self.drag_indices.clone(), originals: self.drag_originals.clone(), delta });
            }
            Drag::ResizeLeft => {
                let Some(grabbed) = self.drag_indices.iter().position(|&i| i == self.drag_note).map(|j| self.drag_originals[j].clone()) else { return out };
                let delta = resize_left_delta(&self.drag_originals, &grabbed, view.x_to_tick(x), snap_on, grid);
                out.push(EditCommand::ResizeLeft { indices: self.drag_indices.clone(), originals: self.drag_originals.clone(), delta });
            }
            Drag::Erase => {
                let (hit, _, _) = view.note_at(x, y, &notes, channel, all_channels, true);
                if hit >= 0 {
                    self.erased_something = true;
                    out.push(EditCommand::Delete(vec![hit]));
                }
            }
            Drag::Muting => {
                let (hit, _, _) = view.note_at(x, y, &notes, channel, all_channels, true);
                if hit >= 0 {
                    out.push(EditCommand::Mute { indices: vec![hit], muted: true });
                }
            }
            Drag::Knife => {
                self.knife_to = if mods.shift { (x, y) } else { (self.knife_from.0, y) };
            }
            Drag::Velocity => {
                let value = self.lane_set_value;
                let hits = lane_hits(view, pattern, channel, all_channels, self.last_velocity_x, x);
                self.last_velocity_x = x;
                out.push(EditCommand::Lane { indices: hits, lane: Lane::Velocity, value });
            }
            Drag::VelocityLine => {
                let hits = lane_hits(view, pattern, channel, all_channels, self.down_x, x);
                out.push(EditCommand::Lane { indices: hits, lane: Lane::Velocity, value: self.lane_set_value });
                self.last_velocity_x = x;
            }
            Drag::VelocitySet => {
                let hits = lane_hits(view, pattern, channel, all_channels, self.last_velocity_x, x);
                self.last_velocity_x = x;
                out.push(EditCommand::Lane { indices: hits, lane: Lane::Velocity, value: self.lane_set_value });
            }
            Drag::KeySelect => out.extend(self.drag_key_select(view, &notes, channel, all_channels, y)),
            Drag::RulerSelect => {
                let t0 = view.snap(view.x_to_tick(down_x.min(x)), snap_on, kind, &[], bar);
                let t1 = view.snap(view.x_to_tick(down_x.max(x)) + if snap_on { grid as f64 } else { 0.0 }, snap_on, kind, &[], bar);
                self.rubber_band = Rect::new(view.tick_to_x(t0 as f64) as i32, view.grid_area.y, (view.tick_to_x(t1 as f64) - view.tick_to_x(t0 as f64)) as i32, view.grid_area.h);
                let s = ruler_select(&self.selection_before, &view.channel_notes(&notes, channel, all_channels), &notes, t0, t1);
                view.set_selection(s.clone());
                out.push(EditCommand::TimeRange(t0, t1));
                out.push(EditCommand::Select(s));
            }
            Drag::Seek => {
                let tick = if snap_on { view.snap(view.x_to_tick(x), true, kind, &[], bar) } else { view.x_to_tick(x) as i64 }.max(0);
                out.push(EditCommand::Seek(tick));
            }
            Drag::Pan => {
                view.scroll_ticks = (self.pan_start_ticks - (x - down_x) as f64 / view.pixels_per_tick).max(0.0);
                let max_y = (view.rows.count * view.row_height - view.grid_area.h).max(0);
                view.scroll_y = (self.pan_start_y - (y - down_y)).clamp(0, max_y);
                out.push(EditCommand::View);
            }
            Drag::Paint => {
                let tick = if snap_on { snap_down(view.x_to_tick(x), grid) } else { view.x_to_tick(x).floor() as i64 };
                let mut guard = 0;
                while tick >= self.next_paint_tick && guard < 64 {
                    out.push(EditCommand::Paint(vec![Note {
                        start: self.next_paint_tick,
                        length: self.paint_length,
                        key: view.y_to_key(y),
                        channel,
                        ..Note::default()
                    }]));
                    self.next_paint_tick += self.paint_length;
                    guard += 1;
                }
            }
            Drag::DrumPaint => {
                let cell = grid.max(1);
                let start = if snap_on { snap_down(view.x_to_tick(x), grid) } else { snap_down(view.x_to_tick(x), TICKS_PER_STEP) }.max(0);
                let key = view.y_to_key(y);
                if start != self.last_drum_cell || key != self.last_drum_key {
                    self.last_drum_cell = start;
                    self.last_drum_key = key;
                    out.push(EditCommand::Paint(vec![Note { start, length: cell, key, channel, ..Note::default() }]));
                }
            }
            _ => {}
        }
        out
    }

    fn drag_key_select(&self, view: &mut PianoRollView, notes: &[Note], channel: i32, all_channels: bool, y: i32) -> Vec<EditCommand> {
        let k0 = view.y_to_key(self.down_y);
        let k1 = view.y_to_key(y);
        let s = key_select(&self.selection_before, &view.channel_notes(notes, channel, all_channels), notes, k0, k1);
        view.set_selection(s.clone());
        vec![EditCommand::Select(s)]
    }

    /// The release: ends the gesture, reports what the host may still need.
    pub fn release(&mut self) -> Drag {
        let was = self.drag;
        self.drag = Drag::None;
        self.armed_hold = None;
        was
    }

    /// The hold's state at `now`: `Some((hold, ring_shown))` while armed, `None` once it fired or was dropped.
    pub fn hold_at(&mut self, now_ms: f64, click_hold_enabled: bool) -> Option<(Hold, bool)> {
        let hold = self.armed_hold?;
        let elapsed = (now_ms - self.pressed_at_ms) as i32;
        if !click_hold_enabled || !hold_fires(elapsed) {
            return Some((hold, hold_ring(elapsed)));
        }
        self.armed_hold = None;
        self.hold_step += 1;
        Some((hold, false))
    }
}

/// The notes whose start x lies within ±3 px of the dragged x range.
fn lane_hits(view: &PianoRollView, pattern: &Pattern, channel: i32, all_channels: bool, from_x: i32, to_x: i32) -> Vec<i32> {
    let lo = from_x.min(to_x) - 3;
    let hi = from_x.max(to_x) + 3;
    let notes = pattern.notes.vec();
    view.selection_or_all(notes, channel, all_channels)
        .into_iter()
        .filter(|&i| {
            let x = view.tick_to_x(notes[i as usize].start as f64) as i32;
            (lo..=hi).contains(&x)
        })
        .collect()
}

fn intersect(a: Rect, b: Rect) -> Rect {
    let x = a.x.max(b.x);
    let y = a.y.max(b.y);
    let r = (a.x + a.w).min(b.x + b.w);
    let bo = (a.y + a.h).min(b.y + b.h);
    Rect::new(x, y, (r - x).max(0), (bo - y).max(0))
}


// --- fourth slice: chord stamps, the channel / ghost menus, the holds and the MPE curves ------------------------------

pub struct NamedIntervals {
    pub name: &'static str,
    pub intervals: &'static [i32],
}

/// The chord box's list, in its order.
pub const CHORDS: [NamedIntervals; 12] = [
    NamedIntervals { name: "Note", intervals: &[0] },
    NamedIntervals { name: "Major", intervals: &[0, 4, 7] },
    NamedIntervals { name: "Minor", intervals: &[0, 3, 7] },
    NamedIntervals { name: "Dim", intervals: &[0, 3, 6] },
    NamedIntervals { name: "Aug", intervals: &[0, 4, 8] },
    NamedIntervals { name: "Sus2", intervals: &[0, 2, 7] },
    NamedIntervals { name: "Sus4", intervals: &[0, 5, 7] },
    NamedIntervals { name: "7", intervals: &[0, 4, 7, 10] },
    NamedIntervals { name: "Maj7", intervals: &[0, 4, 7, 11] },
    NamedIntervals { name: "m7", intervals: &[0, 3, 7, 10] },
    NamedIntervals { name: "m9", intervals: &[0, 3, 7, 10, 14] },
    NamedIntervals { name: "Octave", intervals: &[0, 12] },
];

/// The chosen chord's intervals; top-down, the clicked key is its highest note and comes first.
pub fn chord_intervals(index: i32, top_down: bool) -> Vec<i32> {
    let index = index.clamp(0, CHORDS.len() as i32 - 1) as usize;
    let mut intervals = CHORDS[index].intervals.to_vec();
    if top_down && intervals.len() > 1 {
        let top = *intervals.iter().max().unwrap();
        for i in &mut intervals {
            *i -= top;
        }
        intervals.reverse(); // the clicked (top) note first: it leads the drag
    }
    intervals
}

/// The chord stamp's keys around a clicked key (with scale snap, the chord follows the scale).
pub fn stamp_keys(key: i32, chord_index: i32, top_down: bool, snap_key: impl Fn(i32) -> i32) -> Vec<i32> {
    let mut out = Vec::new();
    let mut add = |k: i32| {
        if (0..=127).contains(&k) && !out.contains(&k) {
            out.push(k);
        }
    };
    let snapped = snap_key(key);
    for interval in chord_intervals(chord_index, top_down) {
        if (0..=127).contains(&(snapped + interval)) {
            add(snap_key(snapped + interval));
        }
    }
    out
}

/// The channel box's "All" item id.
pub const ALL_CHANNELS_ID: i32 = 100000;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ChannelBoxItem {
    pub text: String,
    pub id: i32,
    /// "All" is drawn bold
    pub bold: bool,
    /// the separator after "All"
    pub separator_after: bool,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ChannelBoxModel {
    pub items: Vec<ChannelBoxItem>,
    pub selected_id: i32,
}

/// The channel box's list: the bold "All", a separator, then every channel with a filled dot when it has notes.
pub fn channel_box_model(channels: &[(String, bool)], all_channels: bool, selected: i32) -> ChannelBoxModel {
    let mut items = vec![ChannelBoxItem { text: "All".into(), id: ALL_CHANNELS_ID, bold: true, separator_after: true }];
    for (c, (name, has_notes)) in channels.iter().enumerate() {
        items.push(ChannelBoxItem {
            text: format!("{}{name}", if *has_notes { "● " } else { "    " }),
            id: c as i32 + 1,
            bold: false,
            separator_after: false,
        });
    }
    ChannelBoxModel { items, selected_id: if all_channels { ALL_CHANNELS_ID } else { selected + 1 } }
}

/// One ghost-channel menu row.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct GhostMenuItem {
    pub name: String,
    pub ticked: bool,
    /// the edited channel is bold
    pub bold: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct GhostMenu {
    pub all: String,
    pub none: String,
    pub channels: Vec<GhostMenuItem>,
}

pub fn ghost_menu(channel_names: &[String], ghost_shown: &[bool], current: i32) -> GhostMenu {
    GhostMenu {
        all: "All".into(),
        none: "None".into(),
        channels: channel_names
            .iter()
            .enumerate()
            .map(|(c, name)| GhostMenuItem { name: name.clone(), ticked: ghost_shown.get(c).copied().unwrap_or(false), bold: c as i32 == current })
            .collect(),
    }
}

/// Toggling one channel's ghost notes leaves the others as they are.
pub fn toggle_ghost(shown: &mut [bool], channel: i32) {
    if let Some(s) = usize::try_from(channel).ok().and_then(|c| shown.get_mut(c)) {
        *s = !*s;
    }
}

pub fn set_all_ghosts(shown: &mut [bool], on: bool) {
    shown.fill(on);
}

/// The hold's copy effect: the selection cloned one grid step later, the clone being what the drag moves from now on.
#[derive(Clone, Debug, PartialEq)]
pub struct HoldCopy {
    pub ordered: Vec<Note>,
    pub step: i64,
    /// the grabbed note's position in `ordered`
    pub grabbed_at: usize,
}

pub fn copy_hold(notes: &[Note], drag_indices: &[i32], drag_note: i32, grid: i64) -> Option<HoldCopy> {
    let step = grid.max(1);
    let grabbed_at = drag_indices.iter().position(|&i| i == drag_note)?;
    let mut ordered: Vec<Note> = drag_indices
        .iter()
        .filter_map(|&i| usize::try_from(i).ok().and_then(|i| notes.get(i)).cloned())
        .collect();
    if ordered.is_empty() {
        return None;
    }
    for n in &mut ordered {
        n.start += step;
    }
    Some(HoldCopy { ordered, step, grabbed_at })
}

/// The hold's cycle effect: step 0 a plain note, 1 slide, 2 porta, back to 0.
pub fn cycle_hold(step: i32) -> (i32, bool, bool) {
    let next = (step + 1) % 3;
    (next, next == 1, next == 2)
}

/// The hold's glue effect: the note kept after joining is the earlier one.
pub fn glue_pair(a: i32, b: i32) -> i32 {
    a.min(b)
}

// --- the MPE curve lanes (the curve model is lynx-core's `notecurves`) ------------------------------------------------

use lynx_core::notecurves::{self as nc, NoteCurveLane, NoteCurvesRef};

/// The curve point under a (tick, value) point within `radius` ticks, or -1. The nearest wins.
pub fn mpe_point_at(curves: &NoteCurvesRef, lane: NoteCurveLane, tick: f64, value: f32, radius: f64) -> i32 {
    let Some(c) = curves.get() else { return -1 };
    let mut best = -1.0f64;
    let mut found = -1;
    for (i, p) in c.lane(lane).iter().enumerate() {
        let d = (p.tick as f64 - tick).abs();
        if d <= radius && (p.value - value).abs() <= 0.1 && (best < 0.0 || d < best) {
            best = d;
            found = i as i32;
        }
    }
    found
}

/// Adds (or replaces, on the same tick) a point over the note's own base value; returns its index.
pub fn mpe_add_point(curves: &mut NoteCurvesRef, lane: NoteCurveLane, tick: f64, value: f32, base: f32) -> i32 {
    nc::add_point(curves, lane, tick, value, base)
}

/// Deletes a point (double-click on a point; a lane left empty is gone).
pub fn mpe_remove_point(curves: &mut NoteCurvesRef, lane: NoteCurveLane, index: i32) {
    nc::remove_point(curves, lane, index);
}

/// Clears a lane (Alt+click): back to the note's own value.
pub fn mpe_clear_lane(curves: &mut NoteCurvesRef, lane: NoteCurveLane) {
    nc::clear_lane(curves, lane);
}

/// Moves a point (its tick held in the lane, its value clamped for the lane).
pub fn mpe_move_point(curves: &mut NoteCurvesRef, lane: NoteCurveLane, index: i32, tick: f64, value: f32) {
    nc::move_point(curves, lane, index, tick, value);
}

/// One drawn point every 3 px along the drag (the MPE draw gesture's step).
pub fn mpe_draw_step(pixels_per_tick: f64) -> f64 {
    (3.0 / pixels_per_tick.max(1e-9)).max(1.0)
}

/// Draws a line of values between two ticks over the lane's base value.
pub fn mpe_draw(curves: &mut NoteCurvesRef, lane: NoteCurveLane, t0: f64, t1: f64, v0: f32, v1: f32, step_ticks: f64, base: f32) {
    nc::draw_line(curves, lane, t0, v0, t1, v1, step_ticks, base);
}

/// The value a lane starts from without points: pitch 0, slide the note's Mod X, pressure from its Mod Y.
pub fn mpe_base(lane: NoteCurveLane, n: &Note) -> f32 {
    match lane {
        NoteCurveLane::Pitch => 0.0,
        NoteCurveLane::Timbre => n.mod_x,
        NoteCurveLane::Pressure => if n.mod_y.is_finite() { ((n.mod_y - 0.5) * 2.0).clamp(0.0, 1.0) } else { 0.0 },
    }
}

/// The lane a property-lane id edits (`Lane::MpePitch/Slide/Pressure` in that order), if it is an MPE lane.
pub fn mpe_curve_lane(lane: Lane) -> Option<NoteCurveLane> {
    match lane {
        Lane::MpePitch => Some(NoteCurveLane::Pitch),
        Lane::MpeSlide => Some(NoteCurveLane::Timbre),
        Lane::MpePressure => Some(NoteCurveLane::Pressure),
        _ => None,
    }
}

/// Erases the lane between two ticks.
pub fn mpe_erase(curves: &mut NoteCurvesRef, lane: NoteCurveLane, t0: f64, t1: f64) {
    nc::erase(curves, lane, t0, t1);
}

/// The value a lane shows at a tick (the note's own value where the curve has no point).
pub fn mpe_value_at(curves: &NoteCurvesRef, lane: NoteCurveLane, tick: f64, fallback: f32) -> f32 {
    curves.get().map_or(fallback, |c| c.value_at(lane, tick, fallback))
}

// --- glue / join (the hold's glue effect and Ctrl+G; core/NoteEdit.h `join`) -----------------------------------------

/// Joins the touching/overlapping notes among `indices` (same channel and key, next starting no later than
/// the keeper's end): the keeper (first by channel/key/start) stretches to the joined end, the rest go, and the
/// second note's curves take over from the joint. Returns how many notes were removed.
pub fn glue_notes(pattern: &mut Pattern, indices: &[i32]) -> usize {
    let notes: Vec<Note> = pattern.notes.iter().cloned().collect();
    let mut order: Vec<i32> = indices.iter().copied().filter(|&i| usize::try_from(i).is_ok_and(|u| u < notes.len())).collect();
    order.sort_unstable();
    order.dedup();
    order.sort_by(|&a, &b| {
        let (x, y) = (&notes[a as usize], &notes[b as usize]);
        (x.channel, x.key, x.start).cmp(&(y.channel, y.key, y.start))
    });
    let mut doomed: Vec<usize> = Vec::new();
    let mut keeper: Option<usize> = None;
    for i in order {
        let i = i as usize;
        if let Some(k) = keeper {
            let (kn, n) = (&notes[k], &notes[i]);
            if kn.channel == n.channel && kn.key == n.key && n.start <= kn.start + kn.length.max(0) {
                doomed.push(i);
                continue;
            }
        }
        keeper = Some(i);
    }
    if doomed.is_empty() {
        return 0;
    }
    // apply on a clone, then write back (keeper lengths grow as later notes join it)
    let mut out: Vec<Note> = notes.clone();
    let mut keeper: Option<usize> = None;
    let mut order2: Vec<usize> = indices.iter().filter_map(|&i| usize::try_from(i).ok()).filter(|&u| u < notes.len()).collect();
    order2.sort_unstable();
    order2.dedup();
    order2.sort_by(|&a, &b| (notes[a].channel, notes[a].key, notes[a].start).cmp(&(notes[b].channel, notes[b].key, notes[b].start)));
    for i in order2 {
        if let Some(k) = keeper {
            if out[k].channel == notes[i].channel && out[k].key == notes[i].key && notes[i].start <= out[k].start + out[k].length.max(0) {
                join_curves(&mut out[k], &notes[i]);
                out[k].length = (out[k].start + out[k].length).max(notes[i].start + notes[i].length) - out[k].start;
                continue;
            }
        }
        keeper = Some(i);
    }
    out.retain(|_| true);
    let mut kept: Vec<Note> = Vec::with_capacity(out.len());
    for (idx, n) in out.into_iter().enumerate() {
        if !doomed.contains(&idx) {
            kept.push(n);
        }
    }
    let removed = doomed.len();
    *pattern.notes.edit() = kept;
    pattern.sort_notes();
    removed
}

fn join_curves(keeper: &mut Note, next: &Note) {
    if !keeper.curves.has() && !next.curves.has() {
        return;
    }
    let off = (next.start - keeper.start) as f64;
    let base = |m: &Note, l: NoteCurveLane| mpe_base(l, m);
    let mut joined = keeper.curves.clone();
    {
        let c = joined.edit();
        for lane in [NoteCurveLane::Pitch, NoteCurveLane::Timbre, NoteCurveLane::Pressure] {
            let from: Vec<_> = next.curves.lane(lane).clone();
            if from.is_empty() && c.lane(lane).is_empty() {
                continue;
            }
            let to = c.lane_mut(lane);
            if to.is_empty() {
                to.push(nc::NoteCurvePoint { tick: 0.0, value: base(keeper, lane) });
            }
            // value the keeper's lane held at the joint, before the erase below cuts it off
            let held = {
                let tmp = keeper.curves.clone();
                tmp.value_at(lane, off, base(keeper, lane))
            };
            to.retain(|q| (q.tick as f64) < off);
            to.push(nc::NoteCurvePoint { tick: (off - 1.0).max(0.0) as f32, value: held });
            if from.is_empty() {
                to.push(nc::NoteCurvePoint { tick: off as f32, value: base(next, lane) });
            }
            for q in from {
                to.push(nc::NoteCurvePoint { tick: (off + q.tick as f64) as f32, value: q.value });
            }
        }
    }
    keeper.curves = joined;
    keeper.curves.tidy();
}

// --- the Scale degree chord stamp (core/KeyRegions.h `diatonicChord`) ------------------------------------------------

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DegreeSize {
    Triad,
    Sixth,
    Seventh,
    Ninth,
}

/// The degree chord in the scale at `key`: root first (it leads the drag), then the rest from the lowest up.
/// Empty when the scale is empty. `root`/`steps` are the region's scale (e.g. C major = 0, [0,2,4,5,7,9,11]).
pub fn degree_stamp_keys(key: i32, root: i32, steps: &[i32], size: DegreeSize, inversion: i32) -> Vec<i32> {
    if steps.is_empty() {
        return Vec::new();
    }
    let contains = |k: i32| steps.contains(&((((k - root) % 12) + 12) % 12));
    let mut root_key = key;
    for d in 0..12 {
        if contains(key - d) {
            root_key = key - d;
            break;
        }
        if contains(key + d) {
            root_key = key + d;
            break;
        }
    }
    let rel = ((root_key - root) % 12 + 12) % 12;
    let n = steps.len() as i32;
    let degree = steps.iter().position(|&s| s == rel).unwrap_or(0) as i32;
    let above = |k: i32| {
        let d = degree + k;
        steps[(d.rem_euclid(n)) as usize] + 12 * (d.div_euclid(n)) - steps[degree as usize]
    };
    let mut intervals = vec![0, above(2), above(4)];
    if size == DegreeSize::Sixth {
        intervals.push(above(5));
    }
    if matches!(size, DegreeSize::Seventh | DegreeSize::Ninth) {
        intervals.push(above(6));
    }
    if size == DegreeSize::Ninth {
        intervals.push(above(8));
    }
    intervals.sort_unstable();
    intervals.dedup();
    let inversion = inversion.clamp(0, intervals.len() as i32 - 1);
    for _ in 0..inversion {
        let first = intervals.remove(0);
        intervals.push(first + 12);
    }
    // the root leads, then the others from the lowest up (the stamp's own order); an inversion can
    // put the root an octave up, so lead with the chord's own octave of it
    let root_iv = intervals.iter().copied().find(|i| i.rem_euclid(12) == 0).unwrap_or(0);
    let mut out = Vec::new();
    for iv in std::iter::once(root_iv).chain(intervals.iter().copied()) {
        let k = root_key + iv;
        if (0..=127).contains(&k) && !out.contains(&k) {
            out.push(k);
        }
    }
    out
}

// --- the note inspector (ui/EditorTools.cpp `NoteInspector`: only touched fields are written) ---------------------------

#[derive(Clone, Debug, Default, PartialEq)]
pub struct InspectorEdit {
    pub velocity: Option<f32>,
    pub pan: Option<f32>,
    pub release: Option<f32>,
    pub fine_pitch: Option<f32>,
    pub mod_x: Option<f32>,
    pub mod_y: Option<f32>,
    pub repeat: Option<i32>,
    /// the slider's 1..16 (Colour group); stored as value-1, clamped 0..15
    pub colour_group: Option<i32>,
    pub chance: Option<f32>,
    pub velocity_range: Option<f32>,
    /// ratchets slider 1..=8; 1 or less is stored as 0 (none)
    pub ratchets: Option<i32>,
    pub ratchet_velocity: Option<f32>,
    /// a condition preset index (see `preset`/`apply_preset`)
    pub condition_preset: Option<i32>,
    pub cycle: Option<(u8, u16)>,
    pub slide: Option<bool>,
    pub porta: Option<bool>,
    /// single-note only; length must be > 0 or the whole apply is rejected (the C++ marks it warning and writes nothing)
    pub start: Option<i64>,
    pub length: Option<i64>,
}

/// The inspector's valid indices (out-of-range dropped) and whether it edits a single note.
pub fn inspector_indices(notes: &[Note], indices: &[i32]) -> Vec<i32> {
    indices.iter().copied().filter(|&i| usize::try_from(i).is_ok_and(|u| u < notes.len())).collect()
}

/// Applies an inspector edit: only touched fields are written, and a note whose start/key changed since the
/// inspector opened (`originals`, parallel to `indices`) is skipped. Returns false (writing nothing) when a
/// touched length is not positive. A single-note edit also sorts the pattern.
pub fn inspector_apply(pattern: &mut Pattern, indices: &[i32], originals: &[Note], edit: &InspectorEdit) -> bool {
    if edit.length.is_some_and(|l| l <= 0) {
        return false;
    }
    let single = indices.len() == 1;
    let notes = pattern.notes.edit();
    for (k, &i) in indices.iter().enumerate() {
        let Some(n) = usize::try_from(i).ok().and_then(|u| notes.get_mut(u)) else { continue };
        if let Some(o) = originals.get(k) {
            if n.start != o.start || n.key != o.key {
                continue;
            }
        }
        if let Some(v) = edit.velocity { n.velocity = v; }
        if let Some(v) = edit.pan { n.pan = v; }
        if let Some(v) = edit.release { n.release = v; }
        if let Some(v) = edit.fine_pitch { n.fine_pitch = v; }
        if let Some(v) = edit.mod_x { n.mod_x = v; }
        if let Some(v) = edit.mod_y { n.mod_y = v; }
        if let Some(v) = edit.repeat { n.repeat = v.clamp(0, lynx_core::song::noterepeat::RATE_COUNT); }
        if let Some(v) = edit.colour_group { n.colour = (v - 1).clamp(0, 15); }
        if let Some(v) = edit.chance { n.chance = v; }
        if let Some(v) = edit.velocity_range { n.velocity_range = v; }
        if let Some(v) = edit.ratchets { n.ratchets = if v > 1 { v } else { 0 }; }
        if let Some(v) = edit.ratchet_velocity { n.ratchet_velocity = v; }
        if let Some(p) = edit.condition_preset { apply_preset(n, preset(p)); }
        if let Some((len, mask)) = edit.cycle {
            n.cycle = len;
            n.cycle_mask = if len > 1 { mask } else { 0 };
        }
        if let Some(v) = edit.slide { n.slide = v; }
        if let Some(v) = edit.porta { n.porta = v; }
        if single {
            if let Some(s) = edit.start { n.start = s; }
            if let Some(l) = edit.length { n.length = l; }
        }
    }
    // a probability group has one Chance (the group spread is `note_tools`' job; kept with the host edit)
    if single {
        pattern.sort_notes();
    }
    true
}

/// The inspector's reset levels (FL's Reset: the note defaults, chance back to 100%).
pub fn inspector_reset() -> InspectorEdit {
    let d = Note::default();
    InspectorEdit {
        velocity: Some(d.velocity), pan: Some(0.0), release: Some(d.release), fine_pitch: Some(0.0),
        mod_x: Some(d.mod_x), mod_y: Some(d.mod_y), chance: Some(1.0), velocity_range: Some(0.0),
        repeat: Some(0), ratchets: Some(1), ratchet_velocity: Some(0.0),
        ..InspectorEdit::default()
    }
}

// --- Piano roll scripting: the score a script sees and how its result is written back ---------------------------------
// The Python run itself is the host's (`core/PianoRollScript.cpp` embeds an interpreter); this is the model it
// exchanges: FL's units in `ScriptNote`, selection scoping in `script_score_of`, byte storage in `script_apply`.

#[derive(Clone, Debug, PartialEq)]
pub struct ScriptNote {
    pub number: i32,
    pub time: i64,
    pub length: i64,
    pub group: i32,
    /// 0..1 (0.5 = centre)
    pub pan: f64,
    pub velocity: f64,
    pub release: f64,
    pub color: i32,
    /// Mod X / Mod Y, 0..1
    pub fcut: f64,
    pub fres: f64,
    /// fine pitch in 10-cent units (FL's pitchofs: -120..120 at store; the note holds cents)
    pub pitchofs: i32,
    pub slide: bool,
    pub porta: bool,
    pub muted: bool,
    pub selected: bool,
    /// the index into `ScriptScore::source` this note came from (-1 = added by the script)
    pub origin: i32,
}

impl Default for ScriptNote {
    fn default() -> Self {
        // FL's Note() defaults (100/128 velocity, half release, fcut/fres 128/255)
        Self { number: 0, time: 0, length: 0, group: 0, pan: 0.5, velocity: 0.78125, release: 0.5, color: 0,
               fcut: 128.0 / 255.0, fres: 128.0 / 255.0, pitchofs: 0, slide: false, porta: false, muted: false,
               selected: false, origin: -1 }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct ScriptMarker {
    pub time: i64,
    pub name: String,
    pub mode: i32,
    pub tsnum: i32,
    pub tsden: i32,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct ScriptScore {
    pub ppq: i64,
    pub tsnum: i32,
    pub tsden: i32,
    pub notes: Vec<ScriptNote>,
    pub has_selection: bool,
    pub markers: Vec<ScriptMarker>,
    /// timeline selection; `end <= start` = none
    pub selection_start: i64,
    pub selection_end: i64,
    pub defaults: ScriptNote,
    /// groups used only by notes the script does not see (for `getNextFreeGroupIndex`)
    pub other_groups: Vec<i32>,
    pub source_index: Vec<i32>,
    pub source: Vec<Note>,
}

fn script_note_of(n: &Note) -> ScriptNote {
    ScriptNote {
        number: n.key, time: n.start, length: n.length, group: n.group,
        pan: (((n.pan as f64) + 1.0) * 0.5).clamp(0.0, 1.0),
        velocity: n.velocity as f64, release: n.release as f64, color: n.colour & 15,
        fcut: n.mod_x as f64, fres: n.mod_y as f64, pitchofs: n.fine_pitch.round() as i32,
        slide: n.slide, porta: n.porta, muted: n.muted, selected: false, origin: -1,
    }
}

/// The score of `channel`'s notes (only the selected ones when any of the channel's notes is selected),
/// with FL's marker conversion (a signature marker's mode is FL's time-signature marker, its numbers its own).
pub fn script_score_of(pattern: &Pattern, channel: i32, selection: &[i32], beats_per_bar: i32, beat_unit: i32, time_from: i64, time_to: i64, draw_defaults: &Note) -> ScriptScore {
    use lynx_core::song::marker::Marker;
    let mut sc = ScriptScore { ppq: PPQ as i64, tsnum: if beats_per_bar > 0 { beats_per_bar } else { 4 },
        tsden: if beat_unit > 0 { beat_unit } else { 4 }, ..Default::default() };
    let mut selected = vec![false; pattern.notes.size()];
    for &i in selection {
        if let Some(u) = usize::try_from(i).ok().filter(|&u| u < pattern.notes.size()) {
            if pattern.notes[u].channel == channel {
                selected[u] = true;
            }
        }
    }
    sc.has_selection = selected.iter().any(|&s| s);
    for (i, n) in pattern.notes.iter().enumerate() {
        let seen = n.channel == channel && (!sc.has_selection || selected[i]);
        if !seen {
            if n.group > 0 && !sc.other_groups.contains(&n.group) {
                sc.other_groups.push(n.group);
            }
            continue;
        }
        let mut s = script_note_of(n);
        s.selected = selected[i];
        s.origin = sc.source.len() as i32;
        sc.notes.push(s);
        sc.source_index.push(i as i32);
        sc.source.push(n.clone());
    }
    for m in &pattern.markers {
        let sig = m.is_signature();
        sc.markers.push(ScriptMarker {
            time: m.tick, name: m.name.clone(),
            mode: if sig { Marker::TIME_SIGNATURE } else { m.action },
            tsnum: if sig { m.numerator } else { 4 }, tsden: if sig { m.denominator } else { 4 },
        });
    }
    if time_to > time_from {
        sc.selection_start = time_from;
        sc.selection_end = time_to;
    }
    sc.defaults = script_note_of(draw_defaults);
    sc.defaults.time = 0;
    sc
}

fn stored(v: f64, scale: f64) -> f64 {
    (v * scale).round().clamp(0.0, 255.0) / scale
}

/// Writes a script's result back into `pattern`: the notes it saw are replaced by its notes (LYNX-only fields
/// survive through `origin`), stored as FL bytes (pan/velocity/release ×128, Mod X/Y ×255, pitchofs via
/// |pitchofs+120|), then sorted by start. Returns the indices the script left selected.
pub fn script_apply(pattern: &mut Pattern, channel: i32, score: &ScriptScore) -> Vec<i32> {
    use lynx_core::song::marker::Marker;
    let mut gone = vec![false; pattern.notes.size()];
    for &i in &score.source_index {
        if let Some(u) = usize::try_from(i).ok().filter(|&u| u < gone.len()) {
            gone[u] = true;
        }
    }
    let mut all: Vec<(Note, bool)> = pattern.notes.iter().enumerate().filter(|(i, _)| !gone[*i]).map(|(_, n)| (n.clone(), false)).collect();
    for s in &score.notes {
        let mut n = usize::try_from(s.origin).ok().and_then(|u| score.source.get(u)).cloned().unwrap_or_default();
        n.channel = channel;
        n.key = s.number.clamp(0, 127);
        n.start = s.time.clamp(0, i32::MAX as i64);
        n.length = s.length.clamp(1, i32::MAX as i64);
        n.group = s.group.clamp(0, 0xffff);
        n.pan = (stored(s.pan, 128.0).clamp(0.0, 1.0) * 2.0 - 1.0) as f32;
        n.velocity = stored(s.velocity, 128.0).clamp(0.0, 1.0) as f32;
        n.release = stored(s.release, 128.0).clamp(0.0, 1.0) as f32;
        n.colour = s.color & 15;
        n.mod_x = stored(s.fcut, 255.0).clamp(0.0, 1.0) as f32;
        n.mod_y = stored(s.fres, 255.0).clamp(0.0, 1.0) as f32;
        n.fine_pitch = ((s.pitchofs + 120).abs().clamp(0, 240) - 120) as f32;
        n.slide = s.slide;
        n.porta = s.porta;
        n.muted = s.muted;
        all.push((n, s.selected));
    }
    all.sort_by(|a, b| a.0.start.cmp(&b.0.start));
    let selected: Vec<i32> = all.iter().enumerate().filter(|(_, (_, sel))| *sel).map(|(i, _)| i as i32).collect();
    *pattern.notes.edit() = all.into_iter().map(|(n, _)| n).collect();
    pattern.markers.clear();
    for s in &score.markers {
        let mut m = Marker::default();
        m.tick = s.time.clamp(0, i32::MAX as i64);
        m.name = s.name.clone();
        m.action = s.mode.clamp(0, 12);
        if m.action == Marker::TIME_SIGNATURE {
            m.numerator = s.tsnum.clamp(1, 64);
            m.denominator = s.tsden.clamp(1, 64);
        }
        pattern.markers.push(m);
    }
    pattern.markers.sort_by(|a, b| a.tick.cmp(&b.tick));
    selected
}

/// The next free group index a script sees: one past the highest group in use (unseen notes included).
pub fn script_next_free_group(score: &ScriptScore) -> i32 {
    let mut best = 0;
    for g in score.other_groups.iter().copied().chain(score.notes.iter().map(|n| n.group)) {
        best = best.max(g);
    }
    best + 1
}

#[cfg(test)]
mod tests {
    use super::*;
    use lynx_core::song::meter::Meter;
    use lynx_core::song::pattern::Pattern;

    fn view() -> PianoRollView {
        let mut v = PianoRollView::default();
        v.set_bounds(1000, 700, 72, 0, 0);
        v
    }

    fn note(start: i64, length: i64, key: i32) -> Note {
        Note { start, length, key, channel: 0, ..Note::default() }
    }

    #[test]
    fn key_rows_are_top_down() {
        let rows = KeyRows::default();
        assert_eq!(rows.count, 128);
        assert_eq!(rows.key_of_row[0], 127);
        assert_eq!(rows.key_of_row[127], 0);
        assert_eq!(rows.row_of_key[60], 67);
        assert!(rows.shown(0) && !rows.shown(128) && !rows.shown(-1));
    }

    #[test]
    fn folding_keeps_the_scale() {
        let rows = key_rows(0, 1, true); // C major
        assert_eq!(rows.count, 75, "seven notes per octave");
        assert!(rows.shown(60) && rows.shown(62) && !rows.shown(61));
        assert_eq!(rows.step(61, 0), 62, "a folded key steps to the shown key above");
        assert_eq!(rows.step(60, 1), 62);
        assert_eq!(rows.step(62, -1), 60);
        assert_eq!(key_rows(0, 0, true).count, 128, "no scale: no fold");
    }

    #[test]
    fn pad_rows_are_the_given_keys() {
        let rows = key_rows_of(&[36, 38, 42]);
        assert_eq!(rows.count, 3);
        assert_eq!(rows.key_of_row[0], 42);
        assert_eq!(rows.key_of_row[2], 36);
        assert_eq!(key_rows_of(&[]).count, 128);
        assert_eq!(key_rows_of(&[200]).count, 0, "out of range keys are ignored");
    }

    #[test]
    fn scale_membership_and_snapping() {
        assert!(in_scale(60, 0, 1) && !in_scale(61, 0, 1));
        assert!(in_scale(61, 0, 0), "no scale: everything");
        assert_eq!(snap_to_scale(61, 0, 1), 60);
        assert_eq!(snap_to_scale(61, 0, 0), 61);
        assert_eq!(snap_to_scale(127, 0, 1), 127);
    }

    #[test]
    fn grid_snapping() {
        assert_eq!(snap_down(37.9, 10), 30);
        assert_eq!(snap_down(37.9, 1), 37);
        assert_eq!(snap_round(35.0, 10), 40, "a tie goes later");
        assert_eq!(snap_round(34.0, 10), 30);
        assert_eq!(snap_nearest(21.0, &[0, 20, 80], 5.0, 16), 20);
        assert_eq!(snap_nearest(21.0, &[0, 20, 80], 0.5, 16), 16);
    }

    #[test]
    fn screen_step_is_never_finer_than_a_step() {
        // at 1 px per tick the first step is already wide enough
        assert_eq!(screen_step(1.0, 3840, 16.0), TICKS_PER_STEP / 4);
        // very zoomed out: whole bars, doubled
        assert_eq!(screen_step(0.001, 3840, 16.0), 30720);
        // between: a beat
        assert_eq!(screen_step(0.02, 3840, 16.0), PPQ);
    }

    #[test]
    fn geometry_maps_ticks_and_keys() {
        let v = view();
        assert_eq!(v.tick_to_x(0.0), 72.0);
        assert_eq!(v.tick_to_x(240.0), 72.0 + 240.0 * (24.0 / 240.0));
        assert_eq!(v.x_to_tick(72), 0.0);
        let key = v.y_to_key(HEADER_HEIGHT + 5);
        assert!(v.key_to_y(key) <= HEADER_HEIGHT + 5 && HEADER_HEIGHT + 5 < v.key_to_y(key) + v.row_height);
        assert_eq!(v.row_for(60), 67);
    }

    #[test]
    fn keyboard_velocity_is_soft_at_the_base() {
        let v = view();
        assert!((v.key_velocity_at(0, 60) - 1.0 / 71.0).abs() < 1e-6);
        assert!((v.key_velocity_at(71, 60) - 1.0).abs() < 1e-6);
        assert!((key_click_velocity(5.0, 0.0) - 0.8).abs() < 1e-6);
        // a black key is shorter
        assert!(v.key_velocity_at(40, 61) > v.key_velocity_at(40, 60));
    }

    #[test]
    fn grid_ticks_follow_the_snap_box() {
        let v = view();
        assert_eq!(v.grid_ticks(3840, GridKind::None), 1);
        assert_eq!(v.grid_ticks(3840, GridKind::Ticks(30)), 30);
        assert_eq!(v.grid_ticks(3840, GridKind::Bar), 3840);
        assert!(v.grid_ticks(3840, GridKind::Screen) >= TICKS_PER_STEP / 4);
    }

    #[test]
    fn snap_prefers_note_edges_when_nearest() {
        let v = view();
        assert_eq!(v.snap(37.9, false, GridKind::Bar, &[], 3840), 37);
        assert_eq!(v.snap(37.9, true, GridKind::Ticks(10), &[], 3840), 30);
        // 19 is 1 tick from the candidate 20 at 24 px per step (max distance 10 ticks)
        assert_eq!(v.snap(19.0, true, GridKind::Nearest, &[20], 3840), 20);
        assert_eq!(v.snap(5.0, true, GridKind::Nearest, &[20], 3840), 20);
        assert_eq!(v.snap(5.0, true, GridKind::Nearest, &[900], 3840), 0, "no candidate near: the grid below");
    }

    #[test]
    fn note_length_and_view_length() {
        let mut v = view();
        v.last_length = 111;
        assert_eq!(v.new_note_length(0), 111);
        assert_eq!(v.new_note_length(50), 50);
        let mut p = Pattern::default();
        p.notes.push(note(0, 100, 60));
        let meter = Meter::default();
        assert_eq!(PianoRollView::view_length_ticks(&p, 3840, meter), p.effective_length(meter) + 4 * 3840);
    }

    #[test]
    fn scrolling_is_clamped() {
        let mut v = view();
        v.scroll_ticks = 99999.0;
        v.scroll_y = 99999;
        v.clamp_scroll(20000, v.grid_area);
        assert_eq!(v.scroll_ticks, 20000.0 - v.grid_area.w as f64 / v.pixels_per_tick);
        assert_eq!(v.scroll_y, 128 * 18 - v.grid_area.h);
        v.scroll_ticks = -5.0;
        v.scroll_y = -5;
        v.clamp_scroll(20000, v.grid_area);
        assert_eq!((v.scroll_ticks, v.scroll_y), (0.0, 0));
    }

    #[test]
    fn selection_is_sorted_unique_and_channel_scoped() {
        let mut v = view();
        let notes = vec![note(0, 10, 60), note(0, 10, 61), note(0, 10, 62)];
        assert_eq!(v.channel_notes(&notes, 0, false), vec![0, 1, 2]);
        let mut n2 = notes.clone();
        n2[1].channel = 3;
        assert_eq!(v.channel_notes(&n2, 0, false), vec![0, 2]);
        assert_eq!(v.channel_notes(&n2, 0, true), vec![0, 1, 2]);
        v.set_selection(vec![2, 0, 2]);
        assert_eq!(v.selection, vec![0, 2]);
        assert!(v.is_selected(2) && !v.is_selected(1));
        assert_eq!(v.selection_or_all(&notes, 0, false), vec![0, 2], "the selection wins");
        v.set_selection(vec![]);
        assert_eq!(v.selection_or_all(&notes, 0, false), vec![0, 1, 2]);
        v.select_all(&notes, 0, false);
        assert_eq!(v.selection, vec![0, 1, 2]);
    }

    #[test]
    fn hit_testing_finds_the_top_note_and_its_edges() {
        let v = view();
        let notes = vec![note(0, 240, 60), note(0, 240, 60)];
        let (x, y) = (v.tick_to_x(120.0) as i32, v.key_to_y(60) + 2);
        let (i, right, left) = v.note_at(x, y, &notes, 0, false, true);
        assert_eq!(i, 1, "the last drawn wins");
        assert!(!right && !left);
        let right_x = v.tick_to_x(239.0) as i32;
        assert_eq!(v.note_at(right_x, y, &notes, 0, false, true).1, true);
        let left_x = v.tick_to_x(1.0) as i32;
        assert_eq!(v.note_at(left_x, y, &notes, 0, false, true).2, true);
        assert_eq!(v.note_at(0, y, &notes, 0, false, true).0, -1, "outside the grid");
    }

    #[test]
    fn hover_on_the_keyboard_and_a_ghost() {
        let v = view();
        let notes = vec![note(0, 240, 60)];
        let h = v.hover_at(10, HEADER_HEIGHT + 5, &notes, 0, false, true);
        assert_eq!(h.key, v.y_to_key(HEADER_HEIGHT + 5));
        assert_eq!(h.note, -1);
        let mut other = note(0, 240, 60);
        other.channel = 2;
        let notes2 = vec![other];
        let x = v.tick_to_x(100.0) as i32;
        let y = v.key_to_y(60) + 2;
        assert_eq!(v.ghost_at(x, y, &notes2, 0, |_| true), 0);
        assert_eq!(v.ghost_at(x, y, &notes2, 0, |_| false), -1);
    }

    #[test]
    fn stretch_handle_spans_the_selection() {
        let mut v = view();
        let notes = vec![note(0, 100, 60), note(50, 200, 64)];
        v.selection = vec![0, 1];
        let h = v.stretch_handle(&notes, 0, false).unwrap();
        assert_eq!(h.x, v.tick_to_x(250.0) as i32 + 2);
        v.selection = vec![];
        assert!(v.stretch_handle(&notes, 0, false).is_none());
    }

    #[test]
    fn mute_and_porta_edit_the_pattern() {
        let mut v = view();
        let mut p = Pattern::default();
        p.notes.push(note(0, 10, 60));
        p.notes.push(note(10, 10, 61));
        v.selection = vec![1];
        v.set_notes_muted(&mut p, 0, false, true);
        assert!(!p.notes[0].muted && p.notes[1].muted);
        assert_eq!(v.toggle_porta(&mut p, 0, false), Some(true));
        assert!(p.notes[1].porta);
        assert_eq!(v.toggle_porta(&mut p, 0, false), Some(false));
        assert!(!p.notes[1].porta);
        v.set_selection(vec![]);
        v.set_notes_muted(&mut p, 0, false, true);
        assert!(p.notes[0].muted && p.notes[1].muted, "no selection: every note");
    }

    #[test]
    fn lane_values_round_trip_their_rules() {
        let mut n = Note::default();
        Lane::Velocity.set_value(&mut n, 0.25);
        assert_eq!(Lane::Velocity.value(&n), 0.25);
        Lane::Pan.set_value(&mut n, 0.51);
        assert_eq!(n.pan, 0.0, "snaps to centre");
        Lane::Pan.set_value(&mut n, 1.0);
        assert_eq!(n.pan, 1.0);
        Lane::Chance.set_value(&mut n, 0.1234);
        assert_eq!(n.chance, 0.12);
        Lane::Ratchets.set_value(&mut n, 1.0);
        assert_eq!(n.ratchets, MAX_RATCHETS);
        assert_eq!(ratchet_count(&n), MAX_RATCHETS);
        assert_eq!(Lane::Ratchets.value_text(1.0), "8 strikes");
        assert_eq!(Lane::Ratchets.value_text(0.0), "No ratchets");
        assert!(Lane::Pan.is_bipolar() && !Lane::Velocity.is_bipolar());
        assert!(Lane::Chance.is_chance());
    }

    #[test]
    fn applying_a_lane_value_hits_the_notes_under_the_x() {
        let mut v = view();
        let mut p = Pattern::default();
        p.notes.push(note(0, 10, 60));
        p.notes.push(note(240, 10, 61));
        let x0 = v.tick_to_x(0.0) as i32;
        let hits = v.apply_lane_value(&mut p, Lane::Velocity, x0 + 2, 0.5, x0, 0, false);
        assert_eq!(hits, vec![0]);
        assert_eq!(p.notes[0].velocity, 0.5);
        assert_eq!(p.notes[1].velocity, Note::default().velocity);
        assert_eq!(PianoRollView::velocity_from_y(Rect::new(0, 0, 10, 80), 78), 0.0);
        assert_eq!(PianoRollView::velocity_from_y(Rect::new(0, 0, 10, 80), 2), 1.0);
    }

    #[test]
    fn zoom_keeps_the_anchor_tick() {
        let mut v = view();
        v.set_bounds(1000, 700, 72, 0, 0);
        let grid = v.grid_area;
        v.pixels_per_tick = 0.1;
        v.scroll_ticks = 0.0;
        let anchor_before = v.x_to_tick(500);
        v.zoom_in(500, 2.0, grid, 20000);
        assert!((v.x_to_tick(500) - anchor_before).abs() < 1.0);
        v.zoom_to_ticks(100.0, 200.0, 900);
        assert_eq!(v.scroll_ticks, 100.0);
        assert!((v.pixels_per_tick - 9.0).abs() < 1e-9);
    }

    #[test]
    fn vertical_zoom_keeps_the_key_under_the_cursor() {
        let mut v = view();
        v.set_bounds(1000, 700, 72, 0, 0);
        let grid = v.grid_area;
        let key = 60;
        let centre = v.key_to_y(key) + v.row_height / 2;
        v.set_row_height_around(30, key, centre, grid);
        assert_eq!(v.row_height, 30);
        assert_eq!(v.key_to_y(key) + v.row_height / 2, centre);
        v.set_row_height_around(1000, key, centre, grid);
        assert_eq!(v.row_height, MAX_KEY_HEIGHT);
        v.set_row_height_around(0, key, centre, grid);
        assert_eq!(v.row_height, MIN_KEY_HEIGHT);
    }

    #[test]
    fn zoom_anchor_is_the_middle_of_the_notes_in_view() {
        let v = view();
        let notes = vec![note(0, 10, 60), note(0, 10, 64), note(0, 10, 100)];
        assert_eq!(v.zoom_anchor_key(&notes, 0, false), 62, "the 100 is out of view");
        assert_eq!(zoom_wheel_anchor(&[], 80, 60), 70);
    }

    #[test]
    fn press_actions_follow_fl() {
        assert_eq!(left_action(EditTool::Pencil, Target::Empty, Mods::default()), Action::Create);
        assert_eq!(left_action(EditTool::Brush, Target::Empty, Mods::default()), Action::Paint);
        assert_eq!(left_action(EditTool::Pencil, Target::Item, Mods::default()), Action::Move);
        assert_eq!(left_action(EditTool::Pencil, Target::Item, Mods { shift: true, ..Mods::default() }), Action::CopyMove);
        assert_eq!(left_action(EditTool::Pencil, Target::RightEdge, Mods::default()), Action::ResizeRight);
        assert_eq!(left_action(EditTool::Lasso, Target::Empty, Mods::default()), Action::BoxSelect);
        assert_eq!(left_action(EditTool::Pencil, Target::Item, Mods { ctrl: true, ..Mods::default() }), Action::BoxSelect);
        assert_eq!(left_action(EditTool::Pencil, Target::Item, Mods { ctrl: true, shift: true, ..Mods::default() }), Action::ToggleSelect);
        assert_eq!(left_action(EditTool::Eraser, Target::Empty, Mods::default()), Action::Erase);
        assert_eq!(left_action(EditTool::Mute, Target::Empty, Mods::default()), Action::ToggleMute);
        assert_eq!(left_action(EditTool::Knife, Target::Empty, Mods::default()), Action::Slice);
        assert_eq!(target_for(Zone::RightEdge), Target::RightEdge);
        assert_eq!(target_for(Zone::Outside), Target::Empty);
    }

    #[test]
    fn preview_follows_the_transport() {
        assert!(previews_edited_note(false, false));
        assert!(!previews_edited_note(true, false));
        assert!(previews_edited_note(true, true));
    }

    #[test]
    fn cycle_text_and_parse_round_trip() {
        assert_eq!(cycle_text(4, 0b0101), "1+3:4");
        assert_eq!(cycle_text(4, 0b1010), "2+4:4");
        assert_eq!(cycle_text(4, 0), "-:4");
        assert_eq!(cycle_text(1, 1), "");
        assert_eq!(parse_cycle("2:4"), Some((4, 0b0010)));
        assert_eq!(parse_cycle("2+4:4"), Some((4, 0b1010)));
        assert_eq!(parse_cycle("1,3/4"), Some((4, 0b0101)));
        assert_eq!(parse_cycle("2 4 of 4"), Some((4, 0b1010)));
        assert_eq!(parse_cycle(""), Some((0, 0)));
        assert_eq!(parse_cycle("4"), None);
        assert_eq!(parse_cycle("x"), None);
        assert_eq!(parse_cycle("5:4"), None, "a pass past the cycle");
        assert_eq!(parse_cycle("1:99"), None);
    }

    #[test]
    fn presets_cover_conditions_and_cycles() {
        assert_eq!(preset(0), Preset::default());
        assert_eq!(preset(1), Preset { condition: 1, cycle: 0, mask: 0 });
        assert_eq!(preset(5), Preset { condition: 0, cycle: 2, mask: 1 });
        assert_eq!(preset(6), Preset { condition: 0, cycle: 2, mask: 2 });
        assert_eq!(preset(PRESET_COUNT - 1), Preset { condition: 0, cycle: 8, mask: 128 });
        let mut n = Note::default();
        assert_eq!(preset_of(&n), 0);
        apply_preset(&mut n, preset(7));
        assert_eq!(preset_of(&n), 7);
        assert!(has_condition(&n));
        n.cycle_mask |= 0b1000_0000;
        assert_eq!(preset_of(&n), 7, "bits past the cycle are ignored");
        n.cycle = 3;
        n.cycle_mask = 0b110;
        assert_eq!(preset_of(&n), -1);
        n.condition = CONDITION_FILL;
        n.cycle = 0;
        assert_eq!(preset_of(&n), 3);
        assert_eq!(occurrence_name(CONDITION_ALWAYS), "Always");
        assert_eq!(occurrence_name(CONDITION_NOT_FILL), "Not fill");
    }

    #[test]
    fn the_condition_lane_uses_the_presets() {
        let mut n = Note::default();
        Lane::Condition.set_value(&mut n, 1.0);
        assert_eq!(preset_of(&n), PRESET_COUNT - 1);
        assert!((Lane::Condition.value(&n) - 1.0).abs() < 1e-6);
        Lane::Condition.set_value(&mut n, 0.0);
        assert_eq!(preset_of(&n), 0);
        assert!((Lane::MpePitch.value(&n) - 0.5).abs() < 1e-6);
    }

    #[test]
    fn splitting_a_note_makes_a_tail() {
        let mut p = Pattern::default();
        p.notes.edit().push(Note { start: 10, length: 100, key: 60, slide: true, porta: true, ..Note::default() });
        assert_eq!(split_note(&mut p, 0, 5), -1, "before the start");
        assert_eq!(split_note(&mut p, 0, 110), -1, "past the end");
        assert_eq!(split_note(&mut p, 5, 50), -1, "no such note");
        let tail = split_note(&mut p, 0, 50);
        assert_eq!(tail, 1);
        assert_eq!(p.notes[0].start, 10);
        assert_eq!(p.notes[0].length, 40);
        assert_eq!(p.notes[1].start, 50);
        assert_eq!(p.notes[1].length, 60);
        assert!(!p.notes[1].slide && !p.notes[1].porta, "the tail does not glide again");
    }

    #[test]
    fn the_knife_cuts_under_the_line() {
        let v = view();
        let notes = vec![note(0, 240, 60), note(0, 240, 64)];
        let y60 = v.key_to_y(60) + 2;
        let y64 = v.key_to_y(64) + 2;
        // a click cuts the note under it at the snapped tick
        let x = v.tick_to_x(120.0) as i32;
        let cuts = cut_with_knife(&v, (x, y60), (x, y60), true, &notes, 0, false, 3840, GridKind::Ticks(60));
        assert_eq!(cuts, vec![(0, 120)]);
        // a line across both rows cuts both
        let x2 = v.tick_to_x(180.0) as i32;
        let cuts = cut_with_knife(&v, (x2, y60), (x2, y64), true, &notes, 0, false, 3840, GridKind::Ticks(60));
        assert_eq!(cuts, vec![(0, 180), (1, 180)], "in note order");
        // a cut outside a note makes none
        let cuts = cut_with_knife(&v, (v.tick_to_x(300.0) as i32, y60), (v.tick_to_x(300.0) as i32, y64), true, &notes, 0, false, 3840, GridKind::Ticks(60));
        assert!(cuts.is_empty());
    }

    #[test]
    fn channel_stepping_stops_at_the_ends_and_skips_empty_ones() {
        let has = [true, false, true];
        assert_eq!(step_channel(&has, 0, 1, false), Some(1));
        assert_eq!(step_channel(&has, 0, 1, true), Some(2));
        assert_eq!(step_channel(&has, 2, 1, false), None);
        assert_eq!(step_channel(&has, 0, -1, false), None);
        assert_eq!(step_channel(&[], 0, 1, false), None);
    }

    #[test]
    fn repeats_menu_ticks_the_shared_state() {
        let notes = vec![Note { ratchets: 3, ratchet_velocity: -0.7, ..Note::default() }, Note { ratchets: 3, ratchet_velocity: -0.7, ..Note::default() }];
        let (ratchets, condition, tail) = repeats_menu_items(&notes, &[0, 1], true, Lane::Ratchets);
        assert_eq!(ratchets[0].label, "No ratchets");
        assert!(!ratchets[0].ticked);
        assert!(ratchets[2].ticked, "3 strikes");
        assert_eq!(ratchets[2].action, RepeatAction::SetRatchets(3));
        let fade_out = ratchets.iter().find(|i| i.label == "Fade out (to 30%)").unwrap();
        assert!(fade_out.ticked);
        assert_eq!(condition[0].label, "Always");
        assert!(tail[0].ticked, "Fill on");
        assert_eq!(tail[0].action, RepeatAction::ToggleFill);
        assert!(tail[2].ticked, "the ratchets lane is shown");
        let (ratchets, _, _) = repeats_menu_items(&notes, &[], true, Lane::Velocity);
        assert!(ratchets.iter().all(|i| !i.ticked), "no target: nothing ticked");
    }

    #[test]
    fn operations_keep_the_selection_rules() {
        let mut v = view();
        let mut p = Pattern::default();
        p.notes.edit().push(note(0, 100, 60));
        p.notes.edit().push(note(0, 100, 61));
        let mut selection = vec![1];
        let out = run_operation(&mut p, &mut selection, 0, false, &v.rows, |p, t| discard_lengths(p, t));
        assert_eq!(out, vec![1]);
        assert_eq!(selection, vec![1], "a selection stays");
        assert!(nolength::is(&p.notes[1]));
        assert!(!nolength::is(&p.notes[0]));
        let mut selection = vec![];
        run_operation(&mut p, &mut selection, 0, false, &v.rows, |p, t| discard_lengths(p, t));
        assert!(selection.is_empty(), "no selection before: none after");
        assert!(nolength::is(&p.notes[0]));
        v.set_selection(vec![]);
    }

    // --- the mouse slice ---

    #[test]
    fn press_areas_are_classified() {
        let v = view();
        let velocity = Rect::new(72, 520, 800, 72);
        let zoom = Rect::new(900, 32, 16, 16);
        let bar = Rect::new(72, 592, 800, 8);
        assert_eq!(press_area(&v, 10, 200, velocity, zoom, bar), PressArea::Keyboard);
        assert_eq!(press_area(&v, 905, 40, velocity, zoom, bar), PressArea::ZoomWheel);
        assert_eq!(press_area(&v, 100, 595, velocity, zoom, bar), PressArea::EventPaneBar);
        assert_eq!(press_area(&v, 100, 60, velocity, zoom, bar), PressArea::Ruler);
        assert_eq!(press_area(&v, 100, 540, velocity, zoom, bar), PressArea::Velocity);
        assert_eq!(press_area(&v, 100, 200, velocity, zoom, bar), PressArea::Grid);
        assert_eq!(press_area(&v, 10, 540, velocity, zoom, bar), PressArea::Keyboard);
        assert_eq!(press_area(&v, 10, 60, velocity, zoom, bar), PressArea::Outside);
    }

    #[test]
    fn the_hold_rings_before_it_fires() {
        assert!(!hold_ring(389) && hold_ring(390));
        assert!(!hold_fires(749) && hold_fires(750));
    }

    #[test]
    fn move_delta_snaps_and_locks() {
        let grabbed = note(100, 50, 60);
        // 4 px per tick: x 30 ticks snaps to 30 (grid 10), grabbed at 100 offset 5 -> 30 + 5 - 100 = -65
        let (d, k, raw) = move_delta(&grabbed, 26.0, 62, true, 10, 5, |k| k, Mods::default(), Mods::default());
        assert_eq!(d, -75);
        assert_eq!((k, raw), (2, 2));
        // Alt: free
        let (d, _, _) = move_delta(&grabbed, 26.4, 62, false, 10, 5, |k| k, Mods::default(), Mods::default());
        assert_eq!(d, -69);
        // Shift pressed after the press: the pitch is kept
        let (_, k, raw) = move_delta(&grabbed, 26.0, 62, true, 10, 5, |k| k, Mods { shift: true, ..Mods::default() }, Mods::default());
        assert_eq!((k, raw), (0, 0));
        // Ctrl pressed after: the time is kept
        let (d, _, _) = move_delta(&grabbed, 26.0, 62, true, 10, 5, |k| k, Mods { ctrl: true, ..Mods::default() }, Mods::default());
        assert_eq!(d, 0);
        // held from the press: no lock
        let (d, _, _) = move_delta(&grabbed, 26.0, 62, true, 10, 5, |k| k, Mods { shift: true, ..Mods::default() }, Mods { shift: true, ..Mods::default() });
        assert_eq!(d, -75);
    }

    #[test]
    fn resize_deltas_keep_a_minimum() {
        let grabbed = note(100, 20, 60);
        // end snapped to 30: max(30 - 100, 10) - 20 = -10
        assert_eq!(resize_delta(&grabbed, 26.0, true, 10), -10);
        assert_eq!(resize_delta(&grabbed, 131.0, true, 10), 10);
        assert_eq!(resize_delta(&grabbed, 101.0, false, 10), -10, "free: at least 10 ticks");
        let group = [note(100, 20, 60), note(100, 40, 64)];
        // a left drag far right: never past each note's own length
        assert_eq!(resize_left_delta(&group, &group[0], 999.0, true, 10), 10);
        // far left: never before the first start
        assert_eq!(resize_left_delta(&group, &group[0], -999.0, true, 10), -100);
    }

    #[test]
    fn box_selection_adds_or_takes_out() {
        let notes = vec![note(0, 100, 60), note(0, 100, 62), note(200, 100, 64)];
        let channel = vec![0, 1, 2];
        let mut mode = 0;
        let s = box_select(&[], &channel, &notes, 0.0, 150.0, 70, 50, false, false, false, &mut mode);
        assert_eq!(s, vec![0, 1]);
        assert_eq!(mode, 1);
        // shift over a box whose first note was selected: takes out
        let mut mode = 0;
        let s = box_select(&[0, 1], &channel, &notes, 0.0, 150.0, 70, 50, true, false, false, &mut mode);
        assert_eq!(s, Vec::<i32>::new());
        assert_eq!(mode, -1);
        // the LYNX extra only adds
        let mut mode = 0;
        let s = box_select(&[0, 1], &channel, &notes, 0.0, 150.0, 70, 50, true, false, true, &mut mode);
        assert_eq!(s, vec![0, 1]);
        assert_eq!(mode, 1);
        // a note overlapping the box's left edge is in it
        let s = box_select(&[], &channel, &notes, 250.0, 400.0, 70, 50, false, false, false, &mut 0);
        assert_eq!(s, vec![2]);
    }

    #[test]
    fn ruler_and_key_selections() {
        let notes = vec![note(0, 100, 60), note(150, 100, 62), note(30, 10, 64)];
        let channel = vec![0, 1, 2];
        assert_eq!(ruler_select(&[], &channel, &notes, 20, 160), vec![1, 2], "starts inside, in index order");
        assert_eq!(ruler_select(&[0], &channel, &notes, 20, 160), vec![0, 1, 2]);
        assert_eq!(key_select(&[], &channel, &notes, 60, 64), vec![0, 1, 2]);
        assert_eq!(key_select(&[], &channel, &notes, 61, 63), vec![1]);
    }

    #[test]
    fn line_values_interpolate() {
        assert_eq!(line_value(0, 0.0, 10, 1.0, 5), 0.5);
        assert_eq!(line_value(0, 0.0, 10, 1.0, -5), 0.0);
        assert_eq!(line_value(0, 0.0, 10, 1.0, 50), 1.0);
        assert_eq!(line_value(5, 0.2, 5, 0.7, 99), 0.7, "no width: the end value");
    }

    #[test]
    fn right_hold_turns_into_a_knife() {
        assert!(right_hold_becomes_knife(true, false, false, 350, 2));
        assert!(!right_hold_becomes_knife(false, false, false, 350, 2), "not on empty");
        assert!(!right_hold_becomes_knife(true, true, false, 350, 2), "erased something");
        assert!(!right_hold_becomes_knife(true, false, true, 350, 2), "moved");
        assert!(!right_hold_becomes_knife(true, false, false, 349, 2), "too soon");
    }

    fn press(view: &mut PianoRollView, state: &mut MouseState, pattern: &mut Pattern, x: i32, y: i32, mods: Mods, tool: EditTool) -> Vec<EditCommand> {
        let velocity = Rect::new(72, 520, 800, 72);
        state.press(view, pattern, 0, false, x, y, mods, tool, true, 3840, GridKind::Ticks(60), velocity, Rect::default(), Rect::default(), 1000.0)
    }

    #[test]
    fn pressing_a_note_starts_a_move_of_the_group() {
        let mut view = view();
        let mut state = MouseState::default();
        let mut p = Pattern::default();
        p.notes.edit().extend([note(0, 240, 60), note(0, 240, 64)]);
        crate::note_tools::group_notes(&mut p, &[0, 1]);
        let x = view.tick_to_x(120.0) as i32;
        let y = view.key_to_y(60) + 2;
        let cmds = press(&mut view, &mut state, &mut p, x, y, Mods::default(), EditTool::Pencil);
        assert_eq!(state.drag, Drag::Move);
        assert_eq!(state.drag_note, 0);
        assert_eq!(state.drag_indices, vec![0, 1], "a grouped note brings its group along");
        assert_eq!(state.drag_originals.len(), 2);
        assert!(matches!(cmds.as_slice(), [EditCommand::Preview(60)]));
        assert_eq!(state.armed_hold, Some(Hold::Copy));
    }

    #[test]
    fn dragging_moves_by_the_snapped_delta() {
        let mut view = view();
        let mut state = MouseState::default();
        let mut p = Pattern::default();
        p.notes.edit().push(note(0, 240, 60));
        let x = view.tick_to_x(120.0) as i32;
        let y = view.key_to_y(60) + 2;
        press(&mut view, &mut state, &mut p, x, y, Mods::default(), EditTool::Pencil);
        let to_x = x + 24; // one step right at 0.1 px/tick? 24 px = 240 ticks
        let cmds = state.drag(&mut view, &p, 0, false, to_x, y, Mods::default(), true, 3840, GridKind::Ticks(60), x, y);
        match cmds.as_slice() {
            [EditCommand::Move { delta_ticks, delta_keys, .. }] => {
                assert_eq!(*delta_keys, 0);
                assert_eq!(*delta_ticks, 240, "snapped to the grid");
            }
            other => panic!("{other:?}"),
        }
        assert_eq!(state.release(), Drag::Move);
        assert_eq!(state.drag, Drag::None);
    }

    #[test]
    fn pressing_an_edge_resizes() {
        let mut view = view();
        let mut state = MouseState::default();
        let mut p = Pattern::default();
        p.notes.edit().push(note(0, 240, 60));
        let x = view.tick_to_x(239.0) as i32;
        let y = view.key_to_y(60) + 2;
        press(&mut view, &mut state, &mut p, x, y, Mods::default(), EditTool::Pencil);
        assert_eq!(state.drag, Drag::Resize);
        let cmds = state.drag(&mut view, &p, 0, false, x + 12, y, Mods::default(), true, 3840, GridKind::Ticks(60), x, y);
        match cmds.as_slice() {
            [EditCommand::Resize { delta, .. }] => assert_eq!(*delta, 120),
            other => panic!("{other:?}"),
        }
    }

    #[test]
    fn ctrl_press_boxes_and_selects_on_drag() {
        let mut view = view();
        let mut state = MouseState::default();
        let mut p = Pattern::default();
        p.notes.edit().extend([note(0, 100, 60), note(0, 100, 62)]);
        let x = view.tick_to_x(50.0) as i32;
        let y = view.key_to_y(60) + 2;
        let mut mods = Mods::default();
        mods.ctrl = true;
        press(&mut view, &mut state, &mut p, x, y, mods, EditTool::Pencil);
        assert_eq!(state.drag, Drag::Select);
        let to_x = view.tick_to_x(80.0) as i32;
        let to_y = view.key_to_y(62) + 2;
        let cmds = state.drag(&mut view, &p, 0, false, to_x, to_y, mods, true, 3840, GridKind::Ticks(60), x, y);
        assert!(cmds.iter().any(|c| matches!(c, EditCommand::Select(s) if s == &vec![0, 1])), "{cmds:?}");
        assert_eq!(view.selection, vec![0, 1]);
    }

    #[test]
    fn right_press_erases() {
        let mut view = view();
        let mut state = MouseState::default();
        let mut p = Pattern::default();
        p.notes.edit().push(note(0, 240, 60));
        let x = view.tick_to_x(120.0) as i32;
        let y = view.key_to_y(60) + 2;
        let mut mods = Mods::default();
        mods = Mods { ctrl: false, ..mods };
        // the right button is the host's: this slice takes the erase route through the Eraser tool
        let cmds = press(&mut view, &mut state, &mut p, x, y, mods, EditTool::Eraser);
        assert_eq!(state.drag, Drag::Erase);
        assert_eq!(cmds, vec![EditCommand::Delete(vec![0])]);
        assert!(view.selection.is_empty());
    }

    #[test]
    fn velocity_press_and_drag_set_the_lane_value() {
        let mut view = view();
        let mut state = MouseState::default();
        let mut p = Pattern::default();
        p.notes.edit().push(note(0, 240, 60));
        let x = view.tick_to_x(0.0) as i32;
        let lane = Rect::new(72, 520, 800, 72);
        let cmds = state.press(&mut view, &mut p, 0, false, x, 560, Mods::default(), EditTool::Pencil, true, 3840, GridKind::Ticks(60), lane, Rect::default(), Rect::default(), 0.0);
        assert_eq!(state.drag, Drag::Velocity);
        match cmds.as_slice() {
            [EditCommand::Lane { indices, lane: Lane::Velocity, .. }] => assert_eq!(*indices, vec![0]),
            other => panic!("{other:?}"),
        }
        let cmds = state.drag(&mut view, &p, 0, false, x + 1, 540, Mods::default(), true, 3840, GridKind::Ticks(60), x, 560);
        assert!(matches!(cmds.as_slice(), [EditCommand::Lane { .. }]));
    }

    #[test]
    fn ruler_press_seeks_and_ctrl_drag_selects() {
        let mut view = view();
        let mut state = MouseState::default();
        let mut p = Pattern::default();
        p.notes.edit().extend([note(0, 10, 60), note(300, 10, 62)]);
        let y = TOOLBAR_HEIGHT + OVERVIEW_HEIGHT + 2;
        let x = view.tick_to_x(100.0) as i32;
        let cmds = press(&mut view, &mut state, &mut p, x, y, Mods::default(), EditTool::Pencil);
        assert_eq!(state.drag, Drag::Seek);
        assert!(matches!(cmds.as_slice(), [EditCommand::Seek(60)]), "{cmds:?}");
        let mut mods = Mods::default();
        mods.ctrl = true;
        press(&mut view, &mut state, &mut p, x, y, mods, EditTool::Pencil);
        assert_eq!(state.drag, Drag::RulerSelect);
        let to_x = view.tick_to_x(400.0) as i32;
        let cmds = state.drag(&mut view, &p, 0, false, to_x, y, mods, true, 3840, GridKind::Ticks(60), x, y);
        assert!(cmds.iter().any(|c| matches!(c, EditCommand::Select(s) if s == &vec![1])), "{cmds:?}");
    }

    // --- the fourth slice (Mpe190hyTests.inc / PianoRollScript190Tests.inc laws) ---

    #[test]
    fn chord_and_degree_stamps() {
        assert_eq!(chord_intervals(1, false), vec![0, 4, 7]);
        assert_eq!(chord_intervals(1, true), vec![0, -3, -7], "top-down: clicked key is the top, first");
        assert_eq!(stamp_keys(61, 1, false, |k| snap_to_scale(k, 0, 1)), vec![60, 64, 67]);
        assert_eq!(stamp_keys(126, 11, false, |k| k), vec![126], "out-of-range intervals are dropped");
        // C major degree chords: I = C E G (root first), ii = D F A, V7 adds B
        assert_eq!(degree_stamp_keys(60, 0, &[0, 2, 4, 5, 7, 9, 11], DegreeSize::Triad, 0), vec![60, 64, 67]);
        assert_eq!(degree_stamp_keys(62, 0, &[0, 2, 4, 5, 7, 9, 11], DegreeSize::Triad, 0), vec![62, 65, 69]);
        assert_eq!(degree_stamp_keys(67, 0, &[0, 2, 4, 5, 7, 9, 11], DegreeSize::Seventh, 0), vec![67, 71, 74, 77]);
        assert_eq!(degree_stamp_keys(61, 0, &[0, 2, 4, 5, 7, 9, 11], DegreeSize::Triad, 0), vec![60, 64, 67], "nearest in-scale key, down first");
        // inversion rotates the lowest up an octave; the stamp still leads with the root (now the octave)
        assert_eq!(degree_stamp_keys(60, 0, &[0, 2, 4, 5, 7, 9, 11], DegreeSize::Triad, 1), vec![72, 64, 67]);
        assert!(degree_stamp_keys(60, 0, &[], DegreeSize::Triad, 0).is_empty());
    }

    #[test]
    fn channel_box_and_ghost_menus() {
        let m = channel_box_model(&[("Drums".into(), true), ("Bass".into(), false)], false, 0);
        assert_eq!(m.selected_id, 1);
        assert!(m.items[0].bold && m.items[0].separator_after && m.items[0].id == ALL_CHANNELS_ID);
        assert_eq!(m.items[1].text, "● Drums");
        assert_eq!(m.items[2].text, "    Bass");
        assert_eq!(channel_box_model(&[], true, 3).selected_id, ALL_CHANNELS_ID);
        let g = ghost_menu(&["A".into(), "B".into()], &[true, false], 1);
        assert_eq!((g.all.as_str(), g.none.as_str()), ("All", "None"));
        assert!(g.channels[0].ticked && !g.channels[1].ticked && g.channels[1].bold, "the edited channel is bold");
        let mut shown = vec![true, false];
        toggle_ghost(&mut shown, 1);
        toggle_ghost(&mut shown, 9);
        assert_eq!(shown, vec![true, true]);
        set_all_ghosts(&mut shown, false);
        assert_eq!(shown, vec![false, false]);
    }

    #[test]
    fn hold_copy_cycle_and_glue() {
        let notes = vec![note(0, 100, 60), note(10, 100, 62)];
        let c = copy_hold(&notes, &[0, 1], 1, 240).unwrap();
        assert_eq!((c.step, c.grabbed_at), (240, 1));
        assert_eq!(c.ordered.iter().map(|n| n.start).collect::<Vec<_>>(), vec![240, 250]);
        assert!(copy_hold(&notes, &[0], 1, 240).is_none(), "grabbed note not in the drag: no copy");
        assert_eq!(copy_hold(&notes, &[0], 0, 0).unwrap().step, 1, "grid clamped to at least 1");
        assert_eq!(cycle_hold(0), (1, true, false));
        assert_eq!(cycle_hold(1), (2, false, true));
        assert_eq!(cycle_hold(2), (0, false, false));
        assert_eq!(glue_pair(5, 2), 2);
        // glue joins touching same-key notes, keeps the earlier note's fields, leaves a gap alone
        let mut p = Pattern::default();
        let (mut a, mut b, mut far) = (note(0, 480, 60), note(480, 480, 60), note(2000, 100, 60));
        a.velocity = 0.4;
        b.velocity = 0.9;
        far.velocity = 0.7;
        p.notes.edit().extend([a, b, far]);
        assert_eq!(glue_notes(&mut p, &[0, 1, 2]), 1);
        assert_eq!(p.notes.size(), 2);
        assert_eq!((p.notes[0].start, p.notes[0].length, p.notes[0].velocity), (0, 960, 0.4));
        assert_eq!(p.notes[1].start, 2000);
        assert_eq!(glue_notes(&mut p, &[0]), 0);
    }

    #[test]
    fn glue_keeps_both_notes_curves() {
        use lynx_core::notecurves::{NoteCurveLane, NoteCurvePoint, NoteCurves};
        let mut curves = |pts: &[(f32, f32)]| {
            let mut c = NoteCurves::default();
            c.lane_mut(NoteCurveLane::Pitch).extend(pts.iter().map(|&(t, v)| NoteCurvePoint { tick: t, value: v }));
            let mut r = lynx_core::notecurves::NoteCurvesRef::new();
            r.set(c);
            r
        };
        let mut p = Pattern::default();
        let (mut a, mut b) = (note(0, 480, 60), note(480, 480, 60));
        a.curves = curves(&[(0.0, 0.0), (480.0, 200.0)]);
        b.curves = curves(&[(0.0, -100.0)]);
        p.notes.edit().extend([a, b]);
        assert_eq!(glue_notes(&mut p, &[0, 1]), 1);
        let n = &p.notes[0];
        assert_eq!(n.length, 960);
        assert!((n.curves.value_at(NoteCurveLane::Pitch, 240.0, 0.0) - 100.0).abs() < 0.5);
        assert_eq!(n.curves.value_at(NoteCurveLane::Pitch, 700.0, 0.0), -100.0);
    }

    #[test]
    fn mpe_curve_gestures() {
        use lynx_core::notecurves::{NoteCurveLane, NoteCurvePoint, NoteCurves, NoteCurvesRef};
        let pitch = NoteCurveLane::Pitch;
        let mut r = NoteCurvesRef::new();
        // add: an empty lane starts from the note's base at tick 0; values clamp per lane
        assert_eq!(mpe_add_point(&mut r, pitch, 240.0, 700.0, 0.0), 1);
        assert_eq!(r.lane(pitch).len(), 2);
        assert_eq!(mpe_add_point(&mut r, pitch, 120.0, 99999.0, 0.0), 1);
        assert_eq!(r.lane(pitch)[1].value, lynx_core::notecurves::MAX_PITCH_CENTS);
        // hit: nearest within radius (and value band), else -1
        assert_eq!(mpe_point_at(&r, pitch, 241.0, 700.0, 5.0), 2);
        assert_eq!(mpe_point_at(&r, pitch, 500.0, 700.0, 5.0), -1);
        assert_eq!(mpe_point_at(&NoteCurvesRef::new(), pitch, 0.0, 0.0, 5.0), -1);
        // move: held between neighbours
        mpe_move_point(&mut r, pitch, 1, 500.0, -300.0);
        assert_eq!((r.lane(pitch)[1].tick, r.lane(pitch)[1].value), (239.0, -300.0));
        mpe_remove_point(&mut r, pitch, 1);
        assert_eq!(r.lane(pitch).len(), 2);
        // draw one point every 3 px; erase between ticks; clear drops the lane
        assert!((mpe_draw_step(0.1) - 30.0).abs() < 1e-9);
        assert_eq!(mpe_draw_step(100.0), 1.0);
        mpe_draw(&mut r, pitch, 300.0, 100.0, 100.0, 300.0, 50.0, 0.0);
        mpe_erase(&mut r, pitch, 90.0, 210.0);
        assert_eq!(r.lane(pitch).len(), 3);
        mpe_clear_lane(&mut r, pitch);
        assert!(!r.has());
        assert_eq!(mpe_value_at(&r, pitch, 10.0, 0.25), 0.25, "no curve: the note's own value");
        // bases: pitch 0, slide = Mod X, pressure from Mod Y
        let n = Note { mod_x: 0.3, mod_y: 0.75, ..note(0, 100, 60) };
        assert_eq!(mpe_base(pitch, &n), 0.0);
        assert_eq!(mpe_base(NoteCurveLane::Timbre, &n), 0.3);
        assert!((mpe_base(NoteCurveLane::Pressure, &n) - 0.5).abs() < 1e-6);
        assert_eq!(mpe_curve_lane(Lane::MpeSlide), Some(NoteCurveLane::Timbre));
        assert_eq!(mpe_curve_lane(Lane::Velocity), None);
        let _ = NoteCurves::default();
        let _ = NoteCurvePoint { tick: 0.0, value: 0.0 };
    }

    #[test]
    fn inspector_writes_only_touched_fields() {
        let mut p = Pattern::default();
        let (mut a, mut b) = (note(0, 100, 60), note(100, 100, 62));
        a.velocity = 0.4;
        b.velocity = 0.6;
        p.notes.edit().extend([a.clone(), b.clone()]);
        let orig = vec![a, b];
        let edit = InspectorEdit { velocity: Some(0.9), ratchets: Some(1), colour_group: Some(17), cycle: Some((1, 0b101)),
                                   start: Some(500), length: Some(50), ..Default::default() };
        assert!(inspector_apply(&mut p, &[0, 1], &orig, &edit));
        assert!((p.notes[0].velocity - 0.9).abs() < 1e-6 && (p.notes[1].velocity - 0.9).abs() < 1e-6);
        assert_eq!(p.notes[0].ratchets, 0, "1 ratchet stored as none");
        assert_eq!(p.notes[0].colour, 15, "colour group clamped to 16");
        assert_eq!((p.notes[0].cycle, p.notes[0].cycle_mask), (1, 0), "a 1-cycle keeps no mask");
        assert_eq!(p.notes[0].start, 0, "time/length are single-note only");
        // a note changed under the inspector is skipped; a bad length writes nothing
        p.notes.edit()[0].key = 61;
        let keep = p.notes[1].velocity;
        assert!(inspector_apply(&mut p, &[0, 1], &orig, &InspectorEdit { velocity: Some(0.1), ..Default::default() }));
        assert!((p.notes[0].velocity - 0.9).abs() < 1e-6, "stale note untouched");
        assert!((p.notes[1].velocity - 0.1).abs() < 1e-6);
        let _ = keep;
        assert!(!inspector_apply(&mut p, &[1], &orig[1..], &InspectorEdit { length: Some(0), velocity: Some(0.2), ..Default::default() }));
        assert!((p.notes.iter().find(|n| n.key == 62).unwrap().velocity - 0.1).abs() < 1e-6);
        // single: time/length apply and the pattern re-sorts
        assert!(inspector_apply(&mut p, &[1], &orig[1..], &InspectorEdit { start: Some(0), length: Some(33), ..Default::default() }));
        assert_eq!(inspector_indices(p.notes.as_slice(), &[0, 9, -1, 1]), vec![0, 1]);
        let reset = inspector_reset();
        assert_eq!(reset.pan, Some(0.0));
        assert_eq!(reset.chance, Some(1.0));
    }

    #[test]
    fn script_score_round_trip() {
        // PianoRollScript190Tests.inc pattern: ch0 arpeggio, ch1 notes with a group
        let mut p = Pattern::default();
        for i in 0..4 {
            let mut n = note(i * 960, 480, [60, 64, 67, 72][i as usize]);
            n.velocity = 0.5 + 0.125 * i as f32;
            n.chance = 0.25;
            p.notes.edit().push(n);
        }
        for i in 0..2 {
            let mut n = note(i * 1920 + 10, 100, 36);
            n.channel = 1;
            n.group = 3;
            p.notes.edit().push(n);
        }
        p.sort_notes();
        let before_ch1: Vec<Note> = p.notes.iter().filter(|n| n.channel == 1).cloned().collect();
        // FL units in, selection scoping, unseen groups
        let mut sc = script_score_of(&p, 0, &[], 4, 4, 0, 0, &Note::default());
        assert_eq!((sc.ppq, sc.tsnum, sc.tsden), (PPQ as i64, 4, 4));
        assert_eq!(sc.notes.len(), 4);
        assert_eq!(sc.other_groups, vec![3]);
        assert_eq!(script_next_free_group(&sc), 4);
        assert_eq!((sc.notes[0].number, sc.notes[0].pan, sc.notes[0].velocity), (60, 0.5, 0.5));
        assert_eq!((sc.defaults.velocity, sc.defaults.fcut), (Note::default().velocity as f64, 0.5));
        let sel = script_score_of(&p, 0, &[2], 0, 0, 10, 20, &Note::default()); // index 2 is a channel-0 note after the sort
        assert!(sel.has_selection && sel.notes.len() == 1 && sel.notes[0].selected);
        assert_eq!((sel.selection_start, sel.selection_end), (10, 20));
        // mute ch0 in the score (the reference example): apply keeps ch1 + LYNX-only data, bytes stored
        for n in sc.notes.iter_mut() { n.muted = true; }
        sc.notes[0].velocity = 2.5;
        sc.notes[0].pan = -3.0;
        sc.notes[0].pitchofs = -30;
        let selected = script_apply(&mut p, 0, &mut sc);
        assert!(selected.is_empty());
        assert_eq!(p.notes.size(), 6);
        let ch0: Vec<&Note> = p.notes.iter().filter(|n| n.channel == 0).collect();
        assert!(ch0.iter().all(|n| n.muted));
        assert_eq!(ch0[0].velocity, 1.0, "stored x128 clamped");
        assert_eq!(ch0[0].pan, -1.0);
        assert_eq!(ch0[0].fine_pitch, -30.0);
        assert_eq!(ch0[0].chance, 0.25, "LYNX-only data survives through origin");
        let after_ch1: Vec<Note> = p.notes.iter().filter(|n| n.channel == 1).cloned().collect();
        assert_eq!(after_ch1, before_ch1);
    }
}
