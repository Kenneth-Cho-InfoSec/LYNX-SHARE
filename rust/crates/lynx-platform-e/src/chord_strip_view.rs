//! Pure geometry of `src/ui/ChordStripView.h` (FL's Chord progression tool): the panel heights, the
//! areas of its top bar / ruler / tab / blocks / bottom bar, a block's rectangle from its tick range,
//! the note-line box and key mapping, the key range, and what the mouse is over; plus its remaining
//! pure pieces — the alternatives panel (FL's AltChordsPanel: panel / title / close / refresh / cell
//! geometry and the click routing inside it), the ruler ticks, the Names abs/rel switch areas, the
//! top-bar tooltips, the MIDI-learn gate and the dialog's chord-type table. The `juce::Component`
//! and the painting stay in the host.

use crate::clip_grid::RectI;

pub const TOP_BAR_HEIGHT: i32 = 34;
pub const RULER_HEIGHT: i32 = 16;
pub const TAB_HEIGHT: i32 = 19;
pub const BLOCKS_HEIGHT: i32 = 124;
pub const BOTTOM_HEIGHT: i32 = 26;
pub const ALT_HEIGHT: i32 = 86;
/// The alternatives panel: three 96 px cells plus 2 px at each side (`3 * 96 + 4`).
pub const ALT_PANEL_WIDTH: i32 = 3 * 96 + 4;
pub const ALT_CELL_WIDTH: i32 = 94;
pub const ALT_CELL_HEIGHT: i32 = 30;
pub const ALT_CELL_PITCH_X: i32 = 96;
pub const ALT_CELL_PITCH_Y: i32 = 32;
/// The alternatives header strip the panel's title is drawn in.
pub const ALT_HEADER_HEIGHT: i32 = 18;

/// JUCE's `Rectangle::constrainedWithin (area)`: keep the size when it fits (else the area's) and
/// move the rectangle inside the area.
pub const fn constrained_within(rect: RectI, area: RectI) -> RectI {
    let w = if rect.w < area.w { rect.w } else { area.w };
    let h = if rect.h < area.h { rect.h } else { area.h };
    let span_x = area.w - w;
    let max_x = area.x + if span_x > 0 { span_x } else { 0 };
    let span_y = area.h - h;
    let max_y = area.y + if span_y > 0 { span_y } else { 0 };
    let x = if rect.x < area.x {
        area.x
    } else if rect.x > max_x {
        max_x
    } else {
        rect.x
    };
    let y = if rect.y < area.y {
        area.y
    } else if rect.y > max_y {
        max_y
    } else {
        rect.y
    };
    RectI::new(x, y, w, h)
}

/// The dialog's chord types for Select chord › (`ChordStripView::chordTypes`, in LYNX's names):
/// FL's chord list. The UI translates the names marked `TR_NOOP` in the C++.
pub const CHORD_TYPES: &[(&str, &[i32])] = &[
    ("Major", &[0, 4, 7]),
    ("Minor", &[0, 3, 7]),
    ("Diminished", &[0, 3, 6]),
    ("Augmented", &[0, 4, 8]),
    ("Sus2", &[0, 2, 7]),
    ("Sus4", &[0, 5, 7]),
    ("7", &[0, 4, 7, 10]),
    ("Maj7", &[0, 4, 7, 11]),
    ("m7", &[0, 3, 7, 10]),
    ("m7b5", &[0, 3, 6, 10]),
    ("dim7", &[0, 3, 6, 9]),
    ("6", &[0, 4, 7, 9]),
    ("m6", &[0, 3, 7, 9]),
    ("add9", &[0, 4, 7, 14]),
    ("madd9", &[0, 3, 7, 14]),
    ("9", &[0, 4, 7, 10, 14]),
    ("m9", &[0, 3, 7, 10, 14]),
    ("Maj9", &[0, 4, 7, 11, 14]),
];

pub fn chord_type_intervals(name: &str) -> Option<&'static [i32]> {
    CHORD_TYPES.iter().find(|(n, _)| *n == name).map(|(_, i)| *i)
}

