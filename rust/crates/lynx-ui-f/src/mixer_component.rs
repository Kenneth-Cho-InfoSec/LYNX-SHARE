//! Port of the pure logic of `src/ui/MixerComponent.h`: the strip geometry constants, the VCA / Current
//! pseudo strips, the extras' heights, the EQ control codes, the insert-list choice, the title bar's widths
//! and the strips' dock layout (pinned blocks, the Current and VCA columns, the loudest strip under a point).
//! The rest of `MixerStrips` / `MixerComponent` (hit testing of a strip's parts, fader drag) is
//! `MixerComponent.cpp`, ported in `lynx-ui-b`; the JUCE widgets stay the host.

use lynx_core::song::mixer::MixerDock;
use lynx_platform::mixer_layout::{Layout, Spec};
use lynx_platform::strip_inserts::{self, Geometry};

/// A hidden strip's layout x (the C++ `hiddenX`).
pub const HIDDEN_X: i32 = -100_000;
/// The Current track's pseudo strip index (the C++ `currentStrip`).
pub const CURRENT_STRIP: i32 = -1000;
/// A folded group's tab width.
pub const FOLD_TAB_WIDTH: i32 = 20;
/// The gap between the dock blocks and around a separator.
pub const DOCK_GAP: i32 = 14;
pub const SEPARATOR_GAP: i32 = 8;
/// The loudness panel's width.
pub const LOUDNESS_WIDTH: i32 = 58;
/// The correlation bar's and the peak value box's rows under a meter.
pub const CORRELATION_ROW_HEIGHT: i32 = 6;
pub const PEAK_ROW_HEIGHT: i32 = 13;
/// The route arrow's row at the strip's foot.
pub const ARROW_ROW_HEIGHT: i32 = 14;
/// FL's icon row: one icon a row.
pub const ICON_PITCH: i32 = 18;
pub const ICON_ROWS: i32 = 3;
/// The EQ control codes (`eqParamBase - band * 3 - what`, `eqPointBase - band`).
pub const EQ_PARAM_BASE: i32 = -100;
pub const EQ_POINT_BASE: i32 = -200;
/// The mixer title bar's parts.
pub const MIXER_LAYOUT_BOX_WIDTH: i32 = 112;
pub const MIXER_SWITCH_CHIPS_WIDTH: i32 = 46;
pub const TITLE_ADD_WIDTH: i32 = 26;

/// A VCA strip's pseudo track index (`vcaStrip (i)`).
pub fn vca_strip(i: i32) -> i32 {
    -2 - i
}

/// The VCA index of a pseudo strip, `None` for a real track (the C++ `railStrip <= vcaStrip (0)` test).
pub fn vca_index(strip: i32) -> Option<i32> {
    if strip <= vca_strip(0) { Some(-2 - strip) } else { None }
}

/// The extras under the read-out: the correlation bar and the peak value box.
pub fn extras_height(show_correlation: bool, show_peak_values: bool) -> i32 {
    (if show_correlation { CORRELATION_ROW_HEIGHT } else { 0 }) + (if show_peak_values { PEAK_ROW_HEIGHT } else { 0 })
}

/// The loudness panel's plate beside the Master: `{}` while it is off or hidden (`loudnessX == hiddenX`).
pub fn loudness_area(
    show: bool,
    loudness_x: i32,
    pin_offset: i32,
    gap: i32,
    lane_top: i32,
) -> lynx_platform::window_places::Rect {
    use lynx_platform::window_places::Rect;
    if !show || loudness_x == HIDDEN_X {
        return Rect::new(0, 0, 0, 0);
    }
    Rect::new(loudness_x + pin_offset, 2, LOUDNESS_WIDTH - gap, lane_top - 2)
}

/// The panel's Reset button: inside its plate, under the fader.
pub fn loudness_reset_area(area: lynx_platform::window_places::Rect, fader_bottom: i32) -> lynx_platform::window_places::Rect {
    use lynx_platform::window_places::Rect;
    if area.is_empty() {
        return Rect::new(0, 0, 0, 0);
    }
    Rect::new(area.x + 4, fader_bottom + 3, area.w - 8, 15)
}

/// The short-term bar's well: the fader's height, 8 px wide.
pub fn loudness_bar_area(area: lynx_platform::window_places::Rect, fader_top: i32, fader_bottom: i32) -> lynx_platform::window_places::Rect {
    lynx_platform::window_places::Rect::new(area.x + 6, fader_top, 8, fader_bottom - fader_top)
}

/// An EQ knob code (a band's gain, frequency or width).
pub fn is_eq_param(p: i32) -> bool {
    p <= EQ_PARAM_BASE && p > EQ_PARAM_BASE - 9
}

/// An EQ graph handle code (dragging a band in the graph).
pub fn is_eq_point(p: i32) -> bool {
    p <= EQ_POINT_BASE && p > EQ_POINT_BASE - 3
}

/// FL's Extra large list shows while the LYNX view is off (the C++ `flInsertList`).
pub fn fl_insert_list(layout: Layout, show_strip_inserts: bool) -> bool {
    strip_inserts::fl_list_shown(layout, show_strip_inserts)
}

/// The row metrics of that list.
pub fn inserts_geometry(layout: Layout, show_strip_inserts: bool) -> Geometry {
    if fl_insert_list(layout, show_strip_inserts) { strip_inserts::FL_EXTRA_LARGE } else { strip_inserts::LYNX_VIEW }
}

/// A strip's width: the Master and the Current track are the Master's, a folded group's tab is narrow.
pub fn strip_width_of(spec: &Spec, track: i32, fold_tab: bool) -> i32 {
    if track == 0 || track == CURRENT_STRIP {
        spec.master_width
    } else if fold_tab {
        FOLD_TAB_WIDTH
    } else {
        spec.strip_width
    }
}

/// Whether `track` is a folded group's tab, from the strips' fold choices (one bool per track).
pub fn is_fold_tab(fold_tab: &[bool], track: i32) -> bool {
    track > 0 && (track as usize) < fold_tab.len() && fold_tab[track as usize]
}

// ---- the strips' dock layout (MixerStrips::layoutStrips / pinOffset / stripX / trackAt) ----

