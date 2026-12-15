//! Port of the pure geometry and hit testing of `MixerStrips` (`src/ui/MixerComponent.h` / `.cpp`): the strip's rows,
//! its control areas, what is under a point, the fader rail press, the folded group's tab, a VCA strip, the Current
//! track's meter and the wheel's scroll point. The JUCE widgets, painting and the engine behind them stay the host.
//!
//! `MixerStrips`' selection and layout are `lynx-ui-b`'s (`mix/mixer.rs`); the layout widths are `lynx-platform`'s
//! `mixer_layout`.

use lynx_core::song::automation::{AutomationTarget, AutomationTargetKind};
use lynx_core::song::links::PlaylistTrackMode;
use lynx_core::song::meter::{fader_rail_step_towards, fader_rail_steps_for_hold, UNITY_FADER};
use lynx_core::song::song::{fader_gain, fader_position};
use lynx_core::song::Song;
use lynx_platform::mixer_layout::{Layout, Spec};
use lynx_platform::strip_inserts;
use lynx_platform::value_control::{fader_spec, pan_spec, ValueSpec};
use lynx_platform::window_places::Rect;

use crate::geom::{bottom, contains, expanded, intersection, right, trimmed_left, with_width, with_y};
use crate::mixer_component::{fl_insert_list, ARROW_ROW_HEIGHT, HIDDEN_X, ICON_PITCH, ICON_ROWS};
use crate::mixer_helpers::{fader_to_db, send_spec, stereo_from_text, stereo_text};

/// The routing lane under the strips: the send switch, the send knob and the wires.
pub const SWITCH_HEIGHT: i32 = 16;
pub const SEND_KNOB_HEIGHT: i32 = 26;
pub const WIRES_HEIGHT: i32 = 14;
pub const LANE_HEIGHT: i32 = SWITCH_HEIGHT + SEND_KNOB_HEIGHT + WIRES_HEIGHT + 4;
/// The dB numbers beside the Master meter.
pub const MASTER_SCALE_WIDTH: i32 = 17;

/// What a strip shows, row by row, for its layout and height.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Rows {
    pub number_y: i32,
    pub icon_y: i32,
    pub header: i32,
    pub name_top: i32,
    pub name_height: i32,
    pub knobs_top: i32,
    pub knobs_height: i32,
    pub buttons_top: i32,
    pub buttons_height: i32,
    pub fader_top: i32,
    pub fader_bottom: i32,
    pub readout_height: i32,
    pub arm_y: i32,
    pub icons_top: i32,
    pub clock_top: i32,
    pub inserts_top: i32,
    pub inserts_height: i32,
    pub extras_top: i32,
}

impl Default for Rows {
    fn default() -> Self {
        Self {
            number_y: 4,
            icon_y: 19,
            header: 38,
            name_top: 0,
            name_height: 0,
            knobs_top: 0,
            knobs_height: 0,
            buttons_top: 0,
            buttons_height: 0,
            fader_top: 0,
            fader_bottom: 0,
            readout_height: 0,
            arm_y: -1,
            icons_top: -1,
            clock_top: -1,
            inserts_top: 0,
            inserts_height: 0,
            extras_top: 0,
        }
    }
}

/// What the rows depend on.
#[derive(Clone, Copy, Debug)]
pub struct RowsInput {
    pub height: i32,
    pub spec: Spec,
    pub layout: Layout,
    pub show_strip_inserts: bool,
    /// `extras_height (showCorrelation, showPeakValues)`.
    pub extras: i32,
}

/// The strip's rows, top to bottom (FL's Mixer layout).
pub fn rows(input: &RowsInput) -> Rows {
    let sp = input.spec;
    let compact = input.layout.is_compact();
    let mut r = Rows::default();
    r.header = if sp.vertical_name { 38 } else { 54 };
    // the vertical name column takes what the fader can spare (FL's runs the strip's upper part)
    r.name_height = if sp.vertical_name { ((input.height - 300) / 2).clamp(40, 110) } else { 0 };
    r.knobs_height = if !sp.stereo_knob {
        sp.knob_size + 8
    } else if sp.stacked_knobs {
        sp.knob_size + (sp.knob_size - 6) + 10
    } else {
        32
    };
    r.buttons_height = if compact { 32 } else { 20 }; // compact: mute above solo
    r.readout_height = if sp.db_readout { 16 } else { 0 };

    let mut y = r.header;
    if input.show_strip_inserts && strip_inserts::shown_in(input.layout) {
        // issue #154 part 2: the effects list under the band
        r.inserts_top = y + 2;
        r.inserts_height = strip_inserts::height(strip_inserts::rows_for(input.height));
        y += r.inserts_height + 2;
    }
    if sp.vertical_name && !sp.name_low {
        r.name_top = y;
        y += r.name_height;
    }
    r.knobs_top = y;
    r.buttons_top = r.knobs_top + r.knobs_height;
    r.fader_top = r.buttons_top + r.buttons_height + 6;

    let lane_top = input.height - LANE_HEIGHT;
    // FL's icon row above the route arrow, in every layout: "Enable effect slots / view editors", "Track latency",
    // "Arm disk recording"
    r.icons_top = lane_top - ARROW_ROW_HEIGHT - 2 - ICON_ROWS * ICON_PITCH;
    r.clock_top = r.icons_top + ICON_PITCH;
    r.arm_y = r.icons_top + 2 * ICON_PITCH + (ICON_PITCH - 13) / 2;
    let mut low = r.icons_top - r.readout_height - 4;
    if fl_insert_list(input.layout, input.show_strip_inserts) {
        // FL's Extra large splits the icon row: the plug under the slots' names, above the route arrow
        r.icons_top = lane_top - ARROW_ROW_HEIGHT - 2 - ICON_PITCH;
        r.inserts_height = strip_inserts::height_of(strip_inserts::FL_EXTRA_LARGE, strip_inserts::rows_for(input.height));
        r.inserts_top = r.icons_top - r.inserts_height;
        r.clock_top = r.inserts_top - 2 * ICON_PITCH;
        r.arm_y = r.clock_top + ICON_PITCH + (ICON_PITCH - 13) / 2;
        low = r.clock_top - r.readout_height - 4;
    }
    // the correlation bar and the peak value box (LYNX extras) under the dB read-out
    if input.extras > 0 {
        low -= input.extras;
        r.extras_top = low + r.readout_height + 2;
    }
    if sp.vertical_name && sp.name_low {
        // the alt layouts: the name runs up from the strip's bottom; the dB read-out stays under the fader
        r.name_top = low + r.readout_height - r.name_height;
        low = r.name_top - 4 - r.readout_height;
    }
    r.fader_bottom = (r.fader_top + 40).max(low);
    r
}

/// A strip's hit parts (the C++ `Part`).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Part {
    #[default]
    None,
    Pan,
    Stereo,
    Fader,
    Meter,
    Mute,
    Solo,
    Route,
    Send,
    Header,
    Body,
    Add,
    Arm,
    Input,
    Fold,
    Tab,
    Inserts,
    Invert,
    Swap,
    EffectSlots,
    Latency,
}

/// One strip's geometry: where it is and what it shows.
#[derive(Clone, Copy, Debug)]
pub struct Strip {
    pub x: i32,
    pub track: i32,
    /// `stripWidthOf (track)`: the Master's, the Current track's, a fold tab's or a strip's.
    pub width: i32,
    pub height: i32,
    pub spec: Spec,
    pub layout: Layout,
    pub rows: Rows,
    /// `isFoldTab (track)`: this strip is a folded group's tab, so it shows no insert list.
    pub fold_tab: bool,
}

