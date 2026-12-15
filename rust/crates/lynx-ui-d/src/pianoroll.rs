//! The Piano roll editor: its layout and geometry, hit testing, selection, the note and lane
//! gestures, and the keyboard commands. Port of the JUCE-free logic of `src/ui/PianoRollComponent.cpp`
//! against `lynx-core`'s `Song` / `Pattern` / `Note`. The final drawing calls are the host's: this
//! module walks the model and reports them through [`Render`].
//!
//! Absent here (host glue, or not ported yet; see `PORTING.md`): the JUCE widgets and menus, the tool
//! strip and channel selector, the chord helper and MIDI tools windows, the MPE tab, stacked
//! controller lanes, the event-editor divider and event lanes, file import / export, the Live /
//! Simple layouts' footers, the background waveform, note previews' audio, and the click-and-hold
//! gestures.

use lynx_core::pianokeys;
use lynx_core::song::automation::{AutomationTarget, AutomationTargetKind};
use lynx_core::song::eventedit;
use lynx_core::song::nolength;
use lynx_core::song::noterepeat;
use lynx_core::song::pattern::Pattern;
use lynx_core::song::{Note, Song};

use lynx_platform::playlist_view::{zone_at, EdgeRules, Zone};
use lynx_platform::window_places::Rect;

use crate::editorfeel::{
    self, Glide, HeightZoomDrag, Law, Scroller, SelectionHistory, SpanZoomDrag, View,
};
use crate::grid::{self, GridSetting};
use crate::keyregions;
use crate::keys::{self, KeyRows};
use crate::magiclasso::{self, Trail};
use crate::polish;
use crate::scaledetect;
use crate::touch;

pub const KEYBOARD_WIDTH: i32 = 72;
/// FL's black keys: 64 % of the keyboard.
pub const BLACK_KEY_WIDTH: i32 = KEYBOARD_WIDTH * 16 / 25;
pub const TOOLBAR_HEIGHT: i32 = 32;
pub const OVERVIEW_HEIGHT: i32 = 16;
pub const TIMELINE_HEIGHT: i32 = 22;
pub const HEADER_HEIGHT: i32 = TOOLBAR_HEIGHT + OVERVIEW_HEIGHT + TIMELINE_HEIGHT;
pub const SCROLLBAR_SIZE: i32 = 12;
pub const DEFAULT_VELOCITY_HEIGHT: i32 = 72;
pub const ZOOM_WHEEL_SIZE: i32 = 16;

pub const MIN_PIXELS_PER_TICK: f64 = 2.0 / lynx_core::song::meter::TICKS_PER_STEP as f64;
pub const MAX_PIXELS_PER_TICK: f64 = 8.0;

/// The editor's tools (core/EditorGestures.h `EditTool`; `slip` is the Playlist's).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum EditTool {
    #[default]
    Pencil,
    Brush,
    DrumPaint,
    Eraser,
    Mute,
    Knife,
    Lasso,
    Zoom,
    Listen,
    /// Playlist only: drag inside a clip to move its content under it.
    Slip,
}

impl EditTool {
    pub fn id(self) -> &'static str {
        match self {
            EditTool::Pencil => "pencil",
            EditTool::Brush => "brush",
            EditTool::DrumPaint => "drumPaint",
            EditTool::Eraser => "eraser",
            EditTool::Mute => "mute",
            EditTool::Knife => "knife",
            EditTool::Lasso => "lasso",
            EditTool::Zoom => "zoom",
            EditTool::Listen => "listen",
            EditTool::Slip => "slip",
        }
    }

    pub fn from_id(id: &str) -> Option<EditTool> {
        [
            EditTool::Pencil,
            EditTool::Brush,
            EditTool::DrumPaint,
            EditTool::Eraser,
            EditTool::Mute,
            EditTool::Knife,
            EditTool::Lasso,
            EditTool::Zoom,
            EditTool::Listen,
            EditTool::Slip,
        ]
        .into_iter()
        .find(|t| t.id() == id)
    }

    pub const ALL: [EditTool; 9] = [
        EditTool::Pencil,
        EditTool::Brush,
        EditTool::DrumPaint,
        EditTool::Eraser,
        EditTool::Mute,
        EditTool::Knife,
        EditTool::Lasso,
        EditTool::Zoom,
        EditTool::Listen,
    ];
}

/// The mouse / key modifiers.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Mods {
    pub shift: bool,
    pub ctrl: bool,
    pub alt: bool,
    pub left: bool,
    pub right: bool,
    pub middle: bool,
}

impl Mods {
    pub fn plain() -> Self {
        Self::default()
    }
    pub fn left() -> Self {
        Self { left: true, ..Self::default() }
    }
    pub fn right() -> Self {
        Self { right: true, ..Self::default() }
    }
    pub fn middle() -> Self {
        Self { middle: true, ..Self::default() }
    }
    pub fn with_shift(mut self, on: bool) -> Self {
        self.shift = on;
        self
    }
    pub fn with_ctrl(mut self, on: bool) -> Self {
        self.ctrl = on;
        self
    }
    pub fn with_alt(mut self, on: bool) -> Self {
        self.alt = on;
        self
    }
}

/// A mouse event: the position and the modifiers (the press position is kept by the editor).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct MouseEvent {
    pub x: i32,
    pub y: i32,
    pub mods: Mods,
    pub clicks: i32,
}

impl MouseEvent {
    pub fn new(x: i32, y: i32, mods: Mods) -> Self {
        Self { x, y, mods, clicks: 1 }
    }
    pub fn clicks(mut self, n: i32) -> Self {
        self.clicks = n;
        self
    }
}

/// A key: the code the host mapped, with the letter for the printable ones.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum KeyCode {
    Delete,
    Backspace,
    Escape,
    Left,
    Right,
    Up,
    Down,
    Home,
    Char(char),
    Other(u32),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct KeyPress {
    pub code: KeyCode,
    pub mods: Mods,
}

impl KeyPress {
    pub fn new(code: KeyCode, mods: Mods) -> Self {
        Self { code, mods }
    }
    pub fn letter(&self) -> Option<char> {
        match self.code {
            KeyCode::Char(c) => Some(c.to_ascii_uppercase()),
            _ => None,
        }
    }
}

/// What the editor asks the host to sound.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Preview {
    On { key: i32, velocity: f32 },
    Off,
}

/// The note properties the bottom lane edits (the ids of the C++ `lane*` constants we port).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum LaneProperty {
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
}

impl LaneProperty {
    pub const ALL: [LaneProperty; 10] = [
        LaneProperty::Velocity,
        LaneProperty::Pan,
        LaneProperty::FinePitch,
        LaneProperty::Release,
        LaneProperty::ModX,
        LaneProperty::ModY,
        LaneProperty::Chance,
        LaneProperty::VelocityRange,
        LaneProperty::Ratchets,
        LaneProperty::RatchetVelocity,
    ];

    pub fn is_bipolar(self) -> bool {
        matches!(self, LaneProperty::Pan | LaneProperty::FinePitch | LaneProperty::VelocityRange | LaneProperty::RatchetVelocity)
    }
}

// The lane box's ids (the C++ PianoRollComponent::lane* constants), including the pattern event lanes.
pub const LANE_VELOCITY: i32 = 1;
pub const LANE_PAN: i32 = 2;
pub const LANE_FINE_PITCH: i32 = 3;
pub const LANE_RELEASE: i32 = 4;
pub const LANE_MOD_X: i32 = 5;
pub const LANE_MOD_Y: i32 = 6;
pub const LANE_CHANCE: i32 = 7;
pub const LANE_VELOCITY_RANGE: i32 = 8;
pub const LANE_MPE_PITCH: i32 = 9;
pub const LANE_RATCHET_VELOCITY: i32 = 13;
pub const LANE_LAST: i32 = 14;
/// The first id of a pattern event lane: `event_lane_id_base + k` (k into the target list).
pub const EVENT_LANE_ID_BASE: i32 = 100;

/// The lane box's event targets, in the C++ `rebuildLaneBox` order: every event lane of the pattern
/// with events, then the shown target (it may have no events yet), then the stacked lanes' targets.
/// Each target appears once.
pub fn event_lane_targets(pattern: &Pattern, shown: Option<AutomationTarget>, stacked: &[AutomationTarget]) -> Vec<AutomationTarget> {
    let mut targets: Vec<AutomationTarget> = Vec::new();
    for lane in &pattern.events {
        if lane.target.kind != AutomationTargetKind::None && !lane.events.is_empty() && !targets.contains(&lane.target) {
            targets.push(lane.target);
        }
    }
    for extra in shown.into_iter().chain(stacked.iter().copied()) {
        if !targets.contains(&extra) {
            targets.push(extra);
        }
    }
    targets
}

/// `eventLaneTarget()`: the target of lane id `EVENT_LANE_ID_BASE + k`, when it is in the list.
pub fn event_lane_target(lane_id: i32, targets: &[AutomationTarget]) -> Option<AutomationTarget> {
    let k = lane_id.checked_sub(EVENT_LANE_ID_BASE)?;
    if k >= 0 && (k as usize) < targets.len() {
        Some(targets[k as usize])
    } else {
        None
    }
}

/// `stackedLaneId()`: a stacked lane's spec as a lane box id. An event target maps to its list index
/// (or Velocity when it is not listed); a note property is clamped to the properties a stacked lane can
/// hold (Velocity..Velocity range).
pub fn stacked_lane_id(property: i32, target: Option<AutomationTarget>, targets: &[AutomationTarget]) -> i32 {
    if let Some(t) = target {
        return match targets.iter().position(|x| *x == t) {
            Some(i) => EVENT_LANE_ID_BASE + i as i32,
            None => LANE_VELOCITY,
        };
    }
    property.clamp(LANE_VELOCITY, LANE_VELOCITY_RANGE)
}

/// `laneIsBipolar()`: the lanes drawn around a centre line (event lanes are 0..1 absolute).
pub fn lane_is_bipolar(lane_id: i32) -> bool {
    lane_id == LANE_PAN
        || lane_id == LANE_FINE_PITCH
        || lane_id == LANE_VELOCITY_RANGE
        || lane_id == LANE_RATCHET_VELOCITY
        || lane_id == LANE_MPE_PITCH
        || lane_id >= EVENT_LANE_ID_BASE
}

/// `laneIsChance()`.
pub fn lane_is_chance(lane_id: i32) -> bool {
    lane_id == LANE_CHANCE
}

/// The hit under a point of the grid.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Hover {
    pub key: i32,
    pub note: Option<usize>,
    pub zone: Option<Zone>,
    pub ghost: Option<usize>,
    pub stretch: bool,
}

#[derive(Clone, Debug)]
struct Grabbed {
    indices: Vec<usize>,
    originals: Vec<Note>,
    note: usize,
    grab_offset: i64,
}

#[derive(Clone, Debug)]
enum Drag {
    None,
    Move(Grabbed),
    ResizeRight(Grabbed),
    ResizeLeft(Grabbed),
    Select { before: Vec<usize>, note: Option<usize>, box_mode: i8 },
    Erase,
    Paint { next_tick: i64, length: i64 },
    Muting { target: bool, touched: Vec<usize> },
    Knife { from: (i32, i32), to: (i32, i32) },
    Velocity,
    VelocityLine { originals: Vec<Note>, set_value: f32, down_x: i32 },
    VelocitySet { set_value: f32 },
    RulerSelect { before: Vec<usize> },
    Seek,
    ZoomRange,
    Pan { start_ticks: f64, start_y: i32 },
    KeySelect { before: Vec<usize>, k0: i32 },
    Keyboard,
    Listen,
    Stretch { indices: Vec<usize>, originals: Vec<Note>, anchor: i64, old_end: i64 },
    DrumPaint,
    KeyZoom,
    TimeZoom,
}

/// A press held still: FL's click-and-hold gestures.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Hold {
    #[default]
    None,
    /// Pencil on a note: the note is cloned and the clone dragged.
    Copy,
    /// A new note: plain, slide, porta.
    Cycle,
    /// The edge between two touching notes: they are glued.
    Glue,
}

#[derive(Clone, Copy, Debug)]
struct HoldState {
    kind: Hold,
    serial: u32,
    since: f64,
    down_at: (i32, i32),
    ring: bool,
    step: i32,
    glue_a: i32,
    glue_b: i32,
}

impl Default for HoldState {
    fn default() -> Self {
        Self { kind: Hold::None, serial: 0, since: 0.0, down_at: (0, 0), ring: false, step: 0, glue_a: -1, glue_b: -1 }
    }
}

impl Drag {
    fn grabbed(&self) -> Option<&Grabbed> {
        match self {
            Drag::Move(g) | Drag::ResizeRight(g) | Drag::ResizeLeft(g) => Some(g),
            _ => None,
        }
    }
    fn grabbed_mut(&mut self) -> Option<&mut Grabbed> {
        match self {
            Drag::Move(g) | Drag::ResizeRight(g) | Drag::ResizeLeft(g) => Some(g),
            _ => None,
        }
    }
    fn drag_indices(&self) -> &[usize] {
        self.grabbed().map(|g| g.indices.as_slice()).unwrap_or(&[])
    }
}