/// One track as the dock layout sees it.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct DockTrack {
    pub dock: MixerDock,
    /// FL's group separator before this track (the tracks after it are a new group).
    pub separator: bool,
}

/// What `MixerStrips::layoutStrips` reads: the tracks' docks, the hidden strips and folded tabs, each strip's
/// width (`stripWidthOf`), the VCA count and whether the loudness panel shows.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct DockLayoutInput {
    pub tracks: Vec<DockTrack>,
    /// One bool per track: an unused insert hidden by "Show only used inserts" or a folded group's member.
    pub hidden: Vec<bool>,
    /// One bool per track: a folded group's tab (`isFoldTab`).
    pub fold_tab: Vec<bool>,
    /// One width per track: `strip_width_of` (index 0 is the Master's).
    pub strip_widths: Vec<i32>,
    pub vca_count: i32,
    pub show_loudness: bool,
    /// A normal strip's width (the VCA strips' and the "+" button's).
    pub spec_strip_width: i32,
}

/// A dock gap or a group's separator line: its x and the dock it belongs to.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct DockMark {
    pub x: i32,
    pub dock: MixerDock,
}

/// The strips' x positions and the dock blocks around them (`MixerStrips`' layout fields).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DockLayout {
    /// One x per track and the "+" button at the end (`tracks`).
    pub strip_xs: Vec<i32>,
    pub vca_xs: Vec<i32>,
    pub current_x: i32,
    pub loudness_x: i32,
    pub block_start: [i32; 3],
    pub block_end: [i32; 3],
    pub dock_gaps: Vec<DockMark>,
    pub separator_lines: Vec<DockMark>,
    pub content_width: i32,
    docks: Vec<MixerDock>,
    strip_widths: Vec<i32>,
    spec_strip_width: i32,
}

fn dock_index(dock: MixerDock) -> usize {
    match dock {
        MixerDock::Left => 0,
        MixerDock::Middle => 1,
        MixerDock::Right => 2,
    }
}

impl DockLayout {
    /// The track count (the "+" button is at `track_count`).
    pub fn track_count(&self) -> i32 {
        self.strip_xs.len() as i32 - 1
    }

    /// A track's dock (the Master and any track past the end are in the middle).
    pub fn dock_of(&self, track: i32) -> MixerDock {
        if track >= 0 && (track as usize) < self.docks.len() {
            self.docks[track as usize]
        } else {
            MixerDock::Middle
        }
    }

    /// A strip's width: the Master's and the Current track's is the Master's, the VCA strips' and the "+"
    /// button's is a normal strip's, a folded group's tab is narrow (already in `strip_widths`).
    pub fn strip_width(&self, track: i32) -> i32 {
        if track == 0 || track == CURRENT_STRIP {
            self.strip_widths.first().copied().unwrap_or(self.spec_strip_width)
        } else if track <= -2 || track == self.track_count() {
            self.spec_strip_width
        } else if track > 0 {
            self.strip_widths.get(track as usize).copied().unwrap_or(self.spec_strip_width)
        } else {
            self.spec_strip_width
        }
    }

    /// `MixerStrips::pinOffset`: the pinned left / right block follows the scroll, the middle one never does.
    /// `scroll` is the viewport's scroll (`max (0, -getX())` in the C++).
    pub fn pin_offset(&self, dock: MixerDock, scroll: i32, visible: i32) -> i32 {
        let scroll = scroll.max(0);
        match dock {
            MixerDock::Middle => 0,
            MixerDock::Left => {
                if self.block_end[0] > self.block_start[0] {
                    scroll.min((self.content_width - self.block_end[0]).max(0))
                } else {
                    0
                }
            }
            MixerDock::Right => {
                if self.block_end[2] > self.block_start[2] {
                    (scroll + visible - self.content_width).min(0)
                } else {
                    0
                }
            }
        }
    }

    /// `MixerStrips::stripX`: a strip's drawn x, pinned with its dock (the Current and VCA strips with the
    /// Master's).
    pub fn strip_x(&self, track: i32, scroll: i32, visible: i32) -> i32 {
        if track == CURRENT_STRIP {
            return if self.current_x == HIDDEN_X {
                HIDDEN_X
            } else {
                self.current_x + self.pin_offset(self.dock_of(0), scroll, visible)
            };
        }
        if track <= -2 {
            let i = (-2 - track) as usize;
            return if i < self.vca_xs.len() {
                self.vca_xs[i] + self.pin_offset(self.dock_of(0), scroll, visible)
            } else {
                HIDDEN_X
            };
        }
        if track >= 0 && (track as usize) < self.strip_xs.len() {
            return self.strip_xs[track as usize] + self.pin_offset(self.dock_of(track), scroll, visible);
        }
        if track == 0 {
            4
        } else {
            4 + self.strip_width(0) + 8 + (track - 1) * self.spec_strip_width
        }
    }

    /// `MixerStrips::trackAt`: the strip under `x`. The pinned blocks lie over the scrolled middle, so they are
    /// hit first (left, right, then the middle); -1 under none.
    pub fn track_at(&self, x: i32, scroll: i32, visible: i32) -> i32 {
        for dock in [MixerDock::Left, MixerDock::Right, MixerDock::Middle] {
            for t in 0..=self.track_count() {
                if self.dock_of(t) != dock {
                    continue;
                }
                let sx = self.strip_x(t, scroll, visible);
                if x >= sx && x < sx + self.strip_width(t) {
                    return t;
                }
            }
        }
        -1
    }
}