/// What a click inside the alternatives panel does (`mouseDown`'s alt-panel route: the click is
/// consumed even when it hits none of the buttons or cells). The caller distinguishes a right
/// click (preview) from a left click (`Cell`: choose it and hide the panel).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AltPanelClick {
    /// The panel is hidden, or the point is outside it: the rest of `mouseDown` runs.
    Outside,
    /// The ✕ button: hide the alternatives.
    Close,
    /// The loop button: bump the seed and recompute the candidates.
    Refresh,
    /// One of the candidate cells.
    Cell(i32),
    /// Inside the panel but on none of its controls: consumed, nothing happens.
    Inside,
}

/// What `showAlternativesForSnapshot` does for a block index (for the tests and the shot route).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AltSnapshotAction {
    Show(i32),
    Hide,
}

pub fn snapshot_alt_action(block: i32, block_count: usize) -> AltSnapshotAction {
    if block >= 0 && (block as usize) < block_count {
        AltSnapshotAction::Show(block)
    } else {
        AltSnapshotAction::Hide
    }
}

/// `altCandidates`' request size: `6 + (seed % 3)` candidates from the ranking.
pub fn alt_request_count(seed: u32) -> usize {
    6 + (seed % 3) as usize
}

/// `altCandidates`' window: Refresh starts the list further down the ranking, so a list longer
/// than 6 keeps only its last 6 entries. The returned range indexes the full candidate list.
pub fn alt_window_range(list_len: usize) -> std::ops::Range<usize> {
    let start = if list_len > 6 { list_len - 6 } else { 0 };
    start..list_len
}

/// FL's hint for the part under the mouse (`getTooltip`, untranslated; `tr` stays in the host).
/// A mode index other than 0 or 1 gets the Analyze text, as in the C++ ternary.
pub fn tooltip(hover: Hover) -> &'static str {
    match hover.part {
        Part::Spanner => "Options for generation",
        Part::Generate => "Run generative model on all existing chords",
        Part::Mode => {
            if hover.index == 0 {
                "Generate mode"
            } else if hover.index == 1 {
                "Generate mode: Start over"
            } else {
                "Generate mode: Analyze the notes found in the Piano roll"
            }
        }
        Part::Tab => "Right-click: the key and scale",
        Part::Block => "[LMB] select  [Ctrl] more  [RMB] chord options  [Alt][RMB] preview  [Double-click] alternatives",
        Part::None | Part::Alt => "",
    }
}

/// The MIDI-learn gate (`setLearning`): learning needs exactly one selected chord. Returns the
/// effective on/off state and, when refused, FL's message.
pub fn learning_gate(on: bool, selected_count: usize) -> (bool, Option<&'static str>) {
    if on && selected_count != 1 {
        (false, Some("You must have exactly one chord selected to enable MIDI learn."))
    } else {
        (on, None)
    }
}

/// The part of the view under the mouse (`ChordStripView::Part`).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Part {
    #[default]
    None,
    Spanner,
    Generate,
    Mode,
    Tab,
    Block,
    Alt,
}

/// A hovered part and, for a mode or a block, its index (-1 when none).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Hover {
    pub part: Part,
    pub index: i32,
}

impl Default for Hover {
    fn default() -> Self {
        Self { part: Part::None, index: -1 }
    }
}

/// `ChordStripView`'s geometry at a view width.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ViewGeometry {
    pub width: i32,
}

impl ViewGeometry {
    pub const fn new(width: i32) -> Self {
        Self { width }
    }

    pub const fn preferred_height() -> i32 {
        TOP_BAR_HEIGHT + RULER_HEIGHT + TAB_HEIGHT + BLOCKS_HEIGHT + BOTTOM_HEIGHT + 4
    }

    pub const fn top_bar(&self) -> RectI {
        RectI::new(0, 0, self.width, TOP_BAR_HEIGHT)
    }

    pub const fn spanner_area(&self) -> RectI {
        RectI::new(self.top_bar().centre_x() - 110, 6, 24, 24)
    }

    pub const fn generate_area(&self) -> RectI {
        RectI::new(self.top_bar().centre_x() - 80, 5, 96, 26)
    }

    pub const fn mode_area(&self, m: i32) -> RectI {
        RectI::new(self.top_bar().centre_x() + 22 + m * 26, 7, 22, 22)
    }

    pub const fn ruler_area(&self) -> RectI {
        RectI::new(0, TOP_BAR_HEIGHT, self.width, RULER_HEIGHT)
    }

