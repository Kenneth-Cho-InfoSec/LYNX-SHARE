//! Port of the pure model of `EffectsPanel` (`src/ui/MixerComponent.h` / `.cpp`): FL's effect slot list (10 rows in
//! view, up to 25, scrolling and its "+" tab), the slot / mix / LED / arrow hit areas, the drag target and the wheel
//! law, and the insert EQ / output layout (its fold rule and the EQ control hit testing). The panel's JUCE painting,
//! menus and windows stay the host; the song edits are `lynx-core`'s.
//!
//! `MixerStrips` and `MixerComponent`'s other behaviour is `MixerComponent.cpp`, ported in `lynx-ui-b`; the shared
//! effect rows are `lynx-platform`'s `track_inserts`.

use lynx_core::song::mixer::{EffectKind, EffectSlot, MixerTrack, MAX_EFFECT_SLOTS};
use lynx_core::song::values::TrackEq;
use lynx_platform::modmap::Fl as ModmapFl;

use crate::mixer_component::{is_eq_param, is_eq_point, EQ_PARAM_BASE, EQ_POINT_BASE};
use lynx_platform::track_inserts;
use lynx_platform::value_math as vm;
use lynx_platform::window_places::Rect;

/// The header band, the input row and where the slot list starts.
pub const PANEL_HEADER: i32 = 30;
pub const INPUT_ROW_HEIGHT: i32 = 30;
pub const SLOTS_TOP: i32 = PANEL_HEADER + INPUT_ROW_HEIGHT;
pub const SLOT_HEIGHT: i32 = 24;

/// The FX switch (all effects on / off) in the panel's header, from the panel's width.
pub fn fx_switch_bounds(width: i32) -> Rect {
    Rect::new(width - 58, 6, 48, PANEL_HEADER - 12)
}

/// The input row's arm switch (an insert only): the C++ `EffectsPanel::armBounds`.
pub fn arm_bounds() -> Rect {
    Rect::new(8, PANEL_HEADER + 2, 24, INPUT_ROW_HEIGHT - 8)
}

/// The input source box of the input row: the Master has no arm button, so its box starts where the slots do.
pub fn input_box_bounds(track: i32, width: i32) -> Rect {
    let left = if track > 0 { 38 } else { 8 };
    Rect::new(left, PANEL_HEADER + 2, width - 8 - left, INPUT_ROW_HEIGHT - 8)
}

/// What a point of the input row is over: 1 the arm switch, 2 the input box, 0 neither (the C++ `hoverInput`).
pub fn input_at(track: i32, width: i32, p: (i32, i32)) -> i32 {
    if track > 0 && contains(arm_bounds(), p.0, p.1) {
        1
    } else if track >= 0 && contains(input_box_bounds(track, width), p.0, p.1) {
        2
    } else {
        0
    }
}
/// FL's slots in view (its rows before 2026.2, `Song.h`'s `flEffectSlots`).
pub const FL_EFFECT_SLOTS: i32 = 10;
pub const MAX_SLOTS: i32 = MAX_EFFECT_SLOTS as i32;
pub const SLOT_SCROLL_BAR_WIDTH: i32 = 6;
pub const ADD_TAB_HEIGHT: i32 = 12;
/// The EQ and the output row under the slots.
pub const EQ_GRAPH_HEIGHT: i32 = 84;
pub const EQ_KNOBS_HEIGHT: i32 = 46;
pub const OUTPUT_ROW_HEIGHT: i32 = 30;
pub const EQ_FOLD_BAR_HEIGHT: i32 = 20;
pub const EQ_MIN_HZ: f32 = 20.0;
pub const EQ_MAX_HZ: f32 = 20_000.0;
pub const EQ_RANGE_DB: f32 = 18.0;

use crate::geom::{bottom, contains, remove_from_left, remove_from_right, right, trimmed_right};

// --- FL's effect slot list ----------------------------------------------------------------------------

/// The effect slots an insert shows: its rows, or FL's 10 when it asked for none, 1 .. 25 (`mixerops::effectRowCount`).
pub fn effect_row_count(track: &MixerTrack) -> i32 {
    let rows = track_inserts::effect_rows(track.effects.as_slice());
    let used = rows.last().map(|r| r + 1).unwrap_or(0);
    let asked = if track.slot_rows > 0 { track.slot_rows } else { FL_EFFECT_SLOTS };
    asked.max(used).clamp(1, MAX_SLOTS)
}

/// The slot list's state: the insert's effects, the rows it shows and the first row in view.
#[derive(Clone, Debug)]
pub struct SlotList {
    pub effects: Vec<EffectSlot>,
    pub row_count: i32,
    pub scroll: i32,
    /// A trackpad's small wheel steps, added up (the C++ `slotScrollWheel`).
    pub wheel_accumulator: f64,
    /// The effect dragged by its name, and the row it is over (the C++ `dragSlot` / `dropSlot`).
    pub drag_slot: i32,
    pub drop_slot: i32,
}

impl SlotList {
    pub fn new(effects: Vec<EffectSlot>, row_count: i32) -> Self {
        Self {
            effects,
            row_count: row_count.clamp(1, MAX_SLOTS),
            scroll: 0,
            wheel_accumulator: 0.0,
            drag_slot: -1,
            drop_slot: -1,
        }
    }

    pub fn for_track(track: &MixerTrack) -> Self {
        Self::new(track.effects.as_slice().to_vec(), effect_row_count(track))
    }

    /// The first row in view, kept so that the last rows fill the list.
    pub fn first_row(&self) -> i32 {
        self.scroll.clamp(0, (self.row_count - FL_EFFECT_SLOTS).max(0))
    }

    pub fn slots_scroll(&self) -> bool {
        self.row_count > FL_EFFECT_SLOTS
    }

    /// The row an effect shows in (`mixerops::effectRows`).
    pub fn row_of(&self, index: i32) -> i32 {
        if index < 0 || index as usize >= self.effects.len() {
            return -1;
        }
        track_inserts::effect_rows(&self.effects)[index as usize]
    }

    /// The effect in a row, or -1.
    pub fn effect_in(&self, row: i32) -> i32 {
        track_inserts::effect_at_row(&self.effects, row)
    }

    /// A row's slot bounds; empty for a row scrolled out of view.
    pub fn slot_bounds(&self, row: i32, width: i32) -> Rect {
        let first = self.first_row();
        if row < first || row >= first + FL_EFFECT_SLOTS {
            return Rect::new(0, 0, 0, 0);
        }
        let bar = if self.slots_scroll() { SLOT_SCROLL_BAR_WIDTH + 2 } else { 0 };
        Rect::new(8, SLOTS_TOP + (row - first) * SLOT_HEIGHT, width - 16 - bar, SLOT_HEIGHT - 3)
    }

    /// The slot's dry/wet knob at its row's right.
    pub fn mix_bounds(&self, row: i32, width: i32) -> Rect {
        remove_from_right(trimmed_right(self.slot_bounds(row, width), 20), 24)
    }

    /// The slot's on/off LED.
    pub fn led_bounds(&self, row: i32, width: i32) -> Rect {
        remove_from_right(self.slot_bounds(row, width), 20)
    }

    /// The slot's options arrow at its left.
    pub fn arrow_bounds(&self, row: i32, width: i32) -> Rect {
        remove_from_left(self.slot_bounds(row, width), 18)
    }

    /// The list of FL's 10 rows.
    pub fn list_bounds(&self, width: i32) -> Rect {
        Rect::new(8, SLOTS_TOP, width - 16, FL_EFFECT_SLOTS * SLOT_HEIGHT - 3)
    }

    /// The list's scroll bar (empty when the list does not scroll).
    pub fn scroll_bounds(&self, width: i32) -> Rect {
        if !self.slots_scroll() {
            return Rect::new(0, 0, 0, 0);
        }
        remove_from_right(self.list_bounds(width), SLOT_SCROLL_BAR_WIDTH)
    }

    /// FL 2026.2's "+" tab under the list.
    pub fn add_tab_bounds(&self, width: i32) -> Rect {
        let list = self.list_bounds(width);
        Rect::new(list.x + list.w / 2 - 30, bottom(list) + 2, 60, ADD_TAB_HEIGHT)
    }

    /// Below the list and the tab.
    pub fn slots_bottom(&self, width: i32) -> i32 {
        bottom(self.list_bounds(width)) + 3 + ADD_TAB_HEIGHT
    }

    pub fn scroll_slots_to(&mut self, first: i32) {
        self.scroll = first.clamp(0, (self.row_count - FL_EFFECT_SLOTS).max(0));
    }

    /// Scrolls so that `row` is in view.
    pub fn reveal_row(&mut self, row: i32) {
        let first = self.first_row();
        if row < first {
            self.scroll_slots_to(row);
        } else if row >= first + FL_EFFECT_SLOTS {
            self.scroll_slots_to(row - FL_EFFECT_SLOTS + 1);
        }
    }

    /// The effect under a point (its name, not its mix knob, LED or arrow).
    pub fn slot_at(&self, x: i32, y: i32, width: i32) -> i32 {
        for i in 0..self.effects.len() as i32 {
            let row = self.row_of(i);
            if contains(self.slot_bounds(row, width), x, y)
                && !contains(self.mix_bounds(row, width), x, y)
                && !contains(self.led_bounds(row, width), x, y)
                && !contains(self.arrow_bounds(row, width), x, y)
            {
                return i;
            }
        }
        -1
    }

    /// The effect whose dry/wet knob is under a point, `-1` for none (`mixKnobAt`).
    pub fn mix_knob_at(&self, x: i32, y: i32, width: i32) -> i32 {
        for i in 0..self.effects.len() as i32 {
            if contains(self.mix_bounds(self.row_of(i), width), x, y) {
                return i;
            }
        }
        -1
    }

    /// Where an effect dragged at `y` lands: the row (empty slots too, as FL).
    pub fn drop_target(&self, y: i32) -> i32 {
        let first = self.first_row();
        let last = self.row_count.min(first + FL_EFFECT_SLOTS) - 1;
        (first + (y - SLOTS_TOP) / SLOT_HEIGHT).clamp(first, last.max(first))
    }

    /// A click or drag on the scroll bar's thumb: the rows spread over the bar's height.
    pub fn scroll_thumb_to(&mut self, y: i32, bar: Rect) {
        let spare = self.row_count - FL_EFFECT_SLOTS;
        self.scroll_slots_to(((spare as f32) * (y - bar.y) as f32 / bar.h.max(1) as f32).round() as i32);
    }

    /// A press on a slot's name: the drag starts there.
    pub fn press_slot(&mut self, slot: i32) {
        self.drag_slot = slot;
        self.drop_slot = -1;
    }

    /// A drag of that slot: the row under the mouse (`drop_target`).
    pub fn drag_slot_to(&mut self, y: i32) {
        if self.drag_slot >= 0 {
            self.drop_slot = self.drop_target(y);
        }
    }

    /// The release: the effect to move (from index, to row) when it landed on another row.
    pub fn release_slot(&mut self) -> Option<(i32, i32)> {
        let moved = if self.drag_slot >= 0 && self.drop_slot >= 0 && self.drop_slot != self.row_of(self.drag_slot) {
            Some((self.drag_slot, self.drop_slot))
        } else {
            None
        };
        self.drag_slot = -1;
        self.drop_slot = -1;
        moved
    }

    /// The wheel over the list (`delta` = `deltaY`, or `-deltaX` without one): scrolls one row a step.
    pub fn wheel(&mut self, delta: f64, smooth: bool, inertial: bool) -> i32 {
        let steps = vm::slot_wheel_steps(&mut self.wheel_accumulator, delta, smooth, inertial, 0.3);
        if steps != 0 {
            let first = self.first_row();
            self.scroll_slots_to(first + if steps > 0 { -1 } else { 1 } * steps.abs());
        }
        steps
    }
}

// --- the insert's EQ and output -----------------------------------------------------------------------

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum EqFoldChoice {
    /// Fold only when the view is too short.
    #[default]
    Automatic,
    /// The user unfolded it.
    Open,
    /// The user folded it.
    Folded,
}

/// The EQ / output section under the slots and how it fits the view.
#[derive(Clone, Copy, Debug)]
pub struct EqLayout {
    pub width: i32,
    pub height: i32,
    /// A clean mixer has no built-in EQ (round 163): only the output row.
    pub clean_mixer: bool,
    pub folded: bool,
    pub view_width: i32,
    pub view_height: i32,
    pub scroll_bar_thickness: i32,
    pub choice: EqFoldChoice,
    /// The lowest edge of the selected effect's controls.
    pub selected_effect_bottom: i32,
}

impl Default for EqLayout {
    fn default() -> Self {
        Self {
            width: 0,
            height: 0,
            clean_mixer: false,
            folded: false,
            view_width: 0,
            view_height: 0,
            scroll_bar_thickness: 0,
            choice: EqFoldChoice::Automatic,
            selected_effect_bottom: 0,
        }
    }
}

impl EqLayout {
    pub fn eq_shown(&self) -> bool {
        !self.clean_mixer
    }

    /// The EQ + output section's height.
    pub fn below_height(&self, folded: bool) -> i32 {
        if !self.eq_shown() {
            return OUTPUT_ROW_HEIGHT + 8;
        }
        OUTPUT_ROW_HEIGHT + EQ_FOLD_BAR_HEIGHT + if folded { 4 } else { EQ_GRAPH_HEIGHT + EQ_KNOBS_HEIGHT + 14 }
    }

    /// The top of that section.
    pub fn bottom_top(&self) -> i32 {
        self.height - self.below_height(self.folded)
    }

    /// The EQ's title bar (a click folds / unfolds it).
    pub fn fold_bounds(&self) -> Rect {
        if !self.eq_shown() {
            return Rect::new(0, 0, 0, 0);
        }
        Rect::new(8, self.bottom_top(), self.width - 16, EQ_FOLD_BAR_HEIGHT)
    }

    /// The graph of the three bands.
    pub fn graph_bounds(&self) -> Rect {
        Rect::new(8, self.bottom_top() + EQ_FOLD_BAR_HEIGHT, self.width - 16 - 3 * 18 - 6, EQ_GRAPH_HEIGHT)
    }

    /// A band's gain fader right of the graph.
    pub fn fader_bounds(&self, band: i32) -> Rect {
        let graph = self.graph_bounds();
        Rect::new(right(graph) + 6 + band * 18, graph.y, 16, graph.h)
    }

    /// A band's knob under the graph (`what`: 1 frequency, 2 width).
    pub fn knob_bounds(&self, band: i32, what: i32) -> Rect {
        let fader = self.fader_bounds(band);
        Rect::new(fader.x + fader.w / 2 - 11, bottom(self.graph_bounds()) + 2 + (what - 1) * 22, 22, 22)
    }

    /// The insert's audio output row.
    pub fn output_bounds(&self) -> Rect {
        Rect::new(34, self.height - OUTPUT_ROW_HEIGHT - 2, self.width - 42, OUTPUT_ROW_HEIGHT - 8)
    }

    /// The height the panel needs with the EQ open or folded.
    pub fn needed_height(&self, folded: bool) -> i32 {
        self.selected_effect_bottom + 6 + self.below_height(folded)
    }

    /// Sizes the panel for a view of `w` x `h`: folds the EQ when both don't fit, then scrolls when even that doesn't.
    pub fn fit_to_view(&mut self, w: i32, h: i32, scroll_bar: i32) {
        self.view_width = w;
        self.view_height = h;
        self.scroll_bar_thickness = scroll_bar;
        self.refit();
    }

    pub fn refit(&mut self) {
        if self.view_width <= 0 || self.view_height <= 0 {
            return;
        }
        let folded = self.choice == EqFoldChoice::Folded
            || (self.choice == EqFoldChoice::Automatic && self.view_height < self.needed_height(false));
        let need = self.needed_height(folded);
        let scrolls = self.view_height < need;
        self.folded = folded;
        self.width = self.view_width - if scrolls { self.scroll_bar_thickness } else { 0 };
        self.height = self.view_height.max(need);
    }

    /// Where a band's handle sits in the graph.
    pub fn eq_handle(&self, hz: f32, gain_db: f32) -> (f32, f32) {
        let graph = self.graph_bounds();
        let (gx, gy, gw, gh) = ((graph.x + 4) as f32, (graph.y + 4) as f32, (graph.w - 8) as f32, (graph.h - 8) as f32);
        let hz = hz.clamp(EQ_MIN_HZ, EQ_MAX_HZ);
        let x = gx + gw * (hz / EQ_MIN_HZ).ln() / (EQ_MAX_HZ / EQ_MIN_HZ).ln();
        let y = gy + gh / 2.0 - gh * 0.5 * gain_db / EQ_RANGE_DB;
        (x, y)
    }

