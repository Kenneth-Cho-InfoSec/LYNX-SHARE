//! The pure helpers of `src/ui/PianoRollComponent.cpp`: FL-style key names, black keys, the chord
//! picker's interval table, the chord name of a detected set of keys and the file-extension checks,
//! plus the layout constants, the tick/key view geometry and zoom laws, the scale-box id decoding
//! and the bottom lane's per-note values (`laneValue` / `setLaneValue` / `laneValueText` /
//! `conditionText`). The component, its painting and the engine-facing edits stay in the host.

use lynx_core::song::meter::TICKS_PER_STEP;
use lynx_core::song::note::Note;
use lynx_core::song::{noteconditions, noterepeat};
use lynx_core::{notenames, pianokeys};

use crate::chord_readout;
use crate::editor_feel::viewstack::View as FeelView;

/// FL-style name of a key (key 60 = C5), in the user's note-name setting.
pub fn key_name(key: i32) -> String {
    notenames::key_name(key)
}

/// Whether a key is a black one.
pub fn is_black_key(key: i32) -> bool {
    pianokeys::is_black(key)
}

/// The chord picker's entries: English name (the UI translates it) and semitone intervals.
pub const CHORD_INTERVALS: &[(&str, &[i32])] = &[
    ("Note", &[0]),
    ("Major", &[0, 4, 7]),
    ("Minor", &[0, 3, 7]),
    ("Dim", &[0, 3, 6]),
    ("Aug", &[0, 4, 8]),
    ("Sus2", &[0, 2, 7]),
    ("Sus4", &[0, 5, 7]),
    ("7", &[0, 4, 7, 10]),
    ("Maj7", &[0, 4, 7, 11]),
    ("m7", &[0, 3, 7, 10]),
    ("m9", &[0, 3, 7, 10, 14]),
    ("Octave", &[0, 12]),
];

pub fn chord_intervals(name: &str) -> Option<&'static [i32]> {
    CHORD_INTERVALS.iter().find(|(n, _)| *n == name).map(|(_, i)| *i)
}

/// FL's name for a detected set of keys, in the user's note names (`chordName`): the chord panel's
/// `nameKeys` with ♯ / ♭. Empty when there are fewer than two or more than ten keys.
pub fn chord_name(keys: &[i32]) -> String {
    if !(chord_readout::MIN_KEYS..=chord_readout::MAX_KEYS).contains(&keys.len()) {
        return String::new();
    }
    let notes: [String; 12] = std::array::from_fn(|pc| {
        let name = notenames::pitch_name_current(pc as i32);
        if let Some(stem) = name.strip_suffix('#') {
            format!("{stem}♯")
        } else if name.len() > 1 && name.ends_with('b') {
            format!("{}♭", &name[..name.len() - 1])
        } else {
            name
        }
    });
    let options = chord_readout::NameOptions { notes: Some(notes), ..Default::default() };
    chord_readout::name_keys(keys, &options).text
}

/// JUCE's `File::hasFileExtension` for a file name: one of the `;`-separated extensions, case kept
/// out of the comparison.
pub fn has_file_extension(name: &str, extensions: &str) -> bool {
    let Some((_, ext)) = name.rsplit_once('.') else {
        return false;
    };
    extensions.split(';').any(|e| e.eq_ignore_ascii_case(ext))
}

pub fn is_score_file(name: &str) -> bool {
    has_file_extension(name, "fsc")
}

pub fn is_midi_file(name: &str) -> bool {
    has_file_extension(name, "mid;midi")
}

// --- layout constants (`PianoRollComponent.h`) -------------------------------------------------

/// The keyboard strip on the left (`keyboardWidth`).
pub const KEYBOARD_WIDTH: i32 = 72;
/// FL's black keys: 64 % of the keyboard (`keyboardWidth * 16 / 25`, integer division as in C++).
pub const BLACK_KEY_WIDTH: i32 = KEYBOARD_WIDTH * 16 / 25;
/// The panel title row (`toolbarHeight`).
pub const TOOLBAR_HEIGHT: i32 = 32;
/// The overview strip under the toolbar (`overviewHeight`).
pub const OVERVIEW_HEIGHT: i32 = 16;
/// The overview strip's last 2 px are a band of its own before the ruler (`overviewGap`).
pub const OVERVIEW_GAP: i32 = 2;
/// The ruler / timeline band (`timelineHeight`).
pub const TIMELINE_HEIGHT: i32 = 22;
/// `rulerTop = toolbarHeight + overviewHeight`.
pub const RULER_TOP: i32 = TOOLBAR_HEIGHT + OVERVIEW_HEIGHT;
/// `headerHeight = rulerTop + timelineHeight`: the grid starts below this.
pub const HEADER_HEIGHT: i32 = RULER_TOP + TIMELINE_HEIGHT;
/// The velocity lane's height floating (`defaultVelocityHeight`).
pub const DEFAULT_VELOCITY_HEIGHT: i32 = 72;
/// The velocity lane's height docked in the Clip-launch detail view (`compactVelocityHeight`).
pub const COMPACT_VELOCITY_HEIGHT: i32 = 30;
/// FL's 18 px rows by default (`undockedRowHeight` / `rowHeight`).
pub const DEFAULT_ROW_HEIGHT: i32 = 18;
/// `scrollBarSize`.
pub const SCROLL_BAR_SIZE: i32 = 12;
/// Live's velocity-controls footer bar in the docked view (`liveFooterBar`).
pub const LIVE_FOOTER_BAR: i32 = 18;
/// The toolbar's chord stamp box when the full box (100 px) doesn't fit (`pianoroll::compactChordBoxWidth`).
pub const COMPACT_CHORD_BOX_WIDTH: i32 = 46;
/// `Song.h`'s `maxPixelsPerTick`.
pub const MAX_PIXELS_PER_TICK: f64 = 8.0;
/// `gesture::minKeyHeight` / `maxKeyHeight` (vertical-zoom limits, `core/EditorGestures.h`).
pub const MIN_KEY_HEIGHT: i32 = 6;
pub const MAX_KEY_HEIGHT: i32 = 116;