/// `MixerStrips::layoutStrips`: the strips laid out left to right, the middle block ending with the "+" button.
pub fn dock_layout(input: &DockLayoutInput) -> DockLayout {
    let tracks = input.tracks.len() as i32;
    let mut out = DockLayout {
        strip_xs: vec![0; tracks as usize + 1],
        vca_xs: Vec::new(),
        current_x: HIDDEN_X,
        loudness_x: HIDDEN_X,
        block_start: [0; 3],
        block_end: [0; 3],
        dock_gaps: Vec::new(),
        separator_lines: Vec::new(),
        content_width: 0,
        docks: input.tracks.iter().map(|t| t.dock).collect(),
        strip_widths: input.strip_widths.clone(),
        spec_strip_width: input.spec_strip_width,
    };
    let width = |t: i32| input.strip_widths.get(t as usize).copied().unwrap_or(input.spec_strip_width);

    let mut x = 4;
    let mut any = false;
    let mut after_master = false;
    for dock in [MixerDock::Left, MixerDock::Middle, MixerDock::Right] {
        let d = dock_index(dock);
        out.block_start[d] = x;
        let mut first = true;
        for t in 0..tracks {
            let track = input.tracks[t as usize];
            if track.dock != dock {
                continue;
            }
            if input.hidden.get(t as usize).copied().unwrap_or(false) {
                out.strip_xs[t as usize] = HIDDEN_X;
                continue;
            }
            if any && first && dock == MixerDock::Right {
                // the gap between two blocks belongs to the pinned block: the right block's is before its
                // strips, the left block's after them
                out.dock_gaps.push(DockMark { x: x + DOCK_GAP / 2 - 2, dock });
                x += DOCK_GAP;
            } else if !first && track.separator && t > 0 {
                out.separator_lines.push(DockMark { x: x + SEPARATOR_GAP / 2 - 3, dock });
                x += SEPARATOR_GAP;
            } else if after_master {
                x += 8;
            }
            if t == 0 {
                // the Current track's strip, leftmost in the Master's dock
                out.current_x = x;
                x += width(0) + 4;
            }
            if t == 0 && input.vca_count > 0 {
                // the VCA strips: their own block left of the Master
                for _ in 0..input.vca_count {
                    out.vca_xs.push(x);
                    x += input.spec_strip_width;
                }
                x += 8;
            }
            out.strip_xs[t as usize] = x;
            x += width(t);
            if t == 0 && input.show_loudness {
                // the loudness panel: right of the Master, in its dock
                out.loudness_x = x;
                x += LOUDNESS_WIDTH;
            }
            any = true;
            first = false;
            after_master = t == 0;
        }
        if dock == MixerDock::Middle {
            // the "+" button ends the middle block
            if after_master {
                x += 8;
            }
            out.strip_xs[tracks as usize] = x;
            x += input.spec_strip_width;
            after_master = false;
            any = true;
        }
        out.block_end[d] = x;
        if dock == MixerDock::Left && !first {
            // the left block carries its gap to the middle
            out.dock_gaps.push(DockMark { x: x + DOCK_GAP / 2 - 2, dock });
            x += DOCK_GAP;
            out.block_end[d] = x;
            after_master = false;
        }
    }
    out.content_width = x + 8;
    out
}

/// The title bar tools' width: FL's "+", the layout box and the S / M chips.
pub fn title_tools_width() -> i32 {
    TITLE_ADD_WIDTH + MIXER_SWITCH_CHIPS_WIDTH + MIXER_LAYOUT_BOX_WIDTH
}


/// One item of the mixer layout drop-down (FL's order, round 168h).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct LayoutMenuItem {
    pub layout: Layout,
    /// The layout's display name (the C++ shows `tr(nameOf(l))`).
    pub name: &'static str,
    pub selected: bool,
    pub separator_after: bool,
}

/// The mixer layout menu items in order, with `current` ticked (the C++ `MixerLayoutBox::menu`).
pub fn layout_menu_items(current: Layout) -> Vec<LayoutMenuItem> {
    use lynx_platform::mixer_layout::LAYOUTS;
    LAYOUTS
        .iter()
        .map(|&l| LayoutMenuItem { layout: l, name: l.name(), selected: l == current, separator_after: l.separator_after() })
        .collect()
}

/// The look of a mixer title-bar S / M chip (round 190qh).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ChipLook {
    /// Nothing to clear or restore: the chip is not drawn.
    Hidden,
    /// An insert is soloed / muted: the chip is lit.
    Lit,
    /// The last solos / mutes can be restored: the chip is outlined.
    Restore,
}

/// A chip's look from the track state: lit while any is active, else restore when a memory can be restored.
pub fn chip_look(any_active: bool, can_restore: bool) -> ChipLook {
    if any_active { ChipLook::Lit } else if can_restore { ChipLook::Restore } else { ChipLook::Hidden }
}

/// The S (left, `solo = true`) or M (right) chip bounds inside the title-bar chips area.
pub fn chip_bounds(area: lynx_platform::window_places::Rect, solo: bool) -> lynx_platform::window_places::Rect {
    let r = crate::geom::reduced(area, 2, 4);
    let w = (r.w - 4) / 2;
    if solo { crate::geom::remove_from_left(r, w) } else { crate::geom::remove_from_right(r, w) }
}
/// The waveform view's history: one row per 1/70 s, the newest row at the top (`MixerStrips`' wave ring,
/// round 190lr / DF-60).
pub const WAVE_ROWS: usize = 512;
/// A row's time: 70 rows a second, as FL's filmed scroll (~7 px per 100 ms).
const WAVE_ROW_MS: f64 = 1000.0 / 70.0;

/// The meter waveform history: per meter (track * 2 + side) the loudest block peak of each row, the rows since
/// each meter last had sound, and the ring's newest row. Pure state: the meters feed it, the paint reads it.
#[derive(Clone, Debug, Default)]
pub struct MeterWaves {
    ring: Vec<f32>,
    frame_max: Vec<f32>,
    quiet: Vec<i32>,
    head: usize,
    accum_ms: f64,
}

impl MeterWaves {
    pub fn new() -> Self {
        Self::default()
    }

    /// Forgets every row and meter (turning the view off / on).
    pub fn reset(&mut self) {
        self.ring.clear();
        self.frame_max.clear();
        self.quiet.clear();
        self.head = 0;
        self.accum_ms = 0.0;
    }

    /// Makes room for `count` meters (track * 2), resetting the history when the count changed.
    pub fn ensure(&mut self, count: usize) {
        if self.ring.len() != WAVE_ROWS * count {
            self.ring = vec![0.0; WAVE_ROWS * count];
            self.frame_max = vec![0.0; count];
            self.quiet = vec![WAVE_ROWS as i32; count];
            self.head = 0;
        }
    }