impl Strip {
    pub fn new(x: i32, track: i32, width: i32, height: i32, spec: Spec, layout: Layout, rows: Rows) -> Self {
        Self { x, track, width, height, spec, layout, rows, fold_tab: false }
    }

    fn w(&self) -> i32 {
        self.width - self.spec.gap
    }

    fn compact(&self) -> bool {
        self.layout.is_compact()
    }

    pub fn lane_top(&self) -> i32 {
        self.height - LANE_HEIGHT
    }

    pub fn header_area(&self) -> Rect {
        Rect::new(self.x, 0, self.w(), self.rows.header)
    }

    pub fn name_area(&self) -> Rect {
        let w = self.w();
        if self.rows.name_height <= 0 {
            // Extra large: the name row of the header
            return Rect::new(self.x + 3, 38, w - 6, 14);
        }
        // the name runs up the strip's left part; the right part shows the meters
        let name_width = if self.compact() { w } else { (w - 2 * self.spec.meter_width - 8).max(14) };
        Rect::new(self.x, self.rows.name_top, name_width, self.rows.name_height)
    }

    pub fn icon_area(&self) -> Rect {
        let w = self.w();
        let size = 16.min(w - 2);
        Rect::new(self.x + (w - size) / 2, self.rows.icon_y, size, size)
    }

    pub fn arm_area(&self) -> Rect {
        if self.rows.arm_y >= 0 {
            Rect::new(self.x + (self.w() - 13) / 2, self.rows.arm_y, 13, 13)
        } else {
            Rect::new(self.x + 4, 4, 13, 13)
        }
    }

    pub fn effect_slots_icon(&self) -> Rect {
        let w = self.w();
        Rect::new(self.x + (w - 14) / 2, self.rows.icons_top + (ICON_PITCH - 14) / 2, 14, 14)
    }

    pub fn latency_icon(&self) -> Rect {
        with_y(self.effect_slots_icon(), self.rows.clock_top + (ICON_PITCH - 14) / 2)
    }

    /// A thin level bar under the header (inserts with an input source).
    pub fn input_area(&self) -> Rect {
        Rect::new(self.x + 3, self.rows.header - 3, self.w() - 6, 3)
    }

    pub fn pan_area(&self) -> Rect {
        let r = &self.rows;
        let sp = self.spec;
        let w = self.w();
        if !sp.stereo_knob {
            return Rect::new(self.x, r.knobs_top, w, r.knobs_height);
        }
        if sp.stacked_knobs {
            return Rect::new(self.x, r.knobs_top, w, sp.knob_size + 4);
        }
        Rect::new(self.x, r.knobs_top, w / 2, r.knobs_height)
    }

    pub fn stereo_area(&self) -> Rect {
        let r = &self.rows;
        let sp = self.spec;
        let w = self.w();
        if !sp.stereo_knob {
            return Rect::new(0, 0, 0, 0);
        }
        if sp.stacked_knobs {
            return Rect::new(self.x, r.knobs_top + sp.knob_size + 4, w, r.knobs_height - sp.knob_size - 4);
        }
        Rect::new(self.x + w / 2, r.knobs_top, w - w / 2, r.knobs_height)
    }

    /// "Reverse polarity" left of the stereo knob (empty where the strip has no room).
    pub fn invert_icon(&self) -> Rect {
        let a = self.stereo_area();
        let sp = self.spec;
        let knob = if sp.stacked_knobs { sp.knob_size - 6 } else { 22 };
        let room = (a.w - knob) / 2;
        if a.is_empty() || room < 9 || a.h < 22 {
            return Rect::new(0, 0, 0, 0);
        }
        let w = 12.min(room - 1);
        Rect::new(a.x + (room - w) / 2, a.y + a.h / 2 - 11, w, 10)
    }

    /// "Swap left and right", under the polarity icon.
    pub fn swap_icon(&self) -> Rect {
        let i = self.invert_icon();
        if i.is_empty() {
            return i;
        }
        Rect::new(i.x, i.y + 12, i.w, i.h)
    }

    pub fn mute_area(&self) -> Rect {
        let r = &self.rows;
        let w = self.w();
        if self.compact() {
            return Rect::new(self.x, r.buttons_top, w, 16);
        }
        if self.track == 0 {
            return Rect::new(self.x + 4, r.buttons_top, 24, r.buttons_height);
        }
        Rect::new(self.x + 2, r.buttons_top, w / 2 - 2, r.buttons_height)
    }

    pub fn solo_area(&self) -> Rect {
        let r = &self.rows;
        let w = self.w();
        if self.compact() {
            return Rect::new(self.x + (w - 16) / 2, r.buttons_top + 16, 16, 16);
        }
        Rect::new(self.x + w - 24.min(w / 2), r.buttons_top, 24.min(w / 2), r.buttons_height)
    }

    pub fn fader_area(&self) -> Rect {
        let r = &self.rows;
        let inset = if self.compact() { 1 } else { 5 };
        Rect::new(self.x + inset, r.fader_top, self.w() - 2 * inset, r.fader_bottom - r.fader_top)
    }

    pub fn meter_area(&self) -> Rect {
        with_width(self.fader_area(), self.spec.meter_width * 2 + 2)
    }

    /// The correlation bar under the read-out (empty while off).
    pub fn correlation_area(&self, show_correlation: bool) -> Rect {
        if !show_correlation {
            return Rect::new(0, 0, 0, 0);
        }
        let fader = self.fader_area();
        Rect::new(fader.x, self.rows.extras_top + 1, fader.w, crate::mixer_component::CORRELATION_ROW_HEIGHT - 2)
    }

    /// The peak value box under the read-out (empty while off).
    pub fn peak_value_area(&self, show_peak_values: bool, show_correlation: bool) -> Rect {
        if !show_peak_values {
            return Rect::new(0, 0, 0, 0);
        }
        let fader = self.fader_area();
        Rect::new(
            fader.x,
            self.rows.extras_top + if show_correlation { crate::mixer_component::CORRELATION_ROW_HEIGHT } else { 0 },
            fader.w,
            crate::mixer_component::PEAK_ROW_HEIGHT - 1,
        )
    }

    /// The gain-reduction meter in the gap between the meters and the fader.
    pub fn gr_area(&self) -> Rect {
        let meters = self.meter_area();
        if self.compact() { trimmed_left(meters, meters.w - 2) } else { Rect::new(right(meters) + 1, meters.y, 3, meters.h) }
    }

    /// The fader without the meters (the rail a press steps along).
    pub fn fader_rail(&self) -> Rect {
        let left = self.spec.meter_width * 2 + if self.compact() { 3 } else { 6 } + if self.track == 0 { MASTER_SCALE_WIDTH } else { 0 };
        trimmed_left(self.fader_area(), left)
    }

    pub fn route_area(&self) -> Rect {
        let inset = if self.compact() { 1 } else { 5 };
        Rect::new(self.x + inset, self.lane_top() + 2, self.w() - 2 * inset, SWITCH_HEIGHT)
    }

    /// FL's route arrow at the strip's foot.
    pub fn arrow_area(&self) -> Rect {
        Rect::new(self.x, self.lane_top() - ARROW_ROW_HEIGHT - 2, self.w(), ARROW_ROW_HEIGHT)
    }

    /// The strip's insert effects list (empty while the view is off or on a fold tab).
    pub fn inserts_area(&self) -> Rect {
        if self.rows.inserts_height <= 0 || self.track < 0 || self.fold_tab {
            return Rect::new(0, 0, 0, 0);
        }
        Rect::new(self.x + 2, self.rows.inserts_top, self.w() - 4, self.rows.inserts_height - 4)
    }