/// The pixels-per-tick limits every zoom law goes through: `jlimit (2.0 / ticksPerStep, maxPixelsPerTick, v)`.
pub fn limit_pixels_per_tick(v: f64) -> f64 {
    v.clamp(2.0 / TICKS_PER_STEP as f64, MAX_PIXELS_PER_TICK)
}

// --- the scale boxes' ids (`scaleIndex` / `scaleRoot` / `refreshScaleBoxes`) --------------------

/// Between "No scale" (1) and the scales (`s * 100 + root + 1`) in the combined scale box.
pub const AUTO_SCALE_ID: i32 = 2;
/// `scaleIndex`: the chosen scale's index, 0 for none / Automatic.
pub fn scale_index_from_box_id(id: i32) -> i32 {
    if id <= 1 || id == AUTO_SCALE_ID { 0 } else { id / 100 }
}
/// `scaleRoot`: the chosen scale's root pitch class, 0 for none / Automatic.
pub fn scale_root_from_box_id(id: i32) -> i32 {
    if id <= 1 || id == AUTO_SCALE_ID { 0 } else { id % 100 - 1 }
}
/// The combined scale box's id for a choice (`s * 100 + root + 1`; 1 = none, 2 = Automatic).
pub fn scale_box_id(scale: i32, root: i32, automatic: bool) -> i32 {
    if automatic {
        AUTO_SCALE_ID
    } else if scale > 0 {
        scale * 100 + root + 1
    } else {
        1
    }
}
/// The split name box's id for a scale (`s * 100`; 1 = none, 2 = Automatic; the root is its own box).
pub fn scale_name_box_id(scale: i32, automatic: bool) -> i32 {
    if automatic {
        AUTO_SCALE_ID
    } else if scale > 0 {
        scale * 100
    } else {
        1
    }
}

// --- the view geometry (`tickToX` / `xToTick` / `keyToY` / `rowFor` / `yToKey` and the zooms) --

/// The key `KeyRows::step (key, rows)` returns for a folded key or a row already shown, over plain
/// row tables (the `KeyRows` type itself lives with the note tools; the component only reads it).
/// `rows == 0` is all `rowFor` asks for: the nearest shown key at or above a folded one.
fn stepped_key(key: i32, rows: i32, row_of_key: &[i32; 128], key_of_row: &[i32; 128], count: i32) -> i32 {
    let key = key.clamp(0, 127);
    if count <= 0 {
        return key;
    }
    let mut row = row_of_key[key as usize];
    let mut rows = rows;
    if row < 0 {
        let mut above = key;
        while above < 127 && row_of_key[above as usize] < 0 {
            above += 1;
        }
        row = if row_of_key[above as usize] >= 0 { row_of_key[above as usize] } else { -1 };
        if rows > 0 {
            rows -= 1;
        } else if rows == 0 {
            row = row.max(0);
        }
    }
    key_of_row[(row - rows).clamp(0, count - 1) as usize]
}

/// The piano roll's view: horizontal scroll/zoom, vertical scroll and the key-row height.
/// Defaults as the members start: 24 px per step, 18 px rows, scrolled to roughly C6..C3
/// (`scrollY = (127 - 84) * rowHeight`).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct PianoView {
    pub scroll_ticks: f64,
    pub pixels_per_tick: f64,
    pub scroll_y: i32,
    pub row_height: i32,
}

impl Default for PianoView {
    fn default() -> Self {
        Self {
            scroll_ticks: 0.0,
            pixels_per_tick: 24.0 / TICKS_PER_STEP as f64,
            scroll_y: (127 - 84) * DEFAULT_ROW_HEIGHT,
            row_height: DEFAULT_ROW_HEIGHT,
        }
    }
}

impl PianoView {
    /// `tickToX`: the keyboard width, plus the ticks from the scroll position at the zoom.
    pub fn tick_to_x(&self, tick: f64) -> f64 {
        KEYBOARD_WIDTH as f64 + (tick - self.scroll_ticks) * self.pixels_per_tick
    }

    /// `xToTick` (integer `x`, as the C++ takes an `int`).
    pub fn x_to_tick(&self, x: i32) -> f64 {
        (x - KEYBOARD_WIDTH) as f64 / self.pixels_per_tick + self.scroll_ticks
    }

    /// `rowFor`: the key's row, or for a folded-away key the row of the shown key above it.
    pub fn row_for(&self, key: i32, row_of_key: &[i32; 128], key_of_row: &[i32; 128], count: i32) -> i32 {
        let key = key.clamp(0, 127);
        let row = row_of_key[key as usize];
        if row >= 0 {
            row
        } else {
            row_of_key[stepped_key(key, 0, row_of_key, key_of_row, count) as usize]
        }
    }

    /// `keyToY`: the row's top in component coordinates.
    pub fn key_to_y(&self, key: i32, row_of_key: &[i32; 128], key_of_row: &[i32; 128], count: i32) -> i32 {
        HEADER_HEIGHT + self.row_for(key, row_of_key, key_of_row, count) * self.row_height - self.scroll_y
    }