/// The row shades a host draws.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RowShade {
    White,
    Black,
    InScale,
    OutOfScale,
    Selected,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum GridLine {
    Bar,
    Beat,
    Step,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum NoteState {
    Normal,
    Selected,
    Muted,
}

/// The final drawing calls: the host implements this with JUCE (or any other toolkit).
pub trait Render {
    fn row(&mut self, key: i32, rect: Rect, shade: RowShade);
    fn grid_line(&mut self, x: i32, top: i32, bottom: i32, kind: GridLine);
    fn note(&mut self, index: usize, note: &Note, rect: Rect, state: NoteState);
    fn ghost_note(&mut self, note: &Note, rect: Rect);
    fn time_selection(&mut self, rect: Rect);
    fn selection_box(&mut self, rect: Rect);
    fn keyboard_key(&mut self, key: i32, rect: Rect, black: bool);
    fn velocity_marker(&mut self, index: usize, x: i32, y: i32, value: f32);
    fn playhead(&mut self, x: i32);
    fn ruler_mark(&mut self, x: i32);
}

/// The Piano roll's model and interaction state.
#[derive(Clone, Debug)]
pub struct PianoRoll {
    pub channel: i32,
    pub all_channels: bool,
    pub tool: EditTool,

    pub width: i32,
    pub height: i32,
    pub velocity_height: i32,
    pub event_pane_bar: i32,
    pub live_footer: i32,
    pub mpe_view: bool,
    pub mpe_shown_lanes: u8,
    pub mpe_focus_lane: i32,

    pub scroll_ticks: f64,
    pub pixels_per_tick: f64,
    pub scroll_y: i32,
    pub row_height: i32,
    /// Docked in the Clip-launch detail view: the keys fit the notes and the lane is short.
    pub docked: bool,
    /// The key height to come back to when the docked editor goes home.
    pub undocked_row_height: i32,

    pub rows: KeyRows,
    pub pad_rows: Vec<i32>,
    pub scale_root: i32,
    pub scale_index: i32,
    pub auto_scale: bool,
    pub auto_key: i32,
    pub fold_to_scale: bool,
    pub scale_snap: bool,
    pub key_style: pianokeys::Style,

    pub show_ghosts: bool,
    pub ghost_hidden: Vec<i32>,
    pub edit_ghosts: bool,

    pub snap: GridSetting,
    /// A test / host override of the resolved grid (0 = resolve from `snap`).
    pub grid_override: Option<i64>,

    pub selection: Vec<usize>,
    pub time_from: i64,
    pub time_to: i64,
    pub ruler_mark: i64,
    pub position_tick: i64,
    pub playhead_tick: f64,

    pub lane: LaneProperty,
    pub clipboard: Vec<Note>,
    pub last_length: i64,
    pub default_note_length: i64,
    pub monophonic_painting: bool,
    pub shift_selects_in_draw: bool,
    pub resize_from_left: bool,
    pub mute_key_toggles: bool,
    pub grid_highlights: bool,
    pub black_key_rows: bool,

    pub note_template: Note,
    pub slide: bool,
    pub note_colour: i32,
    pub chord_intervals: Vec<i32>,
    pub chord_top_down: bool,
    pub degree_stamp: bool,
    pub degree_size: keyregions::DegreeSize,
    pub degree_inversion: i32,

    /// FL's Magic lasso (an editor option): a trail over the grid selects the notes it encloses.
    pub magic_lasso: bool,
    pub lasso_path: Trail,
    /// Touch mode: the switch, whether a finger is faked for tests, and the Simple layout's two-finger gestures.
    pub touch_enabled: bool,
    pub touch_force: bool,
    pub touch_simple_layout: bool,
    pub touch_now_ms: f64,
    pub touch_tracker: touch::Tracker,
    pub last_touch_action: String,

    pub edge_law: Law,
    pub edge_quantum: f64,
    pub edge_scroller: Scroller,
    pub key_zoom: HeightZoomDrag,
    pub time_zoom: SpanZoomDrag,
    pub selection_history: SelectionHistory,
    pub view_glide: Glide,
    pub last_drum_cell: i64,
    pub last_drum_key: i32,
    pub hold_enabled: bool,
    /// The host's clock, for the click-and-hold gestures.
    pub clock_ms: f64,
    /// False when a snapshot fires the hold without a real mouse.
    pub hold_reads_mouse: bool,

    pub preview: Option<Preview>,
    pub rubber_band: Option<Rect>,

    hover: Hover,
    drag: Drag,
    down_mods: Mods,
    down_x: i32,
    down_y: i32,
    down_tick: f64,
    down_content_y: i32,
    last_velocity_x: i32,
    paint_length: i64,
    last_scale_drag_keys: i32,
    edge_drag: Option<MouseEvent>,
    edge_layout: bool,
    last_mouse: (i32, i32),
    key_zoom_key: i32,
    key_zoom_start_row: i32,
    key_zoom_centre_y: i32,
    stretch_anchor: i64,
    stretch_end: i64,
    touch_held: Option<MouseEvent>,
    touch_replaying: bool,
    touch_finger_for_tests: i32,
    hold: HoldState,
    auto_key_valid: bool,
    auto_key_notes_hash: u64,
    auto_key_pattern: i32,
    auto_key_channel: i32,
    auto_key_all_channels: bool,
    auto_key_selection: Vec<usize>,
}

impl Default for PianoRoll {
    fn default() -> Self {
        Self::new()
    }
}

impl PianoRoll {
    pub fn new() -> Self {
        let mut note_template = Note::default();
        note_template.channel = 0;
        Self {
            channel: 0,
            all_channels: false,
            tool: EditTool::Pencil,
            width: 900,
            height: 600,
            velocity_height: DEFAULT_VELOCITY_HEIGHT,
            event_pane_bar: 0,
            live_footer: 0,
            mpe_view: false,
            mpe_shown_lanes: crate::mpe::DEFAULT_LANES,
            mpe_focus_lane: crate::mpe::LANE_MPE_PRESSURE,
            scroll_ticks: 0.0,
            pixels_per_tick: 0.1,
            scroll_y: 0,
            row_height: 18,
            docked: false,
            undocked_row_height: 18,
            rows: KeyRows::all(),
            pad_rows: Vec::new(),
            scale_root: 0,
            scale_index: 0,
            auto_scale: false,
            auto_key: scaledetect::NONE,
            fold_to_scale: false,
            scale_snap: false,
            key_style: pianokeys::default_style(),
            show_ghosts: false,
            ghost_hidden: Vec::new(),
            edit_ghosts: false,
            snap: GridSetting::default(),
            grid_override: None,
            selection: Vec::new(),
            time_from: -1,
            time_to: -1,
            ruler_mark: -1,
            position_tick: 0,
            playhead_tick: -1.0,
            lane: LaneProperty::Velocity,
            clipboard: Vec::new(),
            last_length: lynx_core::song::meter::TICKS_PER_STEP,
            default_note_length: 0,
            monophonic_painting: false,
            shift_selects_in_draw: false,
            resize_from_left: true,
            mute_key_toggles: false,
            grid_highlights: true,
            black_key_rows: true,
            note_template,
            slide: false,
            note_colour: 0,
            chord_intervals: vec![0],
            chord_top_down: false,
            degree_stamp: false,
            degree_size: keyregions::DegreeSize::Triad,
            degree_inversion: 0,
            magic_lasso: false,
            lasso_path: Trail::default(),
            touch_enabled: false,
            touch_force: false,
            touch_simple_layout: false,
            touch_now_ms: 0.0,
            touch_tracker: touch::Tracker::default(),
            last_touch_action: String::new(),
            edge_law: Law::default(),
            edge_quantum: 1.0,
            edge_scroller: Scroller::default(),
            key_zoom: HeightZoomDrag::default(),
            time_zoom: SpanZoomDrag::default(),
            selection_history: SelectionHistory::default(),
            view_glide: Glide::default(),
            last_drum_cell: -1,
            last_drum_key: -1,
            hold_enabled: true,
            clock_ms: 0.0,
            hold_reads_mouse: true,
            preview: None,
            rubber_band: None,
            hover: Hover::default(),
            drag: Drag::None,
            down_mods: Mods::default(),
            down_x: 0,
            down_y: 0,
            down_tick: 0.0,
            down_content_y: 0,
            last_velocity_x: 0,
            paint_length: 1,
            last_scale_drag_keys: -1000,
            edge_drag: None,
            edge_layout: false,
            last_mouse: (-1, -1),
            key_zoom_key: 60,
            key_zoom_start_row: 18,
            key_zoom_centre_y: 0,
            stretch_anchor: 0,
            stretch_end: 0,
            touch_held: None,
            touch_replaying: false,
            touch_finger_for_tests: -1,
            hold: HoldState::default(),
            auto_key_valid: false,
            auto_key_notes_hash: 0,
            auto_key_pattern: -1,
            auto_key_channel: -1,
            auto_key_all_channels: false,
            auto_key_selection: Vec::new(),
        }
    }

    pub fn set_size(&mut self, width: i32, height: i32) {
        self.width = width;
        self.height = height;
    }

    pub fn set_tool(&mut self, tool: EditTool) {
        self.tool = tool;
    }

    pub fn set_grid_ticks(&mut self, ticks: i64) {
        self.grid_override = Some(ticks.max(1));
    }

    pub fn clear_grid_override(&mut self) {
        self.grid_override = None;
    }

    // --- layout -------------------------------------------------------------------------------

    pub fn grid_area(&self) -> Rect {
        let lane_h = if self.mpe_view {
            crate::mpe::area_height(crate::mpe::count_of(self.mpe_shown_lanes), (self.height - HEADER_HEIGHT).max(0))
        } else {
            self.velocity_height
        };
        Rect::new(
            KEYBOARD_WIDTH,
            HEADER_HEIGHT,
            (self.width - KEYBOARD_WIDTH - SCROLLBAR_SIZE).max(0),
            (self.height - HEADER_HEIGHT - lane_h - self.event_pane_bar - self.live_footer).max(0),
        )
    }

    pub fn velocity_area(&self) -> Rect {
        let grid = self.grid_area();
        Rect::new(grid.x, grid.y + grid.h + self.event_pane_bar, grid.w, self.velocity_height)
    }

    pub fn event_pane_area(&self) -> Rect {
        self.velocity_area()
    }

    pub fn ruler_area(&self) -> Rect {
        Rect::new(KEYBOARD_WIDTH, TOOLBAR_HEIGHT + OVERVIEW_HEIGHT, (self.width - KEYBOARD_WIDTH).max(0), TIMELINE_HEIGHT)
    }

    pub fn keyboard_area(&self) -> Rect {
        Rect::new(0, HEADER_HEIGHT, KEYBOARD_WIDTH, self.grid_area().h)
    }

    // --- geometry -----------------------------------------------------------------------------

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
            // a folded key: the row above it
            let step = self.rows.step(key, 0);
            self.rows.row_of_key[step as usize]
        }
    }

    pub fn key_to_y(&self, key: i32) -> i32 {
        HEADER_HEIGHT + self.row_for(key) * self.row_height - self.scroll_y
    }

    pub fn y_to_key(&self, y: i32) -> i32 {
        if self.rows.count == 0 {
            return 0;
        }
        let row = ((y - HEADER_HEIGHT + self.scroll_y) / self.row_height).clamp(0, self.rows.count as i32 - 1);
        self.rows.key_of_row[row as usize]
    }

    pub fn folded(&self) -> bool {
        self.rows.count < 128
    }

    pub fn update_key_rows(&mut self) {
        let top_key = self.y_to_key(HEADER_HEIGHT);
        self.rows = if self.pad_rows.is_empty() {
            keys::key_rows(self.scale_root, self.scale_index, self.fold_to_scale)
        } else {
            keys::key_rows_of(&self.pad_rows)
        };
        let max_scroll = (self.rows.count as i32 * self.row_height - self.grid_area().h).max(0);
        self.scroll_y = (self.row_for(top_key) * self.row_height).clamp(0, max_scroll);
    }

    pub fn set_scale(&mut self, root: i32, scale: i32) {
        self.auto_scale = false;
        self.auto_key_valid = false;
        self.scale_root = root.rem_euclid(12);
        self.scale_index = scale.clamp(0, keys::scale_count() as i32 - 1);
        self.update_key_rows();
    }

    pub fn set_auto_scale(&mut self, on: bool) {
        self.auto_scale = on;
        self.auto_key_valid = false;
        if !on {
            self.auto_key = scaledetect::NONE;
        }
    }

    pub fn has_scale(&self) -> bool {
        !self.auto_scale && self.scale_index > 0
    }

    pub fn scale_tonic(&self) -> i32 {
        if self.has_scale() {
            self.scale_root
        } else {
            -1
        }
    }

    pub fn chord_helper_scale(&self) -> Option<(i32, Vec<i32>)> {
        if self.auto_scale || self.scale_index <= 0 || self.scale_index as usize >= keys::SCALES.len() {
            return None;
        }
        Some((self.scale_root, keys::SCALES[self.scale_index as usize].intervals.to_vec()))
    }

    pub fn set_fold_to_scale(&mut self, on: bool) {
        self.fold_to_scale = on;
        self.update_key_rows();
    }

    pub fn in_scale(&self, key: i32) -> bool {
        if self.auto_scale {
            return scaledetect::in_scale(self.auto_key, key);
        }
        self.scale_index > 0 && keys::in_scale(key, self.scale_root, self.scale_index)
    }

    pub fn update_auto_key(&mut self, song: &Song) -> i32 {
        if !self.auto_scale {
            return self.auto_key;
        }
        let notes = song.active_pattern().notes.as_slice();
        let mut h = 0xcbf29ce484222325_u64;
        for n in notes {
            h ^= (n.key as u64) & 0xff;
            h = h.wrapping_mul(0x100000001b3);
            h ^= n.channel as u64;
            h = h.wrapping_mul(0x100000001b3);
        }
        h ^= notes.len() as u64;
        if self.auto_key_valid
            && h == self.auto_key_notes_hash
            && song.current_pattern == self.auto_key_pattern
            && self.channel == self.auto_key_channel
            && self.all_channels == self.auto_key_all_channels
            && self.selection == self.auto_key_selection
        {
            return self.auto_key;
        }
        self.auto_key_valid = true;
        self.auto_key_notes_hash = h;
        self.auto_key_pattern = song.current_pattern;
        self.auto_key_channel = self.channel;
        self.auto_key_all_channels = self.all_channels;
        self.auto_key_selection = self.selection.clone();
        self.auto_key = scaledetect::detect(
            notes,
            |n| self.edits(n),
            |i| self.is_selected(i),
        );
        self.auto_key
    }

    pub fn snap_key(&self, key: i32) -> i32 {
        if self.scale_snap {
            keys::snap_to_scale(key, self.scale_root, self.scale_index)
        } else {
            key.clamp(0, 127)
        }
    }

    pub fn snap_scale(&self) -> Option<(i32, i32)> {
        (!self.auto_scale && self.scale_snap && self.scale_index > 0)
            .then_some((self.scale_root, self.scale_index))
    }

    pub fn set_key_style(&mut self, style: pianokeys::Style) {
        self.key_style = style;
    }

    /// The key clicked on the keyboard: on "piano keys" styles, right of a black key the
    /// white keys above and below it meet in the middle of its row.
    pub fn keyboard_key_at(&self, x: i32, y: i32) -> i32 {
        let key = self.y_to_key(y);
        if !pianokeys::white_keys_meet(self.key_style) || self.folded() {
            return key;
        }
        let next = pianokeys::key_at(
            self.key_style,
            key,
            y - self.key_to_y(key),
            self.row_height,
            x,
            BLACK_KEY_WIDTH,
        );
        if (0..128).contains(&next) && self.rows.shown(next) {
            next
        } else {
            key
        }
    }

    pub fn note_rect(&self, n: &Note) -> Rect {
        let r = self.note_rect_at(n.start, n.length, n.key);
        if nolength::is(n) {
            let x = self.tick_to_x(n.start as f64).floor() as i32 - (nolength::PILL_WIDTH * 0.5).floor() as i32;
            Rect::new(x, r.y, nolength::PILL_WIDTH as i32, r.h)
        } else {
            r
        }
    }

    pub fn note_rect_at(&self, start: i64, length: i64, key: i32) -> Rect {
        let x = self.tick_to_x(start as f64) as i32;
        let y = self.key_to_y(key);
        let w = ((length as f64 * self.pixels_per_tick) - 1.0).max(4.0) as i32;
        let h = (self.row_height - 1).max(2);
        Rect::new(x, y, w, h)
    }

    fn note_bounds(&self, n: &Note) -> (f64, f64) {
        if nolength::is(n) {
            let x = self.tick_to_x(n.start as f64).floor() - (nolength::PILL_WIDTH * 0.5).floor() as f64;
            (x, x + nolength::PILL_WIDTH as f64)
        } else {
            (self.tick_to_x(n.start as f64), self.tick_to_x((n.start + n.length) as f64))
        }
    }

    // --- the song's view ----------------------------------------------------------------------

    pub fn edits(&self, n: &Note) -> bool {
        self.all_channels || n.channel == self.channel
    }

    pub fn ghost_shown(&self, channel: i32) -> bool {
        !self.ghost_hidden.contains(&channel)
    }

    pub fn channel_notes(&self, song: &Song) -> Vec<usize> {
        let p = song.active_pattern();
        (0..p.notes.size())
            .filter(|&i| {
                let n = &p.notes[i];
                self.edits(n) && self.rows.shown(n.key)
            })
            .collect()
    }

    pub fn selection_or_all(&self, song: &Song) -> Vec<usize> {
        if self.selection.is_empty() {
            self.channel_notes(song)
        } else {
            self.selection.clone()
        }
    }

    pub fn is_selected(&self, index: usize) -> bool {
        self.selection.binary_search(&index).is_ok()
    }

    pub fn set_selection(&mut self, mut indices: Vec<usize>) {
        indices.sort_unstable();
        indices.dedup();
        self.selection = indices;
    }

    pub fn select_all(&mut self, song: &Song) {
        let all = self.channel_notes(song);
        self.set_selection(all);
    }

    pub fn set_time_selection(&mut self, from: i64, to: i64) {
        if from < 0 || to <= from {
            self.time_from = -1;
            self.time_to = -1;
        } else {
            self.time_from = from;
            self.time_to = to;
        }
    }

    // --- grid ---------------------------------------------------------------------------------

    pub fn grid_ticks(&self, song: &Song) -> i64 {
        if let Some(t) = self.grid_override {
            return t.max(1);
        }
        self.snap.step(self.pixels_per_tick, song.bar_ticks())
    }

    pub fn snap_candidates(&self, song: &Song) -> Vec<i64> {
        let p = song.active_pattern();
        let dragging = self.drag.drag_indices();
        let mut out = Vec::new();
        for (i, n) in p.notes.iter().enumerate() {
            if (!self.edits(n) && (!self.show_ghosts || !self.ghost_shown(n.channel)))
                || dragging.contains(&i)
            {
                continue;
            }
            out.push(n.start);
            out.push(n.start + n.length);
        }
        out
    }

    pub fn snap(&self, song: &Song, tick: f64, enabled: bool) -> i64 {
        if !enabled {
            return tick.floor() as i64;
        }
        let grid = self.grid_ticks(song);
        if self.snap.kind == crate::grid::GridKind::Nearest {
            return grid::snap_nearest(tick, &self.snap_candidates(song), 10.0 / self.pixels_per_tick, grid);
        }
        grid::snap_down(tick, grid)
    }

    pub fn new_note_length(&self) -> i64 {
        if self.default_note_length > 0 {
            self.default_note_length
        } else {
            self.last_length.max(1)
        }
    }

    pub fn view_length_ticks(&self, song: &Song) -> i64 {
        song.active_pattern().effective_length(song.meter()) + 4 * song.bar_ticks()
    }

    // --- hit testing --------------------------------------------------------------------------

    pub fn note_at(&self, song: &Song, x: i32, y: i32) -> (Option<usize>, bool, bool) {
        let h = self.hover_at(song, x, y);
        let on = self.grid_area().contains(x, y);
        (
            if on { h.note } else { None },
            h.zone == Some(Zone::RightEdge),
            h.zone == Some(Zone::LeftEdge),
        )
    }

    pub fn ghost_at(&self, song: &Song, x: i32, y: i32) -> Option<usize> {
        if !self.show_ghosts {
            return None;
        }
        let p = song.active_pattern();
        let key = self.y_to_key(y);
        for i in (0..p.notes.size()).rev() {
            let n = &p.notes[i];
            if self.edits(n) || n.key != key || !self.ghost_shown(n.channel) {
                continue;
            }
            if nolength::is(n) {
                let r = self.note_rect(n);
                if rect_contains(r, x, y) {
                    return Some(i);
                }
            } else if x as f64 >= self.tick_to_x(n.start as f64) && (x as f64) < self.tick_to_x((n.start + n.length) as f64) {
                return Some(i);
            }
        }
        None
    }

    pub fn hover_at(&self, song: &Song, x: i32, y: i32) -> Hover {
        let mut h = Hover::default();
        if x < KEYBOARD_WIDTH && y >= HEADER_HEIGHT && y < self.grid_area().y + self.grid_area().h {
            h.key = self.keyboard_key_at(x, y);
            return h;
        }
        if self.velocity_area().contains(x, y) {
            let p = song.active_pattern();
            let mut best = 5.0;
            for i in self.channel_notes(song) {
                let d = (self.tick_to_x(p.notes[i].start as f64) - x as f64).abs();
                if d < best {
                    best = d;
                    h.note = Some(i);
                }
            }
            return h;
        }
        if !self.grid_area().contains(x, y) {
            return h;
        }
        h.key = self.y_to_key(y);
        let p = song.active_pattern();
        let rules = EdgeRules { allow_left: self.resize_from_left, ..EdgeRules::default() };
        for i in (0..p.notes.size()).rev() {
            let n = &p.notes[i];
            if !self.edits(n) || n.key != h.key {
                continue;
            }
            if nolength::is(n) {
                if rect_contains(self.note_rect(n), x, y) {
                    h.note = Some(i);
                    h.zone = Some(Zone::Body);
                    return h;
                }
                continue;
            }
            let (x0, x1) = self.note_bounds(n);
            let zone = zone_at(x as f64, x0, x1, rules);
            if zone != Zone::Outside {
                h.note = Some(i);
                h.zone = Some(zone);
                return h;
            }
        }
        h.ghost = self.ghost_at(song, x, y);
        h
    }

    // --- selection / edit helpers -------------------------------------------------------------

    pub fn refuse_frozen_edit(&self, song: &Song) -> bool {
        song.channels
            .get(self.channel.max(0) as usize)
            .map(|c| c.freeze.on())
            .unwrap_or(false)
    }

    /// One undoable edit of the current pattern, growing a set length when the notes went past it.
    pub fn edit_notes<F: FnOnce(&mut Pattern)>(&mut self, song: &mut Song, edit: F) -> bool {
        if self.refuse_frozen_edit(song) {
            return false;
        }
        let bar = song.bar_ticks();
        let end_before = crate::noteops::notes_end(song.active_pattern());
        let p = song.active_pattern_mut();
        edit(p);
        crate::noteops::grow_set_length_to_notes(p, end_before, bar);
        true
    }

    pub fn drag_notes_valid(&self, song: &Song) -> bool {
        let p = song.active_pattern();
        match self.drag.grabbed() {
            None => false,
            Some(g) => {
                g.note < p.notes.size()
                    && g.indices.len() == g.originals.len()
                    && g.indices.contains(&g.note)
                    && g.indices.iter().all(|&i| i < p.notes.size())
            }
        }
    }

    pub fn sort_notes(&mut self, song: &mut Song) {
        let mut tracked = self.selection.clone();
        let drag_note = self.drag.grabbed().map(|g| g.note);
        if let Some(n) = drag_note {
            tracked.push(n);
        }
        crate::noteops::sort_tracking(song.active_pattern_mut(), &mut tracked);
        if drag_note.is_some() {
            let n = tracked.pop().unwrap_or(0);
            if let Some(g) = self.drag.grabbed_mut() {
                g.note = n;
            }
        }
        self.set_selection(tracked);
    }

    pub fn stretch_handle(&self, song: &Song) -> Rect {
        let p = song.active_pattern();
        let mut start = 0;
        let mut end = 0;
        let mut top = -1;
        let mut bottom = 128;
        let mut any = false;
        for &i in &self.selection {
            if i >= p.notes.size() {
                continue;
            }
            let n = &p.notes[i];
            if any {
                start = start.min(n.start);
                end = end.max(n.start + n.length);
            } else {
                start = n.start;
                end = n.start + n.length;
            }
            top = top.max(n.key);
            bottom = bottom.min(n.key);
            any = true;
        }
        if !any || end <= start {
            return Rect::default();
        }
        let grid = self.grid_area();
        let x = self.tick_to_x(end as f64) as i32;
        let y0 = self.key_to_y(top);
        let y1 = self.key_to_y(bottom) + self.row_height;
        let cy = ((y0 + y1) / 2).clamp(grid.y + 10, (grid.y + grid.h - 10).max(grid.y + 10));
        let r = Rect::new(x + 2, cy - 9, 9, 18);
        if rect_intersects(grid, r) {
            r
        } else {
            Rect::default()
        }
    }

    // --- edge auto-scroll ----------------------------------------------------------------------

    pub fn edge_on_lane(&self) -> bool {
        matches!(self.drag, Drag::Velocity | Drag::VelocitySet { .. } | Drag::VelocityLine { .. })
    }

    pub fn edge_scrolls_x(&self) -> bool {
        matches!(
            self.drag,
            Drag::Move(_)
                | Drag::ResizeRight(_)
                | Drag::ResizeLeft(_)
                | Drag::Select { .. }
                | Drag::Paint { .. }
                | Drag::DrumPaint
                | Drag::Velocity
                | Drag::VelocitySet { .. }
                | Drag::VelocityLine { .. }
        )
    }

    pub fn edge_scrolls_y(&self) -> bool {
        matches!(self.drag, Drag::Move(_) | Drag::Select { .. } | Drag::Paint { .. } | Drag::DrumPaint)
    }

    /// One frame of the drag's edge scroll; the host calls it from its frame ticker. True while it runs.
    pub fn edge_scroll_frame(&mut self, song: &mut Song, now_ms: f64) -> bool {
        let Some(at) = self.edge_drag else {
            self.edge_scroller.stop();
            return false;
        };
        if !(self.edge_scrolls_x() || self.edge_scrolls_y()) {
            self.edge_scroller.stop();
            return false;
        }
        let grid = self.grid_area();
        let lane = if self.edge_on_lane() { self.velocity_area() } else { grid };
        let step = self.edge_scroller.update(
            now_ms,
            at.x as f64,
            at.y as f64,
            grid.x as f64,
            lane.y as f64,
            (grid.x + grid.w) as f64,
            (lane.y + lane.h) as f64,
            self.edge_scrolls_x(),
            self.edge_scrolls_y(),
            self.edge_law,
            self.edge_quantum.max(1.0),
        );
        if step.dx == 0.0 && step.dy == 0.0 {
            return step.running;
        }
        let old_ticks = self.scroll_ticks;
        let old_y = self.scroll_y;
        if step.dx != 0.0 {
            self.scroll_ticks = (self.scroll_ticks + step.dx / self.pixels_per_tick).max(0.0);
        }
        if step.dy != 0.0 {
            self.scroll_y = (self.scroll_y + step.dy as i32).max(0);
        }
        if self.scroll_ticks != old_ticks || self.scroll_y != old_y {
            // a lane stroke goes on from where it was in the song: its last point moved with the view
            self.last_velocity_x -= ((self.scroll_ticks - old_ticks) * self.pixels_per_tick).round() as i32;
            let x = if self.edge_scrolls_x() {
                editorfeel::clamp_into(at.x as f64, grid.x as f64, (grid.x + grid.w) as f64) as i32
            } else {
                at.x
            };
            let y = if self.edge_scrolls_y() {
                editorfeel::clamp_into(at.y as f64, lane.y as f64, (lane.y + lane.h) as f64) as i32
            } else {
                at.y
            };
            self.edge_layout = true;
            self.mouse_drag(song, MouseEvent { x, y, ..at });
            self.edge_layout = false;
        }
        step.running
    }

    // --- click-and-hold ------------------------------------------------------------------------

    pub const HOLD_MS: f64 = 750.0;

    pub fn arm_hold(&mut self, kind: Hold, at: (i32, i32), ring: bool) {
        self.hold.kind = kind;
        self.hold.down_at = at;
        self.hold.since = self.clock_ms;
        self.hold.ring = ring;
        self.hold.serial = self.hold.serial.wrapping_add(1);
    }

    pub fn hold_pending(&self) -> bool {
        self.hold.kind != Hold::None
    }

    /// The hold's timer: fires its action once the press stayed still for `HOLD_MS`. The host calls it with
    /// the pointer, whether it is dragging, and the buttons down. True when it did something.
    pub fn hold_fired(&mut self, song: &mut Song, pointer: (i32, i32), dragging: bool, left_down: bool, right_down: bool) -> bool {
        if self.clock_ms - self.hold.since < Self::HOLD_MS || self.hold.kind == Hold::None {
            return false;
        }
        if self.hold_reads_mouse {
            let moved = (pointer.0 - self.hold.down_at.0).abs() + (pointer.1 - self.hold.down_at.1).abs() > 3;
            if !left_down || right_down || dragging || moved {
                self.hold.kind = Hold::None;
                return false;
            }
        }
        let kind = std::mem::take(&mut self.hold.kind);
        self.hold.ring = false;
        match kind {
            Hold::Copy => {
                let (indices, note) = match &self.drag {
                    Drag::Move(g) if !g.indices.is_empty() => (g.indices.clone(), g.note),
                    _ => return false,
                };
                let ordered: Vec<Note> = indices.iter().filter_map(|&i| song.active_pattern().notes.get(i).cloned()).collect();
                if ordered.is_empty() {
                    return false;
                }
                let grabbed_at = indices.iter().position(|&i| i == note).unwrap_or(0);
                let step = self.grid_ticks(song).max(1);
                let shifted: Vec<Note> = ordered.iter().map(|n| Note { start: n.start + step, ..n.clone() }).collect();
                let mut added = Vec::new();
                self.edit_notes(song, |p| {
                    added = crate::noteops::paste(p, &shifted, 0, -1);
                    crate::noteops::regroup(p, &added);
                });
                if added.is_empty() {
                    return false;
                }
                self.set_selection(added.clone());
                if let Drag::Move(g) = &mut self.drag {
                    g.indices = added.clone();
                    g.originals = shifted;
                    g.grab_offset += step;
                    g.note = added[grabbed_at.min(added.len() - 1)];
                }
                true
            }
            Hold::Cycle => {
                if !matches!(self.drag, Drag::Move(_)) {
                    return false;
                }
                let indices = match &self.drag {
                    Drag::Move(g) => g.indices.clone(),
                    _ => return false,
                };
                self.hold.step = (self.hold.step + 1) % 3;
                let step = self.hold.step;
                self.edit_notes(song, |p| {
                    for &i in &indices {
                        if let Some(n) = p.notes.edit().get_mut(i) {
                            n.slide = step % 3 == 1;
                            n.porta = step % 3 == 2;
                        }
                    }
                });
                let at = self.hold.down_at;
                self.arm_hold(Hold::Cycle, at, false);
                true
            }
            Hold::Glue => {
                if !matches!(self.drag, Drag::ResizeRight(_) | Drag::ResizeLeft(_)) || self.hold.glue_a < 0 || self.hold.glue_b < 0 {
                    return false;
                }
                let (a, b) = (self.hold.glue_a as usize, self.hold.glue_b as usize);
                let keep = a.min(b);
                self.edit_notes(song, |p| {
                    crate::noteops::join(p, &[a, b]);
                });
                self.drag = Drag::None;
                self.set_selection(vec![keep]);
                true
            }
            Hold::None => false,
        }
    }

    fn touching_neighbour(&self, song: &Song, index: usize, right_edge: bool) -> i32 {
        let p = song.active_pattern();
        let Some(n) = p.notes.get(index) else { return -1 };
        for (i, o) in p.notes.iter().enumerate() {
            if i == index || o.key != n.key || o.channel != n.channel {
                continue;
            }
            if right_edge {
                if o.start == n.start + n.length {
                    return i as i32;
                }
            } else if o.start + o.length == n.start {
                return i as i32;
            }
        }
        -1
    }

    // --- touch mode ----------------------------------------------------------------------------

    pub fn touch_active(&self) -> bool {
        self.touch_enabled
    }

    pub fn touch_pan(&mut self, dx: f32, dy: f32) {
        self.settle_view_glide();
        self.scroll_ticks = (self.scroll_ticks - dx as f64 / self.pixels_per_tick).max(0.0);
        let max_scroll = (self.rows.count as i32 * self.row_height - self.grid_area().h).max(0);
        self.scroll_y = (self.scroll_y - dy.round() as i32).clamp(0, max_scroll);
    }

    pub fn touch_pinch(&mut self, scale: f32, centre: touch::Point) {
        self.settle_view_glide();
        let anchor = (centre.x - KEYBOARD_WIDTH as f32).max(0.0) as f64;
        let zoomed = (self.pixels_per_tick * scale as f64).clamp(MIN_PIXELS_PER_TICK, MAX_PIXELS_PER_TICK);
        self.scroll_ticks = editorfeel::scroll_for(self.scroll_ticks, self.pixels_per_tick, zoomed, anchor);
        self.pixels_per_tick = zoomed;
    }

    /// A finger's long press: the note inspector (a note under it) or the More menu (the empty grid). The menus
    /// are the host's; the action is recorded as the C++ snapshot field does.
    pub fn touch_long_press(&mut self, song: &mut Song, at: touch::Point) {
        let (x, y) = (at.x as i32, at.y as i32);
        if self.grid_area().contains(x, y) {
            if let (Some(hit), _, _) = self.note_at(song, x, y) {
                let indices = if self.is_selected(hit) { self.selection.clone() } else { vec![hit] };
                self.set_selection(indices);
                self.last_touch_action = format!("note inspector {hit}");
            } else {
                self.last_touch_action = "menu".to_string();
            }
            return;
        }
        self.last_touch_action = "right click".to_string();
        let right = MouseEvent { x, y, mods: Mods::right(), clicks: 1 };
        self.mouse_down(song, right);
        self.mouse_up(song, MouseEvent { mods: Mods::default(), ..right });
    }

    fn run_touch_events(&mut self, song: &mut Song, events: Vec<touch::Event>) {
        for ev in events {
            match ev.action {
                touch::Action::Press => {
                    if let Some(held) = self.touch_held {
                        self.touch_replaying = true;
                        self.mouse_down(song, held);
                        self.touch_replaying = false;
                    }
                }
                touch::Action::LongPress => self.touch_long_press(song, ev.at),
                touch::Action::Pan => self.touch_pan(ev.delta.x, ev.delta.y),
                touch::Action::Pinch => self.touch_pinch(ev.scale, ev.at),
                touch::Action::GestureEnd => {}
            }
        }
    }

    fn touch_point(e: MouseEvent) -> touch::Point {
        touch::Point { x: e.x as f32, y: e.y as f32 }
    }

    /// Feed a finger's press; true = swallowed (the editor must not act on it).
    pub fn touch_mouse_down(&mut self, song: &mut Song, finger: i32, e: MouseEvent, now_ms: f64) -> bool {
        if self.touch_replaying || !self.touch_active() {
            return false;
        }
        if self.touch_tracker.state() == touch::State::Idle {
            self.touch_tracker.set_two_finger(self.touch_simple_layout);
            self.touch_held = Some(MouseEvent { mods: Mods::left(), clicks: 1, ..e });
        }
        let id = if self.touch_finger_for_tests >= 0 { self.touch_finger_for_tests } else { finger };
        let swallowed = self.touch_tracker.down(id, Self::touch_point(e), now_ms);
        let events = self.touch_tracker.take();
        self.run_touch_events(song, events);
        if !swallowed {
            self.mouse_down(song, e);
        }
        swallowed
    }

    pub fn touch_mouse_drag(&mut self, song: &mut Song, finger: i32, e: MouseEvent, now_ms: f64) -> bool {
        if self.touch_replaying || !self.touch_active() || self.touch_tracker.state() == touch::State::Idle {
            return false;
        }
        let id = if self.touch_finger_for_tests >= 0 { self.touch_finger_for_tests } else { finger };
        let swallowed = self.touch_tracker.move_to(id, Self::touch_point(e), now_ms);
        let events = self.touch_tracker.take();
        self.run_touch_events(song, events);
        if !swallowed {
            self.mouse_drag(song, e);
        }
        swallowed
    }

    pub fn touch_mouse_up(&mut self, song: &mut Song, finger: i32, e: MouseEvent, now_ms: f64) -> bool {
        if self.touch_replaying || !self.touch_active() || self.touch_tracker.state() == touch::State::Idle {
            return false;
        }
        let id = if self.touch_finger_for_tests >= 0 { self.touch_finger_for_tests } else { finger };
        let swallowed = self.touch_tracker.up(id, Self::touch_point(e), now_ms);
        let events = self.touch_tracker.take();
        self.run_touch_events(song, events);
        if !swallowed {
            self.mouse_up(song, e);
        }
        if self.touch_tracker.state() == touch::State::Idle {
            self.touch_held = None;
        }
        swallowed
    }

    /// The long-press timer's tick.
    pub fn touch_tick(&mut self, song: &mut Song, now_ms: f64) {
        self.touch_tracker.tick(now_ms);
        let events = self.touch_tracker.take();
        self.run_touch_events(song, events);
    }

    // --- magic lasso ---------------------------------------------------------------------------

    /// Feed a mouse move (button down or not) to FL's Magic lasso.
    pub fn feed_magic_lasso(&mut self, song: &mut Song, x: i32, y: i32, button_down: bool, now_ms: u32, shift: bool) {
        if !self.magic_lasso {
            self.lasso_path.clear();
            return;
        }
        let grid = self.grid_area();
        let at = (x.clamp(grid.x, grid.x + grid.w - 1), y.clamp(grid.y, grid.y + grid.h - 1));
        let loop_ = self.lasso_path.move_to(magiclasso::Point { x: at.0 as f64, y: at.1 as f64 }, now_ms, button_down || !grid.contains(x, y));
        if loop_.is_empty() {
            return;
        }
        let p = song.active_pattern();
        let mut enclosed = Vec::new();
        let mut enclosed_selected = Vec::new();
        for i in self.channel_notes(song) {
            let n = &p.notes[i];
            let r = self.note_rect(n);
            if !rect_intersects(r, grid) {
                continue;
            }
            let inner = magiclasso::inner_rect(magiclasso::LassoRect {
                left: r.x as f64,
                top: r.y as f64,
                right: (r.x + r.w) as f64,
                bottom: (r.y + r.h) as f64,
            });
            if magiclasso::rect_inside_polygon(&loop_, inner) {
                enclosed.push(i);
                enclosed_selected.push(self.is_selected(i));
            }
        }
        match magiclasso::decide(&enclosed, shift, self.selection.len(), &enclosed_selected) {
            magiclasso::Result::Select => {
                let mut chosen = self.selection.clone();
                for i in enclosed {
                    if !chosen.contains(&i) {
                        chosen.push(i);
                    }
                }
                self.set_selection(chosen);
                self.lasso_path.clear();
            }
            magiclasso::Result::ZoomToSelection => {
                let p = song.active_pattern();
                let mut from = i64::MAX;
                let mut to = 0;
                for &i in &self.selection {
                    if i < p.notes.size() {
                        from = from.min(p.notes[i].start);
                        to = to.max(p.notes[i].start + p.notes[i].length);
                    }
                }
                if to > from {
                    self.zoom_to_ticks(from as f64, to as f64);
                }
                self.lasso_path.clear();
            }
            magiclasso::Result::Nothing => {}
        }
    }

    // --- mouse ---------------------------------------------------------------------------------

    pub fn mouse_down(&mut self, song: &mut Song, e: MouseEvent) {
        if song.channels.is_empty() {
            return;
        }
        self.down_mods = e.mods;
        self.down_x = e.x;
        self.down_y = e.y;
        self.down_tick = self.x_to_tick(e.x);
        self.down_content_y = e.y + self.scroll_y;
        self.hover = Hover::default();

        if e.mods.middle && e.mods.right {
            return; // FL's middle + right click tool menu: the host's
        }

        let grid_now = self.grid_area();
        if self.zoom_wheel_area().contains(e.x, e.y) {
            if e.mods.left || e.mods.middle {
                self.begin_key_zoom(song, e);
            }
            return;
        }

        if e.mods.middle {
            let on_notes = grid_now.contains(e.x, e.y);
            let on_ruler = e.y >= TOOLBAR_HEIGHT + OVERVIEW_HEIGHT && e.y < HEADER_HEIGHT && e.x >= KEYBOARD_WIDTH;
            if on_notes && e.mods.ctrl && !e.mods.alt {
                self.begin_key_zoom(song, e);
                return;
            }
            if on_ruler || (on_notes && e.mods.alt) {
                self.begin_time_zoom(e);
                return;
            }
            self.drag = Drag::Pan { start_ticks: self.scroll_ticks, start_y: self.scroll_y };
            return;
        }

        let on_keyboard = e.x < KEYBOARD_WIDTH && e.y >= HEADER_HEIGHT && e.y < grid_now.y + grid_now.h;
        if on_keyboard {
            if e.mods.ctrl {
                let k0 = self.y_to_key(e.y);
                let before = if e.mods.shift { self.selection.clone() } else { Vec::new() };
                self.drag = Drag::KeySelect { before, k0 };
                self.mouse_drag(song, e);
                return;
            }
            if e.mods.left {
                self.drag = Drag::Keyboard;
                let key = self.keyboard_key_at(e.x, e.y);
                self.preview = Some(Preview::On { key, velocity: key_click_velocity(e.x, key) });
            }
            return;
        }

        let ruler = self.ruler_area();
        if ruler.contains(e.x, e.y) {
            if e.mods.right && !e.mods.ctrl && self.marker_at_x(song, e.x).is_some() {
                return; // the marker menu is the host's
            }
            let select = (e.mods.left && (e.mods.ctrl || e.clicks >= 2 || (self.tool == EditTool::Lasso)))
                || (e.mods.right && !e.mods.ctrl);
            if select {
                let before = if e.mods.shift { self.selection.clone() } else { Vec::new() };
                self.drag = Drag::RulerSelect { before };
                return;
            }
            if e.mods.left && !e.mods.shift {
                self.drag = Drag::Seek;
                self.ruler_mark = self.seek_tick(song, e.x, e.mods.alt).max(0);
                self.position_tick = self.ruler_mark;
                return;
            }
        }

        let grid = self.grid_area();
        let velocity = self.velocity_area();
        if (velocity.contains(e.x, e.y) || grid.contains(e.x, e.y)) && self.refuse_frozen_edit(song) {
            return;
        }

        if velocity.contains(e.x, e.y) {
            let value = (((velocity.y + velocity.h - 2 - e.y) as f32) / ((velocity.h - 8).max(1) as f32)).clamp(0.0, 1.0);
            self.last_velocity_x = e.x;
            if e.mods.alt && e.mods.left {
                self.apply_lane_value(song, e.x, self.lane_value(&Note::default()), e.x);
                return;
            }
            if e.mods.right {
                let originals: Vec<Note> = song.active_pattern().notes.iter().cloned().collect();
                self.drag = Drag::VelocityLine { originals, set_value: value, down_x: e.x };
                return;
            }
            if e.mods.shift {
                self.drag = Drag::VelocitySet { set_value: value };
                self.apply_lane_value(song, e.x, value, e.x);
                return;
            }
            self.drag = Drag::Velocity;
            self.apply_velocity(song, e.x, e.x, e.y);
            return;
        }

        if !grid.contains(e.x, e.y) {
            return;
        }

        if e.mods.left && !e.mods.ctrl {
            let handle = self.stretch_handle(song);
            if !handle.is_empty() && rect_expanded(handle, 2).contains(e.x, e.y) {
                let p = song.active_pattern();
                let indices: Vec<usize> =
                    self.selection.iter().copied().filter(|&i| i < p.notes.size() && self.edits(&p.notes[i])).collect();
                let originals: Vec<Note> = indices.iter().map(|&i| p.notes[i].clone()).collect();
                let (anchor, end) = crate::noteops::span(&originals);
                self.stretch_anchor = anchor;
                self.stretch_end = end;
                self.drag = Drag::Stretch { indices, originals, anchor, old_end: end };
                return;
            }
        }

        let (hit, right_edge, left_edge) = self.note_at(song, e.x, e.y);
        let tool = self.tool;

        if hit.is_none() && self.edit_ghosts && e.mods.left && !e.mods.ctrl {
            if let Some(ghost) = self.ghost_at(song, e.x, e.y) {
                self.channel = song.active_pattern().notes[ghost].channel;
                if self.note_at(song, e.x, e.y).0.is_some() {
                    self.mouse_down(song, e);
                }
                return;
            }
        }

        if tool == EditTool::Zoom && e.mods.right && !e.mods.ctrl {
            self.zoom_out(e.x);
            return;
        }

        if e.mods.right {
            if hit.is_none() && self.edit_ghosts {
                if let Some(ghost) = self.ghost_at(song, e.x, e.y) {
                    self.set_selection(Vec::new());
                    self.edit_notes(song, |p| crate::noteops::remove(p, vec![ghost]));
                    return;
                }
            }
            if hit.is_none() && e.clicks >= 2 {
                if let Some(ghost) = self.ghost_at(song, e.x, e.y) {
                    self.channel = song.active_pattern().notes[ghost].channel;
                    return;
                }
            }
            self.drag = Drag::Erase;
            self.set_selection(Vec::new());
            if let Some(h) = hit {
                self.edit_notes(song, |p| crate::noteops::remove(p, vec![h]));
            }
            return;
        }

        let select_resizes = hit.is_some()
            && tool == EditTool::Lasso
            && (right_edge || left_edge)
            && !e.mods.shift
            && !e.mods.ctrl;
        if e.mods.ctrl
            || (tool == EditTool::Lasso && !select_resizes)
            || (hit.is_none() && e.mods.shift && !matches!(tool, EditTool::Brush | EditTool::DrumPaint | EditTool::Pencil))
            || (e.mods.shift && self.shift_selects_in_draw && tool == EditTool::Pencil)
        {
            let before = if e.mods.shift { self.selection.clone() } else { Vec::new() };
            self.drag = Drag::Select { before: before.clone(), note: hit, box_mode: 0 };
            self.rubber_band = None;
            self.set_selection(before);
            return;
        }

        let snap_on = !e.mods.alt;

        match tool {
            EditTool::Eraser => {
                self.drag = Drag::Erase;
                self.set_selection(Vec::new());
                if let Some(h) = hit {
                    self.edit_notes(song, |p| crate::noteops::remove(p, vec![h]));
                }
                return;
            }
            EditTool::Mute => {
                let target = match hit {
                    Some(h) => !song.active_pattern().notes[h].muted,
                    None => true,
                };
                self.drag = Drag::Muting { target, touched: Vec::new() };
                if let Some(h) = hit {
                    if let Drag::Muting { touched, .. } = &mut self.drag {
                        touched.push(h);
                    }
                    self.edit_notes(song, |p| p.notes.edit()[h].muted = target);
                }
                return;
            }
            EditTool::Knife => {
                let p = (e.x, e.y);
                self.drag = Drag::Knife { from: p, to: p };
                return;
            }
            EditTool::Zoom => {
                self.drag = Drag::ZoomRange;
                self.rubber_band = None;
                return;
            }
            EditTool::Listen => {
                self.drag = Drag::Listen;
                self.listen_at(song, e.x);
                return;
            }
            EditTool::Pencil | EditTool::Brush | EditTool::DrumPaint | EditTool::Lasso => {}
            // Slip is the Playlist's tool; this editor never arms it.
            EditTool::Slip => return,
        }

        if let Some(h) = hit {
            if e.mods.shift && !right_edge && !left_edge {
                let sources = if self.is_selected(h) { self.selection.clone() } else { crate::noteops::group_of(song.active_pattern(), h) };
                let grabbed_at = sources.iter().position(|&i| i == h).unwrap_or(0);
                let ordered: Vec<Note> = sources.iter().map(|&i| song.active_pattern().notes[i].clone()).collect();
                let mut added = Vec::new();
                self.edit_notes(song, |p| {
                    added = crate::noteops::paste(p, &ordered, 0, -1);
                    crate::noteops::regroup(p, &added);
                });
                if added.is_empty() {
                    return;
                }
                self.set_selection(added.clone());
                self.drag = Drag::Move(Grabbed {
                    indices: added.clone(),
                    originals: ordered.clone(),
                    note: *added.get(grabbed_at).unwrap_or(&0),
                    grab_offset: ordered.get(grabbed_at).map(|n| n.start).unwrap_or(0) - self.snap(song, self.x_to_tick(e.x), snap_on),
                });
                self.last_scale_drag_keys = -1000;
                if let Some(n) = ordered.get(grabbed_at) {
                    self.preview = Some(Preview::On { key: n.key, velocity: n.velocity });
                }
                return;
            }

            let was_selected = self.is_selected(h);
            if !was_selected {
                let members = crate::noteops::group_of(song.active_pattern(), h);
                self.set_selection(if members.len() > 1 { members } else { Vec::new() });
            }
            let n = song.active_pattern().notes[h].clone();
            let indices = if self.selection.is_empty() { vec![h] } else { self.selection.clone() };
            let originals: Vec<Note> = indices.iter().map(|&i| song.active_pattern().notes[i].clone()).collect();
            let grab_offset = n.start - self.snap(song, self.x_to_tick(e.x), snap_on);
            self.last_length = n.length;
            self.note_template = n.clone();
            let grabbed = Grabbed { indices, originals, note: h, grab_offset };
            self.drag = if right_edge {
                Drag::ResizeRight(grabbed)
            } else if left_edge {
                Drag::ResizeLeft(grabbed)
            } else {
                Drag::Move(grabbed)
            };
            self.last_scale_drag_keys = 0;
            if !e.mods.shift && !e.mods.alt && matches!(tool, EditTool::Pencil | EditTool::Brush) && self.hold_enabled {
                let pending = match &self.drag {
                    Drag::Move(_) => Some(Hold::Copy),
                    Drag::ResizeRight(_) | Drag::ResizeLeft(_) => Some(Hold::Glue),
                    _ => None,
                };
                match pending {
                    Some(Hold::Copy) => self.arm_hold(Hold::Copy, (e.x, e.y), true),
                    Some(Hold::Glue) => {
                        let right = matches!(&self.drag, Drag::ResizeRight(_));
                        let other = self.touching_neighbour(song, h, right);
                        if other >= 0 {
                            self.hold.glue_a = if right { h as i32 } else { other };
                            self.hold.glue_b = if right { other } else { h as i32 };
                            self.arm_hold(Hold::Glue, (e.x, e.y), true);
                        }
                    }
                    _ => {}
                }
            }
            if !right_edge && !left_edge && !was_selected {
                self.preview = Some(Preview::On { key: n.key, velocity: n.velocity });
            }
            return;
        }

        // a new note
        self.set_selection(Vec::new());
        if tool == EditTool::DrumPaint {
            self.drag = Drag::DrumPaint;
            self.last_drum_cell = -1;
            self.last_drum_key = -1;
            self.drum_paint_at(song, e.x, e.y, snap_on);
            return;
        }
        if tool == EditTool::Brush {
            let start = self.snap(song, self.x_to_tick(e.x), snap_on);
            let length = self.new_note_length().max(1);
            let key = self.snap_key(self.y_to_key(e.y));
            self.paint_length = length;
            self.paint_note_at(song, start.max(0), key, crate::noteops::monophonic_paint(e.mods.shift, self.monophonic_painting), length);
            self.drag = Drag::Paint { next_tick: start.max(0) + length, length };
            self.preview = Some(Preview::On { key, velocity: self.note_template.velocity });
            return;
        }

        let mut n = self.note_template.clone();
        n.start = self.snap(song, self.x_to_tick(e.x), snap_on).max(0);
        n.length = self.new_note_length();
        n.channel = self.channel;
        n.slide = self.slide;
        n.colour = self.note_colour;
        let root_key = self.snap_key(self.y_to_key(e.y));
        let stamp: Vec<Note> = self
            .stamp_keys(song, root_key, n.start)
            .into_iter()
            .map(|k| Note { key: k, ..n.clone() })
            .collect();
        n.key = stamp.first().map(|s| s.key).unwrap_or(root_key);
        let mut added = Vec::new();
        self.edit_notes(song, |p| added = crate::noteops::paste(p, &stamp, 0, -1));
        if added.is_empty() {
            return;
        }
        if added.len() > 1 {
            self.set_selection(added.clone());
        }
        let note = added[0];
        self.drag = Drag::Move(Grabbed {
            indices: added,
            originals: stamp,
            note,
            grab_offset: 0,
        });
        self.last_scale_drag_keys = -1000;
        self.preview = Some(Preview::On { key: n.key, velocity: n.velocity });
        if tool == EditTool::Pencil && e.mods.shift {
            if let Drag::Move(g) = std::mem::replace(&mut self.drag, Drag::None) {
                self.drag = Drag::ResizeRight(g);
            }
        }
        self.hold.step = if n.porta {
            2
        } else if n.slide {
            1
        } else {
            0
        };
        if !e.mods.shift && !e.mods.alt && self.hold_enabled {
            self.arm_hold(Hold::Cycle, (e.x, e.y), true);
        }
    }

    pub fn mouse_drag(&mut self, song: &mut Song, e: MouseEvent) {
        self.last_mouse = (e.x, e.y);
        if !self.edge_layout && (self.edge_scrolls_x() || self.edge_scrolls_y()) {
            self.edge_drag = Some(e);
            let grid = self.grid_area();
            let lane = if self.edge_on_lane() { self.velocity_area() } else { grid };
            let x = if self.edge_scrolls_x() {
                editorfeel::clamp_into(e.x as f64, grid.x as f64, (grid.x + grid.w) as f64)
            } else {
                e.x as f64
            };
            let y = if self.edge_scrolls_y() {
                editorfeel::clamp_into(e.y as f64, lane.y as f64, (lane.y + lane.h) as f64)
            } else {
                e.y as f64
            };
            if x != e.x as f64 || y != e.y as f64 {
                self.edge_layout = true;
                self.mouse_drag(song, MouseEvent { x: x as i32, y: y as i32, ..e });
                self.edge_layout = false;
                return;
            }
        } else if !self.edge_layout {
            self.edge_drag = None;
        }
        let snap_on = !e.mods.alt;
        if !self.drag_notes_valid(song) && matches!(self.drag, Drag::Move(_) | Drag::ResizeRight(_) | Drag::ResizeLeft(_)) {
            self.drag = Drag::None;
            return;
        }

        // take the drag out so the helpers can borrow self; always put it back
        let mut drag = std::mem::replace(&mut self.drag, Drag::None);
        'drag_done: {
        match &mut drag {
            Drag::None => {}
            Drag::Pan { start_ticks, start_y } => {
                self.scroll_ticks = (*start_ticks - (e.x - self.down_x) as f64 / self.pixels_per_tick).max(0.0);
                self.scroll_y = (*start_y - (e.y - self.down_y)).max(0);
            }
            Drag::KeyZoom => {
                self.key_zoom.move_by(e.y, e.mods.ctrl);
                self.row_height = self.key_zoom.height(self.key_zoom_start_row, editorfeel::MIN_KEY_HEIGHT, editorfeel::MAX_KEY_HEIGHT);
                let max_scroll = (self.rows.count as i32 * self.row_height - self.grid_area().h).max(0);
                self.scroll_y = (self.row_for(self.key_zoom_key) * self.row_height + self.row_height / 2
                    - (self.key_zoom_centre_y - HEADER_HEIGHT))
                    .clamp(0, max_scroll);
            }
            Drag::TimeZoom => {
                let width = self.grid_area().w.max(1) as f64;
                self.time_zoom.move_by(e.x, e.y, e.mods.ctrl);
                self.set_pixels_per_tick(width / self.time_zoom.span);
                self.scroll_ticks = (self.time_zoom.centre - width * 0.5 / self.pixels_per_tick).max(0.0);
            }
            Drag::Stretch { indices, originals, anchor, old_end } => {
                if originals.is_empty() || *old_end <= *anchor {
                    break 'drag_done;
                }
                let minimum = if snap_on { self.grid_ticks(song).max(1) } else { 10 };
                let end = if snap_on {
                    self.snap(song, self.x_to_tick(e.x) + self.grid_ticks(song) as f64 / 2.0, true)
                } else {
                    self.x_to_tick(e.x) as i64
                };
                let end = end.max(*anchor + minimum);
                let stretched = polish::stretch_notes(originals, *anchor, *old_end, end, 1);
                let indices = indices.clone();
                self.edit_notes(song, |p| {
                    for (j, &i) in indices.iter().enumerate() {
                        if let (Some(n), Some(st)) = (p.notes.edit().get_mut(i), stretched.get(j)) {
                            *n = st.clone();
                        }
                    }
                });
            }
            Drag::DrumPaint => self.drum_paint_at(song, e.x, e.y, snap_on),
            Drag::Keyboard => {
                let key = self.keyboard_key_at(e.x, e.y);
                if self.preview.map(|p| matches!(p, Preview::On { key: k, .. } if k == key)) != Some(true) {
                    self.preview = Some(Preview::On { key, velocity: key_click_velocity(e.x, key) });
                }
            }
            Drag::KeySelect { before, k0 } => {
                let k1 = self.y_to_key(e.y);
                let mut s = before.clone();
                for i in self.channel_notes(song) {
                    let k = song.active_pattern().notes[i].key;
                    if k >= (*k0).min(k1) && k <= (*k0).max(k1) {
                        s.push(i);
                    }
                }
                self.set_selection(s);
            }
            Drag::RulerSelect { before } => {
                let t0 = self.snap(song, self.x_to_tick(self.down_x.min(e.x)), snap_on);
                let t1 = self.snap(
                    song,
                    self.x_to_tick(self.down_x.max(e.x)) + if snap_on { self.grid_ticks(song) as f64 } else { 0.0 },
                    snap_on,
                );
                let mut s = before.clone();
                for i in self.channel_notes(song) {
                    let st = song.active_pattern().notes[i].start as f64;
                    if st >= t0 as f64 && st < t1 as f64 {
                        s.push(i);
                    }
                }
                let grid = self.grid_area();
                self.rubber_band = Some(Rect::new(
                    self.tick_to_x(t0 as f64) as i32,
                    grid.y,
                    (self.tick_to_x(t1 as f64) - self.tick_to_x(t0 as f64)) as i32,
                    grid.h,
                ));
                self.time_from = t0;
                self.time_to = t1;
                self.set_selection(s);
            }
            Drag::Velocity => {
                self.apply_velocity(song, self.last_velocity_x, e.x, e.y);
                self.last_velocity_x = e.x;
            }
            Drag::VelocitySet { set_value } => {
                self.apply_lane_value(song, e.x, *set_value, self.last_velocity_x);
                self.last_velocity_x = e.x;
            }
            Drag::VelocityLine { originals, set_value, down_x } => {
                let lane = self.velocity_area();
                let value = (((lane.y + lane.h - 2 - e.y) as f32) / ((lane.h - 8).max(1) as f32)).clamp(0.0, 1.0);
                let x0 = *down_x;
                let x1 = e.x;
                let lo = x0.min(x1) - 3;
                let hi = x0.max(x1) + 3;
                let targets = self.selection_or_all(song);
                let originals = originals.clone();
                let set_value = *set_value;
                let lane_ref = self.lane;
                let selection = self.selection.clone();
                let (ppt, scroll) = (self.pixels_per_tick, self.scroll_ticks);
                self.edit_notes(song, |p| {
                    for i in targets {
                        let Some(n) = p.notes.edit().get_mut(i) else { continue };
                        if i >= originals.len() {
                            continue;
                        }
                        *n = originals[i].clone();
                        let x = (KEYBOARD_WIDTH as f64 + (n.start as f64 - scroll) * ppt) as i32;
                        if x >= lo && x <= hi {
                            let v = line_value(x0, set_value, x1, value, x);
                            set_lane_value(n, lane_ref, v);
                        }
                    }
                    spread_group_chance(p, &selection);
                });
            }
            Drag::Select { before, note, box_mode } => {
                if (e.x - self.down_x).abs() + (e.y - self.down_y).abs() < 3 && self.rubber_band.is_none() {
                    break 'drag_done;
                }
                let area = self.grid_area();
                let box_ = Rect::new(self.down_x.min(e.x), self.down_y.min(e.y), (e.x - self.down_x).abs(), (e.y - self.down_y).abs());
                let box_ = intersect(area, box_);
                self.rubber_band = if box_.is_empty() { None } else { Some(box_) };
                let corner_x = self.tick_to_x(self.down_tick).round() as i32;
                let corner_y = self.down_content_y - self.scroll_y;
                let full = Rect::new(corner_x.min(e.x), corner_y.min(e.y), (e.x - corner_x).abs(), (e.y - corner_y).abs());
                let t0 = self.down_tick.min(self.x_to_tick(e.x));
                let t1 = self.down_tick.max(self.x_to_tick(e.x));
                let k_top = self.y_to_key(full.y);
                let k_bottom = self.y_to_key(full.y + full.h);
                let p = song.active_pattern();
                let mut in_box = Vec::new();
                for i in self.channel_notes(song) {
                    let n = &p.notes[i];
                    if (n.start + n.length) as f64 > t0 && (n.start as f64) < t1 && n.key <= k_top && n.key >= k_bottom {
                        in_box.push(i);
                    }
                }
                let only_adds = self.shift_selects_in_draw && self.down_mods.shift && !self.down_mods.ctrl;
                let mut s = before.clone();
                if *box_mode == 0 && !in_box.is_empty() {
                    *box_mode = if !only_adds && before.contains(&in_box[0]) { -1 } else { 1 };
                }
                for i in in_box {
                    if *box_mode < 0 {
                        s.retain(|&x| x != i);
                    } else if !s.contains(&i) {
                        s.push(i);
                    }
                }
                let _ = note;
                self.set_selection(s);
            }
            Drag::ZoomRange => {
                if (e.x - self.down_x).abs() + (e.y - self.down_y).abs() < 3 && self.rubber_band.is_none() {
                    break 'drag_done;
                }
                let area = self.grid_area();
                let b = Rect::new(self.down_x.min(e.x), area.y, (e.x - self.down_x).abs(), area.h);
                self.rubber_band = if b.is_empty() { None } else { Some(intersect(area, b)) };
            }
            Drag::Erase => {
                let (hit, _, _) = self.note_at(song, e.x, e.y);
                if let Some(h) = hit {
                    self.edit_notes(song, |p| crate::noteops::remove(p, vec![h]));
                }
            }
            Drag::Muting { target, touched } => {
                let (hit, _, _) = self.note_at(song, e.x, e.y);
                if let Some(h) = hit {
                    if !touched.contains(&h) {
                        touched.push(h);
                        let m = *target;
                        self.edit_notes(song, |p| p.notes.edit()[h].muted = m);
                    }
                }
            }
            Drag::Knife { from, to } => {
                *to = if e.mods.shift { (e.x, e.y) } else { (from.0, e.y) };
            }
            Drag::Seek => {
                self.position_tick = self.seek_tick(song, e.x, e.mods.alt).max(0);
                self.ruler_mark = self.position_tick;
            }
            Drag::Paint { next_tick, length } => {
                let tick = self.snap(song, self.x_to_tick(e.x), snap_on);
                let key = self.snap_key(self.y_to_key(e.y));
                let mut guard = 0;
                while tick >= *next_tick && guard < 64 {
                    self.paint_note_at(song, *next_tick, key, crate::noteops::monophonic_paint(e.mods.shift, self.monophonic_painting), *length);
                    *next_tick += *length;
                    guard += 1;
                }
                if self.preview.map(|p| matches!(p, Preview::On { key: k, .. } if k == key)) != Some(true) {
                    self.preview = Some(Preview::On { key, velocity: self.note_template.velocity });
                }
            }
            Drag::Move(g) => {
                let grabbed = g.originals[g.indices.iter().position(|&i| i == g.note).unwrap_or(0)].clone();
                let mut delta_ticks = self.snap(song, self.x_to_tick(e.x), snap_on).max(0) + g.grab_offset - grabbed.start;
                let mut delta_keys = self.snap_key(self.y_to_key(e.y)) - grabbed.key;
                let mut raw_keys = self.y_to_key(e.y) - grabbed.key;
                if e.mods.shift && !self.down_mods.shift {
                    delta_keys = 0;
                    raw_keys = 0;
                }
                if e.mods.ctrl && !self.down_mods.ctrl {
                    delta_ticks = 0;
                }
                let indices = g.indices.clone();
                let originals = g.originals.clone();
                let note = g.note;
                let folded = self.folded();
                let scale = self.snap_scale().map(|(root, scale)| crate::scalesnap::Scale { root, scale, on: true });
                let on_scale = scale.is_some() && !folded;
                let scale_steps = if on_scale {
                    scale.map(|sc| crate::scalesnap::drag_steps(sc, grabbed.key, grabbed.key + raw_keys)).unwrap_or(0)
                } else {
                    0
                };
                let current = &song.active_pattern().notes[note];
                if current.start == grabbed.start + delta_ticks
                    && if on_scale { scale_steps == self.last_scale_drag_keys } else { current.key == grabbed.key + delta_keys }
                {
                    break 'drag_done;
                }
                let old_key = current.key;
                self.last_scale_drag_keys = scale_steps;
                let rows = self.rows.clone();
                let delta_rows = if folded { self.row_for(grabbed.key) - self.row_for(grabbed.key + delta_keys) } else { 0 };
                self.edit_notes(song, |p| {
                    for (j, &i) in indices.iter().enumerate() {
                        p.notes.edit()[i] = originals[j].clone();
                    }
                    if folded {
                        crate::noteops::move_notes(p, &indices, delta_ticks, 0);
                        if delta_rows != 0 {
                            for (j, &i) in indices.iter().enumerate() {
                                p.notes.edit()[i].key = rows.step(originals[j].key, delta_rows);
                            }
                        }
                        return;
                    }
                    if let Some(sc) = scale {
                        if on_scale {
                            crate::noteops::move_notes(p, &indices, delta_ticks, 0);
                            crate::scalesnap::move_by_steps(p, &indices, scale_steps, sc);
                            return;
                        }
                    }
                    crate::noteops::move_notes(p, &indices, delta_ticks, delta_keys);
                });
                let moved_key = song.active_pattern().notes[note].key;
                if moved_key != old_key {
                    let velocity = song.active_pattern().notes[note].velocity;
                    self.preview = Some(Preview::On { key: moved_key, velocity });
                }
            }
            Drag::ResizeRight(g) => {
                let grabbed = g.originals[g.indices.iter().position(|&i| i == g.note).unwrap_or(0)].clone();
                let minimum = if snap_on { self.grid_ticks(song) } else { 10 };
                let end = if snap_on {
                    self.snap(song, self.x_to_tick(e.x) + self.grid_ticks(song) as f64 / 2.0, true)
                } else {
                    self.x_to_tick(e.x) as i64
                };
                let delta = end.max(grabbed.start + minimum) - grabbed.start - grabbed.length;
                if song.active_pattern().notes[g.note].length == grabbed.length + delta {
                    break 'drag_done;
                }
                self.last_length = grabbed.length + delta;
                let indices = g.indices.clone();
                let originals = g.originals.clone();
                self.edit_notes(song, |p| {
                    for (j, &i) in indices.iter().enumerate() {
                        p.notes.edit()[i].length = minimum.max(originals[j].length + delta);
                    }
                });
            }
            Drag::ResizeLeft(g) => {
                let grabbed = g.originals[g.indices.iter().position(|&i| i == g.note).unwrap_or(0)].clone();
                let minimum = if snap_on { self.grid_ticks(song) } else { 10 };
                let mut delta = self.snap(song, self.x_to_tick(e.x) + if snap_on { self.grid_ticks(song) as f64 / 2.0 } else { 0.0 }, snap_on).max(0)
                    - grabbed.start;
                for o in &g.originals {
                    delta = delta.clamp(-o.start, o.length - minimum.min(o.length));
                }
                if song.active_pattern().notes[g.note].start == grabbed.start + delta {
                    break 'drag_done;
                }
                let indices = g.indices.clone();
                let originals = g.originals.clone();
                self.edit_notes(song, |p| {
                    for (j, &i) in indices.iter().enumerate() {
                        let n = &mut p.notes.edit()[i];
                        n.start = originals[j].start + delta;
                        n.length = originals[j].length - delta;
                    }
                });
                self.last_length = grabbed.length - delta;
            }
            Drag::Listen => {
                self.listen_at(song, e.x);
            }
        }
        }
        self.drag = drag;
    }

    pub fn mouse_up(&mut self, song: &mut Song, e: MouseEvent) {
        self.hold.kind = Hold::None;
        self.hold.ring = false;
        let drag = std::mem::replace(&mut self.drag, Drag::None);
        match drag {
            Drag::Knife { from, to } => self.cut_with_knife(song, from, to, !e.mods.alt),
            Drag::ZoomRange => {
                let band = self.rubber_band;
                if let Some(b) = band {
                    if b.w > 4 {
                        self.zoom_to_ticks(self.x_to_tick(b.x), self.x_to_tick(b.x + b.w));
                    } else {
                        self.zoom_in(e.x);
                    }
                } else {
                    self.zoom_in(e.x);
                }
            }
            Drag::Select { before, note, .. } => {
                if self.rubber_band.is_none() {
                    if let Some(n) = note {
                        let mut s = before;
                        let only_adds = self.shift_selects_in_draw && self.down_mods.shift && !self.down_mods.ctrl;
                        if !s.contains(&n) {
                            s.push(n);
                        } else if !only_adds {
                            s.retain(|&x| x != n);
                        }
                        self.set_selection(s);
                    }
                }
            }
            Drag::RulerSelect { .. } => {
                if self.down_mods.left && (e.x - self.down_x).abs() + (e.y - self.down_y).abs() < 3 {
                    self.set_time_selection(-1, -1);
                    self.ruler_mark = -1;
                    if !self.down_mods.shift {
                        self.set_selection(Vec::new());
                    }
                }
            }
            Drag::Listen => self.preview = Some(Preview::Off),
            Drag::Move(_) | Drag::ResizeRight(_) | Drag::ResizeLeft(_) | Drag::Paint { .. } | Drag::Stretch { .. } | Drag::DrumPaint => {
                self.sort_notes(song)
            }
            _ => {}
        }
        self.preview = Some(Preview::Off);
        self.rubber_band = None;
        self.hover = Hover::default();
    }

    pub fn mouse_move(&mut self, song: &mut Song, e: MouseEvent, now_ms: u32) {
        self.last_mouse = (e.x, e.y);
        self.hover = self.hover_at(song, e.x, e.y);
        self.feed_magic_lasso(song, e.x, e.y, false, now_ms, e.mods.shift);
    }

    pub fn mouse_exit(&mut self) {
        self.hover = Hover::default();
    }

    // --- editing ------------------------------------------------------------------------------

    pub fn apply_velocity(&mut self, song: &mut Song, from_x: i32, to_x: i32, y: i32) {
        let lane = self.velocity_area();
        let value = (((lane.y + lane.h - 2 - y) as f32) / ((lane.h - 8).max(1) as f32)).clamp(0.0, 1.0);
        self.apply_lane_value(song, to_x, value, from_x);
    }

    pub fn apply_lane_value(&mut self, song: &mut Song, to_x: i32, value: f32, from_x: i32) {
        let lo = from_x.min(to_x) - 3;
        let hi = from_x.max(to_x) + 3;
        let p = song.active_pattern();
        let hits: Vec<usize> = self
            .selection_or_all(song)
            .into_iter()
            .filter(|&i| {
                let x = self.tick_to_x(p.notes[i].start as f64) as i32;
                x >= lo && x <= hi
            })
            .collect();
        if hits.is_empty() {
            return;
        }
        let lane = self.lane;
        let selection = self.selection.clone();
        self.edit_notes(song, |p| {
            for i in hits {
                set_lane_value(&mut p.notes.edit()[i], lane, value);
            }
            if lane == LaneProperty::Chance {
                spread_group_chance(p, &selection);
            }
        });
    }

    /// `drawEvents()`: in an event lane, one event per grid step over the dragged x range, at the
    /// y value (0 at the lane's bottom, 1 at its top); `erase` removes that range instead and drops
    /// lanes left empty.
    pub fn draw_events(&mut self, song: &mut Song, target: &AutomationTarget, from_x: i32, to_x: i32, y: i32, erase: bool) {
        let lane = self.velocity_area();
        let value = (((lane.y + lane.h - 2 - y) as f32) / ((lane.h - 8).max(1) as f32)).clamp(0.0, 1.0);
        let step = self.grid_ticks(song).max(1);
        let t0 = ((self.x_to_tick(from_x.min(to_x)) / step as f64).floor() as i64 * step).max(0);
        let t1 = (t0 + step).max((self.x_to_tick(from_x.max(to_x)) / step as f64).floor() as i64 * step + step);
        let index = song.current_pattern;
        if index < 0 || index as usize >= song.patterns.len() {
            return;
        }
        let pattern = &mut song.patterns[index as usize];
        if erase {
            if let Some(l) = eventedit::find_lane_mut(pattern, target) {
                eventedit::erase(l, t0, t1);
            }
            eventedit::remove_empty_lanes(pattern);
        } else {
            eventedit::fill(eventedit::lane_for(pattern, target), t0, t1, value, step);
        }
    }

    /// `insertControllerValue()` (Ctrl+I): the target's current value at the start of the time
    /// selection, or at the pattern's start.
    pub fn insert_controller_value(&mut self, song: &mut Song, target: &AutomationTarget) {
        let value = song.target_value(target);
        let at = if self.time_from >= 0 { self.time_from } else { 0 };
        let index = song.current_pattern;
        if index < 0 || index as usize >= song.patterns.len() {
            return;
        }
        eventedit::set_event(eventedit::lane_for(&mut song.patterns[index as usize], target), at, value);
    }

    pub fn lane_value(&self, n: &Note) -> f32 {
        match self.lane {
            LaneProperty::Velocity => n.velocity,
            LaneProperty::Pan => (n.pan + 1.0) * 0.5,
            LaneProperty::FinePitch => (n.fine_pitch + 120.0) / 240.0,
            LaneProperty::Release => n.release,
            LaneProperty::ModX => n.mod_x,
            LaneProperty::ModY => n.mod_y,
            LaneProperty::Chance => n.chance,
            LaneProperty::VelocityRange => (n.velocity_range + 1.0) * 0.5,
            LaneProperty::Ratchets => {
                (noterepeat::ratchet_count(n) - 1) as f32 / (noterepeat::MAX_RATCHETS - 1) as f32
            }
            LaneProperty::RatchetVelocity => (n.ratchet_velocity + 1.0) * 0.5,
        }
    }

    pub fn drum_paint_at(&mut self, song: &mut Song, x: i32, y: i32, snap_on: bool) {
        let cell = if snap_on { self.grid_ticks(song) } else { lynx_core::song::meter::TICKS_PER_STEP }.max(1);
        let start = if snap_on {
            self.snap(song, self.x_to_tick(x), true).max(0)
        } else {
            grid::snap_down(self.x_to_tick(x), cell).max(0)
        };
        let key = self.snap_key(self.y_to_key(y));
        if start == self.last_drum_cell && key == self.last_drum_key {
            return;
        }
        self.last_drum_cell = start;
        self.last_drum_key = key;
        if polish::has_note_in_cell(song.active_pattern(), self.channel, key, start, cell) {
            return;
        }
        let mut n = self.note_template.clone();
        n.start = start;
        n.length = cell;
        n.key = key;
        n.channel = self.channel;
        n.colour = self.note_colour;
        self.edit_notes(song, |p| {
            crate::noteops::paste(p, std::slice::from_ref(&n), 0, -1);
        });
        if self.preview.map(|p| matches!(p, Preview::On { key: k, .. } if k == key)) != Some(true) {
            self.preview = Some(Preview::On { key, velocity: n.velocity });
        }
    }

    pub fn paint_note_at(&mut self, song: &mut Song, start: i64, key: i32, monophonic: bool, length: i64) {
        let mut n = self.note_template.clone();
        n.start = start.max(0);
        n.length = length;
        n.key = key;
        n.channel = self.channel;
        n.slide = self.slide;
        n.colour = self.note_colour;
        let stamp: Vec<Note> = self.stamp_keys(song, key, start).into_iter().map(|k| Note { key: k, ..n.clone() }).collect();
        self.edit_notes(song, |p| {
            if monophonic {
                let overlapping: Vec<usize> = (0..p.notes.size())
                    .filter(|&i| {
                        let o = &p.notes[i];
                        o.channel == n.channel && o.start < n.start + n.length && o.start + o.length > n.start
                    })
                    .collect();
                crate::noteops::remove(p, overlapping);
            }
            crate::noteops::paste(p, &stamp, 0, -1);
        });
    }

    /// The keys a click writes with the chord stamp (the clicked key is the root).
    /// The scale in force at `tick`: a key marker's, else the editor's own scale.
    pub fn scale_degrees_at(&self, song: &Song, tick: i64) -> keyregions::Degrees {
        let state = keyregions::state_at(song.active_pattern(), tick);
        match state.kind {
            keyregions::StateKind::Key => keyregions::degrees_of(state.value),
            keyregions::StateKind::None => keyregions::Degrees::default(),
            keyregions::StateKind::Editor => {
                if self.auto_scale {
                    if self.auto_key < 0 {
                        keyregions::Degrees::default()
                    } else if self.auto_key < 12 {
                        keyregions::Degrees {
                            root: self.auto_key,
                            steps: vec![0, 2, 4, 5, 7, 9, 11],
                        }
                    } else {
                        keyregions::Degrees {
                            root: self.auto_key - 12,
                            steps: vec![0, 2, 3, 5, 7, 8, 10],
                        }
                    }
                } else if self.scale_index > 0 {
                    keyregions::Degrees {
                        root: self.scale_root,
                        steps: keys::SCALES[self.scale_index as usize].intervals.to_vec(),
                    }
                } else {
                    keyregions::Degrees::default()
                }
            }
        }
    }

    /// The keys a click on `key` at `tick` writes with the chosen stamp (the first leads the drag).
    pub fn stamp_keys(&self, song: &Song, key: i32, tick: i64) -> Vec<i32> {
        let mut out = Vec::new();
        let mut add = |out: &mut Vec<i32>, k: i32| {
            if (0..128).contains(&k) && !out.contains(&k) {
                out.push(k);
            }
        };
        if self.degree_stamp {
            let (chord, root) = keyregions::diatonic_chord(&self.scale_degrees_at(song, tick), key, self.degree_size, self.degree_inversion);
            if chord.is_empty() {
                add(&mut out, key);
            } else {
                let root_at = chord.iter().find(|&&i| i.rem_euclid(12) == 0).copied().unwrap_or(0);
                add(&mut out, root + root_at);
                for i in chord {
                    add(&mut out, root + i);
                }
            }
            return out;
        }
        let snapped = self.snap_key(key);
        for &interval in &self.chord_intervals {
            let k = snapped + if self.chord_top_down { -interval } else { interval };
            if (0..=127).contains(&k) {
                add(&mut out, self.snap_key(k));
            }
        }
        if out.is_empty() {
            add(&mut out, snapped);
        }
        out
    }

    pub fn add_key_marker(&mut self, song: &mut Song, tick: i64, state: keyregions::State) {
        keyregions::add_key_marker(song.active_pattern_mut(), tick, state);
    }

    pub fn add_key_region(&mut self, song: &mut Song, from: i64, to: i64, state: keyregions::State) {
        keyregions::add_key_region(song.active_pattern_mut(), from, to, state);
    }

    pub fn cut_with_knife(&mut self, song: &mut Song, from: (i32, i32), to: (i32, i32), snap_on: bool) {
        let p = song.active_pattern();
        let mut cuts: Vec<(usize, i64)> = Vec::new();
        let dist = ((from.0 - to.0).pow(2) + (from.1 - to.1).pow(2)) as f64;
        if dist < 9.0 {
            if let (Some(hit), _, _) = self.note_at(song, from.0, from.1) {
                let tick = self.snap(song, self.x_to_tick(from.0) + if snap_on { self.grid_ticks(song) as f64 / 2.0 } else { 0.0 }, snap_on);
                cuts.push((hit, tick));
            }
        } else {
            let top = from.1.min(to.1);
            let bottom = from.1.max(to.1);
            for i in 0..p.notes.size() {
                let n = &p.notes[i];
                if !self.edits(n) {
                    continue;
                }
                let row_y = self.key_to_y(n.key) + self.row_height / 2;
                if row_y < top - self.row_height / 2 || row_y > bottom + self.row_height / 2 {
                    continue;
                }
                let y = row_y.clamp(top, bottom);
                let x = if from.1 == to.1 {
                    from.0 as f64
                } else {
                    from.0 as f64 + (y - from.1) as f64 * (to.0 - from.0) as f64 / (to.1 - from.1) as f64
                };
                let tick = self.snap(song, self.x_to_tick(x.round() as i32) + if snap_on { self.grid_ticks(song) as f64 / 2.0 } else { 0.0 }, snap_on);
                if tick > n.start && tick < n.start + n.length {
                    cuts.push((i, tick));
                }
            }
        }
        if cuts.is_empty() {
            return;
        }
        self.set_selection(Vec::new());
        self.edit_notes(song, |p| {
            for (index, tick) in cuts {
                crate::noteops::split(p, index, tick);
            }
        });
        self.sort_notes(song);
    }

    pub fn delete_selection(&mut self, song: &mut Song) {
        if self.selection.is_empty() {
            return;
        }
        let doomed = std::mem::take(&mut self.selection);
        self.edit_notes(song, |p| crate::noteops::remove(p, doomed));
    }

    pub fn copy_selection(&mut self, song: &Song) {
        let target = self.selection_or_all(song);
        self.clipboard = crate::noteops::copy(song.active_pattern(), &target);
    }

    pub fn visible_ghost_notes(&self, song: &Song) -> Vec<Note> {
        let mut out = Vec::new();
        if !self.show_ghosts || self.all_channels {
            return out;
        }
        for n in song.active_pattern().notes.iter() {
            if !self.edits(n) && self.ghost_shown(n.channel) {
                out.push(n.clone());
            }
        }
        out.sort_by_key(|n| n.start);
        out
    }

    pub fn copy_ghost_notes(&mut self, song: &Song) {
        let ghosts = self.visible_ghost_notes(song);
        if !ghosts.is_empty() {
            self.clipboard = ghosts;
        }
    }

    /// Where Ctrl+V puts the clipboard: FL's Pattern-layout rule (core/PastePlace.h).
    pub fn paste_offset(&self, song: &Song) -> i64 {
        if self.clipboard.is_empty() {
            return 0;
        }
        let first = self.clipboard.iter().map(|n| n.start).min().unwrap_or(0);
        let bars = crate::pasteplace::UniformBars { length: song.bar_ticks().max(1) };
        let place = crate::pasteplace::Where {
            first,
            view_from: self.scroll_ticks.max(0.0) as i64,
            view_to: self.x_to_tick(self.grid_area().x + self.grid_area().w) as i64,
            selection: self.time_from,
            ruler_mark: self.ruler_mark,
            position: -1,
            grid: self.grid_ticks(song),
        };
        crate::pasteplace::start(crate::pasteplace::Rule::FlView, &place, |t| bars.at(t)) - first
    }

    pub fn paste(&mut self, song: &mut Song) {
        if self.clipboard.is_empty() {
            return;
        }
        let offset = self.paste_offset(song);
        let clipboard = self.clipboard.clone();
        let channel = if self.all_channels { -1 } else { self.channel };
        let mut added = Vec::new();
        self.edit_notes(song, |p| {
            added = crate::noteops::paste(p, &clipboard, offset, channel);
            crate::noteops::regroup(p, &added);
        });
        self.set_selection(added);
        self.sort_notes(song);
    }

    pub fn duplicate_selection(&mut self, song: &mut Song) {
        let source = self.selection_or_all(song);
        if source.is_empty() {
            return;
        }
        let meter = song.meter();
        let mut added = Vec::new();
        self.edit_notes(song, |p| {
            added = crate::noteops::duplicate_bars(p, &source, meter);
            crate::noteops::regroup(p, &added);
        });
        self.set_selection(added);
        self.sort_notes(song);
    }

    pub fn quantize_operation(&mut self, song: &mut Song, kind: i32) {
        let grid = self.grid_ticks(song);
        let target = self.selection_or_all(song);
        if target.is_empty() {
            return;
        }
        let had_selection = !self.selection.is_empty();
        let mut result = Vec::new();
        self.edit_notes(song, |p| {
            match kind {
                1 => crate::noteops::quantize_full(p, &target, grid),
                2 => {
                    // 50 % toward the grid (TransportEdit::quantizeTick)
                    for &i in &target {
                        if let Some(n) = p.notes.edit().get_mut(i) {
                            let snapped = (n.start + grid / 2) / grid * grid;
                            let moved = n.start + (((snapped - n.start) as f64) * 0.5).round() as i64;
                            n.start = moved.max(0);
                        }
                    }
                }
                _ => crate::noteops::quantize(p, &target, grid),
            }
            result = target.clone();
        });
        self.set_selection(if had_selection { result } else { Vec::new() });
        self.sort_notes(song);
    }

    pub fn nudge(&mut self, song: &mut Song, ticks: i64, keys: i32) {
        if self.selection.is_empty() {
            return;
        }
        let selection = self.selection.clone();
        if self.folded() && keys != 0 && keys.abs() < 12 {
            let rows = self.rows.clone();
            self.edit_notes(song, |p| {
                crate::noteops::move_notes(p, &selection, ticks, 0);
                for &i in &selection {
                    let k = p.notes.edit()[i].key;
                    p.notes.edit()[i].key = rows.step(k, keys);
                }
            });
        } else {
            let scale = self.snap_scale().map(|(root, scale)| crate::scalesnap::Scale { root, scale, on: true });
            let mut keys = keys;
            if (keys == 1 || keys == -1) && scale.is_some() {
                let sc = scale.unwrap();
                self.edit_notes(song, |p| {
                    crate::scalesnap::move_by_steps(p, &selection, keys, sc);
                });
                keys = 0;
            }
            self.edit_notes(song, |p| {
                crate::noteops::move_notes(p, &selection, ticks, keys);
            });
        }
        self.sort_notes(song);
    }

    pub fn set_notes_muted(&mut self, song: &mut Song, mute: bool) {
        let target = self.selection_or_all(song);
        if target.is_empty() {
            return;
        }
        self.edit_notes(song, |p| {
            for i in target {
                p.notes.edit()[i].muted = mute;
            }
        });
    }

    pub fn toggle_porta(&mut self, song: &mut Song) {
        let target = self.selection_or_all(song);
        if target.is_empty() {
            return;
        }
        let porta = target.iter().any(|&i| !song.active_pattern().notes[i].porta);
        self.edit_notes(song, |p| {
            for &i in &target {
                p.notes.edit()[i].porta = porta;
            }
        });
    }

    pub fn discard_lengths(&mut self, song: &mut Song) {
        let target = self.selection_or_all(song);
        if target.is_empty() {
            return;
        }
        self.edit_notes(song, |p| {
            for i in target {
                if let Some(n) = p.notes.edit().get_mut(i) {
                    nolength::make(n);
                }
            }
        });
    }

    pub fn colour_selection(&mut self, song: &mut Song, colour: i32) {
        let target = self.selection_or_all(song);
        self.edit_notes(song, |p| {
            for i in target {
                p.notes.edit()[i].colour = colour;
            }
        });
    }

    pub fn select_by_colour(&mut self, song: &Song, colour: i32) {
        let p = song.active_pattern();
        let s: Vec<usize> = self.channel_notes(song).into_iter().filter(|&i| p.notes[i].colour == colour).collect();
        self.set_selection(s);
    }

    // --- view ---------------------------------------------------------------------------------

    pub fn set_pixels_per_tick(&mut self, p: f64) {
        self.pixels_per_tick = p.clamp(MIN_PIXELS_PER_TICK, MAX_PIXELS_PER_TICK);
    }

    pub fn set_scroll_ticks(&mut self, t: f64) {
        self.scroll_ticks = t.max(0.0);
    }

    pub fn zoom_to_ticks(&mut self, from: f64, to: f64) {
        if to - from < 1.0 {
            return;
        }
        self.set_pixels_per_tick(self.grid_area().w as f64 / (to - from));
        self.scroll_ticks = from.max(0.0);
    }

    pub fn zoom_in(&mut self, anchor_x: i32) {
        let tick = self.x_to_tick(anchor_x);
        self.set_pixels_per_tick(self.pixels_per_tick * 1.25);
        self.scroll_ticks = (tick - (anchor_x - KEYBOARD_WIDTH) as f64 / self.pixels_per_tick).max(0.0);
    }

    pub fn zoom_out(&mut self, anchor_x: i32) {
        let tick = self.x_to_tick(anchor_x);
        self.set_pixels_per_tick(self.pixels_per_tick / 1.25);
        self.scroll_ticks = (tick - (anchor_x - KEYBOARD_WIDTH) as f64 / self.pixels_per_tick).max(0.0);
    }

    /// FL opens the Piano roll with the whole pattern across the view (at least one bar), between
    /// 4 and 64 px a step.
    pub fn fit_pattern_horizontal(&mut self, song: &Song) {
        let width = self.grid_area().w as f64;
        if width <= 0.0 {
            return;
        }
        let step = lynx_core::song::meter::TICKS_PER_STEP as f64;
        let length = (song.bar_ticks() as f64).max(song.active_pattern().effective_length(song.meter()) as f64);
        self.pixels_per_tick = (width / length).clamp(4.0 / step, 64.0 / step);
    }

    pub fn centre_on_tick(&mut self, tick: f64, at: f64) {
        self.scroll_ticks = (tick - self.grid_area().w as f64 * at / self.pixels_per_tick).max(0.0);
    }

    /// FL's VZoomSelect: the small square at the right end of the time scroll bar.
    pub fn zoom_wheel_area(&self) -> Rect {
        Rect::new(self.width - ZOOM_WHEEL_SIZE, TOOLBAR_HEIGHT, ZOOM_WHEEL_SIZE, OVERVIEW_HEIGHT)
    }

    /// The middle of the notes in view, or of the view.
    pub fn zoom_anchor_key(&self, song: &Song) -> i32 {
        let grid = self.grid_area();
        let top = self.y_to_key(grid.y);
        let bottom = self.y_to_key(grid.y + grid.h - 1);
        let p = song.active_pattern();
        let keys: Vec<i32> = self
            .channel_notes(song)
            .into_iter()
            .map(|i| p.notes[i].key)
            .filter(|&k| k <= top && k >= bottom)
            .collect();
        let (mut lo, mut hi) = (128, -1);
        for k in keys {
            lo = lo.min(k);
            hi = hi.max(k);
        }
        if hi < 0 {
            (top + bottom) / 2
        } else {
            (lo + hi) / 2
        }
    }

    pub fn set_row_height_around(&mut self, height: i32, key: i32, centre_y: i32) {
        self.row_height = height.clamp(editorfeel::MIN_KEY_HEIGHT, editorfeel::MAX_KEY_HEIGHT);
        let max_scroll = (self.rows.count as i32 * self.row_height - self.grid_area().h).max(0);
        self.scroll_y = (self.row_for(key) * self.row_height + self.row_height / 2 - (centre_y - HEADER_HEIGHT)).clamp(0, max_scroll);
    }

    pub fn begin_key_zoom(&mut self, song: &Song, e: MouseEvent) {
        self.drag = Drag::KeyZoom;
        self.key_zoom_key = if self.zoom_wheel_area().contains(e.x, e.y) { self.zoom_anchor_key(song) } else { self.y_to_key(e.y) };
        self.key_zoom_start_row = self.row_height;
        self.key_zoom_centre_y = self.key_to_y(self.key_zoom_key) + self.row_height / 2;
        self.key_zoom.begin(e.y);
    }

    pub fn begin_time_zoom(&mut self, e: MouseEvent) {
        self.drag = Drag::TimeZoom;
        let width = self.grid_area().w.max(1) as f64;
        self.time_zoom.begin(width / self.pixels_per_tick, self.scroll_ticks + width * 0.5 / self.pixels_per_tick, e.x, e.y);
    }

    /// The view's whole state, for the view stack and glides.
    pub fn current_view(&self) -> View {
        View { scroll: self.scroll_ticks, pixels_per_unit: self.pixels_per_tick, scroll_y: self.scroll_y as f64 }
    }

    pub fn show_view(&mut self, v: View) {
        self.scroll_ticks = v.scroll.max(0.0);
        self.set_pixels_per_tick(v.pixels_per_unit);
        self.scroll_y = (v.scroll_y.round() as i32).max(0);
    }

    pub fn settle_view_glide(&mut self) {
        if self.view_glide.running {
            self.show_view(self.view_glide.to);
            self.view_glide.running = false;
        }
    }

    /// One glide frame; true while it still runs.
    pub fn glide_frame(&mut self, now_ms: f64) -> bool {
        if !self.view_glide.running {
            return false;
        }
        let v = self.view_glide.at(now_ms);
        let done = self.view_glide.done(now_ms);
        self.show_view(v);
        if done {
            self.view_glide.running = false;
        }
        !done
    }

    /// The pattern marker under a point of the ruler: its flag and the 60 px of name to its right.
    pub fn marker_at_x(&self, song: &Song, x: i32) -> Option<usize> {
        let markers = &song.active_pattern().markers;
        (0..markers.len()).rev().find(|&i| {
            let mx = self.tick_to_x(markers[i].tick as f64) as i32;
            x >= mx - 3 && x <= mx + 60
        })
    }

    pub fn add_marker_pair(&mut self, song: &mut Song, from: i64, to: i64, base: &str) -> i32 {
        crate::noteops::add_pattern_marker_pair(song.active_pattern_mut(), from, to, base)
    }

    pub fn add_markers_every(&mut self, song: &mut Song, bars: i32) -> i32 {
        let (from, to) = (self.time_from, self.time_to);
        let meter = song.meter();
        let p = song.active_pattern_mut();
        let end = p.effective_length(meter);
        crate::noteops::add_pattern_markers_every(p, bars, from, to, end, meter)
    }

    pub fn add_auto_marker(&mut self, song: &mut Song) -> i32 {
        let tick = self.marker_key_tick(song);
        crate::noteops::add_pattern_auto_marker(song.active_pattern_mut(), tick)
    }

    pub fn delete_markers(&mut self, song: &mut Song) -> i32 {
        let (from, to) = (self.time_from, self.time_to);
        crate::noteops::delete_pattern_markers_in(song.active_pattern_mut(), from, to)
    }

    pub fn delete_all_markers(&mut self, song: &mut Song) {
        song.active_pattern_mut().markers.clear();
    }

    /// Rename a marker (`existing` index) or add one at `tick`.
    pub fn edit_marker(&mut self, song: &mut Song, tick: i64, existing: Option<usize>, name: &str) {
        let p = song.active_pattern_mut();
        match existing {
            Some(i) if i < p.markers.len() => p.markers[i].name = name.to_string(),
            _ => {
                let mut m = lynx_core::song::Marker::default();
                m.tick = tick;
                m.name = name.to_string();
                m.denominator = 4;
                crate::noteops::add_pattern_marker(p, m);
            }
        }
    }

    pub fn delete_marker(&mut self, song: &mut Song, index: usize) {
        let p = song.active_pattern_mut();
        if index < p.markers.len() {
            p.markers.remove(index);
        }
    }

    /// Add a time signature change: at the time selection (and back at its end), else at the marker tick.
    pub fn add_signature_change(&mut self, song: &mut Song, numerator: i32, denominator: i32) {
        let has_time = self.time_from >= 0 && self.time_to > self.time_from;
        let meter = song.meter();
        let from = if has_time { self.time_from } else { self.snap(song, self.marker_key_tick(song) as f64, true) };
        let to = if has_time { self.time_to } else { -1 };
        crate::noteops::add_pattern_signature_change(song.active_pattern_mut(), from, to, numerator, denominator, meter);
    }

    /// The tick a marker added now would go to: the time selection's start, else the playhead when in view,
    /// else the bar line nearest the view's left edge.
    pub fn marker_key_tick(&self, song: &Song) -> i64 {
        if self.time_from >= 0 && self.time_to > self.time_from {
            return self.time_from;
        }
        let left = self.scroll_ticks.max(0.0);
        let right = self.x_to_tick(self.grid_area().x + self.grid_area().w);
        if self.playhead_tick >= left && self.playhead_tick <= right {
            return self.playhead_tick as i64;
        }
        let bar = song.bar_ticks();
        let at = left as i64;
        if at % bar > bar / 2 {
            (at / bar + 1) * bar
        } else {
            at / bar * bar
        }
    }

    fn seek_tick(&self, song: &Song, x: i32, alt: bool) -> i64 {
        let tick = self.x_to_tick(x);
        if alt {
            tick as i64
        } else {
            self.snap(song, tick, true)
        }
    }

    fn listen_at(&mut self, song: &Song, x: i32) {
        let p = song.active_pattern();
        let tick = self.x_to_tick(x);
        let mut best: Option<(f64, usize)> = None;
        for i in self.channel_notes(song) {
            let d = (p.notes[i].start as f64 - tick).abs();
            if best.map(|(bd, _)| d < bd).unwrap_or(true) {
                best = Some((d, i));
            }
        }
        if let Some((_, i)) = best {
            let n = &p.notes[i];
            self.preview = Some(Preview::On { key: n.key, velocity: n.velocity });
        }
    }

    pub fn step_channel(&mut self, song: &Song, direction: i32, with_notes_only: bool) {
        let count = song.channels.size() as i32;
        if count == 0 {
            return;
        }
        let p = song.active_pattern();
        for step in 1..=count {
            let c = (self.channel + direction * step).rem_euclid(count);
            if !with_notes_only || p.notes.iter().any(|n| n.channel == c) {
                self.channel = c;
                return;
            }
        }
    }

    // --- keyboard -----------------------------------------------------------------------------

    pub fn handle_key(&mut self, song: &mut Song, key: KeyPress) -> bool {
        let mods = key.mods;
        let cmd = mods.ctrl;
        let letter = key.letter();
        match key.code {
            KeyCode::Delete if !cmd => {
                self.delete_selection(song);
                return true;
            }
            KeyCode::Escape => {
                if self.selection.is_empty() && self.time_from < 0 {
                    return false;
                }
                self.set_selection(Vec::new());
                self.set_time_selection(-1, -1);
                return true;
            }
            KeyCode::Left | KeyCode::Right if cmd && mods.shift => {
                let steps = if key.code == KeyCode::Right { 1 } else { -1 };
                let target = self.selection_or_all(song);
                let grid = self.grid_ticks(song);
                let bar = song.bar_ticks();
                self.edit_notes(song, |p| crate::noteops::rotate(p, &target, grid, bar, steps));
                return true;
            }
            _ => {}
        }
        if cmd && !mods.shift && !mods.alt && letter == Some('U') {
            let target = self.selection_or_all(song);
            let had_selection = !self.selection.is_empty();
            let grid = self.grid_ticks(song);
            let mut pieces = Vec::new();
            self.edit_notes(song, |p| {
                pieces = crate::noteops::chop(p, &target, grid);
            });
            if had_selection {
                self.set_selection(pieces);
            }
            return true;
        }
        if cmd && letter == Some('G') {
            let target = self.selection_or_all(song);
            let had_selection = !self.selection.is_empty();
            self.edit_notes(song, |p| {
                crate::noteops::join(p, &target);
            });
            if had_selection {
                self.set_selection(Vec::new());
            }
            return true;
        }
        if cmd && !mods.alt && letter == Some('L') {
            let target = self.selection_or_all(song);
            self.edit_notes(song, |p| crate::noteops::legato(p, &target));
            return true;
        }
        false
    }

    /// The editing keys the key map names (issue #327).
    pub fn edit_key_action(&mut self, song: &mut Song, id: &str) -> bool {
        match id {
            "pianoRoll.selectAll" => {
                self.select_all(song);
                true
            }
            "pianoRoll.copy" => {
                self.copy_selection(song);
                true
            }
            "pianoRoll.cut" => {
                let doomed = self.selection_or_all(song);
                self.copy_selection(song);
                self.set_selection(doomed);
                self.delete_selection(song);
                true
            }
            "pianoRoll.paste" => {
                self.paste(song);
                true
            }
            "pianoRoll.duplicate" => {
                self.duplicate_selection(song);
                true
            }
            "pianoRoll.portamento" => {
                self.toggle_porta(song);
                true
            }
            "pianoRoll.deselect" => {
                self.set_selection(Vec::new());
                self.set_time_selection(-1, -1);
                self.ruler_mark = -1;
                true
            }
            "pianoRoll.muteNotes" | "pianoRoll.unmuteNotes" => {
                let mut mute = id == "pianoRoll.muteNotes";
                if mute && self.mute_key_toggles {
                    let p = song.active_pattern();
                    let target = self.selection_or_all(song);
                    mute = target.is_empty() || !target.iter().all(|&i| i < p.notes.size() && p.notes[i].muted);
                }
                self.set_notes_muted(song, mute);
                true
            }
            _ => {
                let keys = match id {
                    "pianoRoll.transposeUp" => 1,
                    "pianoRoll.transposeDown" => -1,
                    "pianoRoll.octaveUp" => 12,
                    "pianoRoll.octaveDown" => -12,
                    _ => 0,
                };
                let steps = match id {
                    "pianoRoll.shiftRight" => 1,
                    "pianoRoll.shiftLeft" => -1,
                    _ => 0,
                };
                if (keys == 0 && steps == 0) || self.selection.is_empty() {
                    return false;
                }
                let grid = self.grid_ticks(song);
                self.nudge(song, steps * grid, keys);
                true
            }
        }
    }

    /// The key map's tool / channel actions.
    pub fn run_key_action(&mut self, song: &Song, id: &str) -> bool {
        if let Some(tool) = id.strip_prefix("pianoRoll.tool.").and_then(EditTool::from_id) {
            self.tool = tool;
            return true;
        }
        match id {
            "pianoRoll.slide" => {
                self.slide = !self.slide;
                true
            }
            "pianoRoll.previousChannel" => {
                self.step_channel(song, -1, false);
                true
            }
            "pianoRoll.nextChannel" => {
                self.step_channel(song, 1, false);
                true
            }
            "pianoRoll.previousChannelWithNotes" => {
                self.step_channel(song, -1, true);
                true
            }
            "pianoRoll.nextChannelWithNotes" => {
                self.step_channel(song, 1, true);
                true
            }
            _ => false,
        }
    }

    pub fn take_preview(&mut self) -> Option<Preview> {
        self.preview.take()
    }

    // --- rendering ----------------------------------------------------------------------------

    /// Walks what is in view and reports each draw call to `out`.
    pub fn render(&self, song: &Song, out: &mut impl Render) {
        let grid = self.grid_area();
        let p = song.active_pattern();

        // rows
        for key in 0..128 {
            if !self.rows.shown(key) {
                continue;
            }
            let y = self.key_to_y(key);
            if y > grid.y + grid.h || y + self.row_height < grid.y {
                continue;
            }
            let black = pianokeys::is_black(key);
            let selected_row = self.selection.iter().any(|&i| i < p.notes.size() && p.notes[i].key == key);
            let shade = if selected_row {
                RowShade::Selected
            } else if !self.grid_highlights {
                RowShade::White
            } else if self.auto_scale {
                if self.auto_key < 0 {
                    RowShade::White
                } else if scaledetect::in_scale(self.auto_key, key) {
                    RowShade::InScale
                } else {
                    RowShade::OutOfScale
                }
            } else if self.scale_index > 0 {
                if self.in_scale(key) {
                    RowShade::InScale
                } else {
                    RowShade::OutOfScale
                }
            } else if self.black_key_rows && black {
                RowShade::Black
            } else {
                RowShade::White
            };
            out.row(key, Rect::new(grid.x, y, grid.w, self.row_height), shade);
        }

        // vertical lines
        let step = {
            let g = self.grid_ticks(song);
            if g as f64 * self.pixels_per_tick >= 6.0 {
                g
            } else {
                lynx_core::song::meter::PPQ
            }
        };
        let first = (self.scroll_ticks / step as f64).floor() as i64;
        let last = (self.x_to_tick(grid.x + grid.w) / step as f64).ceil() as i64;
        for i in first..=last {
            let tick = i * step;
            let x = self.tick_to_x(tick as f64) as i32;
            if x < grid.x || x >= grid.x + grid.w {
                continue;
            }
            let kind = if tick % song.bar_ticks() == 0 {
                GridLine::Bar
            } else if tick % lynx_core::song::meter::PPQ == 0 {
                GridLine::Beat
            } else {
                GridLine::Step
            };
            out.grid_line(x, grid.y, grid.y + grid.h, kind);
        }

        // notes and ghosts
        for i in 0..p.notes.size() {
            let n = &p.notes[i];
            if !self.rows.shown(n.key) {
                continue;
            }
            let r = self.note_rect(n);
            if !rect_intersects(r, grid) {
                continue;
            }
            if self.edits(n) {
                let state = if self.is_selected(i) {
                    NoteState::Selected
                } else if n.muted {
                    NoteState::Muted
                } else {
                    NoteState::Normal
                };
                out.note(i, n, r, state);
            } else if self.show_ghosts && self.ghost_shown(n.channel) {
                out.ghost_note(n, r);
            }
        }

        if self.time_from >= 0 && self.time_to > self.time_from {
            let x0 = self.tick_to_x(self.time_from as f64) as i32;
            let x1 = self.tick_to_x(self.time_to as f64) as i32;
            out.time_selection(Rect::new(x0, grid.y, x1 - x0, grid.h));
        }
        if let Some(b) = self.rubber_band {
            if !b.is_empty() {
                out.selection_box(b);
            }
        }

        // keyboard
        let kb = self.keyboard_area();
        for key in 0..128 {
            if !self.rows.shown(key) {
                continue;
            }
            let y = self.key_to_y(key);
            if y > kb.y + kb.h || y + self.row_height < kb.y {
                continue;
            }
            out.keyboard_key(key, Rect::new(0, y, KEYBOARD_WIDTH, self.row_height), pianokeys::is_black(key));
        }

        // velocity lane
        let lane = self.velocity_area();
        if lane.h > 8 {
            for i in self.channel_notes(song) {
                let n = &p.notes[i];
                let value = self.lane_value(n);
                let x = self.tick_to_x(n.start as f64) as i32;
                let y = lane.y + lane.h - 2 - (value * (lane.h - 8) as f32) as i32;
                out.velocity_marker(i, x, y, value);
            }
        }

        if self.playhead_tick >= 0.0 {
            out.playhead(self.tick_to_x(self.playhead_tick) as i32);
        }
        if self.ruler_mark >= 0 {
            out.ruler_mark(self.tick_to_x(self.ruler_mark as f64) as i32);
        }
    }
}