    /// The meters' count, from the ring (`0` before the first `ensure`).
    pub fn count(&self) -> usize {
        if WAVE_ROWS == 0 { 0 } else { self.ring.len() / WAVE_ROWS }
    }

    /// The newest row's index in the ring.
    pub fn head(&self) -> usize {
        self.head
    }

    /// Meters that still show sound in their history (`waveQuiet < waveRows`).
    pub fn is_quiet(&self, meter: usize) -> bool {
        self.quiet.get(meter).is_some_and(|&q| q >= WAVE_ROWS as i32)
    }

    /// One block's peak for `meter` (the loudest wins until the next row is written).
    pub fn observe(&mut self, meter: usize, peak: f32) {
        if let Some(v) = self.frame_max.get_mut(meter) {
            *v = v.max(peak);
        }
    }

    /// One display frame: writes the rows `elapsed_ms` earned (at most 16 at once), then the union of the meter
    /// wells whose history still has sound, when `showing` and anything was written.
    pub fn advance(
        &mut self,
        meter_count: usize,
        elapsed_ms: f64,
        showing: bool,
        hidden: impl Fn(i32) -> bool,
        fold_tab: impl Fn(i32) -> bool,
        meter_area: impl Fn(i32) -> lynx_platform::window_places::Rect,
    ) -> Option<lynx_platform::window_places::Rect> {
        self.ensure(meter_count);
        self.accum_ms = (self.accum_ms + elapsed_ms).min(WAVE_ROW_MS * 16.0);
        let mut rows = 0;
        while self.accum_ms >= WAVE_ROW_MS {
            self.head = (self.head + 1) % WAVE_ROWS;
            let count = self.frame_max.len();
            for i in 0..count {
                let v = self.frame_max[i];
                self.ring[self.head * count + i] = v;
                self.quiet[i] = if v > 1.0e-4 { 0 } else { (self.quiet[i] + 1).min(WAVE_ROWS as i32) };
            }
            self.frame_max.fill(0.0);
            self.accum_ms -= WAVE_ROW_MS;
            rows += 1;
        }
        if rows == 0 || !showing {
            return None;
        }
        let mut dirty: Option<lynx_platform::window_places::Rect> = None;
        for t in 0..self.frame_max.len() / 2 {
            if (self.quiet[t * 2] < WAVE_ROWS as i32 || self.quiet[t * 2 + 1] < WAVE_ROWS as i32)
                && !hidden(t as i32)
                && !fold_tab(t as i32)
            {
                let area = crate::geom::expanded(meter_area(t as i32), 1, 1);
                dirty = Some(match dirty {
                    Some(d) => crate::geom::union(d, area),
                    None => area,
                });
            }
        }
        dirty
    }

    /// The left / right levels of track `t` in the row `y` rows above the newest (`y` = 0: the newest).
    pub fn level(&self, t: i32, y: i32) -> Option<(f32, f32)> {
        let count = self.count();
        if count == 0 || t < 0 || y < 0 || y as usize >= WAVE_ROWS || (t as usize) * 2 + 1 >= count {
            return None;
        }
        let row = (self.head + WAVE_ROWS - y as usize) % WAVE_ROWS * count;
        Some((self.ring[row + t as usize * 2], self.ring[row + t as usize * 2 + 1]))
    }
}

/// The level a track's meter shows now, 0..1 (`levels` is per track * 2, left then right).
pub fn shown_level(levels: &[f32], track: i32, side: i32) -> f32 {
    if track < 0 || !(0..=1).contains(&side) {
        return 0.0;
    }
    let i = (track * 2 + side) as usize;
    levels.get(i).copied().unwrap_or(0.0)
}

/// The extras' (correlation bars, peak values) values each frame: smoothed, quantised, and shown at 15 Hz
/// (`MixerStrips::advanceExtras`, round 190qh / 190rd).
pub struct Extras {
    since_ms: f32,
    correlation: Vec<f32>,
    correlation_shown: Vec<i32>,
    peak_shown: Vec<i32>,
}

/// What one extras frame changed: the values still waiting for their turn, and the boxes to repaint.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct ExtrasFrame {
    pub pending: bool,
    pub dirty: Option<lynx_platform::window_places::Rect>,
}

impl Extras {
    pub fn new() -> Self {
        // (the first frame is due: the C++ starts the accumulator far past a turn)
        Self { since_ms: 1.0e9, correlation: Vec::new(), correlation_shown: Vec::new(), peak_shown: Vec::new() }
    }

    /// The smoothed correlation per track, -1 .. +1.
    pub fn correlation(&self) -> &[f32] {
        &self.correlation
    }

    /// The shown correlation pixels per track.
    pub fn correlation_shown(&self) -> &[i32] {
        &self.correlation_shown
    }

    /// The shown peak values, tenths of a dB (`i32::MIN + 1`: silence).
    pub fn peak_shown(&self) -> &[i32] {
        &self.peak_shown
    }