    /// The EQ control under a point (`eqParamBase - band * 3 - what`, `eqPointBase - band`), or 0.
    pub fn eq_control_at(&self, x: i32, y: i32, eq: &TrackEq) -> i32 {
        if self.folded || !self.eq_shown() {
            return 0;
        }
        for band in 0..3 {
            if contains(self.fader_bounds(band), x, y) {
                return EQ_PARAM_BASE - band * 3;
            }
            for what in 1..=2 {
                if contains(self.knob_bounds(band, what), x, y) {
                    return EQ_PARAM_BASE - band * 3 - what;
                }
            }
        }
        if contains(self.graph_bounds(), x, y) {
            // the nearest handle in the graph: FL's "Tweak band N"
            let mut best = 0;
            let mut best_distance = 1.0e9f32;
            for band in 0..3 {
                let (hx, hy) = self.eq_handle(eq.hz[band as usize], eq.gain_db[band as usize]);
                let d = ((hx - x as f32).powi(2) + (hy - y as f32).powi(2)).sqrt();
                if d < best_distance {
                    best_distance = d;
                    best = band;
                }
            }
            return EQ_POINT_BASE - best;
        }
        0
    }
}


impl SlotList {
    /// The "+" tab's menu items and whether each is enabled (LYNX's own: FL 2026.2 shows no way to take a slot away).
    pub fn add_tab_items(&self) -> [(AddTabItem, bool); 2] {
        [
            (AddTabItem::AddSlot, self.row_count < MAX_SLOTS),
            (AddTabItem::RemoveSlot, self.row_count > 1 && self.effect_in(self.row_count - 1) < 0),
        ]
    }

    /// The row under a drag of a slot's name: the first row in view holding the point, or -1.
    pub fn slot_drop_at(&self, x: i32, y: i32, width: i32) -> i32 {
        for row in self.first_row()..self.row_count {
            if contains(self.slot_bounds(row, width), x, y) {
                return row;
            }
        }
        -1
    }

    /// Where an effect dropped at the point goes: the effect in the slot under it (replaced), the empty row there, or
    /// the end of the chain. `None` when the insert is full and no slot is under the point.
    pub fn drop_target_at(&self, x: i32, y: i32, width: i32) -> Option<DropTarget> {
        let (mut target, mut empty_row) = (-1, -1);
        for row in 0..self.row_count {
            if contains(self.slot_bounds(row, width), x, y) {
                target = self.effect_in(row);
                empty_row = if target < 0 { row } else { -1 };
            }
        }
        if target < 0 && self.effects.len() as i32 >= MAX_SLOTS {
            return None;
        }
        Some(DropTarget { target, empty_row })
    }
}

/// A drop on the slot list: replace `target` (>= 0), or put it in `empty_row` (>= 0), else append.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct DropTarget {
    pub target: i32,
    pub empty_row: i32,
}

/// The "+" tab's menu.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AddTabItem {
    AddSlot,
    RemoveSlot,
}

/// A slot's title after the user typed a name in place: empty when it is empty or the effect's own name (then FL shows
/// the generated one).
pub fn rename_title(own_name: &str, typed: &str) -> String {
    let name = typed.trim();
    if name.is_empty() || name == own_name { String::new() } else { name.to_string() }
}

// --- the selected effect's editor: its knobs, the volume gate, the vocoder's bands, LYNX Tune's keys ----------

pub const GATE_STEPS: i32 = 32;
/// The Fruity Vocoder's band level strip spans 0...2 (1 = unchanged).
pub const MAX_BAND_LEVEL: f32 = 2.0;
/// `lynxtune::noteC`: the first of the 12 note switches (the order of `lynxtune::Param` in `core/LynxTune.h`).
/// shortcut: the value 13 follows that enum; take it from `lynx-core`'s LynxTune port when it exists.
pub const LYNX_TUNE_NOTE_C: i32 = 13;

/// A float rectangle (JUCE's Rectangle<float> rules).
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct RectF {
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub h: f32,
}

impl RectF {
    pub fn new(x: f32, y: f32, w: f32, h: f32) -> Self {
        Self { x, y, w, h }
    }

    pub fn contains(&self, x: f32, y: f32) -> bool {
        self.w > 0.0 && self.h > 0.0 && x >= self.x && x < self.x + self.w && y >= self.y && y < self.y + self.h
    }
}

impl From<Rect> for RectF {
    fn from(r: Rect) -> Self {
        Self::new(r.x as f32, r.y as f32, r.w as f32, r.h as f32)
    }
}

/// The knobs of the selected effect under the slot list, with FL's special views.
pub struct Editor<'a> {
    pub list: &'a SlotList,
    pub selected: i32,
    pub width: i32,
    /// The top of the EQ / output section (`EqLayout::bottom_top`).
    pub bottom_top: i32,
    /// The selected effect's parameters (`effectInfo (kind).params.size()`, the host's catalog).
    pub param_count: i32,
    /// `isSoundgoodizerApprox` of the selected effect.
    pub soundgoodizer_like: bool,
}

impl<'a> Editor<'a> {
    pub fn new(list: &'a SlotList, selected: i32, width: i32, bottom_top: i32, param_count: i32) -> Self {
        Self { list, selected, width, bottom_top, param_count, soundgoodizer_like: false }
    }

    pub fn slot(&self) -> Option<&'a EffectSlot> {
        if self.selected >= 0 { self.list.effects.get(self.selected as usize) } else { None }
    }

    pub fn kind(&self) -> Option<EffectKind> {
        self.slot().map(|s| s.kind)
    }

    pub fn gate_selected(&self) -> bool {
        self.kind() == Some(EffectKind::VolumeGate)
    }

    pub fn vocoder_selected(&self) -> bool {
        self.kind() == Some(EffectKind::Vocoder)
    }

    pub fn tune_selected(&self) -> bool {
        self.kind() == Some(EffectKind::LynxTune)
    }

    /// The knobs the selected effect shows: all of them, the rhythmic envelope's points in use, LYNX Tune's without the
    /// note switches (the keyboard strip has them).
    pub fn shown_params(&self) -> i32 {
        let Some(slot) = self.slot() else { return 0 };
        let all = self.param_count;
        match slot.kind {
            EffectKind::RhythmGain => all.min(2 + 3 * (slot.params[1] * 12.0).round() as i32),
            EffectKind::LynxTune => all.min(LYNX_TUNE_NOTE_C),
            _ => all,
        }
    }

    pub fn plugin_button_bounds(&self) -> Rect {
        Rect::new(20, self.list.slots_bottom(self.width) + 30, self.width - 40, 30)
    }

    /// A knob's bounds, laid out above `area_bottom`.
    pub fn knob_bounds_in(&self, param: i32, area_bottom: i32) -> Rect {
        let mut param = param;
        let mut top = self.list.slots_bottom(self.width) + 40;
        // many parameters (Effector: 12): 4 columns and shorter rows to fit the height
        let count = if !self.gate_selected() { self.shown_params() } else { 0 };
        let columns = if count > 9 { 4 } else { 3 };
        let w = (self.width - 16) / columns;
        let rows = ((count + columns - 1) / columns).max(1);
        let row_height = if count > 9 { ((area_bottom - top - 4) / rows).clamp(64, 86) } else { 86 };
        // volume gate: the 32 steps are bars; the knobs are mix / attack / release
        if self.gate_selected() {
            if param < GATE_STEPS {
                return Rect::new(0, 0, 0, 0);
            }
            param -= GATE_STEPS;
            top = bottom(self.gate_steps_bounds()) + 22;
        }
        if self.vocoder_selected() {
            top = bottom(self.band_levels_bounds()) + 22;
        }
        if self.tune_selected() {
            top = bottom(self.tune_keys_bounds()) + 22;
        }
        Rect::new(8 + (param % columns) * w, top + (param / columns) * row_height, w, row_height - 4)
    }

    /// The row above the selected effect's controls (the sidechain button's row).
    pub fn title_row_y(&self) -> i32 {
        let top = if self.gate_selected() {
            self.gate_steps_bounds().y
        } else if self.vocoder_selected() {
            self.band_levels_bounds().y
        } else if self.tune_selected() {
            self.tune_keys_bounds().y
        } else {
            self.knob_bounds(0).y
        };
        top - 28
    }

    pub fn knob_bounds(&self, param: i32) -> Rect {
        self.knob_bounds_in(param, self.bottom_top)
    }

    /// The lowest edge of the selected effect's controls.
    pub fn selected_effect_bottom(&self) -> i32 {
        let slots_end = self.list.slots_bottom(self.width);
        let mut low = slots_end + 64; // the effect's title row
        let Some(slot) = self.slot() else { return low };
        if slot.kind == EffectKind::Plugin || self.soundgoodizer_like {
            return low.max(bottom(self.plugin_button_bounds()) + 34 + 40);
        }
        if matches!(slot.kind, EffectKind::ParametricEq | EffectKind::FacetEq) {
            return low.max(bottom(self.plugin_button_bounds()) + 10 + 120);
        }
        if slot.kind == EffectKind::Parallel {
            return low.max(self.knob_bounds_in(0, 0).y - 28 + 20 + 22 * slot.branches.len() as i32);
        }
        let count = if self.gate_selected() { 35 } else { self.shown_params() };
        for p in 0..count {
            let r = self.knob_bounds_in(p, 0); // (tight grids at their shortest rows)
            if !r.is_empty() {
                low = low.max(r.y + (r.h - 30).clamp(30, 44) + 32); // knob, name, value
            }
        }
        low
    }

    /// The volume gate's 32 step bars.
    pub fn gate_steps_bounds(&self) -> Rect {
        Rect::new(10, self.list.slots_bottom(self.width) + 40, self.width - 20, 90)
    }

    /// The step and its level under a point of the gate's bars.
    pub fn gate_step_at(&self, x: i32, y: i32) -> (i32, f32) {
        let area = self.gate_steps_bounds();
        let step = ((x - area.x) * GATE_STEPS / area.w.max(1)).clamp(0, GATE_STEPS - 1);
        let value = ((bottom(area) - y) as f32 / area.h as f32).clamp(0.0, 1.0);
        (step, value)
    }

    /// The Fruity Vocoder's bands for its first parameter (4 << 0...5 = 4...128).
    pub fn vocoder_bands(&self) -> i32 {
        let Some(slot) = self.slot() else { return 0 };
        4 << ((slot.params[0] * 5.0).round() as i32).clamp(0, 5)
    }

    /// The vocoder's band level bars.
    pub fn band_levels_bounds(&self) -> Rect {
        Rect::new(10, self.list.slots_bottom(self.width) + 40, self.width - 20, 70)
    }

    /// The band and its level under a point of the vocoder's bars (the unchanged level snaps).
    pub fn band_level_at(&self, x: i32, y: i32) -> Option<(i32, f32)> {
        if !self.vocoder_selected() {
            return None;
        }
        let bands = self.vocoder_bands();
        let area = self.band_levels_bounds();
        let band = ((x - area.x) * bands / area.w.max(1)).clamp(0, bands - 1);
        let mut level = (MAX_BAND_LEVEL * (bottom(area) - y) as f32 / area.h as f32).clamp(0.0, MAX_BAND_LEVEL);
        if (level - 1.0).abs() < 0.04 {
            level = 1.0;
        }
        Some((band, level))
    }

    /// LYNX Tune's note keyboard.
    pub fn tune_keys_bounds(&self) -> Rect {
        Rect::new(10, self.list.slots_bottom(self.width) + 40, self.width - 20, 54)
    }

    /// A key of that keyboard: an octave, white keys in a row, black keys on top (pitch class 0 = C).
    pub fn tune_key_rect(&self, pc: i32) -> RectF {
        const WHITE_INDEX: [i32; 12] = [0, -1, 1, -1, 2, 3, -1, 4, -1, 5, -1, 6];
        const BLACK_AT: [f32; 12] = [0.0, 1.0, 0.0, 2.0, 0.0, 0.0, 4.0, 0.0, 5.0, 0.0, 6.0, 0.0];
        let area: RectF = self.tune_keys_bounds().into();
        let w = area.w / 7.0;
        let pc = pc.rem_euclid(12) as usize;
        if WHITE_INDEX[pc] >= 0 {
            RectF::new(area.x + WHITE_INDEX[pc] as f32 * w, area.y, w, area.h)
        } else {
            RectF::new(area.x + BLACK_AT[pc] * w - w * 0.3, area.y, w * 0.6, area.h * 0.58)
        }
    }

    /// The pitch class under a point of the keyboard (the black keys lie on top), or None.
    pub fn tune_key_at(&self, x: f32, y: f32) -> Option<i32> {
        for pc in [1, 3, 6, 8, 10] {
            if self.tune_key_rect(pc).contains(x, y) {
                return Some(pc);
            }
        }
        for pc in 0..12 {
            if self.tune_key_rect(pc).contains(x, y) {
                return Some(pc);
            }
        }
        None
    }

    /// The parameter a click on the keyboard toggles (`lynxtune::noteC + pc`).
    pub fn tune_toggle_param(&self, pc: i32) -> i32 {
        LYNX_TUNE_NOTE_C + pc
    }

    /// The sidechain button on the effect's title row (`EffectsPanel::sidechainButtonBounds`): empty for the
    /// EQ / parallel / soundgoodizer-like slots and for effects that take no sidechain; under the plugin's name
    /// for a hosted plugin, else left of the Editor button (or the panel edge), at least 60 px wide.
    /// `track` is the panel's insert (< 0: none), `takes_sidechain` the host's
    /// `pluginheader::takesSidechain`, `can_open_native` `NativeEffectWindows::canOpen` of the slot.
    pub fn sidechain_button_bounds(&self, track: i32, takes_sidechain: bool, can_open_native: bool) -> Rect {
        let Some(slot) = self.slot() else { return Rect::new(0, 0, 0, 0) };
        if track < 0 {
            return Rect::new(0, 0, 0, 0);
        }
        if matches!(slot.kind, EffectKind::FacetEq | EffectKind::ParametricEq | EffectKind::Parallel) || self.soundgoodizer_like {
            return Rect::new(0, 0, 0, 0); // Facet EQ has its own picker on its curve page
        }
        if !takes_sidechain {
            return Rect::new(0, 0, 0, 0);
        }
        if slot.kind == EffectKind::Plugin {
            let button = self.plugin_button_bounds();
            return Rect::new(button.x, bottom(button) + 38, button.w, 22);
        }
        let editor_button = slot.kind != EffectKind::VolumeGate && !self.vocoder_selected() && can_open_native;
        let right = if editor_button { self.editor_button_bounds().x - 6 } else { self.width - 10 };
        let width = 130.min((right - 90).max(0));
        if width < 60 {
            Rect::new(0, 0, 0, 0)
        } else {
            Rect::new(right - width, self.title_row_y(), width, 20)
        }
    }

    /// The knob under a point, or -1 (the gate's steps start at 32; a parametric EQ is edited in its window).
    pub fn knob_at(&self, x: i32, y: i32) -> i32 {
        let Some(slot) = self.slot() else { return -1 };
        if matches!(slot.kind, EffectKind::ParametricEq | EffectKind::FacetEq) {
            return -1;
        }
        let count = self.shown_params();
        let mut i = if self.gate_selected() { GATE_STEPS } else { 0 };
        while i < count {
            if contains(self.knob_bounds(i), x, y) {
                return i;
            }
            i += 1;
        }
        -1
    }
}

// --- the editor area beyond the knob grid: gate patterns, the vocoder's band menu, the press routing ------

/// The volume gate's ready-made patterns (`EffectsPanel::showGatePatterns`, like Gross Beat's slots): the level
/// of step `i` of the 32.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum GatePattern {
    AllOpen,
    HalfBeatGate,
    OneBeatGate,
    Offbeat,
    SidechainRamp,
    TranceGate,
    FadeIn,
    FadeOut,
}

impl GatePattern {
    pub const ALL: [GatePattern; 8] = [
        Self::AllOpen,
        Self::HalfBeatGate,
        Self::OneBeatGate,
        Self::Offbeat,
        Self::SidechainRamp,
        Self::TranceGate,
        Self::FadeIn,
        Self::FadeOut,
    ];

    pub fn name(self) -> &'static str {
        match self {
            Self::AllOpen => "All open",
            Self::HalfBeatGate => "1/2 beat gate",
            Self::OneBeatGate => "1 beat gate",
            Self::Offbeat => "Offbeat",
            Self::SidechainRamp => "Sidechain (ramp per beat)",
            Self::TranceGate => "Trance gate",
            Self::FadeIn => "Fade-in over the bar",
            Self::FadeOut => "Fade-out over the bar",
        }
    }

    pub fn level(self, i: i32) -> f32 {
        match self {
            Self::AllOpen => 1.0,
            Self::HalfBeatGate => if i % 4 < 2 { 1.0 } else { 0.0 },
            Self::OneBeatGate => if i % 8 < 4 { 1.0 } else { 0.0 },
            Self::Offbeat => if i % 8 >= 4 { 1.0 } else { 0.0 },
            Self::SidechainRamp => (0.15 + (i % 8) as f32 / 5.0).min(1.0),
            Self::TranceGate => if i % 4 == 3 { 0.0 } else if i % 16 >= 12 { 0.4 } else { 1.0 },
            Self::FadeIn => (i + 1) as f32 / 32.0,
            Self::FadeOut => 1.0 - i as f32 / 32.0,
        }
    }

    /// Writes the 32 steps into the gate's first parameters.
    pub fn apply_to(self, params: &mut [f32]) {
        for (i, p) in params.iter_mut().take(GATE_STEPS as usize).enumerate() {
            *p = self.level(i as i32);
        }
    }
}

/// The vocoder band levels' right-click menu (`EffectsPanel::showBandLevelMenu`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BandLevelMenu {
    Reset,
    Brighter,
    Darker,
}