    /// `yToKey`: the row under `y` (C++ integer division truncates toward zero, as Rust's does),
    /// clamped to the shown rows. An empty row table reads as key 0 (the C++ would be out of bounds).
    pub fn y_to_key(&self, y: i32, key_of_row: &[i32; 128], count: i32) -> i32 {
        if count <= 0 {
            return 0;
        }
        let row = ((y - HEADER_HEIGHT + self.scroll_y) / self.row_height.max(1)).clamp(0, (count - 1).max(0));
        key_of_row[row as usize]
    }

    /// `applyView` without the scroll-bar/repaint tails: zoom and scrolls clamped as the C++ clamps them.
    pub fn apply_view(&mut self, v: FeelView) {
        self.pixels_per_tick = limit_pixels_per_tick(v.pixels_per_unit);
        self.scroll_ticks = v.scroll.max(0.0);
        self.scroll_y = v.scroll_y.round().max(0.0) as i32;
    }

    /// The view `clampedView (v)` returns: `v` after the same clamps `apply_view` makes.
    pub fn clamped_view(&self, v: FeelView) -> FeelView {
        let mut tmp = *self;
        tmp.apply_view(v);
        tmp.view()
    }

    /// `currentView`.
    pub fn view(&self) -> FeelView {
        FeelView {
            scroll: self.scroll_ticks,
            pixels_per_unit: self.pixels_per_tick,
            scroll_y: self.scroll_y as f64,
        }
    }

    /// `zoomIn` / `zoomOut` at `anchorX`: double or halve the zoom, keeping the tick under the anchor.
    pub fn zoom_by(&mut self, anchor_x: i32, factor: f64) {
        let anchor = self.x_to_tick(anchor_x);
        self.pixels_per_tick = limit_pixels_per_tick(self.pixels_per_tick * factor);
        self.scroll_ticks = (anchor - (anchor_x - KEYBOARD_WIDTH) as f64 / self.pixels_per_tick).max(0.0);
    }

    /// `zoomToTicks`: fit `[from, to]` across the grid; nothing if the span is under a tick.
    pub fn zoom_to_ticks(&mut self, from: f64, to: f64, grid_width: i32) {
        if to - from < 1.0 {
            return;
        }
        self.pixels_per_tick = limit_pixels_per_tick(grid_width as f64 / (to - from));
        self.scroll_ticks = from.max(0.0);
    }

    /// `zoomToBars`: the bars `bars` from the bar the view starts in.
    pub fn zoom_to_bars(&mut self, bars: i32, bar_ticks: i64, grid_width: i32) {
        if bar_ticks <= 0 {
            return;
        }
        let bar = bar_ticks as f64;
        let from = (self.scroll_ticks / bar).floor() * bar;
        self.zoom_to_ticks(from, from + bars as f64 * bar, grid_width);
    }

    /// `zoomAroundCentre`'s scroll law is `zoomanchor::scroll_for` (in `editor_feel`); this is its
    /// zoom factor part: `jlimit (2 / ticksPerStep, maxPixelsPerTick, pixelsPerTick * factor)`.
    pub fn zoomed_pixels_per_tick(&self, factor: f64) -> f64 {
        limit_pixels_per_tick(self.pixels_per_tick * factor)
    }

    /// `centreOnTick`: put `tick` at `at` of the view's width.
    pub fn centre_on_tick(&mut self, tick: f64, at: f64, grid_width: i32) {
        self.scroll_ticks = (tick - grid_width as f64 / self.pixels_per_tick * at).max(0.0);
    }

    /// `setRowHeightAround`: resize the rows around `key` under `centreY`, keeping its row centred there.
    pub fn set_row_height_around(
        &mut self,
        height: i32,
        key: i32,
        centre_y: i32,
        row_of_key: &[i32; 128],
        key_of_row: &[i32; 128],
        count: i32,
        grid_height: i32,
    ) {
        self.row_height = height.clamp(MIN_KEY_HEIGHT, MAX_KEY_HEIGHT);
        let max_scroll = (count * self.row_height - grid_height).max(0);
        let want = self.row_for(key, row_of_key, key_of_row, count) * self.row_height + self.row_height / 2
            - (centre_y - HEADER_HEIGHT);
        self.scroll_y = want.clamp(0, max_scroll);
    }

    /// `scrollToNotes`' fit: the zoom showing `length` (at least one bar) across the grid, between
    /// 4 px and 64 px per step.
    pub fn fit_pixels_per_tick(grid_width: i32, bar_ticks: i64, length_ticks: i64) -> f64 {
        let length = (length_ticks.max(1) as f64).max(bar_ticks.max(1) as f64);
        (grid_width as f64 / length).clamp(4.0 / TICKS_PER_STEP as f64, 64.0 / TICKS_PER_STEP as f64)
    }
}

// --- the bottom lane (`laneValue` / `setLaneValue` / `laneValueText` / `conditionText`) --------

/// The lane box's note properties (ids; pattern event lanes follow from `EVENT_LANE_ID_BASE`).
pub const LANE_VELOCITY: i32 = 1;
pub const LANE_PAN: i32 = 2;
pub const LANE_FINE_PITCH: i32 = 3;
pub const LANE_RELEASE: i32 = 4;
pub const LANE_MOD_X: i32 = 5;
pub const LANE_MOD_Y: i32 = 6;
pub const LANE_CHANCE: i32 = 7;
pub const LANE_VELOCITY_RANGE: i32 = 8;
pub const LANE_MPE_PITCH: i32 = 9;
pub const LANE_MPE_SLIDE: i32 = 10;
pub const LANE_MPE_PRESSURE: i32 = 11;
pub const LANE_RATCHETS: i32 = 12;
pub const LANE_RATCHET_VELOCITY: i32 = 13;
pub const LANE_CONDITION: i32 = 14;
pub const LANE_LAST: i32 = 14;
/// Pattern event lanes are `EVENT_LANE_ID_BASE + k`.
pub const EVENT_LANE_ID_BASE: i32 = 100;