    pub const fn tab_area(&self) -> RectI {
        RectI::new(0, TOP_BAR_HEIGHT + RULER_HEIGHT, self.width, TAB_HEIGHT)
    }

    pub const fn tab_text_area(&self) -> RectI {
        self.tab_area().with_width(220)
    }

    pub const fn blocks_area(&self) -> RectI {
        RectI::new(0, TOP_BAR_HEIGHT + RULER_HEIGHT + TAB_HEIGHT, self.width, BLOCKS_HEIGHT)
    }

    pub const fn bottom_area(&self) -> RectI {
        RectI::new(0, self.blocks_area().bottom(), self.width, BOTTOM_HEIGHT)
    }

    pub const fn names_switch_area(&self) -> RectI {
        RectI::new(self.width - 62, self.bottom_area().y + 5, 52, 17)
    }

    /// `tickToX`: the whole strip across the viewer, FL's Zoom.
    pub fn tick_to_x(&self, t: f64, total: i64) -> i32 {
        let total = total.max(1) as f64;
        (2.0 + t / total * f64::from(self.width - 4)).round() as i32
    }

    /// `blockArea (i)`: from the block's start tick to the next block's start.
    pub fn block_area(&self, start: i64, next: i64, total: i64) -> RectI {
        let a = self.blocks_area();
        let x0 = self.tick_to_x(start as f64, total);
        let x1 = self.tick_to_x(next as f64, total);
        RectI::new(x0 + 1, a.y + 1, (x1 - x0 - 1).max(8), a.h - 2)
    }

    /// `blockAt`: the block under `p`, -1 when none. `starts` are the blocks' start ticks and the
    /// strip's end (one more than the blocks).
    pub fn block_at(&self, p: (i32, i32), starts: &[i64], total: i64) -> i32 {
        for i in 0..starts.len().saturating_sub(1) {
            let r = self.block_area(starts[i], starts[i + 1], total);
            if r.contains(p.0, p.1) {
                return i as i32;
            }
        }
        -1
    }

    /// The box of a block's note lines: inset 6 px, below the top 22 and above the bottom 24.
    pub const fn note_lines(block: RectI) -> RectI {
        block.reduced(6, 0).with_trimmed_top(22).with_trimmed_bottom(24)
    }

    /// `keyY`: a key's y in the note lines, the lowest key at the bottom.
    pub fn key_y(lines: RectI, key: i32, low: i32, high: i32) -> f32 {
        lines.bottom() as f32
            - (key - low) as f32 / (high - low).max(1) as f32 * lines.h as f32
    }

    /// `keyRange`: every shown key padded by 2, or C3..C5 when there is none.
    pub fn key_range(keys: &[i32]) -> (i32, i32) {
        let mut low = 128;
        let mut high = -1;
        for &k in keys {
            low = low.min(k);
            high = high.max(k);
        }
        if high < low {
            return (48, 72);
        }
        (low - 2, high + 2)
    }

    /// `setHover`'s decision: the area under `p`, a block only when no other part took it.
    pub fn hover_at(&self, p: (i32, i32), starts: &[i64], total: i64) -> Hover {
        let mut part = Part::None;
        let mut index = -1;
        if self.spanner_area().contains(p.0, p.1) {
            part = Part::Spanner;
        } else if self.generate_area().contains(p.0, p.1) {
            part = Part::Generate;
        } else if self.tab_text_area().contains(p.0, p.1) {
            part = Part::Tab;
        } else {
            for m in 0..3 {
                if self.mode_area(m).contains(p.0, p.1) {
                    part = Part::Mode;
                    index = m;
                }
            }
        }
        if part == Part::None {
            let i = self.block_at(p, starts, total);
            if i >= 0 {
                part = Part::Block;
                index = i;
            }
        }
        Hover { part, index }
    }

    /// The static sub-areas of a block.
    pub const fn lock_area(r: RectI) -> RectI {
        RectI::new(r.x + 4, r.y + 4, 14, 14)
    }

    pub const fn inversion_area(r: RectI) -> RectI {
        RectI::new(r.right() - 30, r.y + 4, 26, 14)
    }

    pub const fn regen_area(r: RectI) -> RectI {
        RectI::new(r.x + 4, r.bottom() - 18, 14, 14)
    }

    pub const fn alt_arrow_area(r: RectI) -> RectI {
        RectI::new(r.centre_x() - 8, r.bottom() - 18, 16, 14)
    }