    /// The send level knob in the routing lane.
    pub fn send_area(&self) -> Rect {
        Rect::new(self.x, self.lane_top() + 2 + SWITCH_HEIGHT, self.w(), SEND_KNOB_HEIGHT)
    }

    /// The fader's cap where `value` puts it.
    pub fn fader_cap(&self, value: f32) -> Rect {
        let rail = self.fader_rail();
        let cap_y = bottom(rail) - (value * rail.h as f32) as i32;
        Rect::new(rail.x, cap_y - 6, rail.w, 12)
    }

    /// The hint / value tip's area for a part (`{}` for the parts without one).
    pub fn tip_area(&self, part: Part, value: f32) -> Rect {
        match part {
            Part::Pan => self.pan_area(),
            Part::Stereo => self.stereo_area(),
            Part::Send => self.send_area(),
            Part::Route => self.route_area(),
            Part::Fader => self.fader_cap(value),
            _ => Rect::new(0, 0, 0, 0),
        }
    }

    /// The thin level bars beside a vertical name (the Wide layouts); empty when the layout has none.
    pub fn name_bars(&self) -> Rect {
        let sp = &self.spec;
        if !sp.vertical_name || sp.name_low || self.compact() || self.track <= 0 {
            return Rect::new(0, 0, 0, 0);
        }
        let box_ = self.name_area();
        let plate_width = self.width - sp.gap;
        Rect::new(right(box_) + 2, box_.y + 6, plate_width - box_.w - 6, box_.h - 12)
    }

    /// The first insert-list row in view, from the saved first row (`clampFirst`).
    pub fn inserts_first(&self, saved_first: i32, effects: i32, geometry: strip_inserts::Geometry) -> i32 {
        strip_inserts::clamp_first(geometry, saved_first, effects, strip_inserts::rows_that_fit(geometry, self.inserts_area().h))
    }

    /// The insert-list item under a point, `-1` outside the list (`itemAt`).
    pub fn inserts_item_at(&self, p: (i32, i32), saved_first: i32, effects: i32, geometry: strip_inserts::Geometry) -> i32 {
        let box_ = self.inserts_area();
        if !contains(box_, p.0, p.1) {
            return -1;
        }
        let rows = strip_inserts::rows_that_fit(geometry, box_.h);
        strip_inserts::item_at(geometry, effects, self.inserts_first(saved_first, effects, geometry), rows, p.1 - box_.y)
    }

    /// What is under a point (the C++ `partAt`).
    pub fn part_at(&self, p: (i32, i32), ctx: &HitContext) -> Part {
        if self.track == ctx.tracks {
            return Part::Add;
        }
        if self.track < 0 || self.track > ctx.tracks {
            return Part::None;
        }
        if ctx.fold_tab {
            return Part::Tab;
        }
        if ctx.fold_head && contains(fold_area(self.x, &self.rows), p.0, p.1) {
            return Part::Fold;
        }
        if contains(expanded(self.arm_area(), 1, 1), p.0, p.1) {
            return Part::Arm;
        }
        if contains(expanded(self.effect_slots_icon(), 1, 1), p.0, p.1) {
            return Part::EffectSlots;
        }
        if contains(expanded(self.latency_icon(), 1, 1), p.0, p.1) {
            return Part::Latency;
        }
        if self.track > 0 && ctx.has_input_source && contains(expanded(self.input_area(), 0, 2), p.0, p.1) {
            return Part::Input;
        }
        if contains(self.inserts_area(), p.0, p.1) {
            return Part::Inserts;
        }
        if contains(self.header_area(), p.0, p.1) || contains(self.name_area(), p.0, p.1) {
            return Part::Header;
        }
        // FL's route arrow: the Send switch from the selected track, as the "→ n" pill
        if ctx.sending && contains(self.arrow_area(), p.0, p.1) && ctx.route {
            return Part::Route;
        }
        if contains(self.pan_area(), p.0, p.1) {
            return Part::Pan;
        }
        if contains(expanded(self.invert_icon(), 1, 1), p.0, p.1) {
            return Part::Invert;
        }
        if contains(expanded(self.swap_icon(), 1, 1), p.0, p.1) {
            return Part::Swap;
        }
        if contains(self.stereo_area(), p.0, p.1) {
            return Part::Stereo;
        }
        if contains(self.mute_area(), p.0, p.1) {
            return Part::Mute;
        }
        if self.track > 0 && contains(self.solo_area(), p.0, p.1) {
            return Part::Solo;
        }
        if ctx.sending && contains(self.route_area(), p.0, p.1) && ctx.route {
            return Part::Route;
        }
        if ctx.sending && contains(self.send_area(), p.0, p.1) && ctx.send_route {
            return Part::Send;
        }
        if contains(self.meter_area(), p.0, p.1) {
            return Part::Meter;
        }
        if contains(expanded(self.fader_rail(), 0, 6), p.0, p.1) {
            return Part::Fader;
        }
        Part::Body
    }

    /// What is under a point of a VCA strip (it has no slots, pan, EQ or routing).
    pub fn vca_part_at(&self, p: (i32, i32)) -> Part {
        if contains(self.header_area(), p.0, p.1) || contains(self.name_area(), p.0, p.1) {
            return Part::Header;
        }
        if contains(self.mute_area(), p.0, p.1) {
            return Part::Mute;
        }
        if contains(self.solo_area(), p.0, p.1) {
            return Part::Solo;
        }
        if contains(self.meter_area(), p.0, p.1) {
            return Part::Meter;
        }
        if contains(expanded(self.fader_rail(), 0, 6), p.0, p.1) {
            return Part::Fader;
        }
        Part::Body
    }

    /// Whether a point is on the Current track's strip.
    pub fn on_current_strip(&self, p: (i32, i32), current_x: i32) -> bool {
        current_x != HIDDEN_X
            && p.0 >= self.x
            && p.0 < self.x + self.width - self.spec.gap
            && p.1 < self.lane_top()
    }

    /// The Current track's meter: a box centred in its strip, down to the Master's fader bottom.
    pub fn current_meter(&self, current_x: i32, master_fader_area: Rect) -> Rect {
        if current_x == HIDDEN_X {
            return Rect::new(0, 0, 0, 0);
        }
        let w = self.width - self.spec.gap;
        let box_width = (w - 8).min(2 * self.spec.meter_width + 2 + 12);
        let top = self.rows.header + 10;
        let low = (top + 40).max(bottom(master_fader_area));
        Rect::new(self.x + (w - box_width) / 2, top, box_width, low - top)
    }

    /// The Current track's effects plug icon (the C++ `currentPlugIcon`), on the icon row of the Master's strip.
    pub fn current_plug_icon(&self, current_x: i32) -> Rect {
        if current_x == HIDDEN_X {
            return Rect::new(0, 0, 0, 0);
        }
        let w = self.width - self.spec.gap;
        Rect::new(self.x + (w - 14) / 2, self.effect_slots_icon().y, 14, 14)
    }

    /// The Current track's arm icon (the C++ `currentArmArea`): none in FL's Extra large layout, which has the plug only.
    pub fn current_arm_area(&self, current_x: i32, fl_insert_list: bool) -> Rect {
        if current_x == HIDDEN_X || fl_insert_list {
            return Rect::new(0, 0, 0, 0);
        }
        let w = self.width - self.spec.gap;
        Rect::new(self.x + (w - 13) / 2, self.arm_area().y, 13, 13)
    }
}