impl BandLevelMenu {
    pub const ALL: [BandLevelMenu; 3] = [Self::Reset, Self::Brighter, Self::Darker];

    pub fn name(self) -> &'static str {
        match self {
            Self::Reset => "Reset band levels",
            Self::Brighter => "Brighter (tilt up)",
            Self::Darker => "Darker (tilt down)",
        }
    }

    /// Band `k` of `n` at this menu's level (1 = unchanged).
    pub fn level(self, k: i32, n: i32) -> f32 {
        let tilt = k as f32 / (n - 1).max(1) as f32;
        match self {
            Self::Reset => 1.0,
            Self::Brighter => 0.5 + tilt,
            Self::Darker => 1.5 - tilt,
        }
    }

    /// Applies the menu to every band level.
    pub fn apply_to_levels(self, levels: &mut [f32]) {
        let n = levels.len() as i32;
        for (k, level) in levels.iter_mut().enumerate() {
            *level = self.level(k as i32, n);
        }
    }
}

/// What a press in the selected effect's editor area starts (the tail of `EffectsPanel::mouseDown` beyond
/// the slot list): a window button, a special strip, or a knob (the caller then applies popup / reset / drag).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum EditorPress {
    None,
    PluginWindow,
    EqWindow,
    FacetEqWindow,
    NativeEditor,
    BandLevelMenu,
    BandLevelDrag,
    GatePatterns,
    GateStepDrag,
    TuneToggle(i32),
    Knob(i32),
}

impl<'a> Editor<'a> {
    /// The "Editor" button on the effect's title row (empty when there is none: a gate / vocoder).
    pub fn editor_button_bounds(&self) -> Rect {
        let y = if self.tune_selected() { self.tune_keys_bounds().y } else { self.knob_bounds(0).y };
        Rect::new(self.width - 96, y - 29, 86, 20)
    }

    /// The press at `(x, y)` in the editor area, in `mouseDown`'s order. `can_open_native` is the host's
    /// `NativeEffectWindows::canOpen` for the selected effect.
    pub fn press_at(&self, x: i32, y: i32, popup: bool, can_open_native: bool) -> EditorPress {
        let Some(slot) = self.slot() else { return EditorPress::None };
        let button = self.plugin_button_bounds();
        let tall_button = Rect::new(button.x, button.y, button.w, 170); // pluginButtonBounds().withHeight(170)
        match slot.kind {
            EffectKind::Plugin if contains(button, x, y) => return EditorPress::PluginWindow,
            EffectKind::ParametricEq if contains(tall_button, x, y) => return EditorPress::EqWindow,
            EffectKind::FacetEq if contains(tall_button, x, y) => return EditorPress::FacetEqWindow,
            _ => {}
        }
        if self.soundgoodizer_like && contains(button, x, y) {
            return EditorPress::NativeEditor;
        }
        if slot.kind != EffectKind::VolumeGate
            && !self.vocoder_selected()
            && can_open_native
            && contains(self.editor_button_bounds(), x, y)
        {
            return EditorPress::NativeEditor;
        }
        if self.vocoder_selected() && contains(self.band_levels_bounds(), x, y) {
            return if popup { EditorPress::BandLevelMenu } else { EditorPress::BandLevelDrag };
        }
        if self.tune_selected() && contains(self.tune_keys_bounds(), x, y) {
            return self.tune_key_at(x as f32, y as f32).map_or(EditorPress::None, EditorPress::TuneToggle);
        }
        if self.gate_selected() && contains(self.gate_steps_bounds(), x, y) {
            return if popup { EditorPress::GatePatterns } else { EditorPress::GateStepDrag };
        }
        let knob = self.knob_at(x, y);
        if knob >= 0 { EditorPress::Knob(knob) } else { EditorPress::None }
    }
}

// --- FL's FX slot menu (its items, order and greyed / ticked states) ------------------------------------

/// An item of the slot's menu, in FL's order.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SlotMenuItem {
    Replace,
    Delete,
    Patcherize,
    PatcherizeAll,
    Presets,
    BrowsePresets,
    SavePresetAs,
    AddToPluginDatabase,
    DisplayPresetName,
    StoreInSpareState,
    FlipWithSpareState,
    LinkAllParameters,
    BrowseParameters,
    AllowThreadedProcessing,
    SmartDisable,
    MoveUp,
    MoveDown,
    ViewEditor,
    RenameColorIcon,
    ChangeColor,
    RandomColor,
    ChangeIcon,
    Scaling,
    Help,
    HotSwap,
    AudioEditor,
    ModulatorFrom,
    CarrierFrom,
    SidechainFrom,
    SourceSample,
    AbCompare,
    GroupIntoRack,
    GroupAllIntoRack,
    Ungroup,
    BypassAllSubstitutes,
    ReloadCrashedPlugin,
    Processing,
    PatcherParameters,
    StoreCurrentAsB,
    SwapWithB,
    ForgetB,
    SampleName,
    ChooseSample,
    RemoveSample,
}

/// What the slot's menu needs to know.
#[derive(Clone, Copy, Debug)]
pub struct SlotMenuState {
    pub is_plugin: bool,
    pub has_live_plugin: bool,
    pub can_patcherize: bool,
    pub can_patcherize_all: bool,
    pub has_presets: bool,
    pub can_locate_presets: bool,
    pub can_save_preset: bool,
    pub has_plugin_id: bool,
    pub favourite: bool,
    pub has_spare: bool,
    pub has_parameter_targets: bool,
    pub can_browse_parameters: bool,
    pub threaded: bool,
    pub smart_disable: bool,
    pub editor_open: bool,
    pub on_hot_swap: bool,
    pub takes_sidechain: bool,
    pub kind: EffectKind,
    pub sample_path_empty: bool,
    pub is_substitute: bool,
    pub plugin_down: bool,
    pub is_rack: bool,
    pub can_ungroup: bool,
}

impl Default for SlotMenuState {
    fn default() -> Self {
        Self {
            is_plugin: false,
            has_live_plugin: false,
            can_patcherize: false,
            can_patcherize_all: false,
            has_presets: false,
            can_locate_presets: false,
            can_save_preset: false,
            has_plugin_id: false,
            favourite: false,
            has_spare: false,
            has_parameter_targets: false,
            can_browse_parameters: false,
            threaded: false,
            smart_disable: false,
            editor_open: false,
            on_hot_swap: false,
            takes_sidechain: false,
            kind: EffectKind::Eq,
            sample_path_empty: true,
            is_substitute: false,
            plugin_down: false,
            is_rack: false,
            can_ungroup: false,
        }
    }
}

/// A line of the menu: an item (enabled, ticked), a section header or a separator.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SlotMenuRow {
    Separator,
    Header(&'static str),
    Item { item: SlotMenuItem, enabled: bool, ticked: bool },
}

impl SlotMenuRow {
    fn item(item: SlotMenuItem, enabled: bool, ticked: bool) -> Self {
        Self::Item { item, enabled, ticked }
    }
}

/// FL's FX slot menu: its items in FL's order, greyed when a mixer slot can't do them in LYNX (never left out), then
/// LYNX's own under a line. The callbacks and submenus are the host's.
pub fn slot_menu(s: &SlotMenuState) -> Vec<SlotMenuRow> {
    use SlotMenuItem::*;
    let mut m = Vec::new();
    m.push(SlotMenuRow::item(Replace, true, false));
    m.push(SlotMenuRow::item(Delete, true, false));
    m.push(SlotMenuRow::Separator);
    m.push(SlotMenuRow::item(Patcherize, s.can_patcherize, false));
    m.push(SlotMenuRow::item(PatcherizeAll, s.can_patcherize_all, false));
    m.push(SlotMenuRow::Header("Presets"));
    m.push(SlotMenuRow::item(Presets, s.has_presets, false));
    m.push(SlotMenuRow::item(BrowsePresets, s.is_plugin && s.has_live_plugin && s.can_locate_presets, false));
    m.push(SlotMenuRow::item(SavePresetAs, s.can_save_preset, false));
    m.push(SlotMenuRow::item(AddToPluginDatabase, s.is_plugin && s.has_plugin_id, s.is_plugin && s.favourite));
    m.push(SlotMenuRow::item(DisplayPresetName, false, true));
    m.push(SlotMenuRow::Header("Spare state"));
    m.push(SlotMenuRow::item(StoreInSpareState, true, false));
    m.push(SlotMenuRow::item(FlipWithSpareState, s.has_spare, false));
    m.push(SlotMenuRow::Header("Parameters"));
    m.push(SlotMenuRow::item(LinkAllParameters, s.has_parameter_targets, false));
    m.push(SlotMenuRow::item(BrowseParameters, s.can_browse_parameters, false));
    m.push(SlotMenuRow::Header("CPU"));
    m.push(SlotMenuRow::item(AllowThreadedProcessing, s.is_plugin, s.is_plugin && s.threaded));
    m.push(SlotMenuRow::item(SmartDisable, true, s.smart_disable));
    m.push(SlotMenuRow::Separator);
    m.push(SlotMenuRow::item(MoveUp, true, false));
    m.push(SlotMenuRow::item(MoveDown, true, false));
    m.push(SlotMenuRow::Separator);
    m.push(SlotMenuRow::item(ViewEditor, true, s.editor_open));
    m.push(SlotMenuRow::item(RenameColorIcon, false, false));
    m.push(SlotMenuRow::item(ChangeColor, false, false));
    m.push(SlotMenuRow::item(RandomColor, false, false));
    m.push(SlotMenuRow::item(ChangeIcon, false, false));
    m.push(SlotMenuRow::Separator);
    m.push(SlotMenuRow::item(Scaling, false, false));
    m.push(SlotMenuRow::item(Help, !s.is_plugin, false));
    // LYNX's own
    m.push(SlotMenuRow::Separator);
    if s.on_hot_swap {
        m.push(SlotMenuRow::item(HotSwap, true, false));
    }
    m.push(SlotMenuRow::item(AudioEditor, true, false));
    if matches!(s.kind, EffectKind::Vocoder | EffectKind::Vocodex) {
        m.push(SlotMenuRow::item(ModulatorFrom, true, false));
        m.push(SlotMenuRow::item(CarrierFrom, true, false));
    } else if s.takes_sidechain {
        m.push(SlotMenuRow::item(SidechainFrom, true, false));
    }
    if matches!(s.kind, EffectKind::Newtone | EffectKind::Newtime) {
        m.push(SlotMenuRow::item(SourceSample, true, false));
    }
    m.push(SlotMenuRow::item(AbCompare, true, false));
    if s.is_substitute {
        m.push(SlotMenuRow::item(BypassAllSubstitutes, true, false));
    }
    if s.is_plugin {
        m.push(SlotMenuRow::item(ReloadCrashedPlugin, s.plugin_down, false));
        m.push(SlotMenuRow::item(Processing, s.has_live_plugin, false));
    }
    if s.kind == EffectKind::Patcher {
        m.push(SlotMenuRow::item(PatcherParameters, true, false));
    }
    m.push(SlotMenuRow::Separator);
    m.push(SlotMenuRow::item(GroupIntoRack, s.can_patcherize, false));
    m.push(SlotMenuRow::item(GroupAllIntoRack, s.can_patcherize_all, false));
    if s.is_rack {
        m.push(SlotMenuRow::item(Ungroup, s.can_ungroup, false));
    }
    m
}

// --- the panel's decisions as data behind the host ---------------------------------------------------

/// Where a slot's editor opens.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum EditorWindow {
    Plugin,
    ParametricEq,
    /// A built-in effect's window (`NativeEffectWindows`).
    Native,
}

/// What a click on a slot asks the host to do.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SlotAction {
    OpenWindow { slot: i32, window: EditorWindow },
    CloseWindow { slot: i32 },
}

/// The host's state the panel's decisions read (the windows, the effect catalog, the spare states).
pub trait PanelHost {
    /// Whether the slot's effect has a native window here.
    fn can_open_native(&self, slot: i32) -> bool;
    /// Whether the slot's window is open now.
    fn window_open(&self, slot: i32) -> bool;
    /// Closes the slot's window: true when one was open and is now closed.
    fn close_window(&self, slot: i32) -> bool;
    /// The kind of the slot's stored spare state, when it has one.
    fn spare_kind(&self, slot: i32) -> Option<EffectKind>;
}

/// `openEditor`: the window of an effect (`None`: it has none here).
pub fn open_editor(kind: EffectKind, slot: i32, host: &dyn PanelHost) -> Option<SlotAction> {
    let window = match kind {
        EffectKind::Plugin => EditorWindow::Plugin,
        EffectKind::ParametricEq => EditorWindow::ParametricEq,
        _ if host.can_open_native(slot) => EditorWindow::Native,
        _ => return None,
    };
    Some(SlotAction::OpenWindow { slot, window })
}

/// `toggleEditor`: FL's click on the slot's name shows its editor, or hides it when it shows.
pub fn toggle_editor(kind: EffectKind, slot: i32, host: &dyn PanelHost) -> Option<SlotAction> {
    if kind == EffectKind::Plugin {
        return Some(if host.window_open(slot) {
            SlotAction::CloseWindow { slot }
        } else {
            SlotAction::OpenWindow { slot, window: EditorWindow::Plugin }
        });
    }
    if host.close_window(slot) { None } else { open_editor(kind, slot, host) }
}

/// Whether the slot has a spare state of its own kind (the A/B menu's Swap / Forget).
pub fn has_spare(slot: i32, kind: EffectKind, host: &dyn PanelHost) -> bool {
    host.spare_kind(slot) == Some(kind)
}

/// The slot menu's submenus.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Submenu {
    AbCompare,
    SourceSample,
}

/// A submenu's rows (the A/B compare's, the source sample's).
pub fn submenu_rows(menu: Submenu, s: &SlotMenuState) -> Vec<SlotMenuRow> {
    use SlotMenuItem::*;
    match menu {
        Submenu::AbCompare => vec![
            SlotMenuRow::item(StoreCurrentAsB, true, false),
            SlotMenuRow::item(SwapWithB, s.has_spare, false),
            SlotMenuRow::item(ForgetB, s.has_spare, false),
        ],
        Submenu::SourceSample => vec![
            SlotMenuRow::item(SampleName, false, false),
            SlotMenuRow::item(ChooseSample, true, false),
            SlotMenuRow::item(RemoveSample, !s.sample_path_empty, false),
        ],
    }
}

/// What the wheel over an EQ control does (round 190oa: FL's wheel over a band changes its level, Ctrl keeps LYNX's
/// width).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum EqWheelAction {
    Level { band: i32 },
    Param { control: i32 },
}

pub fn eq_wheel_action(control: i32, ctrl: bool) -> Option<EqWheelAction> {
    if is_eq_point(control) {
        let band = EQ_POINT_BASE - control;
        if !ctrl {
            return Some(EqWheelAction::Level { band });
        }
        return Some(EqWheelAction::Param { control: EQ_PARAM_BASE - band * 3 - 2 });
    }
    if is_eq_param(control) { Some(EqWheelAction::Param { control }) } else { None }
}

/// A band's level after one wheel notch: 0.8 dB, clamped to the EQ's range and rounded to 0.1 dB.
pub fn eq_level_after(now_db: f32, delta_y: f32, reversed: bool) -> f32 {
    let step = if delta_y > 0.0 { 0.8 } else { -0.8 } * if reversed { -1.0 } else { 1.0 };
    (((now_db + step) * 10.0).round() / 10.0).clamp(-EQ_RANGE_DB, EQ_RANGE_DB)
}

// --- a press on a slot row ---------------------------------------------------------------------------

/// FL's dry/wet knob of a slot (the C++ `mixParam`).
pub const MIX_PARAM: i32 = -2;

/// What a press on the slot list starts.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SlotPress {
    None,
    /// An empty row: the add-effect menu (the effect lands there).
    AddMenu { row: i32 },
    /// A middle-click on an empty row: the effect search at once.
    SlotSearch { row: i32 },
    /// The slot's options arrow.
    Arrow { slot: i32 },
    /// A middle-click on a filled slot: FL's in-place "Plugin name" box.
    Rename { slot: i32 },
    /// The slot's dry/wet knob.
    Mix { slot: i32 },
    /// Alt+click: delete the effect (the LYNX extra).
    Delete { slot: i32 },
    /// A right-click (or Shift+click): the slot's menu.
    Menu { slot: i32 },
    /// Shift+click on the LED: lock / unlock the state.
    LedLock { slot: i32 },
    /// Ctrl / Alt+click on the LED: solo / unsolo.
    LedSolo { slot: i32 },
    /// The LED: bypass.
    Led { slot: i32 },
    /// The slot's name: dragging it moves the effect (a click shows its window).
    DragSlot { slot: i32 },
}