/// `isMpeLane`: ids 9..=11.
pub fn is_mpe_lane(id: i32) -> bool {
    (LANE_MPE_PITCH..=LANE_MPE_PRESSURE).contains(&id)
}

/// `laneIsBipolar`: pan, fine pitch, velocity range, ratchet velocity, MPE pitch and event lanes.
pub fn lane_is_bipolar(id: i32) -> bool {
    id == LANE_PAN
        || id == LANE_FINE_PITCH
        || id == LANE_VELOCITY_RANGE
        || id == LANE_RATCHET_VELOCITY
        || id == LANE_MPE_PITCH
        || id >= EVENT_LANE_ID_BASE
}

/// `laneIsChance`.
pub fn lane_is_chance(id: i32) -> bool {
    id == LANE_CHANCE
}

/// `mpe::pressureOfModY` (`core/Mpe.h`): Mod Y 0.5..1 is pressure 0..1; under 0.5 sends none.
pub fn pressure_of_mod_y(mod_y: f32) -> f32 {
    if mod_y.is_finite() {
        ((mod_y - 0.5) * 2.0).clamp(0.0, 1.0)
    } else {
        0.0
    }
}

fn clamp01(v: f32) -> f32 {
    v.clamp(0.0, 1.0)
}

/// `laneValue (n)`: a note's value on the lane, normalised to 0..1 (the default is velocity).
pub fn lane_value(lane: i32, n: &Note) -> f32 {
    match lane {
        LANE_PAN => (n.pan + 1.0) * 0.5,
        LANE_FINE_PITCH => (n.fine_pitch + 120.0) / 240.0,
        LANE_RELEASE => n.release,
        LANE_MOD_X => n.mod_x,
        LANE_MOD_Y => n.mod_y,
        LANE_CHANCE => n.chance,
        LANE_VELOCITY_RANGE => (n.velocity_range + 1.0) * 0.5,
        LANE_RATCHETS => {
            (noterepeat::ratchet_count(n) - 1) as f32 / (noterepeat::MAX_RATCHETS - 1) as f32
        }
        LANE_RATCHET_VELOCITY => (n.ratchet_velocity + 1.0) * 0.5,
        LANE_CONDITION => {
            let preset = noteconditions::preset_of(n);
            if preset < 0 {
                1.0
            } else {
                preset as f32 / (noteconditions::PRESET_COUNT - 1) as f32
            }
        }
        LANE_MPE_PITCH => 0.5, // (the MPE lanes edit curves, not one value)
        LANE_MPE_SLIDE => n.mod_x,
        LANE_MPE_PRESSURE => pressure_of_mod_y(n.mod_y),
        _ => n.velocity,
    }
}

/// `setLaneValue (n, v)`: set a note's lane value from 0..1, with each lane's snaps (whole percents,
/// whole Live velocity steps, centre snaps). The MPE lanes edit curves, so they leave the note alone.
pub fn set_lane_value(lane: i32, n: &mut Note, v: f32) {
    let v = clamp01(v);
    match lane {
        LANE_PAN => n.pan = if (v - 0.5).abs() < 0.02 { 0.0 } else { v * 2.0 - 1.0 },
        LANE_FINE_PITCH => n.fine_pitch = (v * 240.0 - 120.0).round(),
        LANE_RELEASE => n.release = v,
        LANE_MOD_X => n.mod_x = v,
        LANE_MOD_Y => n.mod_y = v,
        LANE_CHANCE => n.chance = (v * 100.0).round() / 100.0,
        LANE_VELOCITY_RANGE => {
            n.velocity_range = if (v - 0.5).abs() < 0.02 {
                0.0
            } else {
                ((v * 2.0 - 1.0) * 127.0).round() / 127.0
            }
        }
        LANE_RATCHETS => {
            let strikes = 1 + (v * (noterepeat::MAX_RATCHETS - 1) as f32).round() as i32;
            n.ratchets = if strikes > 1 { strikes } else { 0 };
        }
        LANE_RATCHET_VELOCITY => {
            n.ratchet_velocity = if (v - 0.5).abs() < 0.02 {
                0.0
            } else {
                ((v * 2.0 - 1.0) * 100.0).round() / 100.0
            }
        }
        LANE_CONDITION => {
            let index = (v * (noteconditions::PRESET_COUNT - 1) as f32).round() as i32;
            noteconditions::apply(n, &noteconditions::preset(index));
        }
        LANE_MPE_PITCH | LANE_MPE_SLIDE | LANE_MPE_PRESSURE => {}
        _ => n.velocity = v,
    }
}

/// `conditionText (n)`: "Always", the occurrence name, and/or the cycle text, joined with ", ".
pub fn condition_text(n: &Note) -> String {
    if !n.has_condition() {
        return "Always".to_string();
    }
    let mut parts: Vec<String> = Vec::new();
    if n.condition != noteconditions::ALWAYS {
        parts.push(noteconditions::occurrence_name(n.condition as i32).to_string());
    }
    if n.cycle > 1 {
        parts.push(noteconditions::cycle_text(n.cycle as i32, n.cycle_mask));
    }
    parts.join(", ")
}