/// What `part_at` needs of the mixer around the strip.
#[derive(Clone, Copy, Debug)]
pub struct HitContext {
    pub tracks: i32,
    /// The selected insert > 0 and not this strip.
    pub sending: bool,
    pub fold_tab: bool,
    pub fold_head: bool,
    pub has_input_source: bool,
    /// `routes (selected, t) || canRoute (selected, t)`.
    pub route: bool,
    /// `routes (selected, t)`.
    pub send_route: bool,
}

impl HitContext {
    pub fn new(tracks: i32, sending: bool) -> Self {
        Self {
            tracks,
            sending,
            fold_tab: false,
            fold_head: false,
            has_input_source: false,
            route: false,
            send_route: false,
        }
    }
}

/// The fold chevron of a group's first strip.
pub fn fold_area(x: i32, rows: &Rows) -> Rect {
    Rect::new(x + 1, rows.icon_y, 12, 16)
}

/// The loudest level of the members a folded tab stands for (`tab_of`: each member's tab, -1 none).
pub fn tab_level(tab_of: &[i32], levels: &[f32], t: i32) -> f32 {
    let mut level = 0.0f32;
    for (m, &tab) in tab_of.iter().enumerate() {
        if tab == t {
            for ch in 0..2 {
                if let Some(&v) = levels.get(m * 2 + ch) {
                    level = level.max(v);
                }
            }
        }
    }
    level
}

// --- the VCA strip (MixerStrips::vcaMeter / vcaShownLevel / vcaNote) -----------------------------------
// `vcas_of` / `vca_reach` / `vca_gain` are `core/MixerOps.h`'s laws. Their full port is `lynx-core-e`'s
// `mixerops`, which this crate cannot depend on; the VCA strip's hint needs them here.
// shortcut: duplicate MixerOps' VCA chain until lynx-core exports it to this crate.

/// The VCAs that act on `track`: those it is a member of and their parents, each once (a cycle stops).
fn vcas_of(song: &Song, track: i32) -> Vec<i32> {
    let mut out = Vec::new();
    let n = song.vcas.len() as i32;
    for v in 0..n {
        if song.vcas[v as usize].members.binary_search(&track).is_ok() {
            let mut p = v;
            let mut guard = 0;
            while p >= 0 && p < n && guard <= n {
                if !out.contains(&p) {
                    out.push(p);
                }
                p = song.vcas[p as usize].parent;
                guard += 1;
            }
        }
    }
    out
}

/// The inserts VCA `vca` reaches (directly or through a child VCA).
fn vca_reach(song: &Song, vca: i32) -> Vec<i32> {
    let mut out = Vec::new();
    for t in 1..song.mixer.size() as i32 {
        if vcas_of(song, t).contains(&vca) {
            out.push(t);
        }
    }
    out
}

/// The VCAs' linear gain on `track` (1 when it is in none), from their fader positions.
fn vca_gain(song: &Song, track: i32) -> f32 {
    if song.vcas.is_empty() {
        return 1.0;
    }
    let mut g = 1.0;
    for v in vcas_of(song, track) {
        g *= fader_gain(song.vcas[v as usize].level);
    }
    g
}

/// A VCA strip's meter: the loudest member's level for `channel` (0 left, 1 right), 0 for an unknown VCA.
pub fn vca_meter(song: &Song, i: i32, channel: i32, levels: &[f32]) -> f32 {
    let mut level = 0.0f32;
    if i < 0 || i >= song.vcas.len() as i32 {
        return level;
    }
    for m in vca_reach(song, i) {
        if m < 0 || channel < 0 {
            continue;
        }
        if let Some(&v) = levels.get(m as usize * 2 + channel as usize) {
            level = level.max(v);
        }
    }
    level
}

/// A VCA strip's fader value: what its automation shows while it plays, else its own level (`unityFader` for an
/// unknown VCA).
pub fn vca_shown_level(song: &Song, i: i32, shown: Option<f32>) -> f32 {
    if i < 0 || i >= song.vcas.len() as i32 {
        return UNITY_FADER;
    }
    shown.unwrap_or(song.vcas[i as usize].level)
}

/// A member insert's fader hint: each VCA on it with its level (and Muted), then the level that plays.
/// Empty when the insert has no VCA. `muted_text` is the translated "Muted".
pub fn vca_note(song: &Song, track: i32, muted_text: &str) -> String {
    if song.vcas.is_empty() || track <= 0 || track >= song.mixer.size() as i32 {
        return String::new();
    }
    let chain = vcas_of(song, track);
    if chain.is_empty() {
        return String::new();
    }
    let parts: Vec<String> = chain
        .iter()
        .map(|&v| {
            let vca = &song.vcas[v as usize];
            format!(
                "VCA '{}' {} dB{}",
                vca.name,
                fader_to_db(vca.level),
                if vca.muted { format!(" ({muted_text})") } else { String::new() }
            )
        })
        .collect();
    let playing = fader_position(fader_gain(song.mixer[track as usize].volume) * vca_gain(song, track));
    format!("({} \u{2192} {} dB)", parts.join(", "), fader_to_db(playing))
}

/// A VCA strip's fader contract and automation target (`MixerStrips::vcaSpec`): its name and "VCA level", the
/// fader's range defaulting at unity, the drag sweep at least 60 px (the rail's height), and the VCA's level target.
pub fn vca_spec(song: &Song, i: i32, rail_height: i32) -> (ValueSpec, AutomationTarget) {
    let name = if i >= 0 && i < song.vcas.len() as i32 { song.vcas[i as usize].name.clone() } else { String::new() };
    let mut spec = fader_spec(&format!("{name} - VCA level"), UNITY_FADER as f64);
    spec.pixels_for_range = 60f64.max(rail_height as f64);
    (spec, AutomationTarget { kind: AutomationTargetKind::VcaLevel, index: i, slot: 0, param: 0 })
}

fn strip_track_name(song: &Song, t: i32) -> String {
    if t >= 0 && t < song.mixer.size() as i32 {
        song.mixer[t as usize].name.clone()
    } else {
        String::new()
    }
}

/// A strip control's contract and automation target (`MixerStrips::specFor`):
/// pan (-1..1, 150 px sweep), stereo separation (-1..1, its text laws, no target), the send knob from
/// `selected` into `t` (the fader curve, 120 px, `MixerSend` target), else the volume fader (its sweep the
/// rail's height, at least 60 px; `rail_height` is the rail height of track `max(0, t)`, the host's geometry).
pub fn strip_spec(song: &Song, selected: i32, part: Part, t: i32, rail_height: i32) -> (ValueSpec, Option<AutomationTarget>) {
    let name = strip_track_name(song, t);
    if part == Part::Pan {
        let mut spec = pan_spec(&format!("{name} - Pan"));
        spec.pixels_for_range = 150.0;
        return (spec, Some(AutomationTarget { kind: AutomationTargetKind::MixerPan, index: t, slot: 0, param: 0 }));
    }
    if part == Part::Stereo {
        // stereoSpec: -1 widest, 0 normal, +1 mono; no automation target is set in the C++
        let mut spec = ValueSpec::new(&format!("{name} - Stereo separation"), -1.0, 1.0, 0.0);
        spec.to_text = Some(stereo_text);
        spec.from_text = Some(stereo_from_text);
        return (spec, None);
    }
    if part == Part::Send {
        let what = if t == 0 {
            "Level to Master"
        } else if song.send_pre(selected, t) {
            "Send level (pre-fader)"
        } else {
            "Send level"
        };
        let from = strip_track_name(song, selected);
        let spec = send_spec(&format!("{from} \u{2192} {name} - {what}"));
        return (spec, Some(AutomationTarget { kind: AutomationTargetKind::MixerSend, index: selected, slot: t, param: 0 }));
    }
    let mut spec = fader_spec(&format!("{name} - Volume"), UNITY_FADER as f64);
    spec.pixels_for_range = 60f64.max(rail_height as f64);
    (spec, Some(AutomationTarget { kind: AutomationTargetKind::MixerVolume, index: t, slot: 0, param: 0 }))
}