// --- free helpers -----------------------------------------------------------------------------

/// JUCE's `Rectangle<int>::contains`.
trait RectExt {
    fn contains(&self, x: i32, y: i32) -> bool;
}

impl RectExt for Rect {
    fn contains(&self, x: i32, y: i32) -> bool {
        x >= self.x && x < self.x + self.w && y >= self.y && y < self.y + self.h
    }
}

fn rect_contains(r: Rect, x: i32, y: i32) -> bool {
    r.contains(x, y)
}

fn rect_intersects(a: Rect, b: Rect) -> bool {
    a.x < b.x + b.w && b.x < a.x + a.w && a.y < b.y + b.h && b.y < a.y + a.h
}

fn intersect(a: Rect, b: Rect) -> Rect {
    let x = a.x.max(b.x);
    let y = a.y.max(b.y);
    let right = (a.x + a.w).min(b.x + b.w);
    let bottom = (a.y + a.h).min(b.y + b.h);
    Rect::new(x, y, (right - x).max(0), (bottom - y).max(0))
}

fn rect_expanded(r: Rect, dx: i32) -> Rect {
    Rect::new(r.x - dx, r.y - dx, r.w + 2 * dx, r.h + 2 * dx)
}

fn key_click_velocity(x: i32, key: i32) -> f32 {
    let right = if pianokeys::is_black(key) { KEYBOARD_WIDTH * 3 / 5 } else { KEYBOARD_WIDTH - 1 };
    (x as f64 / right.max(1) as f64).clamp(0.0, 1.0) as f32
}

