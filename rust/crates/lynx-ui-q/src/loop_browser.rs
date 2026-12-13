//! Non-drawing logic of `src/ui/LoopBrowserPanel.inc` and `src/ui/LoopBrowserParts.inc` (with the pure
//! `core/LoopKeywords` helpers they call).
//!
//! Ported: the panel's fixed sizes, its height and scroll, the keyword grid's cells and boxes, the mouse
//! reducers (places / reset / favourites / categories / scale / tempo / types / drag / click / wheel), the
//! keyword layout (swap, place, save, load), the Scale / Loop Types words, tempo ranges and bounds, the
//! loop length / tempo / key texts and the Simple layout's row detail. Painting, popup menus, prefs and
//! the Browser's search service are the host's.

use std::collections::HashMap;

use lynx_platform::i18n::{tr, tr_args};

pub const PAD: i32 = 4;
pub const ROW_H: i32 = 20;
pub const CAT_H: i32 = 24;
pub const KEY_H: i32 = 15;
pub const KEY_PITCH: i32 = 17;
pub const COLUMNS: i32 = 4;
pub const HEADER_H: i32 = 18;

pub const CATEGORY_COUNT: usize = 3;

pub const AUDIO: u32 = 1;
pub const MIDI: u32 = 2;
pub const PATTERN: u32 = 4;
pub const ALL_TYPES: u32 = AUDIO | MIDI | PATTERN;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Point {
    pub x: i32,
    pub y: i32,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Rect {
    pub x: i32,
    pub y: i32,
    pub width: i32,
    pub height: i32,
}

impl Rect {
    pub fn new(x: i32, y: i32, width: i32, height: i32) -> Self {
        Self { x, y, width, height }
    }

    pub fn is_empty(&self) -> bool {
        self.width <= 0 || self.height <= 0
    }

    pub fn contains(&self, p: Point) -> bool {
        p.x >= self.x && p.y >= self.y && p.x < self.x + self.width && p.y < self.y + self.height
    }

    pub fn centre(&self) -> Point {
        Point { x: self.x + self.width / 2, y: self.y + self.height / 2 }
    }

    pub fn reduced(&self, dx: i32, dy: i32) -> Self {
        Self {
            x: self.x + dx,
            y: self.y + dy,
            width: (self.width - 2 * dx).max(0),
            height: (self.height - 2 * dy).max(0),
        }
    }

    pub fn remove_from_top(&mut self, amount: i32) -> Self {
        let h = amount.clamp(0, self.height);
        let r = Self { x: self.x, y: self.y, width: self.width, height: h };
        self.y += h;
        self.height -= h;
        r
    }

    pub fn remove_from_left(&mut self, amount: i32) -> Self {
        let w = amount.clamp(0, self.width);
        let r = Self { x: self.x, y: self.y, width: w, height: self.height };
        self.x += w;
        self.width -= w;
        r
    }

    pub fn remove_from_right(&mut self, amount: i32) -> Self {
        let w = amount.clamp(0, self.width);
        let r = Self { x: self.x + self.width - w, y: self.y, width: w, height: self.height };
        self.width -= w;
        r
    }

    pub fn with_x(&self, x: i32) -> Self {
        Self { x, ..*self }
    }

    pub fn with_width(&self, width: i32) -> Self {
        Self { width, ..*self }
    }

    pub fn with_trimmed_right(&self, amount: i32) -> Self {
        Self { width: (self.width - amount).max(0), ..*self }
    }

    pub fn with_size_keeping_centre(&self, width: i32, height: i32) -> Self {
        let c = self.centre();
        Self { x: c.x - width / 2, y: c.y - height / 2, width, height }
    }

    pub fn intersection(&self, other: &Self) -> Self {
        let x = self.x.max(other.x);
        let y = self.y.max(other.y);
        let right = (self.x + self.width).min(other.x + other.width);
        let bottom = (self.y + self.height).min(other.y + other.height);
        Self { x, y, width: (right - x).max(0), height: (bottom - y).max(0) }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Scale {
    Any,
    Minor,
    Major,
    Neither,
    Both,
}

pub fn scale_name(scale: Scale) -> String {
    match scale {
        Scale::Any => tr("Any"),
        Scale::Minor => tr("Minor"),
        Scale::Major => tr("Major"),
        Scale::Neither => tr("Neither"),
        Scale::Both => tr("Good for Both"),
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct TempoRange {
    pub label: &'static str,
    pub min: f64,
    pub max: f64,
}

/// LYNX's Tempo menu (a negative min: near the project tempo).
pub fn tempo_ranges() -> &'static [TempoRange] {
    &[
        TempoRange { label: "Any", min: 0.0, max: 0.0 },
        TempoRange { label: "Near the project tempo", min: -1.0, max: -1.0 },
        TempoRange { label: "Up to 90", min: 1.0, max: 90.0 },
        TempoRange { label: "90 - 110", min: 90.0, max: 110.0 },
        TempoRange { label: "110 - 130", min: 110.0, max: 130.0 },
        TempoRange { label: "130 - 150", min: 130.0, max: 150.0 },
        TempoRange { label: "150 and up", min: 150.0, max: 999.0 },
    ]
}

/// The [min, max] of tempo choice `index` for a project at `bpm` (0, 0 for Any).
pub fn tempo_bounds(index: i32, bpm: f64) -> (f64, f64) {
    let ranges = tempo_ranges();
    if index <= 0 || index as usize >= ranges.len() {
        return (0.0, 0.0);
    }
    let r = ranges[index as usize];
    if r.min < 0.0 {
        let bpm = if bpm > 0.0 { bpm } else { 120.0 };
        (bpm * 0.94, bpm * 1.06)
    } else {
        (r.min, r.max)
    }
}

/// Semitones between two roots (0..=6).
pub fn root_distance(a: i32, b: i32) -> i32 {
    let d = ((a - b) % 12 + 12) % 12;
    d.min(12 - d)
}

/// A loop's length in whole bars at its tempo (0: unknown or under half a bar).
pub fn loop_bars(seconds: f64, tempo: f64, beats_per_bar: i32) -> i32 {
    if !(seconds > 0.0) || !(tempo > 0.0) || beats_per_bar <= 0 {
        return 0;
    }
    let bars = seconds * tempo / 60.0 / beats_per_bar as f64;
    if bars < 0.5 {
        0
    } else {
        bars.round() as i32
    }
}

/// The Tempo column: "120", "128.5" or "" without a tempo.
pub fn tempo_text(tempo: f64) -> String {
    if !(tempo > 0.0) {
        return String::new();
    }
    if (tempo - tempo.round()).abs() < 0.005 {
        format!("{}", tempo.round() as i32)
    } else {
        format!("{tempo:.1}")
    }
}

/// The Key column: "C", "Am" or "" without a key.
pub fn key_text(key_root: i32, scale: Scale) -> String {
    if key_root < 0 {
        return String::new();
    }
    const NAMES: [&str; 12] = ["C", "C#", "D", "D#", "E", "F", "F#", "G", "G#", "A", "A#", "B"];
    let mut text = NAMES[key_root.rem_euclid(12) as usize].to_string();
    if scale == Scale::Minor {
        text.push('m');
    }
    text
}

/// The keyword-button layout the user changed: per category, the keyword ids in grid order.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Layout {
    pub order: [Vec<String>; CATEGORY_COUNT],
}

impl Layout {
    pub fn from_order(order: [Vec<String>; CATEGORY_COUNT]) -> Self {
        Self { order }
    }

    /// Swap the buttons at places `a` and `b` of category `c`.
    pub fn swap(&mut self, c: usize, a: usize, b: usize) -> bool {
        let o = &mut self.order[c];
        if a == b || a >= o.len() || b >= o.len() {
            return false;
        }
        o.swap(a, b);
        true
    }

    /// Put keyword `id` on place `at`: the keyword already shown there swaps, an unshown one takes it.
    pub fn place(&mut self, c: usize, at: usize, id: &str, known: impl Fn(&str) -> bool) -> bool {
        let o = &mut self.order[c];
        if !known(id) || at >= o.len() || o[at] == id {
            return false;
        }
        match o.iter().position(|k| k == id) {
            Some(pos) => o.swap(pos, at),
            None => o[at] = id.to_string(),
        }
        true
    }

    pub fn to_text(&self) -> String {
        const NAMES: [&str; CATEGORY_COUNT] = ["instrument", "genre", "descriptor"];
        let mut out = String::new();
        for (c, name) in NAMES.iter().enumerate() {
            out.push_str(name);
            out.push('=');
            out.push_str(&self.order[c].join(","));
            out.push('\n');
        }
        out
    }

    /// Reads `to_text`'s form, starting from `base`; unknown ids are dropped and the grid keeps its size.
    pub fn from_text(text: &str, base: &Layout, known: impl Fn(&str) -> bool) -> Layout {
        let mut layout = base.clone();
        const NAMES: [&str; CATEGORY_COUNT] = ["instrument", "genre", "descriptor"];
        for line in text.lines() {
            let Some((name, rest)) = line.split_once('=') else { continue };
            let Some(c) = NAMES.iter().position(|n| *n == name) else { continue };
            let mut ids: Vec<String> = Vec::new();
            for id in rest.split(',') {
                if known(id) && !ids.iter().any(|k| k == id) {
                    ids.push(id.to_string());
                }
            }
            let wanted = &base.order[c];
            for d in wanted {
                if ids.len() < wanted.len() && !ids.iter().any(|k| k == d) {
                    ids.push(d.clone());
                }
            }
            ids.truncate(wanted.len());
            layout.order[c] = ids;
        }
        layout
    }
}

/// One keyword button of the grid.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct GridCell {
    pub id: String,
    pub text: String,
    pub category: usize,
    /// its place in the category's layout
    pub place: usize,
    pub area: Rect,
}

/// The buttons of the picked categories, in layout order.
pub fn grid_cells(
    category_mask: u32,
    layout: &Layout,
    lookup: impl Fn(&str) -> Option<(String, String)>,
) -> Vec<GridCell> {
    let mut out = Vec::new();
    for c in 0..CATEGORY_COUNT {
        if category_mask >> c & 1 == 0 {
            continue;
        }
        for (place, id) in layout.order[c].iter().enumerate() {
            if let Some((id, text)) = lookup(id) {
                out.push(GridCell { id, text, category: c, place, area: Rect::default() });
            }
        }
    }
    out
}

/// The grid's number of rows.
pub fn grid_rows(cells: usize) -> i32 {
    ((cells as i32) + COLUMNS - 1) / COLUMNS
}

#[derive(Clone, Copy, Debug, Default)]
pub struct PanelState {
    pub shown_rows: i32,
    pub scroll: i32,
    pub drag_from: i32,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Height {
    pub height: i32,
    pub shown_rows: i32,
    pub scroll: i32,
}

/// The panel's height at most `max_height`, and how many grid rows fit (the rest scroll).
pub fn height_for(rows: i32, max_height: i32, scroll: i32) -> Height {
    let fixed = PAD + ROW_H + 3 + CAT_H + 4 + 4 + ROW_H + 3 + HEADER_H;
    let fit = ((max_height - fixed) / KEY_PITCH).max(2);
    let shown_rows = rows.min(fit);
    let scroll = scroll.clamp(0, (rows - shown_rows).max(0));
    Height { height: fixed + shown_rows * KEY_PITCH, shown_rows, scroll }
}

/// The panel's boxes, in the panel's coordinates.
#[derive(Clone, Debug, Default)]
pub struct LayoutRects {
    pub places_box: Rect,
    pub reset_box: Rect,
    pub fav_box: Rect,
    pub cat_boxes: [Rect; CATEGORY_COUNT],
    pub grid_area: Rect,
    pub scale_box: Rect,
    pub tempo_box: Rect,
    pub header_box: Rect,
    pub types_box: Rect,
}

/// Places every box and every visible cell's button.
pub fn layout(bounds: Rect, cells: &mut [GridCell], state: &mut PanelState) -> LayoutRects {
    let mut area = bounds.reduced(PAD, 0);
    area.remove_from_top(PAD);
    let places_box = area.remove_from_top(ROW_H);
    area.remove_from_top(3);
    let mut row = area.remove_from_top(CAT_H);
    let reset_box = row.remove_from_left(CAT_H + 4);
    let fav_box = row.remove_from_right(CAT_H + 4);
    row = row.reduced(3, 0);
    let mut cat_boxes = [Rect::default(); CATEGORY_COUNT];
    let w = row.width / CATEGORY_COUNT as i32;
    for c in 0..CATEGORY_COUNT {
        let part = if c + 1 == CATEGORY_COUNT { row } else { row.remove_from_left(w) };
        cat_boxes[c] = part
            .reduced(if c == 0 { 0 } else { 2 }, 0)
            .with_trimmed_right(if c + 1 == CATEGORY_COUNT { 0 } else { 1 });
    }
    area.remove_from_top(4);
    let rows = grid_rows(cells.len());
    if state.shown_rows <= 0 {
        state.shown_rows = rows;
    }
    state.scroll = state.scroll.clamp(0, (rows - state.shown_rows).max(0));
    let grid_area = area.remove_from_top(state.shown_rows * KEY_PITCH);
    let col_w = grid_area.width as f64 / COLUMNS as f64;
    for (i, cell) in cells.iter_mut().enumerate() {
        let row = i as i32 / COLUMNS - state.scroll;
        let col = i as i32 % COLUMNS;
        if row < 0 || row >= state.shown_rows {
            continue;
        }
        let x0 = grid_area.x + (col_w * col as f64).round() as i32;
        let x1 = grid_area.x + (col_w * (col + 1) as f64).round() as i32;
        cell.area = Rect::new(x0 + 1, grid_area.y + row * KEY_PITCH + 1, x1 - x0 - 3, KEY_H);
    }
    area.remove_from_top(4);
    let mut row = area.remove_from_top(ROW_H);
    let scale_box = row.remove_from_left(row.width / 2 - 3);
    row.remove_from_left(6);
    let tempo_box = row;
    area.remove_from_top(3);
    let header_box = area.remove_from_top(HEADER_H).with_x(0).with_width(bounds.width);
    let types_box = header_box.with_width(24);
    LayoutRects {
        places_box,
        reset_box,
        fav_box,
        cat_boxes,
        grid_area,
        scale_box,
        tempo_box,
        header_box,
        types_box,
    }
}

/// The button under a point.
pub fn cell_at(cells: &[GridCell], p: Point) -> Option<usize> {
    cells.iter().position(|c| c.area.contains(p))
}

/// The category mask after a click on category `c` (Shift adds / removes categories).
pub fn category_mask(current: u32, c: usize, shift: bool) -> u32 {
    let bit = 1u32 << c;
    let mask = if shift { current ^ bit } else { bit };
    if mask == 0 { bit } else { mask }
}

/// The Loop Types after a click on `bit` (one type stays on).
pub fn types_toggle(types: u32, bit: u32) -> u32 {
    let next = types ^ bit;
    if next == 0 { bit } else { next }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum MouseDownAction {
    ShowPlaces,
    ResetKeywords,
    ToggleFavourites,
    SetCategories(u32),
    ShowScale,
    ShowTempo,
    ShowTypes,
    StartDrag(usize),
    KeywordMenu(usize),
    None,
}

/// The panel's `mouseDown`: what the host must do.
pub fn mouse_down(
    rects: &LayoutRects,
    cells: &[GridCell],
    p: Point,
    shift: bool,
    popup: bool,
    categories: u32,
    state: &mut PanelState,
) -> MouseDownAction {
    state.drag_from = -1;
    if rects.places_box.contains(p) {
        return MouseDownAction::ShowPlaces;
    }
    if rects.reset_box.contains(p) {
        return MouseDownAction::ResetKeywords;
    }
    if rects.fav_box.contains(p) {
        return MouseDownAction::ToggleFavourites;
    }
    for c in 0..CATEGORY_COUNT {
        if rects.cat_boxes[c].contains(p) {
            return MouseDownAction::SetCategories(category_mask(categories, c, shift));
        }
    }
    if rects.scale_box.contains(p) {
        return MouseDownAction::ShowScale;
    }
    if rects.tempo_box.contains(p) {
        return MouseDownAction::ShowTempo;
    }
    if rects.types_box.contains(p) {
        return MouseDownAction::ShowTypes;
    }
    if let Some(i) = cell_at(cells, p) {
        if popup {
            return MouseDownAction::KeywordMenu(i);
        }
        state.drag_from = i as i32;
        return MouseDownAction::StartDrag(i);
    }
    MouseDownAction::None
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum MouseUpAction {
    /// A drag onto another button of the same category: the host swaps the two places.
    Swap { category: usize, from: usize, to: usize },
    /// The picked keywords, after a click.
    SetKeywords(Vec<String>),
    None,
}

/// The panel's `mouseUp`: what the host must do.
pub fn mouse_up(
    cells: &[GridCell],
    p: Point,
    drag_distance: i32,
    state: &mut PanelState,
    keywords: &[String],
    counts: &HashMap<String, i32>,
    loops_ready: bool,
) -> MouseUpAction {
    let from = std::mem::replace(&mut state.drag_from, -1);
    if from < 0 {
        return MouseUpAction::None;
    }
    let from = from as usize;
    let Some(a) = cells.get(from) else { return MouseUpAction::None };
    let to = cell_at(cells, p);
    if let Some(to) = to {
        if to != from && drag_distance > 4 {
            let b = &cells[to];
            if a.category == b.category && a.place != b.place {
                return MouseUpAction::Swap { category: a.category, from: a.place, to: b.place };
            }
            return MouseUpAction::None;
        }
    }
    if to == Some(from) {
        let mut keywords = keywords.to_vec();
        if let Some(i) = keywords.iter().position(|k| *k == a.id) {
            keywords.remove(i);
        } else {
            let dimmed = loops_ready && counts.get(&a.id).is_some_and(|&n| n == 0);
            if dimmed {
                return MouseUpAction::None;
            }
            keywords.push(a.id.clone());
        }
        return MouseUpAction::SetKeywords(keywords);
    }
    MouseUpAction::None
}

/// The grid's scroll after a wheel step over it (None: nothing changed).
pub fn wheel(
    grid_area: Rect,
    p: Point,
    delta_y: f32,
    rows: i32,
    state: &mut PanelState,
) -> Option<i32> {
    if !grid_area.contains(p) || rows <= state.shown_rows {
        return None;
    }
    let before = state.scroll;
    state.scroll = (state.scroll + if delta_y < 0.0 { 1 } else { -1 }).clamp(0, rows - state.shown_rows);
    (state.scroll != before).then_some(state.scroll)
}

/// What the Simple layout's row detail needs of a loop.
#[derive(Clone, Debug, PartialEq)]
pub struct LoopInfoView {
    pub path: String,
    pub tempo: f64,
    pub keywords: Vec<String>,
    pub key_root: i32,
    pub scale: Scale,
}

impl Default for LoopInfoView {
    fn default() -> Self {
        Self { path: String::new(), tempo: 0.0, keywords: Vec::new(), key_root: -1, scale: Scale::Any }
    }
}

impl Default for Scale {
    fn default() -> Self {
        Scale::Any
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum KeywordCategory {
    Instrument,
    Genre,
    Descriptor,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct KeywordView {
    pub id: String,
    pub label: String,
    pub category: KeywordCategory,
}

/// "4 bars · Synth · Moody, Bright · 149bpm · B" for a Simple layout row; `pending`: its length is
/// still being read (the row shows a placeholder until then).
pub fn simple_loop_detail(
    info: &LoopInfoView,
    seconds: Option<f64>,
    factory: bool,
    lookup: impl Fn(&str) -> Option<KeywordView>,
) -> (String, bool) {
    let mut parts: Vec<String> = Vec::new();
    let mut moods: Vec<String> = Vec::new();
    let mut instrument = String::new();
    let mut length_pending = false;
    if info.tempo > 0.0 && !factory {
        match seconds {
            None => length_pending = true,
            Some(secs) => {
                let bars = loop_bars(secs, info.tempo, 4);
                if bars > 0 {
                    parts.push(if bars == 1 { tr("1 bar") } else { tr_args("{0} bars", &[&bars.to_string()]) });
                }
            }
        }
    }
    for id in &info.keywords {
        if let Some(k) = lookup(id) {
            if k.category == KeywordCategory::Instrument && instrument.is_empty() && !k.id.starts_with("all ") {
                instrument = tr(&k.label);
            } else if k.category == KeywordCategory::Descriptor && moods.len() < 2 {
                moods.push(tr(&k.label));
            }
        }
    }
    if !instrument.is_empty() {
        parts.push(instrument);
    }
    if !moods.is_empty() {
        parts.push(moods.join(", "));
    }
    let tempo = tempo_text(info.tempo);
    let key = key_text(info.key_root, info.scale);
    if !tempo.is_empty() {
        parts.push(format!("{tempo}bpm"));
    }
    if !key.is_empty() {
        parts.push(key);
    }
    if parts.is_empty() {
        (" ".to_string(), length_pending)
    } else {
        (parts.join(" \u{b7} "), length_pending)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn lookup(id: &str) -> Option<(String, String)> {
        Some((id.to_string(), id.to_uppercase()))
    }

    fn layout_with(order: [&[&str]; 3]) -> Layout {
        Layout::from_order([
            order[0].iter().map(|s| s.to_string()).collect(),
            order[1].iter().map(|s| s.to_string()).collect(),
            order[2].iter().map(|s| s.to_string()).collect(),
        ])
    }

    #[test]
    fn rect_basics() {
        let mut r = Rect::new(0, 0, 100, 50);
        assert_eq!(r.remove_from_top(10), Rect::new(0, 0, 100, 10));
        assert_eq!(r, Rect::new(0, 10, 100, 40));
        assert_eq!(r.remove_from_left(30), Rect::new(0, 10, 30, 40));
        assert_eq!(r, Rect::new(30, 10, 70, 40));
        assert_eq!(r.remove_from_right(20), Rect::new(80, 10, 20, 40));
        assert_eq!(r, Rect::new(30, 10, 50, 40));
        assert_eq!(r.reduced(5, 5), Rect::new(35, 15, 40, 30));
        assert!(Rect::new(0, 0, 10, 10).contains(Point { x: 9, y: 9 }));
        assert!(!Rect::new(0, 0, 10, 10).contains(Point { x: 10, y: 9 }));
        assert_eq!(Rect::new(0, 0, 10, 10).with_size_keeping_centre(4, 2), Rect::new(3, 4, 4, 2));
    }

    #[test]
    fn height_and_scroll() {
        // 10 rows at 20 px pitch: rows 10, fixed 4+20+3+24+4+4+20+3+18 = 100
        assert_eq!(height_for(10, 1000, 0), Height { height: 100 + 10 * 17, shown_rows: 10, scroll: 0 });
        let h = height_for(10, 100 + 4 * 17, 99);
        assert_eq!(h.shown_rows, 4);
        assert_eq!(h.scroll, 6);
        assert_eq!(h.height, 100 + 4 * 17);
        assert_eq!(height_for(0, 0, 3), Height { height: 100, shown_rows: 0, scroll: 0 });
    }

    #[test]
    fn grid_cells_follow_the_mask_and_layout() {
        let layout = layout_with([&["piano", "kick"], &["jazz"], &["dark"]]);
        let cells = grid_cells(0b001, &layout, lookup);
        assert_eq!(cells.len(), 2);
        assert_eq!(cells[1], GridCell {
            id: "kick".into(),
            text: "KICK".into(),
            category: 0,
            place: 1,
            area: Rect::default()
        });
        assert_eq!(grid_cells(0b111, &layout, lookup).len(), 4);
        assert_eq!(grid_rows(0), 0);
        assert_eq!(grid_rows(4), 1);
        assert_eq!(grid_rows(5), 2);
    }

    #[test]
    fn boxes_and_cells_are_placed() {
        let kw_layout = layout_with([&["a", "b", "c", "d", "e"], &[], &[]]);
        let mut cells = grid_cells(1, &kw_layout, lookup);
        let mut state = PanelState::default();
        let rects = layout(Rect::new(0, 0, 200, 400), &mut cells, &mut state);
        assert_eq!(state.shown_rows, 2);
        assert_eq!(rects.places_box, Rect::new(4, 4, 192, 20));
        assert_eq!(rects.reset_box, Rect::new(4, 27, 28, 24));
        assert_eq!(rects.fav_box, Rect::new(168, 27, 28, 24));
        assert_eq!(rects.cat_boxes[0], Rect::new(35, 27, 42, 24));
        assert_eq!(rects.header_box, Rect::new(0, 27 + 24 + 4 + 2 * 17 + 4 + 20 + 3, 200, 18));
        assert_eq!(rects.types_box, Rect::new(0, rects.header_box.y, 24, 18));
        // 4 columns over 192 px: 48 px each
        assert_eq!(cells[0].area, Rect::new(5, rects.grid_area.y + 1, 45, 15));
        assert_eq!(cells[4].area, Rect::new(5, rects.grid_area.y + 17 + 1, 45, 15));
        assert_eq!(cell_at(&cells, cells[4].area.centre()), Some(4));
        assert_eq!(cell_at(&cells, Point { x: 0, y: 0 }), None);
    }

    #[test]
    fn layout_scrolls_its_cells() {
        let kw_layout = layout_with([&["a", "b", "c", "d", "e", "f", "g", "h", "i"], &[], &[]]);
        let mut cells = grid_cells(1, &kw_layout, lookup);
        let mut state = PanelState { shown_rows: 2, scroll: 1, drag_from: -1 };
        layout(Rect::new(0, 0, 200, 400), &mut cells, &mut state);
        assert!(cells[0].area.is_empty()); // row 0 is scrolled out
        assert!(!cells[4].area.is_empty()); // row 1
        assert!(!cells[8].area.is_empty()); // row 2 -> shown row 1
    }

    #[test]
    fn mouse_down_targets() {
        let kw_layout = layout_with([&["a"], &[], &[]]);
        let mut cells = grid_cells(1, &kw_layout, lookup);
        let mut state = PanelState::default();
        let rects = layout(Rect::new(0, 0, 200, 400), &mut cells, &mut state);
        let mut state = PanelState::default();
        assert_eq!(
            mouse_down(&rects, &cells, rects.places_box.centre(), false, false, 1, &mut state),
            MouseDownAction::ShowPlaces
        );
        assert_eq!(
            mouse_down(&rects, &cells, rects.reset_box.centre(), false, false, 1, &mut state),
            MouseDownAction::ResetKeywords
        );
        assert_eq!(category_mask(0b001, 1, false), 0b010);
        assert_eq!(category_mask(0b001, 0, false), 0b001);
        assert_eq!(category_mask(0b011, 1, true), 0b001);
        assert_eq!(category_mask(0b001, 0, true), 0b001);
        assert_eq!(
            mouse_down(&rects, &cells, cells[0].area.centre(), false, false, 1, &mut state),
            MouseDownAction::StartDrag(0)
        );
        assert_eq!(state.drag_from, 0);
        assert_eq!(
            mouse_down(&rects, &cells, cells[0].area.centre(), false, true, 1, &mut state),
            MouseDownAction::KeywordMenu(0)
        );
    }

    #[test]
    fn mouse_up_clicks_and_drags() {
        let kw_layout = layout_with([&["a", "b"], &[], &[]]);
        let mut cells = grid_cells(1, &kw_layout, lookup);
        let mut rects_state = PanelState::default();
        layout(Rect::new(0, 0, 200, 400), &mut cells, &mut rects_state);
        let counts: HashMap<String, i32> = [("b".to_string(), 0)].into();
        let mut state = PanelState { drag_from: 0, ..Default::default() };
        assert_eq!(
            mouse_up(&cells, cells[0].area.centre(), 0, &mut state, &[], &counts, true),
            MouseUpAction::SetKeywords(vec!["a".into()])
        );
        assert_eq!(state.drag_from, -1);
        let mut state = PanelState { drag_from: 0, ..Default::default() };
        assert_eq!(
            mouse_up(&cells, cells[1].area.centre(), 10, &mut state, &[], &counts, true),
            MouseUpAction::Swap { category: 0, from: 0, to: 1 }
        );
        // a dimmed keyword cannot be picked
        let mut state = PanelState { drag_from: 1, ..Default::default() };
        assert_eq!(mouse_up(&cells, cells[1].area.centre(), 0, &mut state, &[], &counts, true), MouseUpAction::None);
        // unpicking works
        let mut state = PanelState { drag_from: 0, ..Default::default() };
        assert_eq!(
            mouse_up(&cells, cells[0].area.centre(), 0, &mut state, &["a".into(), "x".into()], &counts, true),
            MouseUpAction::SetKeywords(vec!["x".into()])
        );
    }

    #[test]
    fn wheel_scrolls_only_the_grid() {
        let area = Rect::new(0, 0, 100, 50);
        let mut state = PanelState { shown_rows: 2, scroll: 0, drag_from: -1 };
        assert_eq!(wheel(area, Point { x: 5, y: 5 }, -1.0, 5, &mut state), Some(1));
        assert_eq!(wheel(area, Point { x: 5, y: 5 }, 1.0, 5, &mut state), Some(0));
        assert_eq!(wheel(area, Point { x: 5, y: 5 }, 1.0, 5, &mut state), None);
        assert_eq!(wheel(area, Point { x: 500, y: 5 }, -1.0, 5, &mut state), None);
        assert_eq!(wheel(area, Point { x: 5, y: 5 }, -1.0, 2, &mut state), None);
    }

    #[test]
    fn types_and_scale_words() {
        assert_eq!(types_toggle(ALL_TYPES, MIDI), ALL_TYPES ^ MIDI);
        assert_eq!(types_toggle(MIDI, MIDI), MIDI);
        assert_eq!(scale_name(Scale::Both), tr("Good for Both"));
        assert_eq!(scale_name(Scale::Any), tr("Any"));
    }

    #[test]
    fn tempo_and_key_helpers() {
        assert_eq!(tempo_bounds(0, 120.0), (0.0, 0.0));
        let (lo, hi) = tempo_bounds(1, 125.0);
        assert!((lo - 117.5).abs() < 1e-9 && (hi - 132.5).abs() < 1e-9);
        assert_eq!(tempo_bounds(3, 120.0), (90.0, 110.0));
        assert_eq!(root_distance(11, 1), 2);
        assert_eq!(root_distance(0, 6), 6);
        assert_eq!(loop_bars(2.0, 120.0, 4), 1);
        assert_eq!(loop_bars(8.0, 120.0, 4), 4);
        assert_eq!(loop_bars(0.1, 120.0, 4), 0);
        assert_eq!(tempo_text(120.0), "120");
        assert_eq!(tempo_text(128.5), "128.5");
        assert_eq!(tempo_text(0.0), "");
        assert_eq!(key_text(9, Scale::Minor), "Am");
        assert_eq!(key_text(1, Scale::Major), "C#");
        assert_eq!(key_text(-1, Scale::Any), "");
    }

    #[test]
    fn layout_swap_place_and_text() {
        let mut l = layout_with([&["piano", "kick"], &["jazz", "rock"], &[]]);
        let known = |id: &str| ["piano", "kick", "jazz", "rock"].contains(&id);
        assert!(l.swap(0, 0, 1));
        assert_eq!(l.order[0][0], "kick");
        assert!(!l.swap(0, 0, 9));
        assert!(l.place(1, 0, "rock", known));
        assert_eq!(l.order[1], ["rock", "jazz"]);
        assert!(l.place(1, 0, "piano", known));
        assert_eq!(l.order[1], ["piano", "jazz"]);
        assert!(!l.place(1, 0, "nonsense", known));
        let back = Layout::from_text(&l.to_text(), &l, known);
        assert_eq!(back, l);
        let base = layout_with([&["piano", "kick"], &["jazz"], &[]]);
        let parsed = Layout::from_text("instrument=nonsense,piano\n", &base, known);
        assert_eq!(parsed.order[0], ["piano", "kick"]);
        assert_eq!(Layout::from_text("", &base, known), base);
    }

    #[test]
    fn simple_row_detail() {
        let lookup = |id: &str| {
            let (label, category) = match id {
                "synth" => ("Synth", KeywordCategory::Instrument),
                "all synths" => ("All Synths", KeywordCategory::Instrument),
                "moody" => ("Moody", KeywordCategory::Descriptor),
                "bright" => ("Bright", KeywordCategory::Descriptor),
                "warm" => ("Warm", KeywordCategory::Descriptor),
                _ => ("Jazz", KeywordCategory::Genre),
            };
            Some(KeywordView { id: id.to_string(), label: label.to_string(), category })
        };
        let info = LoopInfoView {
            path: "/s/a.wav".into(),
            tempo: 120.0,
            keywords: vec!["all synths".into(), "synth".into(), "moody".into(), "bright".into(), "warm".into()],
            key_root: 9,
            scale: Scale::Minor,
        };
        assert_eq!(simple_loop_detail(&info, None, false, lookup), ("Synth \u{b7} Moody, Bright \u{b7} 120bpm \u{b7} Am".into(), true));
        assert_eq!(simple_loop_detail(&info, Some(2.0), false, lookup).0, "1 bar \u{b7} Synth \u{b7} Moody, Bright \u{b7} 120bpm \u{b7} Am");
        assert_eq!(simple_loop_detail(&info, Some(8.0), false, lookup).0, "4 bars \u{b7} Synth \u{b7} Moody, Bright \u{b7} 120bpm \u{b7} Am");
        // a factory loop's length is not read
        assert_eq!(simple_loop_detail(&info, None, true, lookup).1, false);
        let empty = LoopInfoView::default();
        assert_eq!(simple_loop_detail(&empty, None, false, lookup), (" ".into(), false));
    }
}