/// The value a strip control shows (`MixerStrips::valueOf`): pan, stereo or volume as stored; a send's level
/// as its fader position. An out-of-range track shows 0 (the C++ indexes unchecked).
pub fn strip_value_of(song: &Song, selected: i32, part: Part, t: i32) -> f64 {
    if part == Part::Send {
        return fader_position(song.route_level(selected, t)) as f64;
    }
    if t < 0 || t >= song.mixer.size() as i32 {
        return 0.0;
    }
    let track = &song.mixer[t as usize];
    match part {
        Part::Pan => track.pan as f64,
        Part::Stereo => track.stereo as f64,
        _ => track.volume as f64,
    }
}

/// The other selected strips' values while one is dragged (`MixerStrips::setValue`'s group move): each moves
/// by the dragged control's delta from where the drag grabbed it (`grab`), pan clamped to -1..1 and the
/// fader to 0..1. `group` is empty unless the drag is on its own track and part.
pub fn group_move_values(part: Part, value: f32, grab: f32, group: &[(i32, f32)]) -> Vec<(i32, f32)> {
    let delta = value - grab;
    group
        .iter()
        .map(|&(other, start)| {
            let v = match part {
                Part::Pan => (start + delta).clamp(-1.0, 1.0),
                _ => (start + delta).clamp(0.0, 1.0),
            };
            (other, v)
        })
        .collect()
}

/// Whether insert `t` is the mixer track of an audio Playlist track (the strip then shows FL's audio icon): the
/// Master (0) never is, nor an out-of-range insert (`MixerStrips::linkedToAudioTrack` without its song-stamp cache).
pub fn linked_to_audio_track(song: &Song, t: i32) -> bool {
    if t <= 0 || t >= song.mixer.size() as i32 {
        return false;
    }
    song.playlist_tracks.iter().any(|track| track.mode == PlaylistTrackMode::Audio && track.mixer_track == t)
}

/// The fader position under `mouse_y` (clamped to the rail), what a rail press aims at.
pub fn rail_target(rail: Rect, mouse_y: i32) -> f32 {
    if rail.h <= 0 {
        return 0.0;
    }
    (((rail.y + rail.h) - mouse_y) as f32 / rail.h as f32).clamp(0.0, 1.0)
}

/// A press on a fader's rail: FL steps towards the mouse at once, then one step every ~64 ms while held.
#[derive(Clone, Copy, Debug)]
pub struct RailPress {
    pub strip: i32,
    pub mouse_y: i32,
    pub press_ms: f64,
    pub steps: i32,
    pub released: bool,
}

impl RailPress {
    pub fn begin(strip: i32, mouse_y: i32, press_ms: f64) -> Self {
        Self { strip, mouse_y, press_ms, steps: 0, released: false }
    }

    pub fn drag_to(&mut self, mouse_y: i32) {
        self.mouse_y = mouse_y;
    }

    pub fn release(&mut self) {
        self.released = true;
    }

    /// Where a press aims: the fader position under the mouse (clamped to the rail).
    pub fn target(&self, rail: Rect) -> f32 {
        rail_target(rail, self.mouse_y)
    }

    /// One step towards the mouse; nothing once the button is up.
    pub fn step_once(&mut self, value: f32, rail: Rect) -> f32 {
        if self.released {
            return value;
        }
        self.steps += 1;
        fader_rail_step_towards(value, self.target(rail))
    }

    /// Every step due `now_ms` after the press (at most 64 at once, as the C++ guard).
    pub fn step_held(&mut self, now_ms: f64, mut value: f32, rail: Rect) -> f32 {
        if self.released {
            return value;
        }
        let due = fader_rail_steps_for_hold((now_ms - self.press_ms) as i32);
        for _ in 0..64 {
            if self.steps >= due {
                break;
            }
            value = self.step_once(value, rail);
        }
        value
    }
}

/// The point nearest `preferred` (same row first) where the wheel scrolls the strips, inside `within` and the strips'
/// `bounds`; `preferred` itself when none is found. `scrolls` says whether a point is a strip's blank body.
pub fn wheel_scroll_point(
    preferred: (i32, i32),
    within: Rect,
    bounds: Rect,
    height: i32,
    mut scrolls: impl FnMut(i32, i32) -> bool,
) -> (i32, i32) {
    let within = intersection(within, bounds);
    let mut dy = 0;
    while dy < height {
        for y in [preferred.1 + dy, preferred.1 - dy] {
            let mut dx = 0;
            while dx < 600 {
                for x in [preferred.0 + dx, preferred.0 - dx] {
                    if contains(within, x, y) && scrolls(x, y) {
                        return (x, y);
                    }
                }
                dx += 2;
            }
        }
        dy += 4;
    }
    preferred
}

/// Whether a strip shows the send switch and the routing controls: an insert is selected, not this strip.
pub fn is_sending(selected: i32, track: i32, tracks: i32) -> bool {
    selected > 0 && track != selected && selected < tracks
}

/// A strip is silenced by its mute, a muted VCA, or a solo elsewhere that leaves it inaudible (the Master only by
/// its own mute).
pub fn is_silenced(muted: bool, master: bool, vca_muted: bool, any_solo: bool, audible: bool) -> bool {
    if muted {
        return true;
    }
    if master {
        return false;
    }
    if vca_muted {
        return true;
    }
    if !any_solo {
        return false;
    }
    !audible
}

/// The gain-reduction meter's value: the loudest enabled LYNX dynamics effect's meter (0..1), -1 when none.
/// `meters` is (enabled, reports gain reduction, the effect's meter) per slot.
pub fn gain_reduction(meters: impl IntoIterator<Item = (bool, bool, f32)>) -> f32 {
    meters
        .into_iter()
        .filter(|&(enabled, reports, _)| enabled && reports)
        .fold(-1.0f32, |gr, (_, _, v)| gr.max(v.clamp(0.0, 1.0)))
}