/// The press on a slot row (the C++ `EffectsPanel::mouseDown`'s row part). `alt_click_deletes` is the LYNX extra
/// "mixer.altClickDeletes".
pub fn slot_press(list: &SlotList, x: i32, y: i32, width: i32, mods: ModmapFl, alt_click_deletes: bool) -> SlotPress {
    for row in 0..list.row_count {
        if !contains(list.slot_bounds(row, width), x, y) {
            continue;
        }
        let i = list.effect_in(row);
        if i < 0 {
            if mods.middle && !mods.left && !mods.right {
                return SlotPress::SlotSearch { row };
            }
            return SlotPress::AddMenu { row };
        }
        if contains(list.arrow_bounds(row, width), x, y) {
            return SlotPress::Arrow { slot: i };
        }
        if mods.middle && !mods.left && !mods.right {
            return SlotPress::Rename { slot: i };
        }
        if contains(list.mix_bounds(row, width), x, y) {
            return SlotPress::Mix { slot: i };
        }
        let on_led = contains(list.led_bounds(row, width), x, y);
        if alt_click_deletes && mods.alt && mods.left && !mods.shift && !mods.ctrl && !on_led {
            return SlotPress::Delete { slot: i };
        }
        if mods.popup || (mods.shift && !on_led) {
            return SlotPress::Menu { slot: i };
        }
        if on_led && mods.shift {
            return SlotPress::LedLock { slot: i };
        }
        if on_led && (mods.ctrl || mods.alt) {
            return SlotPress::LedSolo { slot: i };
        }
        if on_led {
            return SlotPress::Led { slot: i };
        }
        return SlotPress::DragSlot { slot: i };
    }
    SlotPress::None
}

// --- the A/B spare states and the source sample -------------------------------------------------------

use std::collections::HashMap;

/// The panel's A/B compare: a spare state per (insert, slot), swapped with the live one on request (not saved).
#[derive(Clone, Debug, Default)]
pub struct SpareStates(HashMap<(i32, i32), EffectSlot>);

impl SpareStates {
    /// "Store the current settings as B" (also FL's "Store in spare state").
    pub fn store(&mut self, track: i32, slot: i32, state: EffectSlot) {
        self.0.insert((track, slot), state);
    }

    pub fn get(&self, track: i32, slot: i32) -> Option<&EffectSlot> {
        self.0.get(&(track, slot))
    }

    /// Whether the spare is the slot's kind (the menu's Swap / Forget are enabled).
    pub fn has(&self, track: i32, slot: i32, kind: EffectKind) -> bool {
        self.get(track, slot).map(|s| s.kind == kind).unwrap_or(false)
    }

    /// "Flip with spare state" / "Swap with B": the spare becomes the current one, the current the spare; the
    /// effect keeps its on/off LED (FL). None when there is no spare.
    pub fn flip(&mut self, track: i32, slot: i32, current: EffectSlot) -> Option<EffectSlot> {
        let stored = self.0.get(&(track, slot))?.clone();
        self.0.insert((track, slot), current);
        let mut back = stored;
        back.enabled = self.0[&(track, slot)].enabled;
        Some(back)
    }

    /// "Forget B".
    pub fn forget(&mut self, track: i32, slot: i32) {
        self.0.remove(&(track, slot));
    }
}

/// The source sample of Newtone / Newtime (the plugin's slave-mode sample).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct SourceSample {
    pub path: String,
}

impl SourceSample {
    pub fn new(path: &str) -> Self {
        Self { path: path.to_string() }
    }

    pub fn file_name(&self) -> Option<&str> {
        if self.path.is_empty() { None } else { self.path.rsplit(['/', '\\']).next() }
    }

    /// The submenu's rows: the current sample's name (disabled), Choose..., Remove.
    pub fn menu_rows(&self) -> Vec<SlotMenuRow> {
        vec![
            SlotMenuRow::item(SlotMenuItem::SampleName, false, false),
            SlotMenuRow::item(SlotMenuItem::ChooseSample, true, false),
            SlotMenuRow::item(SlotMenuItem::RemoveSample, !self.path.is_empty(), false),
        ]
    }

    pub fn choose(&mut self, path: &str) {
        self.path = path.to_string();
    }

    pub fn remove(&mut self) {
        self.path.clear();
    }
}

// --- the EQ window's gestures -------------------------------------------------------------------------

/// A press on the EQ's title bar: the right button bypasses it, a left click folds / unfolds it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FoldPress {
    ToggleBypass,
    ToggleFold,
}

pub fn fold_press(popup: bool) -> FoldPress {
    if popup { FoldPress::ToggleBypass } else { FoldPress::ToggleFold }
}

/// The user's choice after a click on the title bar: once it is set the EQ stops folding on its own.
pub fn fold_click(folded: bool) -> EqFoldChoice {
    if folded { EqFoldChoice::Open } else { EqFoldChoice::Folded }
}

impl EqLayout {
    /// A left drag in the graph: the band's frequency (log) and level.
    pub fn eq_from_graph(&self, x: i32, y: i32) -> (f32, f32) {
        let graph = self.graph_bounds();
        let (gx, gy, gw, gh) = ((graph.x + 4) as f32, (graph.y + 4) as f32, (graph.w - 8) as f32, (graph.h - 8) as f32);
        let fx = ((x as f32 - gx) / gw).clamp(0.0, 1.0);
        let hz = (EQ_MIN_HZ * (EQ_MAX_HZ / EQ_MIN_HZ).powf(fx)).round().clamp(10.0, 16_000.0);
        let db = (((gy + gh / 2.0 - y as f32) / (gh * 0.5) * EQ_RANGE_DB * 10.0).round() / 10.0).clamp(-EQ_RANGE_DB, EQ_RANGE_DB);
        (hz, db)
    }

    /// A right drag on a band's handle: its level alone, from the press (its y and dB).
    pub fn eq_level_drag(&self, from_y: f32, from_db: f32, y: f32) -> f32 {
        let graph = self.graph_bounds();
        let gh = (graph.h - 8) as f32;
        (((from_db + (from_y - y) / (gh * 0.5) * EQ_RANGE_DB) * 10.0).round() / 10.0).clamp(-EQ_RANGE_DB, EQ_RANGE_DB)
    }
}

/// The 3-band strip EQ value as a 0..1 knob/fader position (`MixerComponent.cpp`'s `eqToValue`).
/// `what`: 0 gain, 1 frequency, 2 width.
pub fn eq_to_value(eq: &TrackEq, band: i32, what: i32) -> f32 {
    let b = (band.max(0) as usize).min(2);
    match what {
        0 => (eq.gain_db[b] + EQ_RANGE_DB) / (2.0 * EQ_RANGE_DB),
        1 => (eq.hz[b] / 10.0).ln() / 1600.0f32.ln(),
        _ => eq.width[b],
    }
}

/// The 3-band EQ's band names (`eqBandNames`).
pub const EQ_BAND_NAMES: [&str; 3] = ["Low shelf", "Peak", "High shelf"];

/// The band's graph colour (`eqBandColour`): any band past the peak is the high shelf's blue.
pub fn eq_band_colour(band: i32) -> u32 {
    match band {
        0 => 0xFFE0A33A,
        1 => 0xFF5FC27E,
        _ => 0xFF5B9BE6,
    }
}

/// The EQ's response at `hz` (dB), with the filters the mixer runs (`eqResponseDb`; a band at 0 dB is not
/// processed, like FL). Band frequencies are capped at 45 % of the sample rate, as in `applyTrackEq`.
pub fn eq_response_db(eq: &TrackEq, hz: f64, sample_rate: f64) -> f32 {
    let cap = sample_rate * 0.45;
    let mut bands = [lynx_dsp::Biquad::new(); 3];
    bands[0].shelf(sample_rate, (eq.hz[0] as f64).min(cap), eq.gain_db[0] as f64, false, TrackEq::shelf_slope(eq.width[0]));
    bands[1].peaking(sample_rate, (eq.hz[1] as f64).min(cap), TrackEq::peak_q(eq.width[1]), eq.gain_db[1] as f64);
    bands[2].shelf(sample_rate, (eq.hz[2] as f64).min(cap), eq.gain_db[2] as f64, true, TrackEq::shelf_slope(eq.width[2]));
    let w = std::f64::consts::TAU * hz / sample_rate;
    // z1 = polar(1, -w), z2 = polar(1, -2w), as (real, imag) pairs
    let z1 = (w.cos(), -w.sin());
    let z2 = ((2.0 * w).cos(), -(2.0 * w).sin());
    let mut db = 0.0f64;
    for (b, f) in bands.iter().enumerate() {
        if eq.gain_db[b] == 0.0 {
            continue; // a band at 0 dB is not processed (like FL)
        }
        let num = (f.b0 + f.b1 * z1.0 + f.b2 * z2.0, f.b1 * z1.1 + f.b2 * z2.1);
        let den = (1.0 + f.a1 * z1.0 + f.a2 * z2.0, f.a1 * z1.1 + f.a2 * z2.1);
        // h = num / den (complex division, as in the C++), then |h|
        let d = den.0 * den.0 + den.1 * den.1;
        let h = ((num.0 * den.0 + num.1 * den.1) / d, (num.1 * den.0 - num.0 * den.1) / d);
        db += 20.0 * h.0.hypot(h.1).max(1e-9).log10();
    }
    db as f32
}

/// Applies a 0..1 knob/fader position to the 3-band strip EQ (`MixerComponent.cpp`'s `eqFromValue`).
/// `what`: 0 gain, 1 frequency, 2 width.
pub fn eq_from_value(eq: &mut TrackEq, band: i32, what: i32, value: f32) {
    let b = (band.max(0) as usize).min(2);
    let v = value.clamp(0.0, 1.0);
    match what {
        0 => eq.gain_db[b] = ((v * 2.0 * EQ_RANGE_DB - EQ_RANGE_DB) * 10.0).round() / 10.0,
        1 => eq.hz[b] = (10.0 * 1600.0f32.powf(v)).round(),
        _ => eq.width[b] = v,
    }
}

// --- the parametric EQ window's pure view (`ui/ParametricEqEditor.h`'s `peqview`, over `core/Effects.h`'s `peq`) --

/// The parametric EQ's bands and parameter layout: `band * 4 + field` (0 type, 1 freq, 2 gain, 3 Q).
pub const PEQ_BANDS: i32 = 7;
pub const PEQ_OUTPUT_PARAM: i32 = 28;
pub const PEQ_SLOPE_PARAM: i32 = 29;
/// `peqfl::lawParam`: which law the slot runs (0 LYNX, 0.5 PEQ 2, 1 PEQ 1).
pub const PEQ_LAW_PARAM: usize = 36;

pub fn peq_param(band: i32, field: i32) -> i32 {
    band * 4 + field
}

fn peq_at(params: &[f32], index: i32) -> f32 {
    params.get(index.max(0) as usize).copied().unwrap_or(0.0)
}

/// A band's type (`peq::BandType`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PeqBandType {
    Off,
    Peak,
    LowShelf,
    HighShelf,
    LowCut,
    HighCut,
    BandPass,
    Notch,
}

impl PeqBandType {
    pub const ALL: [PeqBandType; 8] = [
        Self::Off,
        Self::Peak,
        Self::LowShelf,
        Self::HighShelf,
        Self::LowCut,
        Self::HighCut,
        Self::BandPass,
        Self::Notch,
    ];

    pub fn from_value(v: f32) -> Self {
        Self::ALL[((v * 7.0).round() as i32).clamp(0, 7) as usize]
    }

    pub fn value(self) -> f32 {
        self as i32 as f32 / 7.0
    }

    pub fn name(self) -> &'static str {
        match self {
            Self::Off => "Off",
            Self::Peak => "Peak",
            Self::LowShelf => "Low shelf",
            Self::HighShelf => "High shelf",
            Self::LowCut => "Low cut",
            Self::HighCut => "High cut",
            Self::BandPass => "Band-pass",
            Self::Notch => "Notch",
        }
    }

    /// Whether the band has a gain (peak and the shelves).
    pub fn has_gain(self) -> bool {
        matches!(self, Self::Peak | Self::LowShelf | Self::HighShelf)
    }
}

/// Which engine a parametric EQ slot runs (`peqfl::Law`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PeqLaw {
    Lynx,
    Peq2,
    Peq1,
}

pub fn peq_law_of(params: &[f32]) -> PeqLaw {
    match (peq_at(params, PEQ_LAW_PARAM as i32) * 2.0).round() as i32 {
        1 => PeqLaw::Peq2,
        2 => PeqLaw::Peq1,
        _ => PeqLaw::Lynx,
    }
}

pub fn peq_fl_law(params: &[f32]) -> bool {
    peq_law_of(params) != PeqLaw::Lynx
}

/// 20 Hz .. 20 kHz, log (the stored value is 0..1).
pub fn peq_hz(v: f32) -> f64 {
    20.0 * 1000f64.powf(v.clamp(0.0, 1.0) as f64)
}

pub fn peq_hz_value(hz: f64) -> f32 {
    ((hz.max(1.0) / 20.0).ln() / 1000f64.ln()).clamp(0.0, 1.0) as f32
}

/// ±18 dB (the stored value is 0..1, 0.5 = 0 dB).
pub fn peq_gain_db(v: f32) -> f64 {
    (v.clamp(0.0, 1.0) as f64 - 0.5) * 36.0
}

pub fn peq_gain_value(db: f64) -> f32 {
    (db / 36.0 + 0.5).clamp(0.0, 1.0) as f32
}

/// Q 0.1 .. 18, log.
pub fn peq_q(v: f32) -> f64 {
    0.1 * 180f64.powf(v.clamp(0.0, 1.0) as f64)
}

pub fn peq_q_value(q: f64) -> f32 {
    ((q.max(0.01) / 0.1).ln() / 180f64.ln()).clamp(0.0, 1.0) as f32
}

/// A cut's slope in biquads, 1..4 (12..48 dB/oct).
pub fn peq_slope_stages(v: f32) -> i32 {
    1 + (v.clamp(0.0, 1.0) * 3.0).round() as i32
}

pub fn peq_slope_value(stages: i32) -> f32 {
    (stages.clamp(1, 4) - 1) as f32 / 3.0
}

pub fn peq_band_type(params: &[f32], band: i32) -> PeqBandType {
    PeqBandType::from_value(peq_at(params, peq_param(band, 0)))
}

/// A band's order / slope as the editor shows it.
pub fn peq_order_text(params: &[f32], band: i32) -> String {
    let v = peq_at(params, PEQ_SLOPE_PARAM + band);
    if !peq_fl_law(params) {
        return format!("{} dB/oct", 12 * peq_slope_stages(v));
    }
    if peq_law_of(params) == PeqLaw::Peq1 {
        return "12 dB/oct".into();
    }
    const NAMES: [&str; 7] = ["Steep 8", "Steep 6", "Steep 4", "2", "Gentle 4", "Gentle 6", "Gentle 8"];
    NAMES[((v * 6.0).round() as i32).clamp(0, 6) as usize].into()
}

/// A band's width: FL's bandwidth (%) or LYNX's Q.
pub fn peq_width_text(params: &[f32], band: i32) -> String {
    let v = peq_at(params, peq_param(band, 3));
    if peq_fl_law(params) {
        format!("BW {:.0}%", v * 100.0)
    } else {
        format!("Q {:.2}", peq_q(v))
    }
}

/// One menu entry: its label, tick and the (parameter, value) changes choosing it makes.
#[derive(Clone, Debug, PartialEq)]
pub struct PeqMenuItem {
    pub label: String,
    pub ticked: bool,
    pub set: Vec<(i32, f32)>,
}

/// The band's right-click menu (`peqview::showBandMenu` without the Key submenu): every type, then FL's orders
/// (FL law, not PEQ 1) or a cut's slope stages (LYNX law).
pub fn peq_band_menu(params: &[f32], band: i32) -> Vec<PeqMenuItem> {
    let current = peq_band_type(params, band);
    let mut items: Vec<PeqMenuItem> = PeqBandType::ALL
        .iter()
        .map(|t| PeqMenuItem {
            label: t.name().into(),
            ticked: *t == current,
            set: vec![(peq_param(band, 0), t.value())],
        })
        .collect();
    let slope = PEQ_SLOPE_PARAM + band;
    if peq_fl_law(params) && peq_law_of(params) != PeqLaw::Peq1 {
        for order in 0..7 {
            let mut p = params.to_vec();
            if (p.len() as i32) <= slope {
                p.resize(slope as usize + 1, 0.0);
            }
            p[slope as usize] = order as f32 / 6.0;
            items.push(PeqMenuItem {
                label: peq_order_text(&p, band),
                ticked: (peq_at(params, slope) * 6.0).round() as i32 == order,
                set: vec![(slope, order as f32 / 6.0)],
            });
        }
    } else if !peq_fl_law(params) && matches!(current, PeqBandType::LowCut | PeqBandType::HighCut) {
        for stages in 1..=4 {
            items.push(PeqMenuItem {
                label: format!("{} dB/oct", 12 * stages),
                ticked: peq_slope_stages(peq_at(params, slope)) == stages,
                set: vec![(slope, peq_slope_value(stages))],
            });
        }
    }
    items
}

/// A MIDI key's name (English sharps, FL's octave numbering: key 60 = C5).
pub fn peq_key_name(key: i32) -> String {
    const NAMES: [&str; 12] = ["C", "C#", "D", "D#", "E", "F", "F#", "G", "G#", "A", "A#", "B"];
    format!("{}{}", NAMES[key.rem_euclid(12) as usize], key / 12)
}