    pub const fn bass_area(r: RectI) -> RectI {
        RectI::new(r.right() - 18, r.bottom() - 18, 14, 14)
    }

    /// The view's local bounds at the preferred height (the height the host sizes the component to).
    pub const fn local_bounds(&self) -> RectI {
        RectI::new(0, 0, self.width, Self::preferred_height())
    }

    /// `altPanel`: under the block's left edge, its bottom at the blocks' bottom, kept inside the
    /// view (`jmax (0, r.getX())`, then `constrainedWithin (getLocalBounds())`).
    pub fn alt_panel(&self, block: RectI) -> RectI {
        let r = RectI::new(block.x.max(0), self.blocks_area().bottom() - ALT_HEIGHT, ALT_PANEL_WIDTH, ALT_HEIGHT);
        constrained_within(r, self.local_bounds())
    }

    /// `altClose`: the ✕ at the panel's top right.
    pub const fn alt_close(panel: RectI) -> RectI {
        RectI::new(panel.right() - 16, panel.y + 2, 14, 14)
    }

    /// `altRefresh`: the loop button left of the ✕.
    pub const fn alt_refresh(panel: RectI) -> RectI {
        RectI::new(panel.right() - 34, panel.y + 2, 14, 14)
    }

    /// The title strip: the header's height, trimmed 5 px from the left and 36 from the right
    /// (where the buttons are).
    pub const fn alt_title_area(panel: RectI) -> RectI {
        RectI::new(panel.x + 5, panel.y, panel.w - 5 - 36, ALT_HEADER_HEIGHT)
    }

    /// `altCell (k)`: three across, in the panel below its 20 px header row.
    pub const fn alt_cell(panel: RectI, k: i32) -> RectI {
        RectI::new(panel.x + 2 + (k % 3) * ALT_CELL_PITCH_X, panel.y + 20 + (k / 3) * ALT_CELL_PITCH_Y, ALT_CELL_WIDTH, ALT_CELL_HEIGHT)
    }

    /// `altAt`: the candidate cell under `p`, -1 when none of the `count` cells holds it.
    pub fn alt_at(panel: RectI, p: (i32, i32), count: usize) -> i32 {
        for k in 0..count {
            if Self::alt_cell(panel, k as i32).contains(p.0, p.1) {
                return k as i32;
            }
        }
        -1
    }

    /// `mouseDown`'s alternatives-panel route, in order: the ✕, the refresh loop, then a cell.
    pub fn alt_panel_click(alt_open: bool, panel: RectI, p: (i32, i32), count: usize) -> AltPanelClick {
        if !alt_open || !panel.contains(p.0, p.1) {
            return AltPanelClick::Outside;
        }
        if Self::alt_close(panel).contains(p.0, p.1) {
            AltPanelClick::Close
        } else if Self::alt_refresh(panel).contains(p.0, p.1) {
            AltPanelClick::Refresh
        } else {
            let k = Self::alt_at(panel, p, count);
            if k >= 0 { AltPanelClick::Cell(k) } else { AltPanelClick::Inside }
        }
    }

    /// The ruler's ticks (`paint`'s ruler loop): every bar from 0 while it is before the strip's
    /// end, as `(x, 1-based bar number)`. The bar is at least a tick and the total at least 1.
    pub fn ruler_ticks(&self, total_ticks: i64, bar_ticks: i64) -> Vec<(i32, i32)> {
        let total = total_ticks.max(1) as f64;
        let bar = bar_ticks.max(1) as f64;
        let mut ticks = Vec::new();
        let mut t = 0.0f64;
        while t < total {
            ticks.push((self.tick_to_x(t, total_ticks), (t / bar).round() as i32 + 1));
            t += bar;
        }
        ticks
    }

    /// The key tab's width: the measured text plus 32 px, at most the tab's width.
    pub fn tab_width(&self, text_width: i32) -> i32 {
        self.tab_area().w.min(text_width + 32)
    }

    /// The "Names" caption left of the switch: at the switch's x − 60, 54 px wide.
    pub fn names_caption_area(&self) -> RectI {
        let sw = self.names_switch_area();
        RectI::new(sw.x - 60, sw.y, 54, sw.h)
    }