    /// One display frame. `sums` is per track the meters' (lr, ll, rr) tap; `peaks` the held peak per track.
    #[allow(clippy::too_many_arguments)]
    pub fn advance(
        &mut self,
        elapsed_ms: f32,
        show_correlation: bool,
        show_peak_values: bool,
        sums: &[(f32, f32, f32)],
        peaks: &[f32],
        showing: bool,
        hidden: impl Fn(i32) -> bool,
        fold_tab: impl Fn(i32) -> bool,
        correlation_area: impl Fn(i32) -> lynx_platform::window_places::Rect,
        peak_area: impl Fn(i32) -> lynx_platform::window_places::Rect,
    ) -> ExtrasFrame {
        self.since_ms += elapsed_ms;
        let due = self.since_ms >= 1000.0 / 15.0;
        if due {
            self.since_ms = 0.0;
        }
        let tracks = sums.len().max(peaks.len());
        let mut out = ExtrasFrame::default();
        if show_correlation {
            self.correlation.resize(tracks, 0.0);
            self.correlation_shown.resize(tracks, 0);
            let keep = (-elapsed_ms / 300.0).exp();
            for t in 0..tracks {
                let (lr, ll, rr) = sums.get(t).copied().unwrap_or((0.0, 0.0, 0.0));
                // (silence: the bar falls back to the middle; a one-sided signal reads 0, as on a hardware meter)
                let now = if ll > 1.0e-9 && rr > 1.0e-9 { (lr / (ll * rr).sqrt()).clamp(-1.0, 1.0) } else { 0.0 };
                self.correlation[t] = now + (self.correlation[t] - now) * keep;
                if self.correlation[t].abs() < 1.0e-3 {
                    self.correlation[t] = 0.0;
                }
                let area = correlation_area(t as i32);
                let px = (self.correlation[t] * area.w as f32 * 0.5).round() as i32;
                if px != self.correlation_shown[t] {
                    if !due {
                        out.pending = true;
                        continue;
                    }
                    self.correlation_shown[t] = px;
                    if showing && !hidden(t as i32) && !fold_tab(t as i32) {
                        let r = crate::geom::expanded(area, 0, 1);
                        out.dirty = Some(match out.dirty {
                            Some(d) => crate::geom::union(d, r),
                            None => r,
                        });
                    }
                }
            }
        }
        if show_peak_values {
            self.peak_shown.resize(tracks, i32::MIN);
            for t in 0..tracks {
                let peak = peaks.get(t).copied().unwrap_or(0.0);
                let tenths = if peak <= 1.0e-5 {
                    i32::MIN + 1
                } else {
                    (10.0 * gain_to_db(peak, -100.0)).round() as i32
                };
                if tenths != self.peak_shown[t] {
                    if !due {
                        out.pending = true;
                        continue;
                    }
                    self.peak_shown[t] = tenths;
                    if showing && !hidden(t as i32) && !fold_tab(t as i32) {
                        let r = peak_area(t as i32);
                        out.dirty = Some(match out.dirty {
                            Some(d) => crate::geom::union(d, r),
                            None => r,
                        });
                    }
                }
            }
        }
        out
    }
}

impl Default for Extras {
    fn default() -> Self {
        Self::new()
    }
}

/// `juce::Decibels::gainToDecibels (gain, minusInfinityDb)`.
pub fn gain_to_db(gain: f32, minus_infinity_db: f32) -> f32 {
    if gain > 0.0 { (20.0 * gain.log10()).max(minus_infinity_db) } else { minus_infinity_db }
}

#[cfg(test)]
mod tests {
    use super::*;
    use lynx_platform::mixer_layout;

    #[test]
    fn vca_pseudo_strips() {
        assert_eq!(vca_strip(0), -2);
        assert_eq!(vca_strip(3), -5);
        assert_eq!(vca_index(-2), Some(0));
        assert_eq!(vca_index(-5), Some(3));
        assert_eq!(vca_index(-1), None); // a real strip
        assert_eq!(vca_index(4), None);
    }

    #[test]
    fn extras_heights() {
        assert_eq!(extras_height(false, false), 0);
        assert_eq!(extras_height(true, false), 6);
        assert_eq!(extras_height(false, true), 13);
        assert_eq!(extras_height(true, true), 19);
    }

    #[test]
    fn the_loudness_panels_geometry() {
        use lynx_platform::window_places::Rect;
        assert_eq!(loudness_area(false, 100, 3, 4, 600), Rect::new(0, 0, 0, 0));
        assert_eq!(loudness_area(true, HIDDEN_X, 3, 4, 600), Rect::new(0, 0, 0, 0));
        let area = loudness_area(true, 100, 3, 4, 600);
        assert_eq!(area, Rect::new(103, 2, LOUDNESS_WIDTH - 4, 598)); // pinned with the Master
        assert_eq!(loudness_reset_area(area, 500), Rect::new(107, 503, LOUDNESS_WIDTH - 12, 15));
        assert_eq!(loudness_reset_area(Rect::new(0, 0, 0, 0), 500), Rect::new(0, 0, 0, 0));
        assert_eq!(loudness_bar_area(area, 100, 400), Rect::new(109, 100, 8, 300));
    }

    #[test]
    fn eq_codes() {
        assert!(is_eq_param(-100) && is_eq_param(-108));
        assert!(!is_eq_param(-99) && !is_eq_param(-109));
        assert!(is_eq_point(-200) && is_eq_point(-202));
        assert!(!is_eq_point(-199) && !is_eq_point(-203));
    }

    #[test]
    fn strip_widths_follow_the_layout_and_the_fold_tabs() {
        let spec = mixer_layout::spec_of(mixer_layout::Layout::Wide);
        assert_eq!(strip_width_of(&spec, 0, false), spec.master_width);
        assert_eq!(strip_width_of(&spec, CURRENT_STRIP, false), spec.master_width);
        assert_eq!(strip_width_of(&spec, 3, false), spec.strip_width);
        assert_eq!(strip_width_of(&spec, 3, true), FOLD_TAB_WIDTH);
    }

    #[test]
    fn fold_tabs_are_only_real_strips() {
        let tabs = [false, false, true];
        assert!(!is_fold_tab(&tabs, 0));
        assert!(is_fold_tab(&tabs, 2));
        assert!(!is_fold_tab(&tabs, 3)); // past the end
        assert!(!is_fold_tab(&tabs, -1));
    }

    #[test]
    fn the_insert_list_is_fls_only_in_extra_large() {
        assert!(!fl_insert_list(mixer_layout::Layout::Wide, false));
        assert!(fl_insert_list(mixer_layout::Layout::ExtraLarge, false));
        assert!(!fl_insert_list(mixer_layout::Layout::ExtraLarge, true)); // the LYNX view is on
        assert_eq!(inserts_geometry(mixer_layout::Layout::ExtraLarge, false).row_height, 23);
        assert_eq!(inserts_geometry(mixer_layout::Layout::Wide, false).row_height, 13);
    }

    #[test]
    fn title_widths_and_shown_levels() {
        assert_eq!(title_tools_width(), 26 + 46 + 112);
        let levels = [0.25, 0.5, 1.0, 0.0];
        assert_eq!(shown_level(&levels, 0, 0), 0.25);
        assert_eq!(shown_level(&levels, 0, 1), 0.5);
        assert_eq!(shown_level(&levels, 1, 0), 1.0);
        assert_eq!(shown_level(&levels, 1, 1), 0.0);
        assert_eq!(shown_level(&levels, 2, 0), 0.0); // not measured
        assert_eq!(shown_level(&levels, -1, 0), 0.0);
        assert_eq!(shown_level(&levels, 0, 2), 0.0); // no such side
    }