/// The Key submenu's notes: every key whose frequency is in the EQ's 20 Hz .. 20 kHz ("Name   440 Hz"),
/// as (key, hz, label) — the host groups them an octave per submenu.
pub fn peq_key_notes() -> Vec<(i32, f64, String)> {
    (0..=127)
        .filter_map(|key| {
            let hz = 440.0 * 2f64.powf((key - 69) as f64 / 12.0);
            (hz >= 20.0 && hz <= 20_000.0).then(|| {
                let label = if hz < 100.0 { format!("{}   {hz:.1} Hz", peq_key_name(key)) } else { format!("{}   {hz:.0} Hz", peq_key_name(key)) };
                (key, hz, label)
            })
        })
        .collect()
}

/// A band back to its default (`peqview::bandReset`): a fresh EQ's band, or 0 dB when the laws differ.
pub fn peq_band_reset(params: &[f32], band: i32) -> Vec<(i32, f32)> {
    const TYPES: [PeqBandType; PEQ_BANDS as usize] = [
        PeqBandType::LowShelf,
        PeqBandType::Peak,
        PeqBandType::Peak,
        PeqBandType::Peak,
        PeqBandType::Peak,
        PeqBandType::Peak,
        PeqBandType::HighShelf,
    ];
    const FREQS: [f64; PEQ_BANDS as usize] = [80.0, 200.0, 500.0, 1200.0, 3000.0, 6000.0, 12000.0];
    let band = band.clamp(0, PEQ_BANDS - 1) as usize;
    if peq_law_of(params) != PeqLaw::Lynx {
        return vec![(peq_param(band as i32, 2), 0.5)]; // a fresh EQ is LYNX law: 0 dB only
    }
    let b = band as i32;
    vec![
        (peq_param(b, 0), TYPES[band].value()),
        (peq_param(b, 1), peq_hz_value(FREQS[band])),
        (peq_param(b, 2), 0.5),
        (peq_param(b, 3), peq_q_value(1.0)),
    ]
}

/// A parameter's text as the editor shows it (`formatEffectParam`, parametric EQ branch).
pub fn peq_param_text(params: &[f32], param: i32) -> String {
    let v = peq_at(params, param);
    if param == PEQ_OUTPUT_PARAM {
        return format!("{:+.1} dB", peq_gain_db(v));
    }
    if param > PEQ_OUTPUT_PARAM {
        return format!("{} dB/oct", 12 * peq_slope_stages(v));
    }
    match param.rem_euclid(4) {
        0 => PeqBandType::from_value(v).name().into(),
        1 => {
            let hz = peq_hz(v);
            if hz >= 1000.0 { format!("{:.2} kHz", hz / 1000.0) } else { format!("{hz:.0} Hz") }
        }
        2 => format!("{:+.1} dB", peq_gain_db(v)),
        _ => format!("Q {:.2}", peq_q(v)),
    }
}

/// One line about the band (`peqview::bandText`).
pub fn peq_band_text(params: &[f32], band: i32) -> String {
    let t = peq_band_type(params, band);
    let mut text = format!("Band {}: {}   {}", band + 1, t.name(), peq_param_text(params, peq_param(band, 1)));
    if t.has_gain() {
        text += &format!("   {}", peq_param_text(params, peq_param(band, 2)));
    }
    if peq_fl_law(params) {
        text += &format!("   {}   {}", peq_width_text(params, band), peq_order_text(params, band));
    } else if matches!(t, PeqBandType::LowCut | PeqBandType::HighCut) {
        text += &format!("   {}", peq_order_text(params, band));
    } else {
        text += &format!("   {}", peq_width_text(params, band));
    }
    text
}

/// The graph's x for a frequency (20 Hz .. 20 kHz over the area).
pub fn peq_x_for_hz(area: RectF, hz: f64) -> f32 {
    area.x + area.w * ((hz / 20.0).ln() / (20_000f64 / 20.0).ln()) as f32
}

pub fn peq_hz_for_x(area: RectF, x: f32) -> f64 {
    20.0 * (20_000f64 / 20.0).powf(((x - area.x) / area.w).clamp(0.0, 1.0) as f64)
}

/// The graph's y for a level (a NaN level draws at 0 dB).
pub fn peq_y_for_db(area: RectF, db: f64, range_db: f64) -> f32 {
    let db = if db.is_finite() { db.clamp(-range_db, range_db) } else { 0.0 };
    area.y + area.h / 2.0 - area.h * 0.5 * (db / range_db) as f32
}

/// The level for the graph's y, clamped to ±18 dB regardless of the drawn range.
pub fn peq_db_for_y(area: RectF, y: f32, range_db: f64) -> f64 {
    (((area.y + area.h / 2.0 - y) / (area.h * 0.5)) as f64 * range_db).clamp(-18.0, 18.0)
}

/// One hue per band (`band % 7`), ARGB.
pub fn peq_band_colour(band: i32) -> u32 {
    const COLOURS: [u32; 7] = [0xfff2767b, 0xfff2a46b, 0xffe8cf6a, 0xff86d993, 0xff62cfd0, 0xff7aa9f5, 0xffb59af2];
    COLOURS[band.rem_euclid(7) as usize]
}

/// A band's handle in the graph (0 dB for a band without gain).
pub fn peq_handle_position(area: RectF, params: &[f32], band: i32, range_db: f64) -> (f32, f32) {
    let hz = peq_hz(peq_at(params, peq_param(band, 1)));
    let db = if peq_band_type(params, band).has_gain() { peq_gain_db(peq_at(params, peq_param(band, 2))) } else { 0.0 };
    (peq_x_for_hz(area, hz), peq_y_for_db(area, db, range_db))
}

/// The band whose handle is within 12 px of the point (Off bands skipped), or -1.
pub fn peq_band_at(area: RectF, params: &[f32], x: f32, y: f32, range_db: f64) -> i32 {
    let mut best = -1;
    let mut best_distance = 12.0f32;
    for band in 0..PEQ_BANDS {
        if peq_band_type(params, band) == PeqBandType::Off {
            continue;
        }
        let (hx, hy) = peq_handle_position(area, params, band, range_db);
        let d = ((hx - x).powi(2) + (hy - y).powi(2)).sqrt();
        if d < best_distance {
            best = band;
            best_distance = d;
        }
    }
    best
}

/// The graph display's settings (`peqview::DisplaySettings`): the host persists them.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PeqDisplaySettings {
    pub spectrum: bool,
    pub heatmap: bool,
    /// 0 Full, 1 Top, 2 Bottom.
    pub position: i32,
    /// FL's "Solo on Shift" (on by default).
    pub solo_on_shift: bool,
    /// Show the input (pre-EQ) instead of the output.
    pub monitor_input: bool,
}

impl Default for PeqDisplaySettings {
    fn default() -> Self {
        Self { spectrum: true, heatmap: false, position: 0, solo_on_shift: true, monitor_input: false }
    }
}

impl PeqDisplaySettings {
    /// Choosing a heatmap position also turns the heatmap on.
    pub fn set_position(&mut self, position: i32) {
        self.position = position.clamp(0, 2);
        self.heatmap = true;
    }

    pub fn position_name(&self) -> &'static str {
        ["Full", "Top", "Bottom"][self.position.clamp(0, 2) as usize]
    }
}

// --- applying panel edits through the host engine (`AudioEngine`, the fake in the tests records them) -----------

use crate::slot_drag::{AudioEngine, UndoName};

/// One slot's parameter changes as one undo step (the host clamps/skips bad entries, see
/// `AudioEngine::edit_effect_params`).
pub fn apply_param_changes(engine: &mut dyn AudioEngine, track: i32, slot: i32, changes: &[(i32, f32)]) {
    engine.edit_effect_params(track, slot, changes);
}

/// A band's type change (its on/off is the Off type).
pub fn peq_set_type(band: i32, t: PeqBandType) -> Vec<(i32, f32)> {
    vec![(peq_param(band, 0), t.value())]
}

/// A band's frequency change, from a frequency in Hz.
pub fn peq_set_freq(band: i32, hz: f64) -> Vec<(i32, f32)> {
    vec![(peq_param(band, 1), peq_hz_value(hz))]
}

/// A band's gain change, from a level in dB.
pub fn peq_set_gain(band: i32, db: f64) -> Vec<(i32, f32)> {
    vec![(peq_param(band, 2), peq_gain_value(db))]
}

/// A band's Q / width change, from a Q value.
pub fn peq_set_q(band: i32, q: f64) -> Vec<(i32, f32)> {
    vec![(peq_param(band, 3), peq_q_value(q))]
}

/// A handle drag in the graph (`eqMouseDrag`): frequency from x, plus gain from y when the band has one.
pub fn peq_drag_changes(area: RectF, params: &[f32], band: i32, x: f32, y: f32, range_db: f64) -> Vec<(i32, f32)> {
    let mut changes = peq_set_freq(band, peq_hz_for_x(area, x));
    if peq_band_type(params, band).has_gain() {
        changes.extend(peq_set_gain(band, peq_db_for_y(area, y, range_db)));
    }
    changes
}

/// A band-menu choice (`showBandMenu`'s `set` callback: the item's `(param, value)` changes).
pub fn apply_peq_menu_item(engine: &mut dyn AudioEngine, track: i32, slot: i32, item: &PeqMenuItem) {
    apply_param_changes(engine, track, slot, &item.set);
}

/// A volume-gate step (`setGateStep`): one step's level, clamped by the engine edit.
pub fn apply_gate_step(engine: &mut dyn AudioEngine, track: i32, slot: i32, step: i32, value: f32) {
    apply_param_changes(engine, track, slot, &[(step, value)]);
}

/// A ready-made gate pattern (`showGatePatterns`): its 32 steps in one undo step.
pub fn apply_gate_pattern(engine: &mut dyn AudioEngine, track: i32, slot: i32, pattern: GatePattern) {
    let changes: Vec<(i32, f32)> = (0..GATE_STEPS).map(|i| (i, pattern.level(i))).collect();
    apply_param_changes(engine, track, slot, &changes);
}

/// A LYNX Tune keyboard click (`toggleTuneNote`): the note switch flips, computed inside the edit.
pub fn apply_tune_toggle(engine: &mut dyn AudioEngine, track: i32, slot: i32, pitch_class: i32) {
    let param = LYNX_TUNE_NOTE_C + pitch_class;
    engine.edit_song_structural(UndoName::EffectTweak, &mut |song| {
        if track < 0 || slot < 0 {
            return;
        }
        let Some(fx) = song.mixer.edit().get_mut(track as usize).and_then(|t| t.effects.edit().get_mut(slot as usize)) else { return };
        if param >= 0 && (param as usize) < fx.params.len() {
            let v = &mut fx.params[param as usize];
            *v = if *v >= 0.5 { 0.0 } else { 1.0 };
        }
    });
}

pub const VOCODER_MAX_BANDS: usize = 128;
pub const VOCODER_CONTROLS: usize = 12;
const VOCODER_CONTROL_MIN: [i32; VOCODER_CONTROLS] = [0, 0, 0, 0, -1200, 5, 10, 10, 0, 0, 0, 0];
const VOCODER_CONTROL_MAX: [i32; VOCODER_CONTROLS] = [65536, 65536, 128, 1, 1200, 200, 1000, 1000, 1, 160, 160, 160];

/// The vocoder's saved state (`fvocoder::State`): the per-band levels live here, not in the parameters.
#[derive(Clone, Debug, PartialEq)]
pub struct VocoderState {
    pub bands: i32,
    pub order: i32,
    pub listen: i32,
    pub swap: bool,
    pub levels: [f32; VOCODER_MAX_BANDS],
    pub controls: [i32; VOCODER_CONTROLS],
}

impl Default for VocoderState {
    fn default() -> Self {
        Self {
            bands: 16,
            order: 2,
            listen: 2,
            swap: false,
            levels: [1.0; VOCODER_MAX_BANDS],
            controls: [0, 65536, 64, 0, 0, 50, 20, 100, 0, 0, 0, 128],
        }
    }
}

pub fn vocoder_valid_bands(n: i32) -> bool {
    matches!(n, 4 | 8 | 16 | 32 | 64 | 128)
}

fn vocoder_i32(d: &[u8], at: usize) -> i32 {
    i32::from_le_bytes([d[at], d[at + 1], d[at + 2], d[at + 3]])
}

/// FL's saved vocoder state (version >= 2): bands, order, listen, swap, levels, controls.
pub fn vocoder_parse(d: &[u8]) -> Option<VocoderState> {
    if d.len() < 17 || vocoder_i32(d, 0) < 2 {
        return None;
    }
    let mut s = VocoderState::default();
    s.bands = vocoder_i32(d, 4);
    if !vocoder_valid_bands(s.bands) || d.len() < 17 + 4 * s.bands as usize + 4 * VOCODER_CONTROLS {
        return None;
    }
    s.order = vocoder_i32(d, 8).clamp(1, 3);
    s.listen = vocoder_i32(d, 12).clamp(0, 2);
    s.swap = d[16] != 0;
    for k in 0..s.bands as usize {
        let at = 17 + 4 * k;
        let level = f32::from_le_bytes([d[at], d[at + 1], d[at + 2], d[at + 3]]);
        s.levels[k] = if level.is_finite() { level } else { 1.0 };
    }
    for c in 0..VOCODER_CONTROLS {
        s.controls[c] = vocoder_i32(d, 17 + 4 * s.bands as usize + 4 * c);
    }
    Some(s)
}

pub fn vocoder_serialise(s: &VocoderState) -> Vec<u8> {
    let mut d = Vec::with_capacity(17 + 4 * s.bands as usize + 4 * VOCODER_CONTROLS);
    for v in [2, s.bands, s.order, s.listen] {
        d.extend_from_slice(&v.to_le_bytes());
    }
    d.push(s.swap as u8);
    for k in 0..s.bands.max(0) as usize {
        d.extend_from_slice(&s.levels[k].to_le_bytes());
    }
    for c in &s.controls {
        d.extend_from_slice(&c.to_le_bytes());
    }
    d
}

/// The raw control a 0..1 knob stands for, keeping an out-of-range saved value while the knob still shows it.
pub fn vocoder_raw_from_knob(knob: f32, control: usize, saved_raw: i32) -> i32 {
    let (lo, hi) = (VOCODER_CONTROL_MIN[control], VOCODER_CONTROL_MAX[control]);
    let raw = lo + (knob.clamp(0.0, 1.0) * (hi - lo) as f32).round() as i32;
    if raw == saved_raw.clamp(lo, hi) { saved_raw } else { raw }
}

/// The vocoder's state for a slot's current band count (levels kept while the count matches, as FL does):
/// the saved state merged with the slot's parameters.
pub fn vocoder_state_of(slot: &EffectSlot) -> VocoderState {
    let mut s = vocoder_parse(slot.state.as_slice()).unwrap_or_default();
    let bands = 4 << ((slot.params[0] * 5.0).round() as i32).clamp(0, 5);
    if s.bands != bands {
        s.bands = bands;
        s.levels = [1.0; VOCODER_MAX_BANDS];
    }
    s.order = 1 + ((slot.params[1] * 2.0).round() as i32).clamp(0, 2);
    s.listen = ((slot.params[2] * 2.0).round() as i32).clamp(0, 2);
    s.swap = slot.params[3] > 0.5;
    for c in 0..VOCODER_CONTROLS {
        s.controls[c] = vocoder_raw_from_knob(slot.params[4 + c], c, s.controls[c]);
    }
    s
}

fn edit_vocoder_state(engine: &mut dyn AudioEngine, track: i32, slot: i32, edit: impl FnOnce(&mut VocoderState)) {
    let mut edit = Some(edit);
    engine.edit_song_structural(UndoName::EffectTweak, &mut |song| {
        if track < 0 || slot < 0 {
            return;
        }
        let Some(fx) = song.mixer.edit().get_mut(track as usize).and_then(|t| t.effects.edit().get_mut(slot as usize)) else { return };
        let mut state = vocoder_state_of(fx);
        if let Some(f) = edit.take() {
            f(&mut state);
        }
        fx.state.assign(vocoder_serialise(&state));
    });
}

/// One band level (`setBandLevel`): the level is already snapped/clamped by `Editor::band_level_at`.
pub fn apply_vocoder_band_level(engine: &mut dyn AudioEngine, track: i32, slot: i32, band: i32, level: f32) {
    edit_vocoder_state(engine, track, slot, |state| {
        if band >= 0 && (band as usize) < state.levels.len() {
            state.levels[band as usize] = level;
        }
    });
}