    /// The switch's knob: a height-wide square at the left for `abs`, at the right for `rel`.
    pub fn names_knob_area(&self, relative: bool) -> RectI {
        let sw = self.names_switch_area();
        if relative {
            RectI::new(sw.right() - sw.h, sw.y, sw.h, sw.h)
        } else {
            RectI::new(sw.x, sw.y, sw.h, sw.h)
        }
    }

    /// The rest of the switch, where `abs` / `rel` is drawn.
    pub fn names_text_area(&self, relative: bool) -> RectI {
        let sw = self.names_switch_area();
        if relative {
            RectI::new(sw.x, sw.y, sw.w - sw.h, sw.h)
        } else {
            RectI::new(sw.x + sw.h, sw.y, sw.w - sw.h, sw.h)
        }
    }
}

/// The switch's drawn text for the Names mode.
pub const fn names_text(relative: bool) -> &'static str {
    if relative { "rel" } else { "abs" }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn heights_and_areas() {
        assert_eq!((TOP_BAR_HEIGHT, RULER_HEIGHT, TAB_HEIGHT, BLOCKS_HEIGHT, BOTTOM_HEIGHT, ALT_HEIGHT), (34, 16, 19, 124, 26, 86));
        assert_eq!(ViewGeometry::preferred_height(), 34 + 16 + 19 + 124 + 26 + 4);
        let v = ViewGeometry::new(800);
        assert_eq!(v.top_bar(), RectI::new(0, 0, 800, 34));
        assert_eq!(v.spanner_area(), RectI::new(290, 6, 24, 24));
        assert_eq!(v.generate_area(), RectI::new(320, 5, 96, 26));
        assert_eq!(v.mode_area(0), RectI::new(422, 7, 22, 22));
        assert_eq!(v.mode_area(2), RectI::new(474, 7, 22, 22));
        assert_eq!(v.ruler_area(), RectI::new(0, 34, 800, 16));
        assert_eq!(v.tab_area(), RectI::new(0, 50, 800, 19));
        assert_eq!(v.tab_text_area(), RectI::new(0, 50, 220, 19));
        assert_eq!(v.blocks_area(), RectI::new(0, 69, 800, 124));
        assert_eq!(v.bottom_area(), RectI::new(0, 193, 800, 26));
        assert_eq!(v.names_switch_area(), RectI::new(738, 198, 52, 17));
    }

    #[test]
    fn ticks_and_blocks() {
        let v = ViewGeometry::new(204); // x = 2 + t / total * 200
        assert_eq!(v.tick_to_x(0.0, 100), 2);
        assert_eq!(v.tick_to_x(50.0, 100), 102);
        assert_eq!(v.tick_to_x(100.0, 100), 202);
        assert_eq!(v.tick_to_x(1.0, 0), 202); // the total is at least 1: 2 + 200
        assert_eq!(v.tick_to_x(0.0, -5), 2);
        // blocksArea is y 69, h 124
        assert_eq!(v.block_area(0, 50, 100), RectI::new(3, 70, 99, 122));
        assert_eq!(v.block_area(50, 100, 100), RectI::new(103, 70, 99, 122));
        // a sliver keeps at least 8 px
        assert_eq!(v.block_area(0, 1, 100), RectI::new(3, 70, 8, 122));
        // hit testing uses those rectangles
        let starts = [0, 50, 100];
        assert_eq!(v.block_at((10, 80), &starts, 100), 0);
        assert_eq!(v.block_at((150, 80), &starts, 100), 1);
        assert_eq!(v.block_at((10, 69), &starts, 100), -1); // above the blocks
        assert_eq!(v.block_at((50, 200), &starts, 100), -1); // below them
        assert_eq!(v.block_at((10, 80), &[0], 100), -1); // no block
    }

    #[test]
    fn note_lines_and_keys() {
        let block = RectI::new(3, 70, 99, 122);
        let lines = ViewGeometry::note_lines(block);
        assert_eq!(lines, RectI::new(9, 92, 87, 76));
        assert_eq!(ViewGeometry::key_y(lines, 48, 48, 72), 168.0); // the lowest at the bottom
        assert_eq!(ViewGeometry::key_y(lines, 72, 48, 72), 92.0);
        assert_eq!(ViewGeometry::key_y(lines, 60, 48, 72), 130.0);
        assert_eq!(ViewGeometry::key_y(lines, 60, 60, 60), 168.0); // one key: the divisor is at least 1
        assert_eq!(ViewGeometry::key_range(&[]), (48, 72));
        assert_eq!(ViewGeometry::key_range(&[60, 64, 67, 48]), (46, 69));
        assert_eq!(ViewGeometry::key_range(&[0]), (-2, 2));
    }

    #[test]
    fn hover_parts() {
        let v = ViewGeometry::new(800);
        let starts = [0, 50, 100];
        assert_eq!(v.hover_at((300, 10), &starts, 100), Hover { part: Part::Spanner, index: -1 });
        assert_eq!(v.hover_at((350, 10), &starts, 100), Hover { part: Part::Generate, index: -1 });
        assert_eq!(v.hover_at((100, 55), &starts, 100), Hover { part: Part::Tab, index: -1 });
        assert_eq!(v.hover_at((448, 10), &starts, 100), Hover { part: Part::Mode, index: 1 });
        // the tab text area is only 220 wide: past it, a mode check comes before the blocks
        assert_eq!(v.hover_at((600, 55), &starts, 100).part, Part::None);
        // a block, from its area (blocks y 69..193)
        assert_eq!(v.hover_at((10, 80), &starts, 100), Hover { part: Part::Block, index: 0 });
        assert_eq!(v.hover_at((500, 80), &starts, 100), Hover { part: Part::Block, index: 1 });
        assert_eq!(v.hover_at((10, 300), &starts, 100), Hover::default());
    }

    #[test]
    fn block_sub_areas() {
        let r = RectI::new(100, 200, 50, 40);
        assert_eq!(ViewGeometry::lock_area(r), RectI::new(104, 204, 14, 14));
        assert_eq!(ViewGeometry::inversion_area(r), RectI::new(120, 204, 26, 14));
        assert_eq!(ViewGeometry::regen_area(r), RectI::new(104, 222, 14, 14));
        assert_eq!(ViewGeometry::alt_arrow_area(r), RectI::new(117, 222, 16, 14));
        assert_eq!(ViewGeometry::bass_area(r), RectI::new(132, 222, 14, 14));
    }

    #[test]
    fn alt_panel_geometry() {
        // width 800: blocks bottom is 193, so the panel (292x86) sits at y 107 under the block's x
        let v = ViewGeometry::new(800);
        let block = RectI::new(103, 70, 99, 122);
        let panel = v.alt_panel(block);
        assert_eq!(ALT_PANEL_WIDTH, 292);
        assert_eq!(panel, RectI::new(103, 107, 292, 86));
        assert_eq!(ViewGeometry::alt_title_area(panel), RectI::new(108, 107, 251, 18));
        assert_eq!(ViewGeometry::alt_close(panel), RectI::new(379, 109, 14, 14));
        assert_eq!(ViewGeometry::alt_refresh(panel), RectI::new(361, 109, 14, 14));
        // a block near the right edge: constrainedWithin pulls the panel back inside the view
        let panel = v.alt_panel(RectI::new(700, 70, 90, 122));
        assert_eq!(panel, RectI::new(800 - 292, 107, 292, 86));
        // a negative block x is clamped to 0 first, as in the C++
        assert_eq!(v.alt_panel(RectI::new(-5, 70, 90, 122)).x, 0);
        // a view narrower than the panel: the panel shrinks to the view's width
        let narrow = ViewGeometry::new(200);
        assert_eq!(narrow.alt_panel(RectI::new(50, 70, 90, 122)), RectI::new(0, 107, 200, 86));
        // constrainedWithin keeps a fitting size and moves an overflowing one inside
        let area = RectI::new(0, 0, 100, 100);
        assert_eq!(constrained_within(RectI::new(90, 90, 30, 30), area), RectI::new(70, 70, 30, 30));
        assert_eq!(constrained_within(RectI::new(-10, -10, 30, 30), area), RectI::new(0, 0, 30, 30));
        assert_eq!(constrained_within(RectI::new(10, 10, 300, 20), area), RectI::new(0, 10, 100, 20));
    }

    #[test]
    fn alt_cells_and_clicks() {
        let v = ViewGeometry::new(800);
        let panel = v.alt_panel(RectI::new(103, 70, 99, 122)); // (103,107,292,86)
        // cells: x = panel.x + 2 + (k%3)*96, y = panel.y + 20 + (k/3)*32, 94x30
        assert_eq!(ViewGeometry::alt_cell(panel, 0), RectI::new(105, 127, 94, 30));
        assert_eq!(ViewGeometry::alt_cell(panel, 1), RectI::new(201, 127, 94, 30));
        assert_eq!(ViewGeometry::alt_cell(panel, 2), RectI::new(297, 127, 94, 30));
        assert_eq!(ViewGeometry::alt_cell(panel, 3), RectI::new(105, 159, 94, 30));
        assert_eq!(ViewGeometry::alt_cell(panel, 5), RectI::new(297, 159, 94, 30));
        // altAt over 6 candidates; the 2 px column gaps and a panel point over no cell miss
        assert_eq!(ViewGeometry::alt_at(panel, (210, 130), 6), 1);
        assert_eq!(ViewGeometry::alt_at(panel, (380, 170), 6), 5);
        assert_eq!(ViewGeometry::alt_at(panel, (199, 130), 6), -1); // the gap after cell 0
        assert_eq!(ViewGeometry::alt_at(panel, (210, 130), 1), -1); // beyond the list
        assert_eq!(ViewGeometry::alt_at(panel, (210, 130), 0), -1);
        // the click route, in the C++ order: outside, close, refresh, cell, inside-noop
        assert_eq!(ViewGeometry::alt_panel_click(false, panel, (386, 116), 6), AltPanelClick::Outside); // hidden
        assert_eq!(ViewGeometry::alt_panel_click(true, panel, (10, 10), 6), AltPanelClick::Outside); // outside
        assert_eq!(ViewGeometry::alt_panel_click(true, panel, (386, 116), 6), AltPanelClick::Close);
        assert_eq!(ViewGeometry::alt_panel_click(true, panel, (368, 116), 6), AltPanelClick::Refresh);
        assert_eq!(ViewGeometry::alt_panel_click(true, panel, (210, 130), 6), AltPanelClick::Cell(1));
        assert_eq!(ViewGeometry::alt_panel_click(true, panel, (105, 110), 6), AltPanelClick::Inside); // the header
        assert_eq!(ViewGeometry::alt_panel_click(true, panel, (104, 130), 6), AltPanelClick::Inside); // panel edge
    }

    #[test]
    fn alt_candidates_window() {
        // altCandidates: 6 + seed%3 requested, then a longer list keeps only its last 6
        assert_eq!(alt_request_count(0), 6);
        assert_eq!(alt_request_count(1), 7);
        assert_eq!(alt_request_count(2), 8);
        assert_eq!(alt_request_count(3), 6);
        assert_eq!(alt_request_count(u32::MAX), 6); // (2^32-1) % 3 == 0
        assert_eq!(alt_window_range(0), 0..0);
        assert_eq!(alt_window_range(6), 0..6);
        assert_eq!(alt_window_range(8), 2..8);
        let list: Vec<i32> = (0..8).collect();
        assert_eq!(&list[alt_window_range(list.len())], &[2, 3, 4, 5, 6, 7]);
        // showAlternativesForSnapshot: an in-range block shows, anything else hides
        assert_eq!(snapshot_alt_action(0, 3), AltSnapshotAction::Show(0));
        assert_eq!(snapshot_alt_action(2, 3), AltSnapshotAction::Show(2));
        assert_eq!(snapshot_alt_action(3, 3), AltSnapshotAction::Hide);
        assert_eq!(snapshot_alt_action(-1, 3), AltSnapshotAction::Hide);
        assert_eq!(snapshot_alt_action(0, 0), AltSnapshotAction::Hide);
    }

    #[test]
    fn ruler_ticks_and_tab_width() {
        let v = ViewGeometry::new(204); // x = 2 + t / total * 200
        assert_eq!(v.ruler_ticks(100, 25), vec![(2, 1), (52, 2), (102, 3), (152, 4)]);
        assert_eq!(v.ruler_ticks(100, 100), vec![(2, 1)]); // one bar exactly: t=0 only
        assert_eq!(v.ruler_ticks(0, 25), vec![(2, 1)]); // the total is at least 1
        assert_eq!(v.ruler_ticks(3, 0), vec![(2, 1), (69, 2), (135, 3)]); // the bar is at least 1 tick
        assert_eq!(v.ruler_ticks(100, 30), vec![(2, 1), (62, 2), (122, 3), (182, 4)]);
        // the key tab: text width + 32, capped at the tab's width
        let v = ViewGeometry::new(800);
        assert_eq!(v.tab_width(100), 132);
        assert_eq!(v.tab_width(10_000), 800);
    }

    #[test]
    fn names_switch_geometry() {
        let v = ViewGeometry::new(800); // switch at (738,198,52,17)
        assert_eq!(v.names_caption_area(), RectI::new(678, 198, 54, 17));
        assert_eq!(names_text(false), "abs");
        assert_eq!(names_text(true), "rel");
        // abs: knob at the left, text in the rest; rel: knob at the right, text in the rest
        assert_eq!(v.names_knob_area(false), RectI::new(738, 198, 17, 17));
        assert_eq!(v.names_text_area(false), RectI::new(755, 198, 35, 17));
        assert_eq!(v.names_knob_area(true), RectI::new(773, 198, 17, 17));
        assert_eq!(v.names_text_area(true), RectI::new(738, 198, 35, 17));
    }

    #[test]
    fn tooltips_and_learning_gate() {
        assert_eq!(tooltip(Hover { part: Part::Spanner, index: -1 }), "Options for generation");
        assert_eq!(tooltip(Hover { part: Part::Generate, index: -1 }), "Run generative model on all existing chords");
        assert_eq!(tooltip(Hover { part: Part::Mode, index: 0 }), "Generate mode");
        assert_eq!(tooltip(Hover { part: Part::Mode, index: 1 }), "Generate mode: Start over");
        assert_eq!(tooltip(Hover { part: Part::Mode, index: 2 }), "Generate mode: Analyze the notes found in the Piano roll");
        assert_eq!(tooltip(Hover { part: Part::Mode, index: 7 }), "Generate mode: Analyze the notes found in the Piano roll");
        assert_eq!(tooltip(Hover { part: Part::Tab, index: -1 }), "Right-click: the key and scale");
        assert_eq!(
            tooltip(Hover { part: Part::Block, index: 0 }),
            "[LMB] select  [Ctrl] more  [RMB] chord options  [Alt][RMB] preview  [Double-click] alternatives"
        );
        assert_eq!(tooltip(Hover::default()), "");
        assert_eq!(tooltip(Hover { part: Part::Alt, index: 0 }), "");
        // setLearning: on needs exactly one selected chord, else FL's message and learning stays off
        let msg = "You must have exactly one chord selected to enable MIDI learn.";
        assert_eq!(learning_gate(true, 0), (false, Some(msg)));
        assert_eq!(learning_gate(true, 2), (false, Some(msg)));
        assert_eq!(learning_gate(true, 1), (true, None));
        assert_eq!(learning_gate(false, 0), (false, None));
        assert_eq!(learning_gate(false, 3), (false, None));
    }

    #[test]
    fn chord_types_table() {
        // ChordStripView::chordTypes, in order
        let want: [(&str, &[i32]); 18] = [
            ("Major", &[0, 4, 7]),
            ("Minor", &[0, 3, 7]),
            ("Diminished", &[0, 3, 6]),
            ("Augmented", &[0, 4, 8]),
            ("Sus2", &[0, 2, 7]),
            ("Sus4", &[0, 5, 7]),
            ("7", &[0, 4, 7, 10]),
            ("Maj7", &[0, 4, 7, 11]),
            ("m7", &[0, 3, 7, 10]),
            ("m7b5", &[0, 3, 6, 10]),
            ("dim7", &[0, 3, 6, 9]),
            ("6", &[0, 4, 7, 9]),
            ("m6", &[0, 3, 7, 9]),
            ("add9", &[0, 4, 7, 14]),
            ("madd9", &[0, 3, 7, 14]),
            ("9", &[0, 4, 7, 10, 14]),
            ("m9", &[0, 3, 7, 10, 14]),
            ("Maj9", &[0, 4, 7, 11, 14]),
        ];
        assert_eq!(CHORD_TYPES.len(), 18);
        for (name, intervals) in want {
            assert_eq!(chord_type_intervals(name), Some(intervals), "{name}");
        }
        assert_eq!(chord_type_intervals("major"), None); // case-sensitive, as the C++ names are
        assert_eq!(chord_type_intervals(""), None);
    }
}