    #[test]
    fn layout_menu_lists_every_layout_in_order_and_ticks_the_current() {
        let items = layout_menu_items(Layout::Wide3);
        let layouts: Vec<_> = items.iter().map(|i| i.layout).collect();
        assert_eq!(layouts, lynx_platform::mixer_layout::LAYOUTS.to_vec());
        assert_eq!(items.len(), 8);
        for it in &items {
            assert_eq!(it.name, it.layout.name());
            assert_eq!(it.selected, it.layout == Layout::Wide3);
            assert_eq!(it.separator_after, it.layout.separator_after());
        }
        // Separators follow the two "alt" layouts, nowhere else.
        let seps: Vec<_> = items.iter().filter(|i| i.separator_after).map(|i| i.layout).collect();
        assert_eq!(seps, vec![Layout::CompactAlt, Layout::WideAlt]);
    }

    #[test]
    fn switch_chip_look_is_lit_restore_or_hidden() {
        assert_eq!(chip_look(true, false), ChipLook::Lit);
        assert_eq!(chip_look(true, true), ChipLook::Lit); // active wins over restore
        assert_eq!(chip_look(false, true), ChipLook::Restore);
        assert_eq!(chip_look(false, false), ChipLook::Hidden);
    }

    #[test]
    fn meter_waves_write_one_row_per_70th_of_a_second() {
        use lynx_platform::window_places::Rect;
        let mut w = MeterWaves::new();
        w.ensure(4);
        assert_eq!(w.count(), 4);
        assert!(w.is_quiet(0)); // no sound yet: every meter starts quiet
        w.observe(0, 0.5);
        w.observe(1, 0.25);
        w.observe(0, 0.2); // the loudest peak of the row wins
        w.observe(4, 1.0); // no such meter
        assert_eq!(
            w.advance(4, WAVE_ROW_MS, true, |_| false, |_| false, |t| Rect::new(t * 10, 0, 5, 5)),
            Some(Rect::new(-1, -1, 7, 7)) // the first track's well, expanded by 1
        );
        assert_eq!(w.level(0, 0), Some((0.5, 0.25))); // the newest row
        assert!(!w.is_quiet(0));
        // the frame's peaks are cleared: the next row is silence
        w.advance(4, WAVE_ROW_MS, true, |_| false, |_| false, |t| Rect::new(t * 10, 0, 5, 5));
        assert_eq!(w.level(0, 0), Some((0.0, 0.0)));
        assert_eq!(w.level(0, 1), Some((0.5, 0.25))); // one row older
        // less than a row accumulates
        let head = w.head();
        assert_eq!(w.advance(4, WAVE_ROW_MS * 0.5, true, |_| false, |_| false, |_| Rect::new(0, 0, 1, 1)), None);
        assert_eq!(w.head(), head);
    }

    #[test]
    fn meter_waves_dirty_area_is_the_union_of_the_live_wells() {
        use lynx_platform::window_places::Rect;
        let mut w = MeterWaves::new();
        w.ensure(6);
        w.observe(0, 0.1);
        w.observe(2, 0.1);
        w.observe(4, 0.1);
        let area = |t: i32| Rect::new(t * 10, 0, 5, 5);
        // tracks 0, 1 and 2; track 1 hidden, track 2 folded: only 0 is left
        assert_eq!(w.advance(6, WAVE_ROW_MS, true, |t| t == 1, |t| t == 2, area), Some(Rect::new(-1, -1, 7, 7)));
        // nothing on screen: no repaint, the history still advances
        let head = w.head();
        assert_eq!(w.advance(6, WAVE_ROW_MS, false, |_| false, |_| false, area), None);
        assert_ne!(w.head(), head);
        // two live wells: their union
        w.observe(0, 0.1);
        w.observe(2, 0.1);
        assert_eq!(w.advance(6, WAVE_ROW_MS, true, |_| false, |_| false, area), Some(Rect::new(-1, -1, 27, 7)));
    }

    #[test]
    fn meter_waves_go_quiet_after_512_silent_rows() {
        use lynx_platform::window_places::Rect;
        let mut w = MeterWaves::new();
        w.ensure(2);
        w.observe(0, 1.0);
        w.advance(2, WAVE_ROW_MS, true, |_| false, |_| false, |_| Rect::new(0, 0, 1, 1));
        for _ in 0..WAVE_ROWS {
            w.advance(2, WAVE_ROW_MS, true, |_| false, |_| false, |_| Rect::new(0, 0, 1, 1));
        }
        assert!(w.is_quiet(0) && w.is_quiet(1));
        assert_eq!(w.level(0, WAVE_ROWS as i32 - 1), Some((0.0, 0.0)));
        assert_eq!(w.level(0, WAVE_ROWS as i32), None); // past the history
        assert_eq!(w.advance(2, WAVE_ROW_MS, true, |_| false, |_| false, |_| Rect::new(0, 0, 1, 1)), None);
        w.reset();
        assert_eq!(w.count(), 0);
        assert_eq!(w.level(0, 0), None);
    }

    #[test]
    fn meter_waves_clamp_to_16_rows_a_frame() {
        use lynx_platform::window_places::Rect;
        let mut w = MeterWaves::new();
        w.ensure(2);
        w.observe(0, 0.9);
        w.advance(2, 10_000.0, true, |_| false, |_| false, |_| Rect::new(0, 0, 1, 1));
        // only the first written row took the peak
        assert!((0..16).any(|y| w.level(0, y) == Some((0.9, 0.0))));
        assert_eq!(w.level(0, 16), Some((0.0, 0.0)));
        assert!((1..=16).contains(&w.head()));
        // the rest of the time is dropped, not carried
        assert_eq!(w.advance(2, 0.0, true, |_| false, |_| false, |_| Rect::new(0, 0, 1, 1)), None);
    }