/// The band menu (`showBandLevelMenu`): every band's level in one undo step.
pub fn apply_vocoder_band_menu(engine: &mut dyn AudioEngine, track: i32, slot: i32, menu: BandLevelMenu) {
    edit_vocoder_state(engine, track, slot, |state| {
        let n = state.bands.max(0) as usize;
        state.levels[..n].iter_mut().enumerate().for_each(|(k, level)| *level = menu.level(k as i32, n as i32));
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    fn fx(row: i32) -> EffectSlot {
        EffectSlot { row, ..Default::default() }
    }

    // src/Slots260Shot190qf.inc: 10 slots by default, the "+" tab adds one and the list scrolls to show it
    #[test]
    fn ten_slots_then_the_tab_adds_rows() {
        let mut list = SlotList::new(vec![], 10);
        assert_eq!(list.first_row(), 0);
        assert!(!list.slot_bounds(9, 300).is_empty());
        assert!(list.scroll_bounds(300).is_empty());
        assert!(bottom(list.add_tab_bounds(300)) > bottom(list.slot_bounds(9, 300)));
        let tab = list.add_tab_bounds(300);
        list.row_count = 11;
        list.reveal_row(10);
        assert_eq!(list.first_row(), 1);
        assert!(!list.slot_bounds(10, 300).is_empty());
        assert!(list.slot_bounds(0, 300).is_empty());
        assert!(!list.scroll_bounds(300).is_empty());
        assert_eq!(list.add_tab_bounds(300), tab); // the list keeps the height of 10 rows
        list.row_count = 14;
        list.reveal_row(13);
        assert_eq!(list.first_row(), 4);
        assert!(!list.slot_bounds(13, 300).is_empty());
    }

    #[test]
    fn the_wheel_scrolls_the_list_a_row_a_notch() {
        let mut list = SlotList::new(vec![], 14);
        list.scroll_slots_to(4);
        assert_eq!(list.wheel(1.0, false, false), 1);
        assert_eq!(list.wheel(1.0, false, false), 1);
        assert_eq!(list.first_row(), 2);
        for _ in 0..4 {
            list.wheel(1.0, false, false);
        }
        assert_eq!(list.first_row(), 0);
        list.wheel(-1.0, false, false);
        assert_eq!(list.first_row(), 1);
        // a trackpad's small steps add up; inertia moves nothing
        assert_eq!(list.wheel(0.1, true, false), 0);
        assert_eq!(list.wheel(0.2, true, false), 1);
        assert_eq!(list.wheel(0.5, true, true), 0);
    }

    #[test]
    fn rows_and_hit_areas() {
        let list = SlotList::new(vec![fx(0), fx(3)], 10);
        assert_eq!(list.row_of(0), 0);
        assert_eq!(list.row_of(1), 3);
        assert_eq!(list.row_of(9), -1);
        assert_eq!(list.effect_in(3), 1);
        assert_eq!(list.effect_in(1), -1);
        let slot = list.slot_bounds(0, 300);
        assert_eq!(list.slot_at(slot.x + 40, slot.y + 10, 300), 0); // the name
        let mix = list.mix_bounds(0, 300);
        assert_eq!(list.slot_at(mix.x + 2, mix.y + 2, 300), -1); // the mix knob is not the slot
        assert_eq!(list.mix_knob_at(mix.x + 2, mix.y + 2, 300), 0);
        assert_eq!(list.mix_knob_at(slot.x + 40, slot.y + 10, 300), -1);
        let arrow = list.arrow_bounds(0, 300);
        assert_eq!(list.slot_at(arrow.x + 2, arrow.y + 2, 300), -1);
        assert_eq!(fx_switch_bounds(300), Rect::new(242, 6, 48, PANEL_HEADER - 12));
    }

    #[test]
    fn the_title_row_is_above_the_selected_effects_controls() {
        let (list, count) = editor_of(EffectKind::Eq, 3);
        let e = Editor::new(&list, 0, 300, 566, count);
        assert_eq!(e.title_row_y(), e.knob_bounds(0).y - 28);
        let (list, _) = editor_of(EffectKind::LynxTune, 18);
        let e = Editor::new(&list, 0, 300, 566, 18);
        assert_eq!(e.title_row_y(), e.tune_keys_bounds().y - 28);
        let (list, _) = editor_of(EffectKind::VolumeGate, 32);
        let e = Editor::new(&list, 0, 300, 566, 32);
        assert_eq!(e.title_row_y(), e.gate_steps_bounds().y - 28);
    }

    #[test]
    fn the_drop_target_stays_among_the_rows_in_view() {
        let mut list = SlotList::new(vec![fx(0), fx(1)], 14);
        list.scroll_slots_to(4);
        assert_eq!(list.drop_target(SLOTS_TOP), 4);
        assert_eq!(list.drop_target(SLOTS_TOP + SLOT_HEIGHT * 2 + 3), 6);
        assert_eq!(list.drop_target(SLOTS_TOP - 50), 4); // above the list
        assert_eq!(list.drop_target(10_000), 13); // below it: the last row
        list.row_count = 10;
        list.scroll_slots_to(0);
        assert_eq!(list.drop_target(10_000), 9);
    }

    #[test]
    fn row_count_is_fls_ten_or_the_rows_asked_for() {
        let mut track = MixerTrack::default();
        assert_eq!(effect_row_count(&track), 10);
        track.slot_rows = 14;
        assert_eq!(effect_row_count(&track), 14);
        track.effects = lynx_core::cowvector::CowVector::from_vec(vec![fx(0), fx(11)]);
        track.slot_rows = 0;
        assert_eq!(effect_row_count(&track), 12); // the effect in row 11 keeps its row shown
        track.slot_rows = 25;
        assert_eq!(effect_row_count(&track), 25);
        track.slot_rows = 40;
        assert_eq!(effect_row_count(&track), 25); // never past FL 2026.2's 25
    }

    #[test]
    fn the_eq_section_heights_and_bounds() {
        let mut eq = EqLayout { width: 300, height: 760, ..EqLayout::default() };
        assert_eq!(eq.below_height(false), 30 + 20 + 84 + 46 + 14);
        assert_eq!(eq.below_height(true), 30 + 20 + 4);
        assert_eq!(eq.bottom_top(), 760 - 194);
        assert_eq!(eq.fold_bounds(), Rect::new(8, 760 - 194, 284, 20));
        let graph = eq.graph_bounds();
        assert_eq!(graph, Rect::new(8, 760 - 194 + 20, 284 - 54 - 6, 84));
        assert_eq!(eq.fader_bounds(0), Rect::new(graph.x + graph.w + 6, graph.y, 16, 84));
        assert_eq!(eq.fader_bounds(2).x, graph.x + graph.w + 6 + 36);
        assert_eq!(eq.knob_bounds(1, 1), Rect::new(eq.fader_bounds(1).x + 8 - 11, graph.y + graph.h + 2, 22, 22));
        assert_eq!(eq.knob_bounds(1, 2).y, graph.y + graph.h + 24);
        assert_eq!(eq.output_bounds(), Rect::new(34, 760 - 32, 258, 22));
        // a clean mixer: only the output row
        eq.clean_mixer = true;
        assert!(!eq.eq_shown());
        assert_eq!(eq.below_height(false), 38);
        assert!(eq.fold_bounds().is_empty());
    }

    #[test]
    fn fitting_the_view_folds_then_scrolls() {
        let mut eq = EqLayout { selected_effect_bottom: 200, ..EqLayout::default() };
        eq.fit_to_view(300, 760, 8);
        assert!(!eq.folded); // 200 + 6 + 194 fits
        assert_eq!((eq.width, eq.height), (300, 760));
        eq.fit_to_view(300, 300, 8);
        assert!(eq.folded); // 300 < 400
        assert_eq!((eq.width, eq.height), (300, 300)); // 200 + 6 + 54 fits
        eq.fit_to_view(300, 200, 8);
        assert!(eq.folded);
        assert_eq!(eq.width, 300 - 8); // 200 < 260: the viewport scrolls
        assert_eq!(eq.height, 260);
        eq.choice = EqFoldChoice::Open;
        eq.fit_to_view(300, 300, 8);
        assert!(!eq.folded); // the user unfolded it
        eq.choice = EqFoldChoice::Folded;
        eq.fit_to_view(300, 760, 8);
        assert!(eq.folded); // the user folded it
        let mut none = EqLayout::default();
        none.fit_to_view(0, 760, 8);
        assert_eq!((none.width, none.height), (0, 0)); // no view: nothing changes
    }

    #[test]
    fn eq_hit_testing_finds_the_fader_knobs_and_the_nearest_handle() {
        let mut eq = EqLayout { width: 300, height: 760, ..EqLayout::default() };
        eq.refit();
        let eqv = TrackEq::default();
        let fader = eq.fader_bounds(1);
        assert_eq!(eq.eq_control_at(fader.x + 2, fader.y + 2, &eqv), EQ_PARAM_BASE - 3);
        let knob = eq.knob_bounds(2, 2);
        assert_eq!(eq.eq_control_at(knob.x + 10, knob.y + 2, &eqv), EQ_PARAM_BASE - 6 - 2);
        let graph = eq.graph_bounds();
        let (hx, hy) = eq.eq_handle(eqv.hz[1], eqv.gain_db[1]);
        assert_eq!(eq.eq_control_at(hx as i32, hy as i32, &eqv), EQ_POINT_BASE - 1);
        assert_eq!(eq.eq_control_at(graph.x + 1, graph.y + 1, &eqv), EQ_POINT_BASE); // nearest: band 0
        assert_eq!(eq.eq_control_at(1, 1, &eqv), 0);
        eq.folded = true;
        assert_eq!(eq.eq_control_at(fader.x + 2, fader.y + 2, &eqv), 0);
    }

    #[test]
    fn eq_handles_follow_the_curve() {
        let eq = EqLayout { width: 300, height: 760, ..EqLayout::default() };
        let graph = eq.graph_bounds();
        let (x0, _) = eq.eq_handle(EQ_MIN_HZ, 0.0);
        let (x1, _) = eq.eq_handle(EQ_MAX_HZ, 0.0);
        assert!((x0 - (graph.x + 4) as f32).abs() < 1.0e-3);
        assert!((x1 - (graph.x + graph.w - 4) as f32).abs() < 1.0e-3);
        let (_, y_up) = eq.eq_handle(1000.0, EQ_RANGE_DB);
        let (_, y_down) = eq.eq_handle(1000.0, -EQ_RANGE_DB);
        assert!(y_up < y_down);
        assert!((y_up - (graph.y + 4) as f32).abs() < 1.0e-3);
    }

    fn fxk(kind: EffectKind) -> EffectSlot {
        EffectSlot { kind, ..Default::default() }
    }

    fn editor_of(kind: EffectKind, param_count: i32) -> (SlotList, i32) {
        let list = SlotList::new(vec![fxk(kind)], 10);
        (list, param_count)
    }

    #[test]
    fn the_knob_grid_has_three_or_four_columns() {
        let (list, count) = editor_of(EffectKind::Eq, 3);
        let e = Editor::new(&list, 0, 300, 566, count);
        // three columns of 94 px, 86 px rows from slotsBottom + 40
        let top = list.slots_bottom(300) + 40;
        assert_eq!(e.knob_bounds(0), Rect::new(8, top, 94, 82));
        assert_eq!(e.knob_bounds(1), Rect::new(102, top, 94, 82));
        assert_eq!(e.knob_bounds(3), Rect::new(8, top + 86, 94, 82));
        // many parameters: four columns and shorter rows that fit the area
        let e = Editor::new(&list, 0, 300, 566, 12);
        assert_eq!(e.knob_bounds(0), Rect::new(8, top, 71, 66));
        assert_eq!(e.knob_bounds(4), Rect::new(8, top + 70, 71, 66));
    }

    #[test]
    fn the_effect_bottom_is_below_its_last_knob() {
        let (list, count) = editor_of(EffectKind::Eq, 3);
        let mut e = Editor::new(&list, 0, 300, 566, count);
        assert_eq!(e.selected_effect_bottom(), list.slots_bottom(300) + 40 + 44 + 32);
        e.selected = 9; // no such slot: the title row only
        assert_eq!(e.selected_effect_bottom(), list.slots_bottom(300) + 64);
        e.selected = 0;
        e.soundgoodizer_like = true;
        assert_eq!(e.selected_effect_bottom(), bottom(e.plugin_button_bounds()) + 34 + 40);
    }

    #[test]
    fn the_volume_gate_steps_and_knobs() {
        let (list, _) = editor_of(EffectKind::VolumeGate, 35);
        let e = Editor::new(&list, 0, 300, 566, 35);
        assert!(e.gate_selected());
        assert!(e.knob_bounds(31).is_empty()); // the 32 steps are bars
        let area = e.gate_steps_bounds();
        assert_eq!(e.knob_bounds(32), Rect::new(8, bottom(area) + 22, 94, 82));
        assert_eq!(e.gate_step_at(area.x, bottom(area)), (0, 0.0));
        let (step, value) = e.gate_step_at(area.x + area.w, area.y);
        assert_eq!(step, 31);
        assert!((value - 1.0).abs() < 1.0e-6);
        assert_eq!(e.knob_at(8 + 2, bottom(area) + 22 + 2), 32);
        assert_eq!(e.knob_at(area.x + 2, area.y + 2), -1); // the bars are not knobs
    }

    #[test]
    fn the_vocoder_bands() {
        let mut slot = fxk(EffectKind::Vocoder);
        slot.params[0] = 1.0; // the most bands
        let list = SlotList::new(vec![slot], 10);
        let e = Editor::new(&list, 0, 300, 566, 8);
        assert_eq!(e.vocoder_bands(), 128);
        let area = e.band_levels_bounds();
        assert_eq!(e.band_level_at(area.x, area.y), Some((0, MAX_BAND_LEVEL)));
        assert_eq!(e.band_level_at(area.x + area.w, bottom(area)), Some((127, 0.0)));
        let (band, level) = e.band_level_at(area.x + 1, bottom(area) - area.h / 2 + 1).unwrap();
        assert_eq!(band, 0);
        assert!((level - 1.0).abs() < 1.0e-6); // snaps to the unchanged level
        let plain = SlotList::new(vec![fxk(EffectKind::Eq)], 10);
        assert_eq!(Editor::new(&plain, 0, 300, 566, 3).band_level_at(10, 10), None);
        assert_eq!(Editor::new(&plain, 0, 300, 566, 3).vocoder_bands(), 4);
    }

    #[test]
    fn the_tune_keyboard() {
        let (list, _) = editor_of(EffectKind::LynxTune, 18);
        let e = Editor::new(&list, 0, 300, 566, 18);
        assert!(e.tune_selected());
        assert_eq!(e.shown_params(), LYNX_TUNE_NOTE_C); // the note switches are the keyboard
        let c = e.tune_key_rect(0);
        assert_eq!(c, RectF::new(10.0, 352.0, 40.0, 54.0));
        let cs = e.tune_key_rect(1);
        assert_eq!(cs, RectF::new(38.0, 352.0, 24.0, 54.0 * 0.58));
        assert_eq!(e.tune_key_at(12.0, 400.0), Some(0));
        assert_eq!(e.tune_key_at(40.0, 355.0), Some(1)); // the black key lies on top
        assert_eq!(e.tune_key_at(9.0, 400.0), None);
        assert_eq!(e.tune_toggle_param(1), LYNX_TUNE_NOTE_C + 1);
        assert_eq!(e.knob_bounds(0).y, bottom(e.tune_keys_bounds()) + 22);
    }

    #[test]
    fn the_rhythmic_envelope_shows_its_points_in_use() {
        let mut slot = fxk(EffectKind::RhythmGain);
        slot.params[1] = 0.5; // 6 points
        let list = SlotList::new(vec![slot], 10);
        let e = Editor::new(&list, 0, 300, 566, 20);
        assert_eq!(e.shown_params(), 2 + 3 * 6);
    }

    #[test]
    fn knob_at_skips_the_gate_steps_and_the_eq_windows() {
        let (list, _) = editor_of(EffectKind::Eq, 3);
        let e = Editor::new(&list, 0, 300, 566, 3);
        assert_eq!(e.knob_at(8 + 2, list.slots_bottom(300) + 40 + 2), 0);
        assert_eq!(e.knob_at(5, 5), -1);
        let peq = SlotList::new(vec![fxk(EffectKind::ParametricEq)], 10);
        assert_eq!(Editor::new(&peq, 0, 300, 566, 3).knob_at(8 + 2, list.slots_bottom(300) + 40 + 2), -1);
    }

    #[test]
    fn the_add_tab_menu() {
        let mut list = SlotList::new(vec![], 10);
        assert_eq!(list.add_tab_items(), [(AddTabItem::AddSlot, true), (AddTabItem::RemoveSlot, true)]);
        list.row_count = 25;
        assert_eq!(list.add_tab_items(), [(AddTabItem::AddSlot, false), (AddTabItem::RemoveSlot, true)]);
        list.effects = vec![fx(24)];
        assert_eq!(list.add_tab_items()[1], (AddTabItem::RemoveSlot, false)); // the last row holds an effect
        list.row_count = 1;
        assert_eq!(list.add_tab_items()[1], (AddTabItem::RemoveSlot, false));
    }

    #[test]
    fn drops_land_on_the_slot_under_the_mouse() {
        let list = SlotList::new(vec![fx(0), fx(1)], 10);
        let slot = list.slot_bounds(1, 300);
        assert_eq!(list.slot_drop_at(slot.x + 2, slot.y + 2, 300), 1);
        assert_eq!(list.slot_drop_at(2, 2, 300), -1);
        assert_eq!(list.drop_target_at(slot.x + 2, slot.y + 2, 300), Some(DropTarget { target: 1, empty_row: -1 }));
        let empty = list.slot_bounds(2, 300);
        assert_eq!(list.drop_target_at(empty.x + 2, empty.y + 2, 300), Some(DropTarget { target: -1, empty_row: 2 }));
        assert_eq!(list.drop_target_at(2, 2, 300), Some(DropTarget { target: -1, empty_row: -1 })); // the end
        let full = SlotList::new((0..25).map(fx).collect(), 25);
        assert_eq!(full.drop_target_at(2, 2, 300), None); // full: no slot under the point
    }

    #[test]
    fn a_typed_slot_name_becomes_its_title() {
        assert_eq!(rename_title("Delay", "  My Delay "), "My Delay");
        assert_eq!(rename_title("Delay", "Delay"), String::new()); // its own name: no title
        assert_eq!(rename_title("Delay", "   "), String::new());
    }

    #[test]
    fn the_slot_menu_keeps_fls_order_and_greys_what_lynx_cannot_do() {
        let s = SlotMenuState::default();
        let menu = slot_menu(&s);
        assert_eq!(menu[0], SlotMenuRow::item(SlotMenuItem::Replace, true, false));
        assert_eq!(menu[1], SlotMenuRow::item(SlotMenuItem::Delete, true, false));
        assert_eq!(menu[2], SlotMenuRow::Separator);
        assert_eq!(menu[3], SlotMenuRow::item(SlotMenuItem::Patcherize, false, false));
        let find = |item| menu.iter().find(|r| matches!(r, SlotMenuRow::Item { item: i, .. } if *i == item)).copied();
        assert_eq!(find(SlotMenuItem::Help), Some(SlotMenuRow::item(SlotMenuItem::Help, true, false)));
        assert_eq!(find(SlotMenuItem::AllowThreadedProcessing), Some(SlotMenuRow::item(SlotMenuItem::AllowThreadedProcessing, false, false)));
        assert!(find(SlotMenuItem::HotSwap).is_none());
        assert_eq!(find(SlotMenuItem::AbCompare), Some(SlotMenuRow::item(SlotMenuItem::AbCompare, true, false)));

        let mut plugin = SlotMenuState { is_plugin: true, has_live_plugin: true, has_plugin_id: true, favourite: true, threaded: true, ..s };
        let menu = slot_menu(&plugin);
        let find = |item| menu.iter().find(|r| matches!(r, SlotMenuRow::Item { item: i, .. } if *i == item)).copied();
        assert_eq!(find(SlotMenuItem::AddToPluginDatabase), Some(SlotMenuRow::item(SlotMenuItem::AddToPluginDatabase, true, true)));
        assert_eq!(find(SlotMenuItem::AllowThreadedProcessing), Some(SlotMenuRow::item(SlotMenuItem::AllowThreadedProcessing, true, true)));
        assert_eq!(find(SlotMenuItem::Help), Some(SlotMenuRow::item(SlotMenuItem::Help, false, false)));

        // the side-chain picker: the vocoder's two, another effect's one
        let vocoder = SlotMenuState { kind: EffectKind::Vocoder, ..plugin };
        let menu = slot_menu(&vocoder);
        assert!(menu.contains(&SlotMenuRow::item(SlotMenuItem::ModulatorFrom, true, false)));
        assert!(menu.contains(&SlotMenuRow::item(SlotMenuItem::CarrierFrom, true, false)));
        plugin.kind = EffectKind::Compressor;
        plugin.takes_sidechain = true;
        let menu = slot_menu(&plugin);
        assert!(menu.contains(&SlotMenuRow::item(SlotMenuItem::SidechainFrom, true, false)));
        assert!(!menu.contains(&SlotMenuRow::item(SlotMenuItem::ModulatorFrom, true, false)));
    }


    struct FakeHost {
        native: bool,
        open: bool,
        closes: bool,
        spare: Option<EffectKind>,
    }

    impl PanelHost for FakeHost {
        fn can_open_native(&self, _slot: i32) -> bool {
            self.native
        }
        fn window_open(&self, _slot: i32) -> bool {
            self.open
        }
        fn close_window(&self, _slot: i32) -> bool {
            self.closes
        }
        fn spare_kind(&self, _slot: i32) -> Option<EffectKind> {
            self.spare
        }
    }

    #[test]
    fn a_slots_editor_opens_by_kind() {
        let host = FakeHost { native: true, open: false, closes: false, spare: None };
        assert_eq!(open_editor(EffectKind::Plugin, 2, &host), Some(SlotAction::OpenWindow { slot: 2, window: EditorWindow::Plugin }));
        assert_eq!(
            open_editor(EffectKind::ParametricEq, 2, &host),
            Some(SlotAction::OpenWindow { slot: 2, window: EditorWindow::ParametricEq })
        );
        assert_eq!(open_editor(EffectKind::Delay, 2, &host), Some(SlotAction::OpenWindow { slot: 2, window: EditorWindow::Native }));
        let no_native = FakeHost { native: false, open: false, closes: false, spare: None };
        assert_eq!(open_editor(EffectKind::Delay, 2, &no_native), None);
    }

    #[test]
    fn toggling_a_slots_editor() {
        let open = FakeHost { native: true, open: true, closes: false, spare: None };
        assert_eq!(toggle_editor(EffectKind::Plugin, 1, &open), Some(SlotAction::CloseWindow { slot: 1 }));
        let closed = FakeHost { native: true, open: false, closes: false, spare: None };
        assert_eq!(
            toggle_editor(EffectKind::Plugin, 1, &closed),
            Some(SlotAction::OpenWindow { slot: 1, window: EditorWindow::Plugin })
        );
        // a native effect's window closes first; when none was open it opens
        let closes = FakeHost { native: true, open: false, closes: true, spare: None };
        assert_eq!(toggle_editor(EffectKind::Delay, 1, &closes), None);
        assert_eq!(
            toggle_editor(EffectKind::Delay, 1, &closed),
            Some(SlotAction::OpenWindow { slot: 1, window: EditorWindow::Native })
        );
    }

    #[test]
    fn the_spare_state_is_the_same_kind() {
        let host = FakeHost { native: true, open: false, closes: false, spare: Some(EffectKind::Delay) };
        assert!(has_spare(1, EffectKind::Delay, &host));
        assert!(!has_spare(1, EffectKind::Reverb, &host));
        assert!(!has_spare(1, EffectKind::Delay, &FakeHost { spare: None, ..host }));
    }

    #[test]
    fn the_submenus_rows() {
        let s = SlotMenuState::default();
        let ab = submenu_rows(Submenu::AbCompare, &s);
        assert_eq!(ab[0], SlotMenuRow::item(SlotMenuItem::StoreCurrentAsB, true, false));
        assert_eq!(ab[1], SlotMenuRow::item(SlotMenuItem::SwapWithB, false, false));
        let with_spare = SlotMenuState { has_spare: true, ..s };
        assert_eq!(submenu_rows(Submenu::AbCompare, &with_spare)[2], SlotMenuRow::item(SlotMenuItem::ForgetB, true, false));
        let sample = submenu_rows(Submenu::SourceSample, &s);
        assert_eq!(sample[0], SlotMenuRow::item(SlotMenuItem::SampleName, false, false));
        assert_eq!(sample[2], SlotMenuRow::item(SlotMenuItem::RemoveSample, false, false));
        let loaded = SlotMenuState { sample_path_empty: false, ..s };
        assert_eq!(submenu_rows(Submenu::SourceSample, &loaded)[2], SlotMenuRow::item(SlotMenuItem::RemoveSample, true, false));
    }

    #[test]
    fn the_eq_wheel_decisions() {
        assert_eq!(eq_wheel_action(EQ_POINT_BASE - 1, false), Some(EqWheelAction::Level { band: 1 }));
        assert_eq!(eq_wheel_action(EQ_POINT_BASE - 1, true), Some(EqWheelAction::Param { control: EQ_PARAM_BASE - 3 - 2 }));
        assert_eq!(eq_wheel_action(EQ_PARAM_BASE - 4, false), Some(EqWheelAction::Param { control: EQ_PARAM_BASE - 4 }));
        assert_eq!(eq_wheel_action(3, false), None);
        // 0.8 dB a notch, the band's range, a tenth's rounding
        assert_eq!(eq_level_after(0.0, 1.0, false), 0.8);
        assert_eq!(eq_level_after(0.0, -1.0, false), -0.8);
        assert_eq!(eq_level_after(0.0, 1.0, true), -0.8); // a reversed wheel
        assert_eq!(eq_level_after(17.95, 1.0, false), EQ_RANGE_DB);
        assert_eq!(eq_level_after(-17.96, -1.0, false), -EQ_RANGE_DB);
        assert_eq!(eq_level_after(0.04, 1.0, false), 0.8);
    }


    fn mods() -> ModmapFl {
        ModmapFl { left: true, ..Default::default() }
    }

    #[test]
    fn a_press_on_a_slots_name_led_mix_or_arrow() {
        let list = SlotList::new(vec![fx(0), fx(1)], 10);
        let slot = list.slot_bounds(0, 300);
        assert_eq!(slot_press(&list, 100, slot.y + 5, 300, mods(), false), SlotPress::DragSlot { slot: 0 });
        let mix = list.mix_bounds(0, 300);
        assert_eq!(slot_press(&list, mix.x + 2, mix.y + 2, 300, mods(), false), SlotPress::Mix { slot: 0 });
        let arrow = list.arrow_bounds(0, 300);
        assert_eq!(slot_press(&list, arrow.x + 2, arrow.y + 2, 300, mods(), false), SlotPress::Arrow { slot: 0 });
        let led = list.led_bounds(0, 300);
        assert_eq!(slot_press(&list, led.x + 2, led.y + 2, 300, mods(), false), SlotPress::Led { slot: 0 });
        let shift = ModmapFl { shift: true, ..mods() };
        assert_eq!(slot_press(&list, led.x + 2, led.y + 2, 300, shift, false), SlotPress::LedLock { slot: 0 });
        let ctrl = ModmapFl { ctrl: true, ..mods() };
        assert_eq!(slot_press(&list, led.x + 2, led.y + 2, 300, ctrl, false), SlotPress::LedSolo { slot: 0 });
        let alt = ModmapFl { alt: true, ..mods() };
        assert_eq!(slot_press(&list, led.x + 2, led.y + 2, 300, alt, false), SlotPress::LedSolo { slot: 0 });
        let popup = ModmapFl { popup: true, ..mods() };
        assert_eq!(slot_press(&list, 100, slot.y + 5, 300, popup, false), SlotPress::Menu { slot: 0 });
        assert_eq!(slot_press(&list, 100, slot.y + 5, 300, shift, false), SlotPress::Menu { slot: 0 });
        // the LYNX Alt+click delete, but not on the LED
        assert_eq!(slot_press(&list, 100, slot.y + 5, 300, alt, true), SlotPress::Delete { slot: 0 });
        assert_eq!(slot_press(&list, 100, slot.y + 5, 300, alt, false), SlotPress::DragSlot { slot: 0 });
        assert_eq!(slot_press(&list, led.x + 2, led.y + 2, 300, alt, true), SlotPress::LedSolo { slot: 0 });
        // a middle click renames a filled slot
        let middle = ModmapFl { middle: true, left: false, ..mods() };
        assert_eq!(slot_press(&list, 100, slot.y + 5, 300, middle, false), SlotPress::Rename { slot: 0 });
        // elsewhere
        assert_eq!(slot_press(&list, 2, 2, 300, mods(), false), SlotPress::None);
    }

    #[test]
    fn a_press_on_an_empty_row_opens_the_add_menu() {
        let list = SlotList::new(vec![], 10);
        let row = list.slot_bounds(3, 300);
        assert_eq!(slot_press(&list, 100, row.y + 5, 300, mods(), false), SlotPress::AddMenu { row: 3 });
        let middle = ModmapFl { middle: true, left: false, ..mods() };
        assert_eq!(slot_press(&list, 100, row.y + 5, 300, middle, false), SlotPress::SlotSearch { row: 3 });
    }

    #[test]
    fn dragging_a_slot_to_another_row() {
        let mut list = SlotList::new(vec![fx(0), fx(1)], 10);
        list.press_slot(0);
        let row = list.slot_bounds(1, 300);
        list.drag_slot_to(row.y + 5);
        assert_eq!(list.drop_slot, 1);
        assert_eq!(list.release_slot(), Some((0, 1)));
        assert_eq!(list.drag_slot, -1);
        assert_eq!(list.release_slot(), None);
        // onto its own row: nothing to move
        list.press_slot(1);
        let row = list.slot_bounds(1, 300);
        list.drag_slot_to(row.y + 5);
        assert_eq!(list.release_slot(), None);
        // a release without a drag in progress
        assert_eq!(list.release_slot(), None);
    }

    #[test]
    fn the_scroll_thumb_spreads_the_rows() {
        let mut list = SlotList::new(vec![], 14);
        let bar = list.scroll_bounds(300);
        list.scroll_thumb_to(bar.y, bar);
        assert_eq!(list.first_row(), 0);
        list.scroll_thumb_to(bar.y + bar.h, bar);
        assert_eq!(list.first_row(), 4);
        list.scroll_thumb_to(bar.y + bar.h / 2, bar);
        assert_eq!(list.first_row(), 2);
    }

    #[test]
    fn the_ab_spare_states() {
        let mut spare = SpareStates::default();
        let b = fxk(EffectKind::Delay);
        assert!(!spare.has(1, 0, EffectKind::Delay));
        assert_eq!(spare.flip(1, 0, fxk(EffectKind::Eq)), None);
        spare.store(1, 0, b.clone());
        assert!(spare.has(1, 0, EffectKind::Delay));
        assert!(!spare.has(1, 0, EffectKind::Eq));
        let mut current = fxk(EffectKind::Eq);
        current.enabled = false;
        let back = spare.flip(1, 0, current.clone()).unwrap();
        assert_eq!(back.kind, EffectKind::Delay);
        assert!(!back.enabled); // the LED stays the live one's (FL)
        assert_eq!(spare.get(1, 0).unwrap().kind, EffectKind::Eq); // the two swapped
        spare.forget(1, 0);
        assert_eq!(spare.get(1, 0), None);
    }

    #[test]
    fn the_source_sample_menu() {
        let mut sample = SourceSample::default();
        assert_eq!(sample.file_name(), None);
        assert_eq!(sample.menu_rows()[2], SlotMenuRow::item(SlotMenuItem::RemoveSample, false, false));
        sample.choose("/samples/voice.wav");
        assert_eq!(sample.file_name(), Some("voice.wav"));
        assert_eq!(sample.menu_rows()[2], SlotMenuRow::item(SlotMenuItem::RemoveSample, true, false));
        assert_eq!(sample.menu_rows()[0], SlotMenuRow::item(SlotMenuItem::SampleName, false, false));
        sample.remove();
        assert!(sample.path.is_empty());
    }

    #[test]
    fn the_eq_title_bar_gestures() {
        assert_eq!(fold_press(true), FoldPress::ToggleBypass);
        assert_eq!(fold_press(false), FoldPress::ToggleFold);
        assert_eq!(fold_click(false), EqFoldChoice::Folded);
        assert_eq!(fold_click(true), EqFoldChoice::Open);
    }

    #[test]
    fn a_drag_in_the_eq_graph_sets_frequency_and_level() {
        let eq = EqLayout { width: 300, height: 760, ..EqLayout::default() };
        let graph = eq.graph_bounds();
        let (gx, gy, gh) = ((graph.x + 4), (graph.y + 4), (graph.h - 8) as f32);
        let mid_y = gy + gh as i32 / 2;
        assert_eq!(eq.eq_from_graph(gx, mid_y), (EQ_MIN_HZ, 0.0));
        let (hz, db) = eq.eq_from_graph(gx + graph.w - 8, gy);
        assert_eq!(hz, 16_000.0); // clamped
        assert_eq!(db, EQ_RANGE_DB);
        let (_, db) = eq.eq_from_graph(gx, gy + gh as i32 + 100);
        assert_eq!(db, -EQ_RANGE_DB);
        // the level alone, from the press
        assert_eq!(eq.eq_level_drag(mid_y as f32, 0.0, mid_y as f32), 0.0);
        assert_eq!(eq.eq_level_drag(mid_y as f32, 0.0, (mid_y as f32) - gh / 4.0), 9.0);
        assert_eq!(eq.eq_level_drag(mid_y as f32, 17.9, (mid_y as f32) + 1000.0), -EQ_RANGE_DB);
    }

    #[test]
    fn the_strip_eq_response_is_the_mixers_filters() {
        assert_eq!(EQ_BAND_NAMES, ["Low shelf", "Peak", "High shelf"]);
        assert_eq!(eq_band_colour(0), 0xFFE0A33A);
        assert_eq!(eq_band_colour(1), 0xFF5FC27E);
        assert_eq!(eq_band_colour(2), 0xFF5B9BE6);
        assert_eq!(eq_band_colour(9), 0xFF5B9BE6); // the C++ else branch
        let sr = 48_000.0;
        // flat EQ: 0 dB everywhere (bands at 0 dB are not processed)
        assert_eq!(eq_response_db(&TrackEq::default(), 1000.0, sr), 0.0);
        // a peaking band is exact at its centre
        let mut eq = TrackEq::default();
        eq.gain_db[1] = 6.0;
        assert!((eq_response_db(&eq, 1500.0, sr) - 6.0).abs() < 1e-4);
        assert!(eq_response_db(&eq, 1500.0, sr) > eq_response_db(&eq, 100.0, sr));
        // a low shelf reaches its gain at DC
        let mut eq = TrackEq::default();
        eq.gain_db[0] = -9.0;
        assert!((eq_response_db(&eq, 0.0, sr) + 9.0).abs() < 1e-4);
        // a high shelf reaches its gain at Nyquist
        let mut eq = TrackEq::default();
        eq.gain_db[2] = 4.0;
        assert!((eq_response_db(&eq, sr / 2.0, sr) - 4.0).abs() < 1e-3);
        // bands add in dB
        let mut both = TrackEq::default();
        both.gain_db = [-9.0, 6.0, 0.0];
        let at_dc = eq_response_db(&both, 0.0, sr);
        let mk = |g: [f32; 3]| TrackEq { gain_db: g, ..TrackEq::default() };
        assert!((at_dc - (eq_response_db(&mk([-9.0, 0.0, 0.0]), 0.0, sr) + eq_response_db(&mk([0.0, 6.0, 0.0]), 0.0, sr))).abs() < 1e-4);
    }

    #[test]
    fn the_sidechain_button_bounds_follow_the_slot_kind() {
        let empty = Rect::new(0, 0, 0, 0);
        // a native effect with an Editor button: left of it, capped at 130 px
        let (list, _) = editor_of(EffectKind::Delay, 3);
        let e = Editor::new(&list, 0, 300, 566, 3);
        let right = e.editor_button_bounds().x - 6;
        // width = min(130, right - 90): here right - 90 = 108, so the button is 108 px, not 130
        assert_eq!(e.sidechain_button_bounds(1, true, true), Rect::new(right - 108, e.title_row_y(), 108, 20));
        // without an Editor button it ends at the panel edge
        assert_eq!(e.sidechain_button_bounds(1, true, false), Rect::new(290 - 130, e.title_row_y(), 130, 20));
        // no sidechain, no insert, nothing selected: none
        assert_eq!(e.sidechain_button_bounds(1, false, true), empty);
        assert_eq!(e.sidechain_button_bounds(-1, true, true), empty);
        let none = Editor::new(&list, -1, 300, 566, 3);
        assert_eq!(none.sidechain_button_bounds(1, true, true), empty);
        // too narrow a panel: under 60 px wide, none
        let narrow = Editor::new(&list, 0, 150, 566, 3);
        assert_eq!(narrow.sidechain_button_bounds(1, true, false), empty);
        // the gate and the vocoder never have an Editor button beside it
        let (list, _) = editor_of(EffectKind::VolumeGate, 35);
        let e = Editor::new(&list, 0, 300, 566, 35);
        assert_eq!(e.sidechain_button_bounds(1, true, true), Rect::new(160, e.title_row_y(), 130, 20));
        // a plugin: under the plugin button, full width
        let (list, _) = editor_of(EffectKind::Plugin, 2);
        let e = Editor::new(&list, 0, 300, 566, 2);
        let b = e.plugin_button_bounds();
        assert_eq!(e.sidechain_button_bounds(1, true, false), Rect::new(b.x, b.y + b.h + 38, b.w, 22));
        // Facet / parametric EQ and Parallel have none; a soundgoodizer-like slot neither
        for kind in [EffectKind::FacetEq, EffectKind::ParametricEq, EffectKind::Parallel] {
            let list = SlotList::new(vec![fxk(kind)], 10);
            let e = Editor::new(&list, 0, 300, 566, 3);
            assert_eq!(e.sidechain_button_bounds(1, true, true), empty, "{kind:?}");
        }
        let (list, _) = editor_of(EffectKind::Delay, 3);
        let mut e = Editor::new(&list, 0, 300, 566, 3);
        e.soundgoodizer_like = true;
        assert_eq!(e.sidechain_button_bounds(1, true, true), empty);
    }

    #[test]
    fn the_gate_patterns_write_their_32_steps() {
        assert_eq!(GatePattern::ALL.map(|p| p.name())[0], "All open");
        assert_eq!(GatePattern::TranceGate.name(), "Trance gate");
        let mut params = [9.0f32; 40];
        GatePattern::OneBeatGate.apply_to(&mut params);
        assert_eq!(&params[..8], &[1.0, 1.0, 1.0, 1.0, 0.0, 0.0, 0.0, 0.0]);
        assert_eq!(params[32], 9.0); // only the steps are written
        GatePattern::FadeIn.apply_to(&mut params);
        assert_eq!(params[0], 1.0 / 32.0);
        assert_eq!(params[31], 1.0);
        GatePattern::FadeOut.apply_to(&mut params);
        assert_eq!(params[31], 1.0 - 31.0 / 32.0);
        assert_eq!(GatePattern::SidechainRamp.level(7), 1.0); // 0.15 + 7/5 clamps at 1
        assert_eq!(GatePattern::TranceGate.level(3), 0.0);
        assert_eq!(GatePattern::TranceGate.level(12), 0.4);
        assert_eq!(GatePattern::Offbeat.level(0), 0.0);
        assert_eq!(GatePattern::Offbeat.level(4), 1.0);
    }

    #[test]
    fn the_vocoder_band_level_menu_tilts_the_levels() {
        assert_eq!(BandLevelMenu::ALL.map(|m| m.name()), ["Reset band levels", "Brighter (tilt up)", "Darker (tilt down)"]);
        let mut levels = [0.0f32; 4];
        BandLevelMenu::Brighter.apply_to_levels(&mut levels);
        assert_eq!(levels, [0.5, 0.5 + 1.0 / 3.0, 0.5 + 2.0 / 3.0, 1.5]);
        BandLevelMenu::Darker.apply_to_levels(&mut levels);
        assert_eq!(levels[0], 1.5);
        assert_eq!(levels[3], 0.5);
        BandLevelMenu::Reset.apply_to_levels(&mut levels);
        assert_eq!(levels, [1.0; 4]);
        assert_eq!(BandLevelMenu::Brighter.level(0, 1), 0.5); // one band: n - 1 clamps at 1
    }

    #[test]
    fn a_press_in_the_editor_area_routes_by_kind() {
        // a plugin: its button opens the window
        let (list, _) = editor_of(EffectKind::Plugin, 3);
        let e = Editor::new(&list, 0, 300, 566, 3);
        let b = e.plugin_button_bounds();
        assert_eq!(e.press_at(b.x + 2, b.y + 2, false, true), EditorPress::PluginWindow);
        // the parametric EQ: the tall button area opens its window, a knob press is none (edited there)
        let peq_list = SlotList::new(vec![fxk(EffectKind::ParametricEq)], 10);
        let e = Editor::new(&peq_list, 0, 300, 566, 3);
        let b = e.plugin_button_bounds();
        assert_eq!(e.press_at(b.x + 2, b.y + 100, false, true), EditorPress::EqWindow);
        // the facet EQ likewise
        let facet = SlotList::new(vec![fxk(EffectKind::FacetEq)], 10);
        let e = Editor::new(&facet, 0, 300, 566, 3);
        assert_eq!(e.press_at(b.x + 2, b.y + 2, false, true), EditorPress::FacetEqWindow);
        // a native effect: the Editor button on the title row, and its knobs elsewhere
        let (list, _) = editor_of(EffectKind::Delay, 3);
        let e = Editor::new(&list, 0, 300, 566, 3);
        let eb = e.editor_button_bounds();
        assert_eq!(eb, Rect::new(204, e.knob_bounds(0).y - 29, 86, 20));
        assert_eq!(e.press_at(eb.x + 2, eb.y + 2, false, true), EditorPress::NativeEditor);
        assert_eq!(e.press_at(eb.x + 2, eb.y + 2, false, false), EditorPress::None); // no native window here
        assert_eq!(e.press_at(10, e.knob_bounds(0).y + 2, true, true), EditorPress::Knob(0));
        // the gate: steps drag, right press the patterns menu; no Editor button
        let (list, _) = editor_of(EffectKind::VolumeGate, 35);
        let e = Editor::new(&list, 0, 300, 566, 35);
        let g = e.gate_steps_bounds();
        assert_eq!(e.press_at(g.x + 2, g.y + 2, false, true), EditorPress::GateStepDrag);
        assert_eq!(e.press_at(g.x + 2, g.y + 2, true, true), EditorPress::GatePatterns);
        // the vocoder: band levels drag / menu
        let (list, _) = editor_of(EffectKind::Vocoder, 8);
        let e = Editor::new(&list, 0, 300, 566, 8);
        let v = e.band_levels_bounds();
        assert_eq!(e.press_at(v.x + 2, v.y + 2, false, true), EditorPress::BandLevelDrag);
        assert_eq!(e.press_at(v.x + 2, v.y + 2, true, true), EditorPress::BandLevelMenu);
        // tune: a key toggles its note parameter
        let (list, _) = editor_of(EffectKind::LynxTune, 18);
        let e = Editor::new(&list, 0, 300, 566, 18);
        assert_eq!(e.press_at(12, 400, false, true), EditorPress::TuneToggle(0));
        // nothing selected: nothing
        let e = Editor::new(&list, 9, 300, 566, 18);
        assert_eq!(e.press_at(12, 400, false, true), EditorPress::None);
    }

    fn peq_params() -> Vec<f32> {
        // a fresh LYNX-law parametric EQ (the core defaults), 40 parameters
        let mut p = vec![0.0f32; 40];
        let types = [2, 1, 1, 1, 1, 1, 3];
        let freqs = [80.0, 200.0, 500.0, 1200.0, 3000.0, 6000.0, 12000.0];
        for band in 0..7usize {
            p[peq_param(band as i32, 0) as usize] = PeqBandType::ALL[types[band]].value();
            p[peq_param(band as i32, 1) as usize] = peq_hz_value(freqs[band]);
            p[peq_param(band as i32, 2) as usize] = 0.5;
            p[peq_param(band as i32, 3) as usize] = peq_q_value(1.0);
        }
        p[PEQ_OUTPUT_PARAM as usize] = 0.5; // the fresh EQ's output
        p
    }

    #[test]
    fn the_peq_conversions_round_trip() {
        assert!((peq_hz(peq_hz_value(1000.0)) - 1000.0).abs() < 0.05); // f32-stored knob
        assert_eq!(peq_hz(0.0), 20.0);
        assert_eq!(peq_gain_db(0.5), 0.0);
        assert_eq!(peq_gain_db(1.0), 18.0);
        assert_eq!(peq_gain_value(0.0), 0.5);
        assert!((peq_q(peq_q_value(1.0)) - 1.0).abs() < 1.0e-5);
        assert_eq!(peq_slope_stages(peq_slope_value(3)), 3);
        assert_eq!(PeqBandType::from_value(PeqBandType::BandPass.value()), PeqBandType::BandPass);
        assert!(PeqBandType::Peak.has_gain() && !PeqBandType::LowCut.has_gain());
        assert_eq!(PeqBandType::LowShelf.name(), "Low shelf");
        // the graph mapping: log frequency, level clamped to the range, 0 dB for a non-finite level
        let area = RectF::new(0.0, 0.0, 1000.0, 200.0);
        assert!(peq_x_for_hz(area, 20.0).abs() < 1.0e-3);
        assert!((peq_hz_for_x(area, peq_x_for_hz(area, 1000.0)) - 1000.0).abs() < 0.01);
        assert_eq!(peq_y_for_db(area, 24.0, 24.0), 0.0);
        assert_eq!(peq_y_for_db(area, f64::NAN, 24.0), 100.0);
        assert_eq!(peq_db_for_y(area, 0.0, 24.0), 18.0); // hard ±18 clamp, not the range
        assert_eq!(peq_band_colour(0), 0xfff2767b);
        assert_eq!(peq_band_colour(7), peq_band_colour(0));
    }

    #[test]
    fn the_peq_band_menu_key_notes_and_reset() {
        let mut p = peq_params();
        assert_eq!(peq_law_of(&p), PeqLaw::Lynx);
        let menu = peq_band_menu(&p, 0);
        assert_eq!(menu.len(), 8); // the types only: a shelf on LYNX law has no slope rows
        assert_eq!(menu[2].label, "Low shelf");
        assert!(menu[2].ticked);
        assert_eq!(menu[1].set, vec![(0, PeqBandType::Peak.value())]);
        // a cut on LYNX law gets the slope stages
        p[peq_param(1, 0) as usize] = PeqBandType::LowCut.value();
        let menu = peq_band_menu(&p, 1);
        assert_eq!(menu.len(), 12);
        assert_eq!(menu[8].label, "12 dB/oct");
        assert!(menu[8].ticked);
        assert_eq!(menu[11].set, vec![(PEQ_SLOPE_PARAM + 1, peq_slope_value(4))]);
        // FL law (PEQ 2): the seven orders, ticked from the slope value
        p[PEQ_LAW_PARAM] = 0.5;
        p[(PEQ_SLOPE_PARAM + 1) as usize] = 3.0 / 6.0;
        let menu = peq_band_menu(&p, 1);
        assert_eq!(menu[8 + 3].label, "2");
        assert!(menu[8 + 3].ticked);
        assert_eq!(peq_order_text(&p, 1), "2");
        assert_eq!(peq_width_text(&p, 1), format!("BW {:.0}%", p[peq_param(1, 3) as usize] * 100.0));
        p[PEQ_LAW_PARAM] = 1.0; // PEQ 1: no order rows, always "12 dB/oct"
        assert_eq!(peq_band_menu(&p, 1).len(), 8);
        assert_eq!(peq_order_text(&p, 1), "12 dB/oct");
        // key notes: A4 = 69 = 440 Hz, in range; the lowest in-range key is below 25 Hz
        let notes = peq_key_notes();
        let a4 = notes.iter().find(|(k, _, _)| *k == 69).unwrap();
        assert_eq!(a4.1, 440.0);
        assert_eq!(a4.2, "A5   440 Hz"); // FL numbering: C5 = key 60
        assert!(notes.iter().all(|(_, hz, _)| (20.0..=20_000.0).contains(hz)));
        assert_eq!(peq_key_name(60), "C5");
        // reset: same law restores the fresh band, another law only the gain
        assert_eq!(peq_band_reset(&p, 1), vec![(peq_param(1, 2), 0.5)]);
        p[PEQ_LAW_PARAM] = 0.0;
        let reset = peq_band_reset(&p, 1);
        assert_eq!(reset.len(), 4);
        assert_eq!(reset[0], (peq_param(1, 0), PeqBandType::Peak.value()));
        assert_eq!(reset[2], (peq_param(1, 2), 0.5));
    }

    #[test]
    fn the_peq_handles_band_text_and_display_settings() {
        let mut p = peq_params();
        let area = RectF::new(0.0, 0.0, 1000.0, 200.0);
        // band 1 (200 Hz, gain 0 dB) sits on the centre line; band_at finds it within 12 px, Off bands never
        let (hx, hy) = peq_handle_position(area, &p, 1, 24.0);
        assert_eq!(hy, 100.0);
        assert_eq!(peq_band_at(area, &p, hx, hy, 24.0), 1);
        assert_eq!(peq_band_at(area, &p, hx + 12.0, hy, 24.0), -1); // not within 12 px (strict)
        p[peq_param(1, 0) as usize] = PeqBandType::Off.value();
        assert_eq!(peq_band_at(area, &p, hx, hy, 24.0), -1);
        // band text: type, frequency, gain (when it has one), width
        p[peq_param(1, 0) as usize] = PeqBandType::Peak.value();
        p[peq_param(1, 2) as usize] = peq_gain_value(3.0);
        let text = peq_band_text(&p, 1);
        assert!(text.starts_with("Band 2: Peak   200 Hz   +3.0 dB"), "{text}");
        assert_eq!(peq_param_text(&p, PEQ_OUTPUT_PARAM), "+0.0 dB");
        // display defaults and the position choice turning the heatmap on
        let mut settings = PeqDisplaySettings::default();
        assert!(settings.spectrum && !settings.heatmap && settings.solo_on_shift);
        settings.set_position(2);
        assert!(settings.heatmap);
        assert_eq!(settings.position_name(), "Bottom");
        settings.set_position(9);
        assert_eq!(settings.position, 2);
    }

    #[test]
    fn the_input_rows_arm_switch_and_box() {
        assert_eq!(arm_bounds(), Rect::new(8, 32, 24, 22));
        // Master: no arm button, the box starts at 8; an insert: the arm at 8..32, the box at 38
        assert_eq!(input_box_bounds(0, 300), Rect::new(8, 32, 284, 22));
        assert_eq!(input_box_bounds(3, 300), Rect::new(38, 32, 254, 22));
        // the hit test: the arm first, then the box, only for real tracks
        assert_eq!(input_at(3, 300, (10, 40)), 1);
        assert_eq!(input_at(3, 300, (40, 40)), 2);
        assert_eq!(input_at(3, 300, (7, 40)), 0);
        assert_eq!(input_at(0, 300, (10, 40)), 2); // the Master's box begins at 8
        assert_eq!(input_at(0, 300, (5, 40)), 0);
        assert_eq!(input_at(-1, 300, (10, 40)), 0); // no track: nothing
        // JUCE's edges: the right / bottom edges are outside
        assert_eq!(input_at(3, 300, (32, 40)), 0);
        assert_eq!(input_at(3, 300, (10, 54)), 0);
        // too narrow for an insert's box: it is empty and never hit
        assert!(input_box_bounds(3, 20).is_empty());
        assert_eq!(input_at(3, 20, (10, 40)), 1); // the arm still is there
        assert_eq!(input_at(3, 20, (39, 40)), 0);
    }

}