/// `laneValueText (v)`: what a lane value reads as while it is set ("4 strikes", "+20%", "2:4");
/// "" for the lanes that just read as a percent.
pub fn lane_value_text(lane: i32, v: f32) -> String {
    let v = clamp01(v);
    let mut n = Note::default();
    match lane {
        LANE_RATCHETS => {
            set_lane_value(lane, &mut n, v);
            let strikes = noterepeat::ratchet_count(&n);
            if strikes <= 1 {
                "No ratchets".to_string()
            } else {
                format!("{strikes} strikes")
            }
        }
        LANE_RATCHET_VELOCITY => {
            set_lane_value(lane, &mut n, v);
            let pct = (n.ratchet_velocity * 100.0).round() as i32;
            if n.ratchet_velocity > 0.0 {
                format!("+{pct}%")
            } else {
                format!("{pct}%")
            }
        }
        LANE_CONDITION => {
            set_lane_value(lane, &mut n, v);
            condition_text(&n)
        }
        _ => String::new(),
    }
}

/// `applyVelocity`'s `y -> value` law: the lane's bottom edge minus 2 px is full, its height less
/// 8 px is the travel. A lane no taller than 8 px reads from its bottom edge.
pub fn lane_value_at_y(lane_bottom: i32, lane_height: i32, y: i32) -> f32 {
    let travel = (lane_height - 8).max(1) as f32;
    clamp01((lane_bottom - 2 - y) as f32 / travel)
}