/// FL's pointer on a strip: a pointing hand on the fader, the mute / solo switch and the small switches; the name,
/// the knobs, the meter and the routing row keep the arrow.
pub fn pointing_hand(part: Part) -> bool {
    matches!(
        part,
        Part::Fader | Part::Mute | Part::Solo | Part::Invert | Part::Swap | Part::Arm | Part::Fold | Part::EffectSlots | Part::Latency
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::mixer_component::extras_height;
    use lynx_platform::mixer_layout;

    fn spec() -> Spec {
        mixer_layout::spec_of(Layout::Wide)
    }

    fn strip(track: i32, width: i32, height: i32) -> Strip {
        let input = RowsInput { height, spec: spec(), layout: Layout::Wide, show_strip_inserts: false, extras: 0 };
        Strip::new(0, track, width, height, spec(), Layout::Wide, rows(&input))
    }

    #[test]
    fn the_rows_follow_the_layout_and_the_height() {
        let s = spec();
        let input = RowsInput { height: 700, spec: s, layout: Layout::Wide, show_strip_inserts: false, extras: 0 };
        let r = rows(&input);
        assert_eq!(r.header, 38);
        assert_eq!(r.name_height, ((700 - 300) / 2).clamp(40, 110));
        assert_eq!(r.knobs_top, r.header + r.name_height);
        assert_eq!(r.buttons_top, r.knobs_top + r.knobs_height);
        assert_eq!(r.fader_top, r.buttons_top + 20 + 6);
        assert_eq!(r.icons_top, 700 - LANE_HEIGHT - ARROW_ROW_HEIGHT - 2 - 3 * ICON_PITCH);
        assert_eq!(r.clock_top, r.icons_top + ICON_PITCH);
        assert_eq!(r.arm_y, r.icons_top + 2 * ICON_PITCH + 2);
        assert!(r.fader_bottom >= r.fader_top + 40);
        // a short strip: the fader keeps its 40 px
        let input = RowsInput { height: 260, ..input };
        let r = rows(&input);
        assert_eq!(r.fader_bottom, r.fader_top + 40);
        // the extras shorten the fader
        let input = RowsInput { height: 700, extras: extras_height(true, true), ..input };
        let r = rows(&input);
        assert_eq!(r.extras_top, r.icons_top - extras_height(true, true) - 2);
    }

    #[test]
    fn fl_extra_large_splits_the_icon_row() {
        let input = RowsInput { height: 700, spec: spec(), layout: Layout::ExtraLarge, show_strip_inserts: false, extras: 0 };
        let r = rows(&input);
        let lane_top = 700 - LANE_HEIGHT;
        assert_eq!(r.icons_top, lane_top - ARROW_ROW_HEIGHT - 2 - ICON_PITCH);
        assert_eq!(r.inserts_height, strip_inserts::height_of(strip_inserts::FL_EXTRA_LARGE, strip_inserts::rows_for(700)));
        assert_eq!(r.inserts_top, r.icons_top - r.inserts_height);
        assert_eq!(r.clock_top, r.inserts_top - 2 * ICON_PITCH);
    }

    #[test]
    fn the_extras_shorten_the_fader_and_sit_under_the_read_out() {
        // src/MixerQolShot190qh.inc: on, the fader is shorter by the two rows; the bar and the box under the read-out
        let input = |extras| RowsInput { height: 700, spec: spec(), layout: Layout::Wide, show_strip_inserts: false, extras };
        let plain = Strip::new(0, 3, 44, 700, spec(), Layout::Wide, rows(&input(0)));
        let with = Strip::new(0, 3, 44, 700, spec(), Layout::Wide, rows(&input(extras_height(true, true))));
        assert_eq!(plain.fader_area().h - with.fader_area().h, extras_height(true, true));
        let corr = with.correlation_area(true);
        let peak = with.peak_value_area(true, true);
        assert!(corr.y > bottom(with.fader_area()) + 12);
        assert!(peak.y >= bottom(corr));
        assert!(bottom(peak) <= with.arrow_area().y);
        assert!(with.correlation_area(false).is_empty());
        assert!(with.peak_value_area(false, true).is_empty());
        // without the correlation bar the peak box takes its place
        assert_eq!(with.peak_value_area(true, false).y, with.rows.extras_top);
    }

    #[test]
    fn the_strip_areas() {
        let st = strip(3, 44, 700);
        let sp = spec();
        let w = 44 - sp.gap;
        assert_eq!(st.header_area(), Rect::new(0, 0, w, st.rows.header));
        if sp.stacked_knobs {
            assert_eq!(st.pan_area(), Rect::new(0, st.rows.knobs_top, w, sp.knob_size + 4));
            assert_eq!(st.stereo_area(), Rect::new(0, st.rows.knobs_top + sp.knob_size + 4, w, st.rows.knobs_height - sp.knob_size - 4));
        } else {
            assert_eq!(st.pan_area(), Rect::new(0, st.rows.knobs_top, w / 2, st.rows.knobs_height));
            assert_eq!(st.stereo_area(), Rect::new(w / 2, st.rows.knobs_top, w - w / 2, st.rows.knobs_height));
        }
        assert_eq!(st.fader_area(), Rect::new(5, st.rows.fader_top, w - 10, st.rows.fader_bottom - st.rows.fader_top));
        assert_eq!(st.meter_area().w, sp.meter_width * 2 + 2);
        assert_eq!(st.fader_rail().x, 5 + sp.meter_width * 2 + 6);
        assert_eq!(st.route_area(), Rect::new(5, st.lane_top() + 2, w - 10, SWITCH_HEIGHT));
        assert_eq!(st.send_area(), Rect::new(0, st.lane_top() + 2 + SWITCH_HEIGHT, w, SEND_KNOB_HEIGHT));
        assert_eq!(st.arrow_area(), Rect::new(0, st.lane_top() - ARROW_ROW_HEIGHT - 2, w, ARROW_ROW_HEIGHT));
        // the Master has the dB scale beside its meter
        let master = strip(0, 72, 700);
        assert_eq!(master.fader_rail().x, 5 + sp.meter_width * 2 + 6 + MASTER_SCALE_WIDTH);
        // the cap follows the fader value
        let rail = st.fader_rail();
        let cap = st.fader_cap(0.8);
        assert_eq!(cap.y, bottom(rail) - (0.8 * rail.h as f32) as i32 - 6);
    }

    #[test]
    fn what_is_under_a_point() {
        let st = strip(3, 44, 700);
        let mut ctx = HitContext::new(5, false);
        assert_eq!(st.part_at((10, 10), &ctx), Part::Header); // the header band
        let fader = st.fader_area();
        assert_eq!(st.part_at((fader.x + 2, st.rows.fader_top + 20), &ctx), Part::Meter); // the meter is the fader's left
        let rail = st.fader_rail();
        assert_eq!(st.part_at((rail.x + 2, rail.y + 20), &ctx), Part::Fader);
        let mute = st.mute_area();
        assert_eq!(st.part_at((mute.x + 2, mute.y + 2), &ctx), Part::Mute);
        let solo = st.solo_area();
        assert_eq!(st.part_at((solo.x + 2, solo.y + 2), &ctx), Part::Solo);
        assert_eq!(st.part_at((10, st.lane_top() + 3), &ctx), Part::Body); // routing lane: not sending
        // sending: the route switch and the arrow are the route
        ctx.sending = true;
        ctx.route = true;
        assert_eq!(st.part_at((10, st.lane_top() + 3), &ctx), Part::Route);
        assert_eq!(st.part_at((10, st.lane_top() - ARROW_ROW_HEIGHT), &ctx), Part::Route);
        // the "+" button and a folded tab
        let add = Strip::new(0, 5, 44, 700, spec(), Layout::Wide, st.rows);
        assert_eq!(add.part_at((1, 1), &ctx), Part::Add);
        let mut tab_ctx = HitContext::new(5, false);
        tab_ctx.fold_tab = true;
        assert_eq!(st.part_at((1, 1), &tab_ctx), Part::Tab);
    }

    #[test]
    fn the_remaining_strip_pieces() {
        let st = strip(3, 44, 700);
        // the tip area is the control's own, the fader's follows its value
        assert_eq!(st.tip_area(Part::Pan, 0.0), st.pan_area());
        assert_eq!(st.tip_area(Part::Stereo, 0.0), st.stereo_area());
        assert_eq!(st.tip_area(Part::Send, 0.0), st.send_area());
        assert_eq!(st.tip_area(Part::Route, 0.0), st.route_area());
        assert_eq!(st.tip_area(Part::Fader, 0.8), st.fader_cap(0.8));
        assert!(st.tip_area(Part::Mute, 0.0).is_empty());
        // the thin bars beside a Wide vertical name
        let name = st.name_area();
        assert_eq!(st.name_bars(), Rect::new(right(name) + 2, name.y + 6, 44 - spec().gap - name.w - 6, name.h - 12));
        assert!(strip(0, 72, 700).name_bars().is_empty()); // the Master has none
        // the insert list's first row and item under a point
        let input = RowsInput { height: 700, spec: spec(), layout: Layout::Wide, show_strip_inserts: true, extras: 0 };
        let st = Strip::new(0, 3, 44, 700, spec(), Layout::Wide, rows(&input));
        let area = st.inserts_area();
        assert!(!area.is_empty());
        let g = strip_inserts::LYNX_VIEW;
        let rows_fit = strip_inserts::rows_that_fit(g, area.h);
        assert_eq!(st.inserts_first(99, 10, g), strip_inserts::clamp_first(g, 99, 10, rows_fit));
        assert_eq!(st.inserts_item_at((area.x + 1, area.y + 1), 0, 10, g), 0);
        assert_eq!(st.inserts_item_at((area.x - 1, area.y + 1), 0, 10, g), -1);
    }

    #[test]
    fn a_fold_tab_has_no_insert_area() {
        // MixerComponent.cpp: insertsArea is empty on a fold tab (isFoldTab)
        let input = RowsInput { height: 700, spec: spec(), layout: Layout::Wide, show_strip_inserts: true, extras: 0 };
        let mut st = Strip::new(0, 3, 44, 700, spec(), Layout::Wide, rows(&input));
        assert!(!st.inserts_area().is_empty()); // unfolded: the list is there
        st.fold_tab = true;
        assert!(st.inserts_area().is_empty()); // folded: the tab has none
        // and the list's hit test finds no item on the tab
        let g = strip_inserts::LYNX_VIEW;
        assert_eq!(st.inserts_item_at((3, st.rows.inserts_top + 1), 0, 10, g), -1);
    }

    #[test]
    fn the_polarity_and_swap_icons_need_room() {
        let wide = strip(3, 44, 700);
        assert!(!wide.invert_icon().is_empty());
        assert_eq!(wide.swap_icon().y, wide.invert_icon().y + 12);
        let compact = {
            let input = RowsInput { height: 700, spec: mixer_layout::spec_of(Layout::Compact), layout: Layout::Compact, show_strip_inserts: false, extras: 0 };
            Strip::new(0, 3, 20, 700, input.spec, Layout::Compact, rows(&input))
        };
        assert!(compact.invert_icon().is_empty()); // no stereo knob
    }

    #[test]
    fn the_rail_press_law() {
        let rail = Rect::new(0, 0, 20, 300);
        let mut press = RailPress::begin(1, rail.y + rail.h - 4, 0.0);
        let v = press.step_once(0.8, rail);
        assert!((v - (0.8 - 0.0056)).abs() < 1.0e-6);
        press.drag_to(rail.y + 2);
        let v = press.step_once(v, rail);
        assert!((v - 0.8).abs() < 1.0e-6);
        // held: the steps due by the time
        let mut press = RailPress::begin(0, rail.y + 2, 0.0);
        let v = press.step_held(0.0, 0.2, rail);
        assert!((v - 0.2056).abs() < 1.0e-6); // one step at once
        let v = press.step_held(130.0, v, rail);
        assert_eq!(press.steps, 3); // 2 + (130 - 64) / 64 = 3 steps
        assert!((v - (0.2056 + 2.0 * 0.0056)).abs() < 1.0e-6);
        press.release();
        assert_eq!(press.step_held(1000.0, v, rail), v);

        // tests/Mixer177a4Tests.inc: FL's hint after 100 clicks below the cap: 100 % -> 30 % of 0 dB's position
        use lynx_core::song::meter::{fader_rail_step_towards, fader_rail_steps_for_hold, UNITY_FADER};
        let mut value = UNITY_FADER;
        for _ in 0..100 {
            value = fader_rail_step_towards(value, 0.0);
        }
        assert!((value / UNITY_FADER - 0.30).abs() < 0.005, "{}", value / UNITY_FADER);
        // held, it reaches the mouse and stays: never past it
        let mut value = UNITY_FADER;
        for _ in 0..1000 {
            value = fader_rail_step_towards(value, 0.61);
        }
        assert_eq!(value, 0.61);
        // FL, held 50 / 100 / 160 / 250 / 300 / 400 ms: 1 / 2 / 3 / 4 / 5 / 7 steps
        for (ms, steps) in [(50, 1), (100, 2), (160, 3), (250, 4), (300, 5), (400, 7)] {
            assert_eq!(fader_rail_steps_for_hold(ms), steps, "{ms} ms");
            let mut press = RailPress::begin(0, rail.y + 2, 0.0);
            press.step_held(ms as f64, 0.0, rail);
            assert_eq!(press.steps, steps, "{ms} ms through the press");
        }
    }

    #[test]
    fn the_fold_tab_level_is_its_loudest_member() {
        let tab_of = [-1, 2, 2, -1];
        let levels = [0.1, 0.2, 0.5, 0.3, 0.9, 0.0];
        assert_eq!(tab_level(&tab_of, &levels, 2), 0.9);
        assert_eq!(tab_level(&tab_of, &levels, 1), 0.0);
        assert_eq!(fold_area(10, &Rows::default()), Rect::new(11, 19, 12, 16));
    }

    #[test]
    fn a_vca_strips_parts() {
        let st = strip(-2, 44, 700);
        assert_eq!(st.vca_part_at((10, 10)), Part::Header);
        let mute = st.mute_area();
        assert_eq!(st.vca_part_at((mute.x + 2, mute.y + 2)), Part::Mute);
        let rail = st.fader_rail();
        assert_eq!(st.vca_part_at((rail.x + 2, rail.y + 20)), Part::Fader);
        assert_eq!(st.vca_part_at((10, st.lane_top() - ARROW_ROW_HEIGHT)), Part::Body);
    }

    #[test]
    fn the_current_track_strip_and_meter() {
        let current = strip(crate::mixer_component::CURRENT_STRIP, 72, 700);
        assert!(current.on_current_strip((10, 10), 0));
        assert!(!current.on_current_strip((10, 10), HIDDEN_X));
        assert!(!current.on_current_strip((10, current.lane_top()), 0)); // the routing lane is not its
        let meter = current.current_meter(0, strip(0, 72, 700).fader_area());
        assert_eq!(meter.x, (72 - current.spec.gap - meter.w) / 2);
        assert_eq!(meter.y, current.rows.header + 10);
        assert!(meter.w <= 2 * current.spec.meter_width + 14);
        assert!(current.current_meter(HIDDEN_X, Rect::new(0, 0, 10, 10)).is_empty());
    }

    #[test]
    fn the_current_columns_plug_and_arm_icons() {
        let current = strip(crate::mixer_component::CURRENT_STRIP, 72, 700);
        let gap = current.spec.gap;
        let w = 72 - gap;
        let plug = current.current_plug_icon(0);
        assert_eq!(plug, Rect::new((w - 14) / 2, current.effect_slots_icon().y, 14, 14));
        let arm = current.current_arm_area(0, false);
        assert_eq!(arm, Rect::new((w - 13) / 2, current.arm_area().y, 13, 13));
        // FL's Extra large has the plug only
        assert!(!current.current_plug_icon(0).is_empty());
        assert!(current.current_arm_area(0, true).is_empty());
        // a hidden Current column has neither
        assert!(current.current_plug_icon(HIDDEN_X).is_empty());
        assert!(current.current_arm_area(HIDDEN_X, false).is_empty());
    }

    #[test]
    fn the_vca_strips_meter_shown_level_and_note() {
        use lynx_core::song::mixer::Vca;
        let mut song = Song::make_default();
        song.mixer = Song::default_mixer(8).into();
        let position = |db: f32| fader_position(10f32.powf(db / 20.0));
        let mut drums = Vca::default();
        drums.name = "Drums".into();
        drums.members = vec![2, 3];
        drums.level = position(-6.0);
        song.vcas.push(drums);
        let mut master = Vca::default();
        master.name = "Master VCA".into();
        master.level = position(-2.0);
        song.vcas.push(master);
        song.vcas[0].parent = 1;
        assert_eq!(song.vcas[0].members, vec![2, 3]);

        // the meter: the loudest member of the VCA's reach, per channel
        let mut levels = [0.0f32; 16];
        levels[4] = 0.5; // insert 2 left
        levels[5] = 0.25; // insert 2 right
        levels[6] = 0.75; // insert 3 left
        levels[7] = 0.1; // insert 3 right
        assert_eq!(vca_meter(&song, 0, 0, &levels), 0.75);
        assert_eq!(vca_meter(&song, 0, 1, &levels), 0.25);
        assert_eq!(vca_meter(&song, 1, 0, &levels), 0.75); // the parent reaches them too
        assert_eq!(vca_meter(&song, 9, 0, &levels), 0.0); // no such VCA
        assert_eq!(vca_meter(&song, 0, 0, &[]), 0.0); // no levels yet

        // the shown level: the automation's while it plays, else the VCA's own
        song.vcas[0].level = 0.4;
        assert_eq!(vca_shown_level(&song, 0, None), 0.4);
        assert_eq!(vca_shown_level(&song, 0, Some(0.9)), 0.9);
        assert_eq!(vca_shown_level(&song, -1, Some(0.9)), UNITY_FADER);
        assert_eq!(vca_shown_level(&song, 99, None), UNITY_FADER);

        // the note: each VCA of the chain, its level and mute, then what plays
        song.vcas[0].level = position(-6.0);
        let note = vca_note(&song, 2, "Muted");
        assert_eq!(note, "(VCA 'Drums' -6.0 dB, VCA 'Master VCA' -2.0 dB \u{2192} -8.0 dB)");
        song.vcas[1].muted = true;
        assert_eq!(vca_note(&song, 2, "Muted"), "(VCA 'Drums' -6.0 dB, VCA 'Master VCA' -2.0 dB (Muted) \u{2192} -8.0 dB)");
        // no VCA on it, or none at all, or the Master itself: no note
        assert_eq!(vca_note(&song, 1, "Muted"), "");
        assert_eq!(vca_note(&song, 0, "Muted"), "");
        assert_eq!(vca_note(&song, 99, "Muted"), "");
        song.vcas.clear();
        assert_eq!(vca_note(&song, 2, "Muted"), "");
    }

    #[test]
    fn the_vca_spec_is_a_fader_for_the_vca_level() {
        use lynx_core::song::mixer::Vca;
        let mut song = Song::make_default();
        song.mixer = Song::default_mixer(4).into();
        let mut drums = Vca::default();
        drums.name = "Drums".into();
        song.vcas.push(drums);
        let (spec, target) = vca_spec(&song, 0, 120);
        assert_eq!(spec.name, "Drums - VCA level");
        assert_eq!(spec.minimum, 0.0);
        assert_eq!(spec.maximum, 1.0);
        assert_eq!(spec.default_value, UNITY_FADER as f64);
        assert_eq!(spec.pixels_for_range, 120.0);
        assert_eq!(target, AutomationTarget { kind: AutomationTargetKind::VcaLevel, index: 0, slot: 0, param: 0 });
        // a short rail still sweeps 60 px; an unknown VCA has an empty name but its target
        assert_eq!(vca_spec(&song, 0, 20).0.pixels_for_range, 60.0);
        let (spec, target) = vca_spec(&song, 9, 100);
        assert_eq!(spec.name, " - VCA level");
        assert_eq!(target.index, 9);
    }

    #[test]
    fn a_track_linked_to_an_audio_playlist_track() {
        use lynx_core::song::playlist::PlaylistTrack;
        let mut song = Song::make_default();
        song.mixer = Song::default_mixer(8).into();
        song.playlist_tracks = vec![
            PlaylistTrack { mode: PlaylistTrackMode::Audio, mixer_track: 2, ..Default::default() },
            PlaylistTrack { mode: PlaylistTrackMode::Instrument, mixer_track: 3, ..Default::default() },
            PlaylistTrack { mode: PlaylistTrackMode::Audio, mixer_track: 0, ..Default::default() }, // the Master: never
            PlaylistTrack { mode: PlaylistTrackMode::Audio, mixer_track: 99, ..Default::default() }, // past the mixer
            PlaylistTrack { mode: PlaylistTrackMode::Audio, mixer_track: -1, ..Default::default() },
            PlaylistTrack { mode: PlaylistTrackMode::Audio, mixer_track: 2, ..Default::default() },
        ];
        assert!(linked_to_audio_track(&song, 2));
        for t in [-1, 0, 1, 3, 7, 8, 99] {
            assert!(!linked_to_audio_track(&song, t), "insert {t}");
        }
        song.playlist_tracks.clear();
        assert!(!linked_to_audio_track(&song, 2));
    }

    #[test]
    fn the_wheel_scroll_point_searches_outwards_then_down() {
        let within = Rect::new(0, 0, 300, 700);
        let bounds = Rect::new(0, 0, 300, 700);
        // nothing scrolls at the preferred point, but a blank body is 6 px below
        let p = wheel_scroll_point((100, 100), within, bounds, 700, |x, y| x == 100 && y == 104);
        assert_eq!(p, (100, 104));
        // nothing at all: the preferred point itself
        let p = wheel_scroll_point((100, 100), within, bounds, 700, |_, _| false);
        assert_eq!(p, (100, 100));
        // the nearest row inside `within` when everything scrolls
        let p = wheel_scroll_point((100, 100), Rect::new(0, 0, 300, 50), bounds, 700, |_, _| true);
        assert_eq!(p, (100, 48));
    }

    #[test]
    fn the_silenced_and_gain_reduction_predicates() {
        assert!(is_silenced(true, false, false, false, true));
        assert!(is_silenced(false, false, true, false, true));
        assert!(!is_silenced(false, true, true, true, false)); // the Master only by its mute
        assert!(!is_silenced(false, false, false, true, true));
        assert!(is_silenced(false, false, false, true, false)); // a solo elsewhere leaves it inaudible
        assert!(!is_silenced(false, false, false, false, false));

        assert_eq!(gain_reduction(std::iter::empty()), -1.0);
        assert_eq!(gain_reduction([(true, true, 0.4), (true, true, 0.9), (false, true, 1.0)]), 0.9);
        assert_eq!(gain_reduction([(true, false, 1.0)]), -1.0); // not a LYNX dynamics effect
        assert_eq!(gain_reduction([(true, true, 2.0)]), 1.0); // clamped
    }

    #[test]
    fn the_pointing_hand_parts() {
        for part in [Part::Fader, Part::Mute, Part::Solo, Part::Invert, Part::Swap, Part::Arm, Part::Fold, Part::EffectSlots, Part::Latency] {
            assert!(pointing_hand(part), "{part:?}");
        }
        for part in [Part::None, Part::Header, Part::Body, Part::Meter, Part::Pan, Part::Route, Part::Send, Part::Inserts] {
            assert!(!pointing_hand(part), "{part:?}");
        }
    }

    #[test]
    fn sending_needs_a_selected_insert() {
        assert!(is_sending(3, 2, 5));
        assert!(!is_sending(0, 2, 5)); // the Master selected: no sends
        assert!(!is_sending(2, 2, 5)); // itself
        assert!(!is_sending(7, 2, 5)); // out of range
    }

}