    #[test]
    fn extras_smooth_the_correlation_and_show_it_at_15_hz() {
        use lynx_platform::window_places::Rect;
        let area = |_| Rect::new(0, 0, 100, 4);
        let mut e = Extras::new();
        let f = e.advance(100.0, true, false, &[(0.5, 1.0, 1.0)], &[], true, |_| false, |_| false, area, area);
        assert!(f.pending == false && f.dirty == Some(Rect::new(0, -1, 100, 6)));
        // 0.5 now, the old 0 kept by exp (-100 / 300)
        assert!((e.correlation()[0] - 0.5 * (1.0 - (-100.0f32 / 300.0).exp())).abs() < 1.0e-6);
        assert_eq!(e.correlation_shown()[0], 7);
        // a one-sided signal reads 0, the bar falls towards it
        let before = e.correlation()[0];
        e.advance(1.0, true, false, &[(1.0, 0.0, 1.0)], &[], true, |_| false, |_| false, area, area);
        assert!(e.correlation()[0] < before && e.correlation()[0] > 0.0);
        // a jump is smoothed now but shown only on the next 15 Hz turn
        let f = e.advance(50.0, true, false, &[(1.0, 1.0, 1.0)], &[], true, |_| false, |_| false, area, area);
        assert!(f.pending);
        assert_eq!(e.correlation_shown()[0], 7);
        let f = e.advance(100.0, true, false, &[(1.0, 1.0, 1.0)], &[], true, |_| false, |_| false, area, area);
        assert!(!f.pending);
        assert!(e.correlation_shown()[0] > 7);
        // silence settles exactly at the middle
        for _ in 0..100 {
            e.advance(100.0, true, false, &[(0.0, 0.0, 0.0)], &[], true, |_| false, |_| false, area, area);
        }
        assert_eq!(e.correlation()[0], 0.0);
        assert_eq!(e.correlation_shown()[0], 0);
    }

    #[test]
    fn extras_peak_values_are_tenths_of_a_db() {
        use lynx_platform::window_places::Rect;
        let area = |_| Rect::new(0, 0, 10, 5);
        let mut e = Extras::new();
        e.advance(0.0, false, true, &[], &[1.0], true, |_| false, |_| false, area, area);
        assert_eq!(e.peak_shown()[0], 0); // 0 dB
        let f = e.advance(1.0, false, true, &[], &[0.5], true, |_| false, |_| false, area, area);
        assert!(f.pending); // -60.2 dB waits for its turn
        assert_eq!(e.peak_shown()[0], 0);
        e.advance(100.0, false, true, &[], &[0.5], true, |_| false, |_| false, area, area);
        assert_eq!(e.peak_shown()[0], -60);
        e.advance(100.0, false, true, &[], &[0.0], true, |_| false, |_| false, area, area);
        assert_eq!(e.peak_shown()[0], i32::MIN + 1); // silence
        assert_eq!(gain_to_db(0.0, -100.0), -100.0);
    }

    #[test]
    fn extras_edge_values_follow_the_cxx() {
        use lynx_platform::window_places::Rect;
        let area = |_| Rect::new(0, 0, 100, 4);
        // a one-sided tap (either side at or below 1e-9) reads 0, never a division by zero
        let mut e = Extras::new();
        e.advance(1000.0, true, false, &[(1.0, 1.0e-9, 1.0)], &[], true, |_| false, |_| false, area, area);
        assert_eq!(e.correlation()[0], 0.0);
        // the ratio is clamped to -1 .. +1
        let mut e = Extras::new();
        e.advance(1000.0, true, false, &[(10.0, 1.0, 1.0)], &[], true, |_| false, |_| false, area, area);
        assert!((e.correlation()[0] - 1.0).abs() < 0.05);
        // the 15 Hz turn: 1000 / 15 ms is due, one ms less is not
        let mut e = Extras::new();
        e.advance(0.0, false, true, &[], &[1.0], true, |_| false, |_| false, area, area); // the first frame is due
        let f = e.advance(66.0, false, true, &[], &[0.5], true, |_| false, |_| false, area, area);
        assert!(f.pending);
        let f = e.advance(1.0, false, true, &[], &[0.5], true, |_| false, |_| false, area, area);
        assert!(!f.pending);
        assert_eq!(e.peak_shown()[0], -60);
        // a peak at the silence floor shows nothing; just above it, the -100 dB floor
        e.advance(100.0, false, true, &[], &[1.0e-5], true, |_| false, |_| false, area, area);
        assert_eq!(e.peak_shown()[0], i32::MIN + 1);
        e.advance(100.0, false, true, &[], &[1.001e-5], true, |_| false, |_| false, area, area);
        assert_eq!(e.peak_shown()[0], -1000);
    }

    #[test]
    fn extras_repaint_skips_hidden_and_folded_strips() {
        use lynx_platform::window_places::Rect;
        let area = |t: i32| Rect::new(t * 20, 0, 10, 4);
        let sums = [(0.5, 1.0, 1.0), (0.5, 1.0, 1.0)];
        let mut e = Extras::new();
        let f = e.advance(100.0, true, false, &sums, &[], true, |t| t == 1, |_| false, area, area);
        assert_eq!(f.dirty, Some(Rect::new(0, -1, 10, 6))); // track 1 is hidden
        let mut e = Extras::new();
        let f = e.advance(100.0, true, false, &sums, &[], true, |_| false, |_| false, area, area);
        assert_eq!(f.dirty, Some(Rect::new(0, -1, 30, 6))); // both, one box
        let mut e = Extras::new();
        let f = e.advance(100.0, true, false, &sums, &[], false, |_| false, |_| false, area, area);
        assert_eq!(f.dirty, None); // not on screen: the values still update
        assert_eq!(e.correlation_shown(), &[1, 1]);
    }