fn line_value(x0: i32, v0: f32, x1: i32, v1: f32, x: i32) -> f32 {
    if x1 == x0 {
        return v1;
    }
    let t = (x - x0) as f32 / (x1 - x0) as f32;
    v0 + (v1 - v0) * t
}

fn set_lane_value(n: &mut Note, lane: LaneProperty, v: f32) {
    let v = v.clamp(0.0, 1.0);
    match lane {
        LaneProperty::Pan => n.pan = if (v - 0.5).abs() < 0.02 { 0.0 } else { v * 2.0 - 1.0 },
        LaneProperty::FinePitch => n.fine_pitch = (v * 240.0 - 120.0).round(),
        LaneProperty::Release => n.release = v,
        LaneProperty::ModX => n.mod_x = v,
        LaneProperty::ModY => n.mod_y = v,
        LaneProperty::Chance => n.chance = (v * 100.0).round() / 100.0,
        LaneProperty::VelocityRange => {
            n.velocity_range = if (v - 0.5).abs() < 0.02 { 0.0 } else { ((v * 2.0 - 1.0) * 127.0).round() / 127.0 }
        }
        LaneProperty::Ratchets => {
            let strikes = 1 + (v * (noterepeat::MAX_RATCHETS - 1) as f32).round() as i32;
            n.ratchets = if strikes > 1 { strikes } else { 0 };
        }
        LaneProperty::RatchetVelocity => {
            n.ratchet_velocity = if (v - 0.5).abs() < 0.02 { 0.0 } else { ((v * 2.0 - 1.0) * 100.0).round() / 100.0 }
        }
        LaneProperty::Velocity => n.velocity = v,
    }
}