/// The inverse (`liveVelocityHoverForSnapshot`): the `y` a lane value is drawn at.
pub fn lane_y_at_value(lane_bottom: i32, lane_height: i32, value: f32) -> i32 {
    lane_bottom - 2 - ((lane_height - 8).max(1) as f32 * clamp01(value)).round() as i32
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keys_and_names() {
        for key in [1, 3, 6, 8, 10, 13, 61] {
            assert!(is_black_key(key));
        }
        for key in [0, 2, 4, 5, 7, 9, 11, 60] {
            assert!(!is_black_key(key));
        }
        assert_eq!(key_name(60), "C5"); // FL's octaves (`tests/Rea165fTests.inc`)
        assert_eq!(key_name(60), notenames::key_name(60));
    }

    #[test]
    fn chord_table() {
        assert_eq!(CHORD_INTERVALS.len(), 12);
        // `PianoRollComponent.cpp`'s `chords()` table, in order
        let want: [(&str, &[i32]); 12] = [
            ("Note", &[0]),
            ("Major", &[0, 4, 7]),
            ("Minor", &[0, 3, 7]),
            ("Dim", &[0, 3, 6]),
            ("Aug", &[0, 4, 8]),
            ("Sus2", &[0, 2, 7]),
            ("Sus4", &[0, 5, 7]),
            ("7", &[0, 4, 7, 10]),
            ("Maj7", &[0, 4, 7, 11]),
            ("m7", &[0, 3, 7, 10]),
            ("m9", &[0, 3, 7, 10, 14]),
            ("Octave", &[0, 12]),
        ];
        for (name, intervals) in want {
            assert_eq!(chord_intervals(name), Some(intervals), "{name}");
        }
        assert_eq!(chord_intervals("nope"), None);
    }

    #[test]
    fn chord_name_of_keys() {
        // C++ `PianoRollComponent.cpp` `chordName` over `chordread::nameKeys`
        // `tests/Logger181bTests.inc`: chord181b_names
        assert_eq!(chord_name(&[60, 64]), "M 3rd");
        assert_eq!(chord_name(&[60, 67]), "5th");
        assert_eq!(chord_name(&[60, 72]), "Octave");
        assert_eq!(chord_name(&[60, 84]), "Octave +");
        assert_eq!(chord_name(&[64, 60]), "M 3rd");
        assert_eq!(chord_name(&[60, 64, 67]), "C");
        assert_eq!(chord_name(&[69, 72, 76]), "Am");
        assert_eq!(chord_name(&[69, 72, 76, 79]), "Am 7");
        assert_eq!(chord_name(&[67, 71, 74, 77]), "G 7");
        assert_eq!(chord_name(&[60, 64, 67, 71]), "C ∆");
        assert_eq!(chord_name(&[61, 65, 68]), "C♯");
        assert_eq!(chord_name(&[48, 64, 67, 72]), "C"); // the bass is the root
        assert_eq!(chord_name(&[40, 60, 67, 72]), "C/E"); // a bass far below
        assert_eq!(chord_name(&[60, 65, 67]), "Csus4");
        assert_eq!(chord_name(&[60, 62, 67]), "Gsus4"); // (the same notes as Csus2: sus4 is likelier)
        assert_eq!(chord_name(&[60, 63, 67]), "Cm");
        assert_eq!(chord_name(&[60, 63]), "m 3rd");
        assert_eq!(chord_name(&[60]), "");
        assert_eq!(chord_name(&[]), "");
        assert_eq!(
            chord_name(&[60, 61, 62, 63, 64, 65, 66, 67, 68, 69, 70, 71]),
            ""
        );
    }

    #[test]
    fn file_extensions() {        assert!(is_score_file("a.fsc"));
        assert!(is_score_file("a.FSC"));
        assert!(!is_score_file("a.mid"));
        assert!(is_midi_file("a.mid"));
        assert!(is_midi_file("a.MIDI"));
        assert!(!is_midi_file("a.fsc"));
        assert!(!is_midi_file("noext"));
        assert!(!has_file_extension("a.tar.gz", "mid"));
        assert!(has_file_extension("a.tar.gz", "gz"));
    }

    fn all_rows() -> ([i32; 128], [i32; 128]) {
        // every key shown, key 127 at row 0 (as `keyRows (0, 0, false)` builds it)
        let mut row_of_key = [0; 128];
        let mut key_of_row = [0; 128];
        for key in 0..128i32 {
            row_of_key[key as usize] = 127 - key;
            key_of_row[(127 - key) as usize] = key;
        }
        (row_of_key, key_of_row)
    }

    #[test]
    fn layout_constants_and_scale_box_ids() {
        assert_eq!(KEYBOARD_WIDTH, 72);
        assert_eq!(BLACK_KEY_WIDTH, 46); // 72 * 16 / 25 in C++ integer division
        assert_eq!((TOOLBAR_HEIGHT, OVERVIEW_HEIGHT, TIMELINE_HEIGHT), (32, 16, 22));
        assert_eq!(RULER_TOP, 48);
        assert_eq!(HEADER_HEIGHT, 70);
        assert_eq!((DEFAULT_VELOCITY_HEIGHT, COMPACT_VELOCITY_HEIGHT), (72, 30));
        assert_eq!((DEFAULT_ROW_HEIGHT, SCROLL_BAR_SIZE, LIVE_FOOTER_BAR), (18, 12, 18));
        assert_eq!(COMPACT_CHORD_BOX_WIDTH, 46);
        assert_eq!((MIN_KEY_HEIGHT, MAX_KEY_HEIGHT), (6, 116));
        // the zoom limits: 2 px per step .. `maxPixelsPerTick`
        assert_eq!(limit_pixels_per_tick(0.0), 2.0 / TICKS_PER_STEP as f64);
        assert_eq!(limit_pixels_per_tick(99.0), MAX_PIXELS_PER_TICK);
        assert_eq!(limit_pixels_per_tick(0.5), 0.5);

        // `scaleIndex` / `scaleRoot` over the combined box's ids
        for id in [1, 2, 0, -3] {
            assert_eq!((scale_index_from_box_id(id), scale_root_from_box_id(id)), (0, 0), "id {id}");
        }
        assert_eq!((scale_index_from_box_id(101), scale_root_from_box_id(101)), (1, 0));
        assert_eq!((scale_index_from_box_id(112), scale_root_from_box_id(112)), (1, 11));
        assert_eq!((scale_index_from_box_id(305), scale_root_from_box_id(305)), (3, 4));
        // and back: combined and split boxes
        assert_eq!(scale_box_id(0, 0, false), 1);
        assert_eq!(scale_box_id(0, 0, true), AUTO_SCALE_ID);
        assert_eq!(scale_box_id(3, 4, false), 305);
        assert_eq!(scale_box_id(1, 11, false), 112);
        assert_eq!(scale_name_box_id(0, false), 1);
        assert_eq!(scale_name_box_id(0, true), AUTO_SCALE_ID);
        assert_eq!(scale_name_box_id(3, false), 300);
    }

    #[test]
    fn view_geometry_zoom_and_rows() {
        let (row_of_key, key_of_row) = all_rows();
        let mut v = PianoView::default();
        assert_eq!(v.row_height, DEFAULT_ROW_HEIGHT);
        assert_eq!(v.scroll_y, 43 * 18); // (127 - 84) * rowHeight: roughly C6..C3
        assert_eq!(v.pixels_per_tick, 24.0 / TICKS_PER_STEP as f64);
        // tick <-> x round trip around the keyboard edge
        assert_eq!(v.tick_to_x(0.0), KEYBOARD_WIDTH as f64);
        assert_eq!(v.x_to_tick(KEYBOARD_WIDTH), 0.0);
        let x = v.tick_to_x(960.0);
        assert!((v.x_to_tick(x.round() as i32) - 960.0).abs() < 1.0);
        // key <-> y: key 127 is row 0, at the header; key 60 is row 67
        assert_eq!(v.row_for(60, &row_of_key, &key_of_row, 128), 67);
        assert_eq!(v.row_for(-5, &row_of_key, &key_of_row, 128), 127); // clamped to key 0
        assert_eq!(v.row_for(200, &row_of_key, &key_of_row, 128), 0); // clamped to key 127
        assert_eq!(v.key_to_y(127, &row_of_key, &key_of_row, 128), HEADER_HEIGHT - v.scroll_y);
        assert_eq!(v.y_to_key(v.key_to_y(60, &row_of_key, &key_of_row, 128) + 1, &key_of_row, 128), 60);
        // above the grid / below it clamps to the end rows (C++ truncating division, then the clamp)
        assert_eq!(v.y_to_key(HEADER_HEIGHT - 1000, &key_of_row, 128), 127);
        assert_eq!(v.y_to_key(HEADER_HEIGHT + 100_000, &key_of_row, 128), 0);

        // a folded key takes the row of the shown key above it (`step (key, 0)`)
        let mut folded_row = row_of_key;
        folded_row[61] = -1; // C#5 folded away: rowFor reads key 62's row
        assert_eq!(v.row_for(61, &folded_row, &key_of_row, 128), folded_row[62]);

        // zoom in/out keep the anchor tick in place, within the limits, never before 0
        v.scroll_ticks = 1000.0;
        let anchor_tick = v.x_to_tick(300);
        v.zoom_by(300, 2.0);
        assert!((v.x_to_tick(300) - anchor_tick).abs() < 1e-6);
        assert_eq!(v.pixels_per_tick, 2.0 * (24.0 / TICKS_PER_STEP as f64));
        v.zoom_by(300, 0.5);
        v.zoom_by(72, 1e9);
        assert_eq!(v.pixels_per_tick, MAX_PIXELS_PER_TICK);
        v.zoom_by(72, 1e-9);
        assert_eq!(v.pixels_per_tick, 2.0 / TICKS_PER_STEP as f64);
        assert!(v.scroll_ticks >= 0.0);

        // zoomToTicks / zoomToBars / centreOnTick
        let mut z = PianoView::default();
        z.zoom_to_ticks(100.0, 100.5, 720); // under a tick: nothing
        assert_eq!(z.pixels_per_tick, PianoView::default().pixels_per_tick);
        z.zoom_to_ticks(240.0, 240.0 + 1920.0, 960);
        assert_eq!(z.scroll_ticks, 240.0);
        assert_eq!(z.pixels_per_tick, 0.5);
        z.scroll_ticks = 2000.0;
        z.zoom_to_bars(2, 3840, 768); // from the bar containing 2000 (bar 0), two bars
        assert_eq!(z.scroll_ticks, 0.0);
        assert_eq!(z.pixels_per_tick, 768.0 / 7680.0);
        z.zoom_to_bars(2, 0, 768); // no bar length: no-op guard
        assert_eq!(z.scroll_ticks, 0.0);
        z.centre_on_tick(10_000.0, 0.5, 768);
        assert!((z.scroll_ticks - (10_000.0 - 768.0 / z.pixels_per_tick * 0.5)).abs() < 1e-9);
        z.centre_on_tick(1.0, 1.0, 768);
        assert_eq!(z.scroll_ticks, 0.0);

        // applyView / clampedView clamp pixels, scroll and scrollY like the C++
        let clamped = z.clamped_view(FeelView { scroll: -5.0, pixels_per_unit: 99.0, scroll_y: 12.6 });
        assert_eq!(clamped, FeelView { scroll: 0.0, pixels_per_unit: MAX_PIXELS_PER_TICK, scroll_y: 13.0 });
        z.apply_view(FeelView { scroll: 10.0, pixels_per_unit: 0.0, scroll_y: -1.0 });
        assert_eq!(z.pixels_per_tick, 2.0 / TICKS_PER_STEP as f64);
        assert_eq!((z.scroll_ticks, z.scroll_y), (10.0, 0));

        // setRowHeightAround centres the key's row and clamps height and scroll
        let mut r = PianoView::default();
        r.set_row_height_around(36, 60, HEADER_HEIGHT + 100, &row_of_key, &key_of_row, 128, 200);
        assert_eq!(r.row_height, 36);
        assert_eq!(r.scroll_y, (67 * 36 + 18 - 100).clamp(0, 128 * 36 - 200));
        r.set_row_height_around(9999, 127, HEADER_HEIGHT, &row_of_key, &key_of_row, 128, 200);
        assert_eq!(r.row_height, MAX_KEY_HEIGHT);
        assert_eq!(r.scroll_y, 58); // row 0: 0 * 116 + 116 / 2 - 0, inside the clamp range

        // scrollToNotes' fit zoom: at least one bar, 4..64 px per step
        assert_eq!(PianoView::fit_pixels_per_tick(960, 3840, 960), 0.25); // the bar, not the short pattern, sets the length
        assert_eq!(PianoView::fit_pixels_per_tick(3840, 3840, 7680), 64.0 / TICKS_PER_STEP as f64); // clamped at 64 px per step
        assert_eq!(PianoView::fit_pixels_per_tick(10, 3840, 3840 * 100), 4.0 / TICKS_PER_STEP as f64);
    }

    #[test]
    fn lane_values_and_texts() {
        // ids and their kinds
        assert_eq!((LANE_VELOCITY, LANE_PAN, LANE_CONDITION, LANE_LAST), (1, 2, 14, 14));
        assert!(is_mpe_lane(LANE_MPE_PITCH) && is_mpe_lane(LANE_MPE_PRESSURE));
        assert!(!is_mpe_lane(LANE_VELOCITY) && !is_mpe_lane(EVENT_LANE_ID_BASE));
        for id in [LANE_PAN, LANE_FINE_PITCH, LANE_VELOCITY_RANGE, LANE_RATCHET_VELOCITY, LANE_MPE_PITCH, 100, 137] {
            assert!(lane_is_bipolar(id), "{id}");
        }
        for id in [LANE_VELOCITY, LANE_MOD_X, LANE_CHANCE, LANE_CONDITION] {
            assert!(!lane_is_bipolar(id), "{id}");
        }
        assert!(lane_is_chance(LANE_CHANCE) && !lane_is_chance(LANE_PAN));

        let mut n = Note::default();
        // velocity (the default lane, and any unknown id)
        set_lane_value(LANE_VELOCITY, &mut n, 0.25);
        assert_eq!((n.velocity, lane_value(LANE_VELOCITY, &n), lane_value(99, &n)), (0.25, 0.25, 0.25));
        set_lane_value(42, &mut n, 2.0); // clamped to 1
        assert_eq!(n.velocity, 1.0);
        // pan: 0..1 <-> -1..1, snapping to centre inside 0.02 (not at it)
        set_lane_value(LANE_PAN, &mut n, 0.75);
        assert_eq!((n.pan, lane_value(LANE_PAN, &n)), (0.5, 0.75));
        set_lane_value(LANE_PAN, &mut n, 0.51);
        assert_eq!(n.pan, 0.0);
        set_lane_value(LANE_PAN, &mut n, 0.49);
        assert_eq!(n.pan, 0.0);
        // (0.48 is just outside the snap in f32: |0.48 - 0.5| = 0.020000001 > 0.02)
        set_lane_value(LANE_PAN, &mut n, 0.48);
        assert!(n.pan < 0.0);
        set_lane_value(LANE_PAN, &mut n, 0.0);
        assert_eq!(n.pan, -1.0);
        // fine pitch: whole cents in -120..120
        set_lane_value(LANE_FINE_PITCH, &mut n, 1.0);
        assert_eq!((n.fine_pitch, lane_value(LANE_FINE_PITCH, &n)), (120.0, 1.0));
        set_lane_value(LANE_FINE_PITCH, &mut n, 0.25);
        assert_eq!(n.fine_pitch, -60.0);
        // release / mod X / mod Y straight through
        set_lane_value(LANE_RELEASE, &mut n, 0.3);
        set_lane_value(LANE_MOD_X, &mut n, 0.4);
        set_lane_value(LANE_MOD_Y, &mut n, 0.6);
        assert_eq!((lane_value(LANE_RELEASE, &n), lane_value(LANE_MOD_X, &n), lane_value(LANE_MOD_Y, &n)), (0.3, 0.4, 0.6));
        // chance: whole percents
        set_lane_value(LANE_CHANCE, &mut n, 0.1234);
        assert_eq!(n.chance, 0.12);
        // velocity range: whole Live steps of 1/127, snapping to none at the centre
        set_lane_value(LANE_VELOCITY_RANGE, &mut n, 1.0);
        assert_eq!((n.velocity_range, lane_value(LANE_VELOCITY_RANGE, &n)), (1.0, 1.0));
        set_lane_value(LANE_VELOCITY_RANGE, &mut n, 0.51);
        assert_eq!(n.velocity_range, 0.0);
        set_lane_value(LANE_VELOCITY_RANGE, &mut n, 0.75);
        assert_eq!(n.velocity_range, (0.5f32 * 127.0).round() / 127.0);
        // ratchets: 1..8 strikes in steps, 1 = none (the stored 0)
        set_lane_value(LANE_RATCHETS, &mut n, 1.0);
        assert_eq!((n.ratchets, lane_value(LANE_RATCHETS, &n)), (8, 1.0));
        set_lane_value(LANE_RATCHETS, &mut n, 0.0);
        assert_eq!((n.ratchets, lane_value(LANE_RATCHETS, &n)), (0, 0.0));
        set_lane_value(LANE_RATCHETS, &mut n, 0.5);
        assert_eq!(n.ratchets, 1 + (0.5f32 * 7.0).round() as i32); // 1 + round(3.5) = 5 strikes stored... <=1 check below
        // ratchet velocity: whole percents, centre = none
        set_lane_value(LANE_RATCHET_VELOCITY, &mut n, 0.75);
        assert_eq!((n.ratchet_velocity, lane_value(LANE_RATCHET_VELOCITY, &n)), (0.5, 0.75));
        set_lane_value(LANE_RATCHET_VELOCITY, &mut n, 0.5);
        assert_eq!(n.ratchet_velocity, 0.0);
        // the MPE lanes: pitch reads the centre, slide is mod X, pressure is pressureOfModY;
        // setting any of them leaves the note alone
        let before = n.clone();
        set_lane_value(LANE_MPE_PITCH, &mut n, 0.9);
        set_lane_value(LANE_MPE_SLIDE, &mut n, 0.9);
        set_lane_value(LANE_MPE_PRESSURE, &mut n, 0.9);
        assert_eq!(n, before);
        assert_eq!(lane_value(LANE_MPE_PITCH, &n), 0.5);
        assert_eq!(lane_value(LANE_MPE_SLIDE, &n), n.mod_x);
        assert_eq!(lane_value(LANE_MPE_PRESSURE, &n), pressure_of_mod_y(n.mod_y));
        assert_eq!(pressure_of_mod_y(0.5), 0.0);
        assert_eq!(pressure_of_mod_y(0.25), 0.0);
        assert_eq!(pressure_of_mod_y(1.0), 1.0);
        assert_eq!(pressure_of_mod_y(f32::NAN), 0.0);

        // lane texts
        assert_eq!(lane_value_text(LANE_RATCHETS, 0.0), "No ratchets");
        assert_eq!(lane_value_text(LANE_RATCHETS, 1.0), "8 strikes");
        assert_eq!(lane_value_text(LANE_RATCHET_VELOCITY, 0.5), "0%");
        assert_eq!(lane_value_text(LANE_RATCHET_VELOCITY, 0.6), "+20%");
        assert_eq!(lane_value_text(LANE_RATCHET_VELOCITY, 0.4), "-20%");
        assert_eq!(lane_value_text(LANE_PAN, 0.75), ""); // a percent lane: no text
        // the condition lane and conditionText
        assert_eq!(lane_value_text(LANE_CONDITION, 0.0), "Always");
        let mut c = Note::default();
        assert_eq!(condition_text(&c), "Always");
        c.condition = noteconditions::FIRST_PASS;
        assert_eq!(condition_text(&c), "First pass");
        let mut cyc = Note { cycle: 4, cycle_mask: 0b1010, ..Default::default() };
        assert_eq!(condition_text(&cyc), "2+4:4");
        cyc.condition = noteconditions::NOT_FILL;
        assert_eq!(condition_text(&cyc), "Not fill, 2+4:4");
        // the lane round-trips a preset, and a note in no preset reads at the top
        set_lane_value(LANE_CONDITION, &mut c, 1.0);
        assert!((lane_value(LANE_CONDITION, &c) - 1.0).abs() < 1e-6);
        let odd = Note { cycle: 4, cycle_mask: 0b1010, ..Default::default() };
        assert_eq!(lane_value(LANE_CONDITION, &odd), 1.0); // presetOf = -1 -> 1
        assert_eq!(lane_value_text(LANE_CONDITION, 1.0), condition_text(&c));

        // the velocity lane's y law and its inverse
        assert_eq!(lane_value_at_y(200, 72, 198), 0.0);
        assert_eq!(lane_value_at_y(200, 72, 200 - 2 - 64), 1.0);
        assert_eq!(lane_value_at_y(200, 72, 300), 0.0);
        assert!((lane_value_at_y(200, 72, lane_y_at_value(200, 72, 0.25)) - 0.25).abs() < 1e-6);
        assert_eq!(lane_y_at_value(200, 72, 1.0), 200 - 2 - 64);
        assert_eq!(lane_value_at_y(200, 8, 197), 1.0); // a lane no taller than 8: 1 px travel
    }
}