    #[test]
    fn the_master_leads_the_middle_block() {
        let input = DockLayoutInput {
            tracks: vec![DockTrack::default(); 4],
            strip_widths: vec![72, 44, 44, 44],
            spec_strip_width: 44,
            ..Default::default()
        };
        let layout = dock_layout(&input);
        // the Current track's strip is leftmost, then the Master, then the strips, then the "+" button
        assert_eq!(layout.current_x, 4);
        assert_eq!(layout.strip_xs, vec![80, 160, 204, 248, 292]);
        assert_eq!(layout.content_width, 344);
        assert_eq!(layout.block_start[1], 4);
        assert_eq!(layout.block_end[1], 336);
        assert_eq!(layout.pin_offset(MixerDock::Middle, 100, 200), 0);
        assert_eq!(layout.track_at(80, 0, 400), 0);
        assert_eq!(layout.track_at(160, 0, 400), 1);
        assert_eq!(layout.track_at(292, 0, 400), 4); // the "+" button
        assert_eq!(layout.track_at(79, 0, 400), -1); // left of the Master
    }

    #[test]
    fn the_pinned_blocks_lie_over_the_scrolled_middle() {
        let input = DockLayoutInput {
            tracks: vec![
                DockTrack { dock: MixerDock::Left, separator: false },
                DockTrack { dock: MixerDock::Middle, separator: false },
                DockTrack { dock: MixerDock::Right, separator: false },
            ],
            strip_widths: vec![72, 44, 44],
            spec_strip_width: 44,
            ..Default::default()
        };
        let layout = dock_layout(&input);
        assert_eq!(layout.strip_xs, vec![80, 166, 268, 210]);
        assert_eq!(layout.content_width, 320);
        assert_eq!(layout.dock_gaps, vec![
            DockMark { x: 157, dock: MixerDock::Left },
            DockMark { x: 259, dock: MixerDock::Right },
        ]);
        let (scroll, visible) = (100, 200);
        assert_eq!(layout.pin_offset(MixerDock::Left, scroll, visible), 100);
        assert_eq!(layout.pin_offset(MixerDock::Right, scroll, visible), -20);
        assert_eq!(layout.strip_x(0, scroll, visible), 180);
        assert_eq!(layout.strip_x(2, scroll, visible), 248);
        // the pinned left block is hit before the middle strip under it
        assert_eq!(layout.track_at(200, scroll, visible), 0);
        assert_eq!(layout.track_at(260, scroll, visible), 2); // past the pinned left strip
        assert_eq!(layout.track_at(100, scroll, visible), -1);
        // no scroll: the left block stays, the right one still follows the viewport's end
        assert_eq!(layout.pin_offset(MixerDock::Left, 0, visible), 0);
        assert_eq!(layout.pin_offset(MixerDock::Right, 0, visible), -120);
    }

    #[test]
    fn the_vca_and_loudness_columns_follow_the_master() {
        let input = DockLayoutInput {
            tracks: vec![DockTrack::default(); 2],
            strip_widths: vec![72, 44],
            vca_count: 2,
            show_loudness: true,
            spec_strip_width: 44,
            ..Default::default()
        };
        let layout = dock_layout(&input);
        assert_eq!(layout.current_x, 4);
        assert_eq!(layout.vca_xs, vec![80, 124]);
        assert_eq!(layout.strip_xs[0], 176);
        assert_eq!(layout.loudness_x, 248);
        assert_eq!(layout.strip_xs[1], 314);
        assert_eq!(layout.strip_xs[2], 358); // "+"
        assert_eq!(layout.content_width, 410);
        assert_eq!(layout.strip_x(CURRENT_STRIP, 0, 500), 4);
        assert_eq!(layout.strip_x(vca_strip(0), 0, 500), 80);
        assert_eq!(layout.strip_x(vca_strip(1), 0, 500), 124);
        assert_eq!(layout.strip_x(vca_strip(2), 0, 500), HIDDEN_X); // no third VCA
        assert_eq!(layout.strip_width(CURRENT_STRIP), 72);
        assert_eq!(layout.strip_width(vca_strip(0)), 44);
        assert_eq!(layout.strip_width(2), 44); // the "+" button
    }

    #[test]
    fn a_hidden_strip_takes_no_room_and_is_never_hit() {
        let input = DockLayoutInput {
            tracks: vec![DockTrack::default(); 3],
            hidden: vec![false, true, false],
            strip_widths: vec![44, 44, 44],
            spec_strip_width: 44,
            ..Default::default()
        };
        let layout = dock_layout(&input);
        assert_eq!(layout.strip_xs, vec![52, HIDDEN_X, 104, 148]);
        assert_eq!(layout.content_width, 200);
        assert_eq!(layout.track_at(104, 0, 400), 2);
        assert_eq!(layout.track_at(52, 0, 400), 0);
    }

    #[test]
    fn a_separator_line_sits_before_its_group() {
        let input = DockLayoutInput {
            tracks: vec![
                DockTrack::default(),
                DockTrack::default(),
                DockTrack { dock: MixerDock::Middle, separator: true },
            ],
            strip_widths: vec![44, 44, 44],
            spec_strip_width: 44,
            ..Default::default()
        };
        let layout = dock_layout(&input);
        assert_eq!(layout.separator_lines, vec![DockMark { x: 149, dock: MixerDock::Middle }]);
        assert_eq!(layout.strip_xs, vec![52, 104, 156, 200]);
        assert_eq!(layout.content_width, 252);
    }

    #[test]
    fn switch_chip_bounds_split_the_title_area() {
        let area = lynx_platform::window_places::Rect::new(0, 0, MIXER_SWITCH_CHIPS_WIDTH, 24);
        let s = chip_bounds(area, true);
        let m = chip_bounds(area, false);
        // Both sit inside the reduced area.
        let inner = crate::geom::reduced(area, 2, 4);
        assert!(s.x >= inner.x && crate::geom::right(s) <= crate::geom::right(inner));
        assert!(m.x >= inner.x && crate::geom::right(m) <= crate::geom::right(inner));
        // Same size, same row, a 4 px gap between them, S on the left.
        assert_eq!(s.h, inner.h);
        assert_eq!(s.y, inner.y);
        assert_eq!(s.w, m.w);
        assert_eq!(s.h, m.h);
        assert_eq!(m.x - crate::geom::right(s), 4);
        assert!(s.x < m.x);
        // The exact geometry for the real 46 px title-bar width.
        assert_eq!(s, lynx_platform::window_places::Rect::new(2, 4, 19, 16));
        assert_eq!(m, lynx_platform::window_places::Rect::new(25, 4, 19, 16));
    }
}