fn spread_group_chance(p: &mut Pattern, edited: &[usize]) {
    for &i in edited {
        if i >= p.notes.size() {
            continue;
        }
        let from = p.notes[i].clone();
        if from.chance_group == 0 {
            continue;
        }
        for n in p.notes.edit() {
            if n.chance_group == from.chance_group {
                n.chance = from.chance;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use lynx_core::cowvector::CowVector;
    use lynx_core::song::automation::{PatternEvent, PatternEvents};
    use lynx_core::song::ChannelDef;

    fn note(start: i64, key: i32, length: i64) -> Note {
        Note { start, key, length, channel: 0, velocity: 0.8, ..Default::default() }
    }

    fn song_with(notes: Vec<Note>) -> Song {
        let mut s = Song::default();
        s.channels.push(ChannelDef::default());
        let mut p = Pattern::default();
        p.notes = CowVector::from_vec(notes);
        s.patterns.push(p);
        s.current_pattern = 0;
        s
    }

    fn roll() -> PianoRoll {
        let mut r = PianoRoll::new();
        r.set_size(900, 600);
        r.set_grid_ticks(10);
        // key 60 in view (all 128 rows are taller than the window)
        r.scroll_y = (r.row_for(60) * r.row_height - 100).max(0);
        r
    }

    fn at(r: &PianoRoll, tick: i64, key: i32) -> (i32, i32) {
        (r.tick_to_x(tick as f64) as i32, r.key_to_y(key) + r.row_height / 2)
    }

    #[test]
    fn geometry_round_trips() {
        let r = roll();
        assert_eq!(r.tick_to_x(960.0), 72.0 + 96.0);
        assert_eq!(r.x_to_tick(168), 960.0);
        // all 128 keys: key 127 is row 0, key 0 is row 127
        assert_eq!(r.row_for(127), 0);
        assert_eq!(r.row_for(0), 127);
        let y = r.key_to_y(60);
        assert_eq!(r.y_to_key(y), 60);
        assert_eq!(r.y_to_key(y + r.row_height - 1), 60);
    }

    #[test]
    fn hit_testing_finds_body_and_edges() {
        let s = song_with(vec![note(0, 60, 100)]);
        let r = roll();
        let (x, y) = at(&r, 0, 60);
        // the note spans x 72..81 (9 px): a quarter of it, at most 6 px, is an edge
        assert_eq!(r.note_at(&s, x + 2, y), (Some(0), false, false));
        assert_eq!(r.note_at(&s, x + 8, y), (Some(0), true, false));
        assert_eq!(r.note_at(&s, x + 30, y), (None, false, false));
        // another key's row misses it
        assert_eq!(r.note_at(&s, x + 2, r.key_to_y(61) + 2).0, None);
    }

    #[test]
    fn selection_is_channel_scoped() {
        let s = song_with(vec![
            note(0, 60, 10),
            Note { channel: 1, ..note(0, 64, 10) },
            note(0, 62, 10),
        ]);
        let mut r = roll();
        r.select_all(&s);
        assert_eq!(r.selection, vec![0, 2]);
        r.set_selection(vec![2, 0, 2]);
        assert_eq!(r.selection, vec![0, 2]);
        assert!(r.is_selected(0) && !r.is_selected(1));
        r.all_channels = true;
        r.select_all(&s);
        assert_eq!(r.selection, vec![0, 1, 2]);
    }

    #[test]
    fn drag_moves_a_note() {
        let mut s = song_with(vec![note(0, 60, 100)]);
        let mut r = roll();
        let (x, y) = at(&r, 0, 60);
        r.mouse_down(&mut s, MouseEvent::new(x + 2, y, Mods::left()));
        r.mouse_drag(&mut s, MouseEvent::new(x + 2 + 20, y, Mods::left()));
        r.mouse_up(&mut s, MouseEvent::new(x + 2 + 20, y, Mods::plain()));
        // 20 px at 0.1 px/tick = 200 ticks, snapped down to 200
        assert_eq!(s.active_pattern().notes[0].start, 200);
        assert_eq!(s.active_pattern().notes[0].length, 100);
    }

    #[test]
    fn drag_resizes_from_the_right_edge() {
        let mut s = song_with(vec![note(0, 60, 100)]);
        let mut r = roll();
        let (x, y) = at(&r, 0, 60);
        r.mouse_down(&mut s, MouseEvent::new(x + 8, y, Mods::left())); // the right edge
        r.mouse_drag(&mut s, MouseEvent::new(x + 48, y, Mods::left()));
        r.mouse_up(&mut s, MouseEvent::new(x + 48, y, Mods::plain()));
        // 480 ticks, snapped down (+ half a grid) to 480
        assert_eq!(s.active_pattern().notes[0].start, 0);
        assert_eq!(s.active_pattern().notes[0].length, 480);
    }

    #[test]
    fn select_tool_toggles_on_release() {
        let mut s = song_with(vec![note(0, 60, 100)]);
        let mut r = roll();
        r.set_tool(EditTool::Lasso);
        let (x, y) = at(&r, 0, 60);
        r.mouse_down(&mut s, MouseEvent::new(x + 2, y, Mods::left().with_shift(true)));
        r.mouse_up(&mut s, MouseEvent::new(x + 2, y, Mods::plain()));
        assert_eq!(r.selection, vec![0]);
        // again: Shift+click takes it out
        r.mouse_down(&mut s, MouseEvent::new(x + 2, y, Mods::left().with_shift(true)));
        r.mouse_up(&mut s, MouseEvent::new(x + 2, y, Mods::plain()));
        assert!(r.selection.is_empty());
    }

    #[test]
    fn brush_paints_a_run() {
        let mut s = song_with(vec![]);
        let mut r = roll();
        r.set_tool(EditTool::Brush);
        r.last_length = 20;
        let (x, y) = at(&r, 0, 64);
        r.mouse_down(&mut s, MouseEvent::new(x, y, Mods::left()));
        r.mouse_drag(&mut s, MouseEvent::new(x + 60, y, Mods::left()));
        r.mouse_up(&mut s, MouseEvent::new(x + 60, y, Mods::plain()));
        let starts: Vec<i64> = s.active_pattern().notes.iter().map(|n| n.start).collect();
        assert!(starts.contains(&0) && starts.contains(&20) && starts.contains(&40));
    }

    #[test]
    fn velocity_lane_sets_the_value() {
        let mut s = song_with(vec![note(0, 60, 100)]);
        let mut r = roll();
        let lane = r.velocity_area();
        let x = r.tick_to_x(0.0) as i32;
        let y = lane.y + lane.h / 2;
        r.mouse_down(&mut s, MouseEvent::new(x, y, Mods::left()));
        r.mouse_up(&mut s, MouseEvent::new(x, y, Mods::plain()));
        let v = s.active_pattern().notes[0].velocity;
        assert!(v > 0.3 && v < 0.7, "velocity {v}");
    }

    #[test]
    fn keyboard_chop_and_delete() {
        let mut s = song_with(vec![note(0, 60, 100)]);
        let mut r = roll();
        r.set_grid_ticks(40);
        r.select_all(&s);
        assert!(r.handle_key(&mut s, KeyPress::new(KeyCode::Char('U'), Mods { ctrl: true, ..Mods::default() })));
        assert_eq!(s.active_pattern().notes.size(), 3);
        assert!(r.handle_key(&mut s, KeyPress::new(KeyCode::Delete, Mods::default())));
        assert_eq!(s.active_pattern().notes.size(), 0);
    }

    #[test]
    fn paste_places_at_the_ruler_mark() {
        let mut s = song_with(vec![note(1000, 60, 100)]);
        let mut r = roll();
        r.set_selection(vec![0]);
        r.copy_selection(&s);
        r.ruler_mark = 2000;
        r.scroll_ticks = 0.0;
        r.paste(&mut s);
        assert_eq!(s.active_pattern().notes.size(), 2);
        assert_eq!(s.active_pattern().notes[1].start, 2000);
    }

    #[test]
    fn scale_snap_drag_moves_by_scale_steps() {
        let mut s = song_with(vec![note(0, 60, 100)]);
        let mut r = roll();
        r.set_scale(0, keys::scale_named("Major"));
        r.scale_snap = true;
        let (x, y) = at(&r, 0, 60);
        r.mouse_down(&mut s, MouseEvent::new(x + 2, y, Mods::left()));
        let y2 = r.key_to_y(62) + r.row_height / 2;
        r.mouse_drag(&mut s, MouseEvent::new(x + 2, y2, Mods::left()));
        r.mouse_up(&mut s, MouseEvent::new(x + 2, y2, Mods::plain()));
        assert_eq!(s.active_pattern().notes[0].key, 62); // C -> D: one scale step
    }

    #[test]
    fn knife_splits_at_the_click() {
        let mut s = song_with(vec![note(0, 60, 100)]);
        let mut r = roll();
        r.set_tool(EditTool::Knife);
        let (x, y) = at(&r, 50, 60);
        r.mouse_down(&mut s, MouseEvent::new(x, y, Mods::left()));
        r.mouse_up(&mut s, MouseEvent::new(x, y, Mods::plain()));
        assert_eq!(s.active_pattern().notes.size(), 2);
        let mut lengths: Vec<i64> = s.active_pattern().notes.iter().map(|n| n.length).collect();
        lengths.sort_unstable();
        assert_eq!(lengths, vec![50, 50]);
    }

    #[test]
    fn right_click_erases_and_the_mute_tool_mutes() {
        let mut s = song_with(vec![note(0, 60, 100), note(200, 62, 100)]);
        let mut r = roll();
        let (x, y) = at(&r, 0, 60);
        r.mouse_down(&mut s, MouseEvent::new(x + 2, y, Mods::right()));
        r.mouse_up(&mut s, MouseEvent::new(x + 2, y, Mods::plain()));
        assert_eq!(s.active_pattern().notes.size(), 1);

        r.set_tool(EditTool::Mute);
        let (x, y) = at(&r, 200, 62);
        r.mouse_down(&mut s, MouseEvent::new(x + 2, y, Mods::left()));
        r.mouse_up(&mut s, MouseEvent::new(x + 2, y, Mods::plain()));
        assert!(s.active_pattern().notes[0].muted);
    }

    #[test]
    fn ghost_notes_hit_below_the_real_ones() {
        let s = song_with(vec![Note { channel: 1, ..note(0, 62, 100) }]);
        let mut r = roll();
        let (x, y) = at(&r, 0, 62);
        assert_eq!(r.ghost_at(&s, x + 2, y), None); // ghosts off
        r.show_ghosts = true;
        assert_eq!(r.ghost_at(&s, x + 2, y), Some(0));
        assert_eq!(r.note_at(&s, x + 2, y).0, None); // it is not this channel's note
    }

    #[derive(Default)]
    struct Recorder {
        rows: Vec<(i32, RowShade)>,
        notes: Vec<(usize, NoteState)>,
        ghosts: usize,
        keys: usize,
        markers: usize,
    }

    impl Render for Recorder {
        fn row(&mut self, key: i32, _rect: Rect, shade: RowShade) {
            self.rows.push((key, shade));
        }
        fn grid_line(&mut self, _x: i32, _top: i32, _bottom: i32, _kind: GridLine) {}
        fn note(&mut self, index: usize, _note: &Note, _rect: Rect, state: NoteState) {
            self.notes.push((index, state));
        }
        fn ghost_note(&mut self, _note: &Note, _rect: Rect) {
            self.ghosts += 1;
        }
        fn time_selection(&mut self, _rect: Rect) {}
        fn selection_box(&mut self, _rect: Rect) {}
        fn keyboard_key(&mut self, _key: i32, _rect: Rect, _black: bool) {
            self.keys += 1;
        }
        fn velocity_marker(&mut self, _index: usize, _x: i32, _y: i32, _value: f32) {}
        fn playhead(&mut self, _x: i32) {}
        fn ruler_mark(&mut self, _x: i32) {
            self.markers += 1;
        }
    }

    #[test]
    fn render_walks_the_model() {
        let s = song_with(vec![note(0, 60, 100), Note { channel: 1, ..note(0, 62, 100) }]);
        let mut r = roll();
        r.set_selection(vec![0]);
        r.show_ghosts = true;
        r.ruler_mark = 0;
        let mut rec = Recorder::default();
        r.render(&s, &mut rec);
        assert!(rec.notes.contains(&(0, NoteState::Selected)));
        assert_eq!(rec.ghosts, 1);
        assert_eq!(rec.markers, 1);
        assert!(rec.keys > 0 && !rec.rows.is_empty());
    }

    // tests/Pr190jvTests.inc: pr190jv_auto_scale_in_the_piano_roll
    #[test]
    fn auto_scale_updates_and_highlights_rows() {
        let s = song_with(vec![
            note(0, 57, 24),
            note(0, 60, 24),
            note(0, 64, 24),
            Note { channel: 1, ..note(0, 62, 24) },
            Note { channel: 1, ..note(24, 66, 24) },
            Note { channel: 1, ..note(48, 69, 24) },
        ]);

        let mut r = roll();
        r.set_auto_scale(true);
        assert!(!r.has_scale());
        assert_eq!(r.scale_tonic(), -1);
        assert!(r.chord_helper_scale().is_none());

        // Channel 0 -> A minor (21)
        assert_eq!(r.update_auto_key(&s), 21);
        assert!(r.in_scale(68)); // G# in A harmonic minor
        assert!(!r.in_scale(67)); // G out
        assert_eq!(
            r.scale_degrees_at(&s, 0),
            keyregions::Degrees {
                root: 9,
                steps: vec![0, 2, 3, 5, 7, 8, 10],
            }
        );

        let mut rec = Recorder::default();
        r.render(&s, &mut rec);
        assert!(rec.rows.contains(&(60, RowShade::InScale))); // C in A minor
        assert!(rec.rows.contains(&(61, RowShade::OutOfScale))); // C# out

        // Switching channel to 1 -> D major (2)
        r.channel = 1;
        assert_eq!(r.update_auto_key(&s), 2);
        assert_eq!(
            r.scale_degrees_at(&s, 0),
            keyregions::Degrees {
                root: 2,
                steps: vec![0, 2, 4, 5, 7, 9, 11],
            }
        );

        // Selecting < 3 notes on channel 1 -> NONE, all rows White
        r.set_selection(vec![3, 4]);
        assert_eq!(r.update_auto_key(&s), scaledetect::NONE);
        let mut rec2 = Recorder::default();
        r.render(&s, &mut rec2);
        assert!(rec2
            .rows
            .iter()
            .filter(|&&(k, _)| k != 62 && k != 66)
            .all(|&(_, shade)| shade == RowShade::White));

        // Explicit scale clears auto_scale
        r.set_scale(2, 1);
        assert!(!r.auto_scale);
        assert!(r.has_scale());
        assert_eq!(r.scale_tonic(), 2);
        assert!(r.chord_helper_scale().is_some());
    }

    #[test]
    fn keyboard_key_style_option_controls_hit_testing() {
        // C++ PianoRollComponent::keyboardKeyAt uses keyStyle (round 190oo default: FL).
        let mut r = PianoRoll::new();
        r.row_height = 14;
        r.scroll_y = 0;
        // Row key C#5 = 61. On Piano/FL white keys meet behind the black key.
        let y_top = r.key_to_y(61);
        let y_bottom = y_top + r.row_height - 1;
        assert_eq!(r.key_style, pianokeys::default_style());
        // Right of a black key, above middle -> white key above (D5 = 62).
        assert_eq!(r.keyboard_key_at(BLACK_KEY_WIDTH, y_top), 62);
        // Right of a black key, below middle -> white key below (C5 = 60).
        assert_eq!(r.keyboard_key_at(BLACK_KEY_WIDTH + 10, y_bottom), 60);
        // On the black key itself -> black key.
        assert_eq!(r.keyboard_key_at(0, y_top), 61);

        r.set_key_style(pianokeys::Style::Flat);
        assert_eq!(r.keyboard_key_at(BLACK_KEY_WIDTH, y_top), 61);
        assert_eq!(r.keyboard_key_at(BLACK_KEY_WIDTH + 10, y_bottom), 61);

        // Piano style behaves like FL for hit-testing (both meet behind black keys).
        r.set_key_style(pianokeys::Style::Piano);
        assert_eq!(r.keyboard_key_at(BLACK_KEY_WIDTH, y_top), 62);
        assert_eq!(r.keyboard_key_at(BLACK_KEY_WIDTH + 10, y_bottom), 60);

        // Folded rows: no behind-the-black-key remap (C++: folded() -> row key).
        r.set_key_style(pianokeys::Style::Fl);
        r.set_fold_to_scale(true);
        r.set_scale(0, 1); // C major, C# not shown
        let y_c = r.key_to_y(60);
        assert_eq!(r.keyboard_key_at(BLACK_KEY_WIDTH, y_c), 60);
    }

    // src/ui/PianoRollComponent.cpp scrollToNotes(): fitPattern spans at least one bar, 4..64 px a step.
    #[test]
    fn fit_pattern_puts_the_whole_pattern_in_view() {
        let step = lynx_core::song::meter::TICKS_PER_STEP as f64;
        let mut r = PianoRoll::new();
        r.set_size(900, 600);
        let mut s = Song::default();
        let bar = s.bar_ticks();
        r.fit_pattern_horizontal(&s);
        let width = r.grid_area().w as f64;
        assert_eq!(r.pixels_per_tick, (width / bar as f64).clamp(4.0 / step, 64.0 / step));

        // a long pattern: the minimum
        s.active_pattern_mut().length_ticks = 100 * bar;
        r.fit_pattern_horizontal(&s);
        assert_eq!(r.pixels_per_tick, 4.0 / step);

        // a wide view: the maximum
        r.set_size(20000, 600);
        s.active_pattern_mut().length_ticks = 0;
        r.fit_pattern_horizontal(&s);
        assert_eq!(r.pixels_per_tick, 64.0 / step);

        // no grid width: nothing changes
        r.set_size(KEYBOARD_WIDTH + SCROLLBAR_SIZE, 600);
        r.pixels_per_tick = 0.123;
        r.fit_pattern_horizontal(&s);
        assert_eq!(r.pixels_per_tick, 0.123);
    }

    // src/ui/PianoRollComponent.cpp rebuildLaneBox(): the pattern's event lanes with events, the
    // shown one, the stacked lanes' targets, each once, in that order.
    #[test]
    fn event_lane_targets_follow_the_cpp_rebuild_order() {
        let a = AutomationTarget { kind: AutomationTargetKind::Tempo, ..Default::default() };
        let b = AutomationTarget { kind: AutomationTargetKind::Crossfader, ..Default::default() };
        let c = AutomationTarget { kind: AutomationTargetKind::MixerVolume, index: 2, ..Default::default() };
        let shown = AutomationTarget { kind: AutomationTargetKind::ModulatorMacro, index: 1, ..Default::default() };
        let stacked = AutomationTarget { kind: AutomationTargetKind::VcaLevel, index: 3, ..Default::default() };
        let event = vec![PatternEvent { tick: 0, value: 0.5 }];
        let mut p = Pattern::default();
        p.events.push(PatternEvents { target: a, events: event.clone() });
        p.events.push(PatternEvents { target: b, events: Vec::new() }); // no events: not listed
        p.events.push(PatternEvents { target: AutomationTarget::default(), events: event.clone() }); // kind none
        p.events.push(PatternEvents { target: c, events: event });
        assert_eq!(event_lane_targets(&p, None, &[]), vec![a, c]);
        assert_eq!(event_lane_targets(&p, Some(a), &[]), vec![a, c]);
        assert_eq!(event_lane_targets(&p, Some(shown), &[]), vec![a, c, shown]);
        assert_eq!(event_lane_targets(&p, Some(shown), &[stacked, shown, a]), vec![a, c, shown, stacked]);
    }

    // src/ui/PianoRollComponent.cpp eventLaneTarget() / stackedLaneId().
    #[test]
    fn event_lane_ids_map_like_the_cpp() {
        let a = AutomationTarget { kind: AutomationTargetKind::Tempo, ..Default::default() };
        let b = AutomationTarget { kind: AutomationTargetKind::Crossfader, ..Default::default() };
        let targets = [a, b];
        assert_eq!(event_lane_target(EVENT_LANE_ID_BASE, &targets), Some(a));
        assert_eq!(event_lane_target(EVENT_LANE_ID_BASE + 1, &targets), Some(b));
        for id in [EVENT_LANE_ID_BASE - 1, EVENT_LANE_ID_BASE + 2, i32::MIN, i32::MAX] {
            assert_eq!(event_lane_target(id, &targets), None, "id {id}");
        }
        // a stacked lane: an event target maps to its index, an unlisted one to Velocity
        assert_eq!(stacked_lane_id(LANE_VELOCITY, Some(b), &targets), EVENT_LANE_ID_BASE + 1);
        assert_eq!(stacked_lane_id(LANE_VELOCITY, Some(a), &[]), LANE_VELOCITY);
        // a note property is clamped to the ones a stacked lane can hold
        assert_eq!(stacked_lane_id(LANE_MOD_Y, None, &[]), LANE_MOD_Y);
        assert_eq!(stacked_lane_id(0, None, &[]), LANE_VELOCITY);
        assert_eq!(stacked_lane_id(99, None, &[]), LANE_VELOCITY_RANGE);
    }

    // src/ui/PianoRollComponent.cpp laneIsBipolar() / laneIsChance().
    #[test]
    fn lane_kind_checks_match_the_cpp() {
        for id in [LANE_PAN, LANE_FINE_PITCH, LANE_VELOCITY_RANGE, LANE_RATCHET_VELOCITY, LANE_MPE_PITCH, EVENT_LANE_ID_BASE] {
            assert!(lane_is_bipolar(id), "lane {id}");
        }
        for id in [LANE_VELOCITY, LANE_RELEASE, LANE_MOD_X, LANE_MOD_Y, LANE_CHANCE, LANE_LAST, EVENT_LANE_ID_BASE - 1] {
            assert!(!lane_is_bipolar(id), "lane {id}");
        }
        assert!(lane_is_chance(LANE_CHANCE));
        assert!(!lane_is_chance(LANE_VELOCITY) && !lane_is_chance(EVENT_LANE_ID_BASE));
    }

    // src/ui/PianoRollComponent.cpp drawEvents(): one event per grid step, the y value, erase removes
    // the range and the lane left empty.
    #[test]
    fn event_lane_draw_fills_and_erases_one_event_per_grid_step() {
        let mut r = PianoRoll::new();
        r.set_size(900, 600);
        r.velocity_height = 100;
        r.event_pane_bar = 0;
        r.live_footer = 0;
        let mut s = Song::default();
        s.patterns.clear();
        s.patterns.push(Pattern::default());
        s.current_pattern = 0;
        let target = AutomationTarget { kind: AutomationTargetKind::Tempo, ..Default::default() };
        let lane = r.velocity_area();
        let y = lane.y + lane.h / 2;
        let value = (((lane.y + lane.h - 2 - y) as f32) / ((lane.h - 8).max(1) as f32)).clamp(0.0, 1.0);
        let step = r.grid_ticks(&s).max(1);
        let x0 = r.tick_to_x((4 * step) as f64) as i32;
        let x1 = r.tick_to_x((6 * step) as f64) as i32;
        let t0 = ((r.x_to_tick(x0) / step as f64).floor() as i64 * step).max(0);
        let t1 = (t0 + step).max((r.x_to_tick(x1) / step as f64).floor() as i64 * step + step);

        r.draw_events(&mut s, &target, x0, x1, y, false);
        let l = eventedit::find_lane(&s.patterns[0], &target).expect("the lane is created");
        let want: Vec<i64> = (t0..t1).step_by(step as usize).collect();
        assert_eq!(l.events.iter().map(|e| e.tick).collect::<Vec<_>>(), want);
        assert!(l.events.iter().all(|e| (e.value - value).abs() < 1e-6));

        // an event outside the erased range stays
        eventedit::set_event(eventedit::lane_for(&mut s.patterns[0], &target), t0 - step, 0.25);
        r.draw_events(&mut s, &target, x0, x1, y, true);
        let l = eventedit::find_lane(&s.patterns[0], &target).expect("one event is left");
        assert_eq!(l.events, vec![PatternEvent { tick: t0 - step, value: 0.25 }]);

        // erasing the rest drops the empty lane
        r.draw_events(&mut s, &target, x0, x1, y, true);
        assert!(eventedit::find_lane(&s.patterns[0], &target).is_some());
        r.draw_events(&mut s, &target, r.tick_to_x((t0 - step) as f64) as i32, x1, y, true);
        assert!(eventedit::find_lane(&s.patterns[0], &target).is_none());
    }

    // src/ui/PianoRollComponent.cpp insertControllerValue(): the target's value at the time
    // selection's start, or at the pattern's start.
    #[test]
    fn insert_controller_value_uses_the_time_selection_or_the_pattern_start() {
        let mut r = PianoRoll::new();
        let mut s = Song::default();
        s.patterns.clear();
        s.patterns.push(Pattern::default());
        s.current_pattern = 0;
        let target = AutomationTarget { kind: AutomationTargetKind::Tempo, ..Default::default() };
        assert!(s.set_target_value(&target, 0.5));
        let value = s.target_value(&target);

        r.set_time_selection(-1, -1);
        r.insert_controller_value(&mut s, &target);
        assert_eq!(eventedit::find_lane(&s.patterns[0], &target).unwrap().events, vec![PatternEvent { tick: 0, value }]);

        r.set_time_selection(10, 20);
        r.insert_controller_value(&mut s, &target);
        assert_eq!(
            eventedit::find_lane(&s.patterns[0], &target).unwrap().events,
            vec![PatternEvent { tick: 0, value }, PatternEvent { tick: 10, value }]
        );
    }
}
