//! Non-drawing logic of `src/ui/LoopBrowserPanel.inc` and `src/ui/LoopBrowserParts.inc` (with the pure
//! `core/LoopKeywords` helpers they call).
//!
//! Ported: the panel's fixed sizes, its height and scroll, the keyword grid's cells and boxes, the mouse
//! reducers (places / reset / favourites / categories / scale / tempo / types / drag / click / wheel), the
//! keyword layout (swap, place, save, load), the Scale / Loop Types words, tempo ranges and bounds, the
//! loop length / tempo / key texts and the Simple layout's row detail. Painting, popup menus, prefs and
//! the Browser's search service are the host's.

use std::collections::{BTreeMap, HashMap};

use lynx_platform::i18n::{tr, tr_args};
use lynx_ui_e::loop_keywords::{
    Category as LoopKeywordCategory, Filter as LoopFilter, LoopInfo as LoopKeywordInfo, Scale as LoopScale,
    keyword_counts, matches as loop_matches,
};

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

/// The centre of a keyword's visible button (`-1, -1` when it has none).
pub fn cell_centre(cells: &[GridCell], id: &str) -> Point {
    for c in cells {
        if c.id == id && !c.area.is_empty() {
            return c.area.centre();
        }
    }
    Point { x: -1, y: -1 }
}

/// A keyword's centre in the window (the panel's position added), for `--loopshot`.
pub fn keyword_centre(cells: &[GridCell], id: &str, panel: Point) -> Point {
    let c = cell_centre(cells, id);
    Point { x: c.x + panel.x, y: c.y + panel.y }
}

/// The number of loop rows `--snapshot` shows.
pub fn num_loops_shown(loops_shown: bool, rows: usize) -> usize {
    if loops_shown { rows } else { 0 }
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

/// What a loop analysis found (the fields `applyLoopFilter` reads of `loopanalysis::Result`).
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct LoopAnalysis {
    /// a loop of whole beats (4 or more, within 4 % of a beat)
    pub whole_beats: bool,
    pub bpm: f64,
    /// root 0 = C … 11 = B, and whether it is minor
    pub key: Option<(i32, bool)>,
}

impl LoopAnalysis {
    pub fn is_loop(&self) -> bool {
        self.whole_beats && self.bpm > 0.0
    }
}

/// One entry of a Loop Browser popup menu: the host shows it and runs its action.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MenuAction {
    ShowAllPlaces,
    Place(usize),
    SetScale(Scale),
    ToggleNearKey,
    TempoChoice(usize),
    TypesAll,
    ToggleTypes(u32),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum MenuEntry {
    Item { label: String, enabled: bool, ticked: bool, action: MenuAction },
    Separator,
    Header(String),
}

/// The Places menu: Show All, then each place, the current one ticked.
pub fn places_menu(place_names: &[String], current: i32) -> Vec<MenuEntry> {
    let mut out = vec![MenuEntry::Item {
        label: tr("Show All"),
        enabled: true,
        ticked: current < 0,
        action: MenuAction::ShowAllPlaces,
    }];
    out.push(MenuEntry::Separator);
    for (p, name) in place_names.iter().enumerate() {
        out.push(MenuEntry::Item {
            label: name.clone(),
            enabled: true,
            ticked: current == p as i32,
            action: MenuAction::Place(p),
        });
    }
    out
}

/// The name of the picked place, or "Show All".
pub fn loop_place_name(place_names: &[String], index: i32) -> String {
    if index >= 0 && (index as usize) < place_names.len() {
        place_names[index as usize].clone()
    } else {
        tr("Show All")
    }
}

/// The Scale menu: Any / Minor / Major / Neither / Good for Both, then the near-key filter
/// (enabled only when the project has a key).
pub fn scale_menu(current: Scale, project_key: Option<i32>, near_key: bool) -> Vec<MenuEntry> {
    const ITEMS: [(Scale, &str); 5] = [
        (Scale::Any, "Any"),
        (Scale::Minor, "Minor"),
        (Scale::Major, "Major"),
        (Scale::Neither, "Neither"),
        (Scale::Both, "Good for Both"),
    ];
    let mut out: Vec<MenuEntry> = ITEMS
        .iter()
        .map(|(s, name)| MenuEntry::Item {
            label: tr(name),
            enabled: true,
            ticked: current == *s,
            action: MenuAction::SetScale(*s),
        })
        .collect();
    out.push(MenuEntry::Separator);
    out.push(MenuEntry::Item {
        label: tr("Only keys close to the project key (within two semitones)"),
        enabled: project_key.is_some(),
        ticked: near_key,
        action: MenuAction::ToggleNearKey,
    });
    out
}

/// The Tempo menu: each range, the project tempo on the "near the project" one, a separator after the second.
pub fn tempo_menu(current: i32, song_bpm: f64) -> Vec<MenuEntry> {
    let mut out = Vec::new();
    for (i, range) in tempo_ranges().iter().enumerate() {
        let mut name = tr(range.label);
        if range.min < 0.0 {
            name.push_str(&format!(" ({} BPM)", song_bpm.round() as i64));
        }
        out.push(MenuEntry::Item {
            label: name,
            enabled: true,
            ticked: current == i as i32,
            action: MenuAction::TempoChoice(i),
        });
        if i == 1 {
            out.push(MenuEntry::Separator);
        }
    }
    out
}

/// The Loop Types menu: All Loops, then Audio / MIDI / Pattern (each ticked when it is on).
pub fn types_menu(types: u32) -> Vec<MenuEntry> {
    let mut out = vec![
        MenuEntry::Header(tr("Loop Types")),
        MenuEntry::Item {
            label: tr("All Loops"),
            enabled: true,
            ticked: types == ALL_TYPES,
            action: MenuAction::TypesAll,
        },
    ];
    for (bit, name) in [(AUDIO, "Audio Loops"), (MIDI, "MIDI Loops"), (PATTERN, "Pattern Loops")] {
        out.push(MenuEntry::Item {
            label: tr(name),
            enabled: true,
            ticked: types & bit != 0,
            action: MenuAction::ToggleTypes(bit),
        });
    }
    out
}

/// The category mask a click sets (at least one category stays shown).
pub fn loop_categories(mask: u32) -> u32 {
    mask.clamp(1, (1 << CATEGORY_COUNT) - 1)
}

/// The Tempo menu choice, clamped to the ranges.
pub fn tempo_choice(choice: i32, count: usize) -> i32 {
    choice.clamp(0, (count as i32 - 1).max(0))
}

/// LYNX's own beats and sounds are listed under Show All, in the Simple layout only.
pub fn factory_loops_shown(place_index: i32, simple_layout: bool) -> bool {
    place_index < 0 && simple_layout
}

/// Each listed file that is a loop, described with the words below the place it is in: the user's
/// own folder names above it don't count. `is_loop` and `describe` are the `LoopKeywords` calls.
pub fn describe_loops<T>(
    paths: &[String],
    root_paths: &[String],
    is_loop: impl Fn(&str) -> bool,
    describe: impl Fn(&str, &str) -> T,
) -> Vec<T> {
    let mut out = Vec::with_capacity(paths.len());
    for path in paths {
        let name = path.rsplit(['/', '\\']).next().unwrap_or(path.as_str());
        if !is_loop(name) {
            continue;
        }
        let mut below = path.as_str();
        for root in root_paths {
            if path.len() > root.len() && path.starts_with(root.as_str()) {
                below = path.get(root.len() + 1..).unwrap_or("");
                break;
            }
        }
        out.push(describe(path, below));
    }
    out
}

/// The Loop Browser's places (`BrowserComponent::loopPlaces`): the root folders this Browser shows
/// whose kind the SOUNDS tab lists, plus FL's Scores (`fl_midi`), in `all_roots` order.
///
/// `K` is the host's `RootKind`; `shows_root` is `browserplaces::tabShowsRoot (sounds, kind)`.
pub fn loop_places<K: Copy + PartialEq>(
    all_roots: &[String],
    all_root_kinds: &[K],
    is_present: impl Fn(&str) -> bool,
    shows_root: impl Fn(K) -> bool,
    fl_midi: K,
) -> Vec<String> {
    let mut out = Vec::new();
    for (root, &kind) in all_roots.iter().zip(all_root_kinds) {
        if is_present(root) && (shows_root(kind) || kind == fl_midi) {
            out.push(root.clone());
        }
    }
    out
}

/// One results row whose detail `loopLengthsArrived` updates in place.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DetailRow {
    /// The row's file (None: not a file row, such as LYNX's own content).
    pub path: Option<String>,
    pub detail: String,
}

/// The row update of `BrowserComponent::loopLengthsArrived` (the host checks that the Loop Browser
/// is shown in the Simple layout): a file row whose loop has a tempo gets its detail again once its
/// length is read. Rows still waiting for a length, unchanged rows and unknown files stay as they
/// are. Returns how many rows changed.
pub fn loop_lengths_arrived(
    rows: &mut [DetailRow],
    infos: &[LoopInfoView],
    is_factory: impl Fn(&str) -> bool,
    seconds_of: impl Fn(&str) -> Option<f64>,
    lookup: impl Fn(&str) -> Option<KeywordView>,
) -> usize {
    // the loops with a tempo, by path (a duplicated path keeps its first)
    let mut by_path: HashMap<&str, &LoopInfoView> = HashMap::new();
    for info in infos {
        if info.tempo > 0.0 {
            by_path.entry(info.path.as_str()).or_insert(info);
        }
    }
    let mut changed = 0;
    for row in rows {
        let Some(path) = row.path.as_deref() else { continue };
        let Some(info) = by_path.get(path) else { continue };
        let (detail, pending) = simple_loop_detail(info, seconds_of(path), is_factory(path), &lookup);
        if pending || detail == row.detail {
            continue;
        }
        row.detail = detail;
        changed += 1;
    }
    changed
}

/// A loop row's detail outside the Simple layout: the tempo and the key ("", " ", or "98 · Am").
pub fn loop_row_detail(tempo: &str, key: &str, has_file: bool) -> Option<String> {
    if tempo.is_empty() && key.is_empty() {
        return has_file.then(|| " ".to_string());
    }
    let mut text = tempo.to_string();
    if !tempo.is_empty() && !key.is_empty() {
        text.push_str("  \u{b7}  ");
    }
    text.push_str(key);
    Some(text)
}

/// Fills the tempo and key the name gave none of from the analysis results.
pub fn apply_analysis(infos: &mut [LoopInfoView], known: impl Fn(&str) -> Option<LoopAnalysis>) {
    for info in infos {
        if info.tempo > 0.0 && info.key_root >= 0 {
            continue;
        }
        let Some(r) = known(&info.path) else { continue };
        if !(info.tempo > 0.0) && r.is_loop() {
            info.tempo = r.bpm;
        }
        if info.key_root < 0 {
            if let Some((root, minor)) = r.key {
                info.key_root = root;
                info.scale = if minor { Scale::Minor } else { Scale::Major };
            }
        }
    }
}

/// What the analysis request decision reads of a loop.
pub trait AnalysisCandidate {
    fn path(&self) -> &str;
    fn tempo(&self) -> f64;
    fn key_root(&self) -> i32;
}

impl AnalysisCandidate for LoopInfoView {
    fn path(&self) -> &str {
        &self.path
    }
    fn tempo(&self) -> f64 {
        self.tempo
    }
    fn key_root(&self) -> i32 {
        self.key_root
    }
}

impl AnalysisCandidate for LoopKeywordInfo {
    fn path(&self) -> &str {
        &self.path
    }
    fn tempo(&self) -> f64 {
        self.tempo
    }
    fn key_root(&self) -> i32 {
        self.key_root
    }
}

/// The paths whose tempo or key is unknown and that need analysing (factory loops not, at most `limit`).
pub fn unknown_loops<T: AnalysisCandidate>(
    infos: &[T],
    is_factory: impl Fn(&str) -> bool,
    limit: usize,
) -> Vec<String> {
    let mut out = Vec::new();
    for info in infos {
        if (!(info.tempo() > 0.0) || info.key_root() < 0) && !is_factory(info.path()) && out.len() < limit {
            out.push(info.path().to_string());
        }
    }
    out
}

/// Appends LYNX's own beats and sounds to the answer when the view lists them (`factoryLoopsShown`):
/// the factory source is only asked then.
pub fn merge_factory_loops(
    infos: &mut Vec<LoopKeywordInfo>,
    factory_shown: bool,
    factory_loops: impl FnOnce() -> Vec<LoopKeywordInfo>,
) {
    if factory_shown {
        infos.extend(factory_loops());
    }
}

/// The user's tags that name a keyword give it (and what it implies) to the loop.
///
/// `tags_of` is the tag store's keys of a path, `tag_name` its name of a tag key.
pub fn apply_tag_keywords(
    infos: &mut [LoopKeywordInfo],
    tags_of: impl Fn(&str) -> Vec<String>,
    tag_name: impl Fn(&str) -> Option<String>,
) {
    for info in infos {
        for key in tags_of(&info.path) {
            let Some(name) = tag_name(&key) else { continue };
            let Some(k) = lynx_ui_e::loop_keywords::find(&name) else { continue };
            info.keywords.insert(k.id.to_string());
            for also in k.also {
                info.keywords.insert((*also).to_string());
            }
        }
    }
}

/// What `loopsAnswered` leaves for the view.
#[derive(Clone, Debug, PartialEq)]
pub struct LoopsAnswered {
    /// The loops with LYNX's own content and the tag keywords added.
    pub infos: Vec<LoopKeywordInfo>,
    /// The paths to analyse (at most the limit, factory loops not).
    pub analysis: Vec<String>,
}

/// The pure sequence of `BrowserComponent::loopsAnswered` after its id / shown guard: merge the
/// factory loops, add the tag keywords, sort by name, then decide what to analyse.
///
/// The sort is the caller's (`sort_by_name`): JUCE's `compareNatural` is the boundary, not ported
/// here (four Rust implementations already exist in other crates).
#[allow(clippy::too_many_arguments)]
pub fn loops_answered(
    mut infos: Vec<LoopKeywordInfo>,
    factory_shown: bool,
    factory_loops: impl FnOnce() -> Vec<LoopKeywordInfo>,
    tags_of: impl Fn(&str) -> Vec<String>,
    tag_name: impl Fn(&str) -> Option<String>,
    sort_by_name: impl FnOnce(&mut Vec<LoopKeywordInfo>),
    is_factory: impl Fn(&str) -> bool,
    analysis_limit: usize,
) -> LoopsAnswered {
    merge_factory_loops(&mut infos, factory_shown, factory_loops);
    apply_tag_keywords(&mut infos, tags_of, tag_name);
    sort_by_name(&mut infos);
    let analysis = unknown_loops(&infos, is_factory, analysis_limit);
    LoopsAnswered { infos, analysis }
}

/// The line under the results list: "4 items", plus "indexing..." or the truncation note.
pub fn loop_items_line(count: usize, loops_answer: bool, truncated: bool, max_loops: usize) -> String {
    let mut line = if count == 1 { tr("1 item") } else { tr_args("{0} items", &[&count.to_string()]) };
    if !loops_answer {
        line.push_str("  \u{b7}  ");
        line.push_str(&tr("indexing..."));
    } else if truncated {
        line.push_str("  \u{b7}  ");
        line.push_str(&tr_args("the first {0} files searched", &[&max_loops.to_string()]));
    }
    line
}

/// The results list's message when no loop is shown.
pub fn empty_loops_text(loop_infos_empty: bool, loops_answer: bool) -> String {
    if !loop_infos_empty {
        tr("No loop matches these keywords.")
    } else if loops_answer {
        tr("No loops in these places: add a sample folder (Browser options > Add folder...).")
    } else {
        tr("Looking for loops...")
    }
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

/// The Loop Browser's filter for one update (`applyLoopFilter`'s `f`): the trimmed search text, the
/// tempo choice's bounds and, when it is on and the project has a key, its root for the near-key filter.
pub fn build_loop_filter(
    base: &LoopFilter,
    text: &str,
    tempo_choice: i32,
    song_bpm: f64,
    near_key: bool,
    project_key: Option<i32>,
) -> LoopFilter {
    let mut f = base.clone();
    f.text = text.trim().to_string();
    let (min, max) = tempo_bounds(tempo_choice, song_bpm);
    f.tempo_min = min;
    f.tempo_max = max;
    if let Some(root) = project_key {
        if near_key {
            f.near_key = root;
        }
    }
    f
}

/// One row of the Loop Browser's results: a file, or LYNX's own beat / sound (its factory key).
#[derive(Clone, Debug, PartialEq)]
pub struct LoopRow {
    pub path: String,
    pub name: String,
    /// LYNX's own content: its factory key (None: a file row).
    pub factory: Option<String>,
    pub detail: String,
    /// The Simple layout's length in bars is still being read.
    pub length_pending: bool,
}

/// What `applyLoopFilter` puts on screen.
#[derive(Clone, Debug, PartialEq)]
pub struct LoopFilterRows {
    /// Per keyword, how many loops would still pass with it picked too (0: drawn dimmed).
    pub counts: BTreeMap<String, i32>,
    pub rows: Vec<LoopRow>,
    /// The Simple rows whose length is not known yet (the host asks its reader for these).
    pub unread: Vec<String>,
    /// The results view's message when it shows nothing.
    pub message: String,
    /// The line under the list ("4 items  ·  indexing...").
    pub items_line: String,
}

fn local_scale(s: LoopScale) -> Scale {
    match s {
        LoopScale::Any => Scale::Any,
        LoopScale::Minor => Scale::Minor,
        LoopScale::Major => Scale::Major,
        LoopScale::Neither => Scale::Neither,
        LoopScale::Both => Scale::Both,
    }
}

fn keyword_view(id: &str) -> Option<KeywordView> {
    let k = lynx_ui_e::loop_keywords::find(id)?;
    Some(KeywordView {
        id: k.id.to_string(),
        label: k.label.to_string(),
        category: match k.category {
            LoopKeywordCategory::Instrument => KeywordCategory::Instrument,
            LoopKeywordCategory::Genre => KeywordCategory::Genre,
            LoopKeywordCategory::Descriptor => KeywordCategory::Descriptor,
        },
    })
}

/// The row building of `BrowserComponent::applyLoopFilter`: fills what the name gave none of from
/// `analysis`, counts the keywords, keeps the loops that pass `filter` and describes each row.
///
/// `favourite` is the loop's place in the user's collection; `factory_of` gives LYNX's own content's
/// factory key; `seconds_of` gives a loop's file length (None: not read yet, so its Simple row waits).
#[allow(clippy::too_many_arguments)]
pub fn apply_loop_filter(
    infos: &mut [LoopKeywordInfo],
    filter: &LoopFilter,
    favourite: impl Fn(usize) -> bool,
    analysis: impl Fn(&str) -> Option<LoopAnalysis>,
    factory_of: impl Fn(&str) -> Option<String>,
    seconds_of: impl Fn(&str) -> Option<f64>,
    simple: bool,
    loops_answer: bool,
    truncated: bool,
    max_loops: usize,
) -> LoopFilterRows {
    for info in infos.iter_mut() {
        if info.tempo > 0.0 && info.key_root >= 0 {
            continue;
        }
        let Some(r) = analysis(&info.path) else { continue };
        if !(info.tempo > 0.0) && r.is_loop() {
            info.tempo = r.bpm;
        }
        if info.key_root < 0 {
            if let Some((root, minor)) = r.key {
                info.key_root = root;
                info.scale = if minor { LoopScale::Minor } else { LoopScale::Major };
            }
        }
    }
    let counts = keyword_counts(infos, filter, |i| favourite(i));
    let mut rows = Vec::new();
    let mut unread = Vec::new();
    for (i, info) in infos.iter().enumerate() {
        if !loop_matches(info, filter, favourite(i)) {
            continue;
        }
        let factory = factory_of(&info.path);
        let mut length_pending = false;
        let detail = if simple {
            let view = LoopInfoView {
                path: info.path.clone(),
                tempo: info.tempo,
                keywords: info.keywords.iter().cloned().collect(),
                key_root: info.key_root,
                scale: local_scale(info.scale),
            };
            let (detail, pending) = simple_loop_detail(&view, seconds_of(&info.path), factory.is_some(), keyword_view);
            length_pending = pending;
            if pending {
                unread.push(info.path.clone());
            }
            detail
        } else {
            let tempo = tempo_text(info.tempo);
            let key = key_text(info.key_root, local_scale(info.scale));
            loop_row_detail(&tempo, &key, factory.is_none()).unwrap_or_default()
        };
        rows.push(LoopRow {
            path: info.path.clone(),
            name: info.name.clone(),
            factory,
            detail,
            length_pending,
        });
    }
    let message = if rows.is_empty() { empty_loops_text(infos.is_empty(), loops_answer) } else { String::new() };
    let items_line = loop_items_line(rows.len(), loops_answer, truncated, max_loops);
    LoopFilterRows { counts, rows, unread, message, items_line }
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
    fn every_mouse_target_and_release_edge() {
        let kw_layout = layout_with([&["a", "b"], &["c", "d"], &[]]);
        let mut cells = grid_cells(0b111, &kw_layout, lookup);
        let mut layout_state = PanelState::default();
        let rects = layout(Rect::new(0, 0, 200, 400), &mut cells, &mut layout_state);
        let mut state = PanelState::default();
        let down = |p: Point, shift: bool, popup: bool, categories: u32, state: &mut PanelState| {
            mouse_down(&rects, &cells, p, shift, popup, categories, state)
        };
        assert_eq!(down(rects.fav_box.centre(), false, false, 0, &mut state), MouseDownAction::ToggleFavourites);
        assert_eq!(
            down(rects.cat_boxes[0].centre(), false, false, 1, &mut state),
            MouseDownAction::SetCategories(category_mask(1, 0, false))
        );
        assert_eq!(
            down(rects.cat_boxes[1].centre(), true, false, 0b011, &mut state),
            MouseDownAction::SetCategories(category_mask(0b011, 1, true))
        );
        assert_eq!(down(rects.scale_box.centre(), false, false, 0, &mut state), MouseDownAction::ShowScale);
        assert_eq!(down(rects.tempo_box.centre(), false, false, 0, &mut state), MouseDownAction::ShowTempo);
        assert_eq!(down(rects.types_box.centre(), false, false, 0, &mut state), MouseDownAction::ShowTypes);
        assert_eq!(down(Point { x: -1, y: -1 }, false, false, 0, &mut state), MouseDownAction::None);
        assert_eq!(state.drag_from, -1); // every press clears the drag

        let counts: HashMap<String, i32> = [("a".to_string(), 0)].into();
        let up = |p: Point, distance: i32, state: &mut PanelState, keywords: &[String], ready: bool| {
            mouse_up(&cells, p, distance, state, keywords, &counts, ready)
        };
        // no press, or a stale index
        assert_eq!(up(cells[0].area.centre(), 0, &mut PanelState::default(), &[], true), MouseUpAction::None);
        let mut state = PanelState { drag_from: 99, ..Default::default() };
        assert_eq!(up(cells[0].area.centre(), 0, &mut state, &[], true), MouseUpAction::None);
        // a long drag onto another category is not a swap
        let mut state = PanelState { drag_from: 0, ..Default::default() };
        assert_eq!(up(cells[2].area.centre(), 10, &mut state, &[], true), MouseUpAction::None);
        // a short move is neither a swap nor a click on the start
        let mut state = PanelState { drag_from: 0, ..Default::default() };
        assert_eq!(up(cells[2].area.centre(), 3, &mut state, &[], true), MouseUpAction::None);
        // a dimmed keyword is not picked while the results are ready, but is unpicked, and is picked before they are
        let mut state = PanelState { drag_from: 0, ..Default::default() };
        assert_eq!(up(cells[0].area.centre(), 0, &mut state, &[], true), MouseUpAction::None);
        let mut state = PanelState { drag_from: 0, ..Default::default() };
        assert_eq!(up(cells[0].area.centre(), 0, &mut state, &["a".to_string()], true), MouseUpAction::SetKeywords(Vec::new()));
        let mut state = PanelState { drag_from: 0, ..Default::default() };
        assert_eq!(up(cells[0].area.centre(), 0, &mut state, &[], false), MouseUpAction::SetKeywords(vec!["a".to_string()]));
        // released off the grid: nothing
        let mut state = PanelState { drag_from: 0, ..Default::default() };
        assert_eq!(up(Point { x: -5, y: -5 }, 0, &mut state, &[], true), MouseUpAction::None);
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
    fn tempo_bounds_edges() {
        // no project tempo: "near" uses 120 BPM
        let (lo, hi) = tempo_bounds(1, 0.0);
        assert!((lo - 112.8).abs() < 1e-9 && (hi - 127.2).abs() < 1e-9);
        // an unknown choice is Any
        assert_eq!(tempo_bounds(-1, 120.0), (0.0, 0.0));
        assert_eq!(tempo_bounds(7, 120.0), (0.0, 0.0));
        // each range keeps its own bounds
        assert_eq!(tempo_bounds(2, 120.0), (1.0, 90.0));
        assert_eq!(tempo_bounds(5, 120.0), (130.0, 150.0));
        assert_eq!(tempo_bounds(6, 120.0), (150.0, 999.0));
    }

    #[test]
    fn root_distance_and_key_text_edges() {
        assert_eq!(root_distance(0, 0), 0);
        assert_eq!(root_distance(0, 7), 5);
        assert_eq!(root_distance(6, 0), 6);
        assert_eq!(root_distance(1, 10), 3);
        assert_eq!(root_distance(-1, 11), 0);
        // the root wraps; only a minor scale adds the "m"
        assert_eq!(key_text(12, Scale::Major), "C");
        assert_eq!(key_text(14, Scale::Any), "D");
        assert_eq!(key_text(11, Scale::Both), "B");
        assert_eq!(key_text(0, Scale::Minor), "Cm");
        assert_eq!(key_text(-1, Scale::Minor), "");
    }

    #[test]
    fn loop_bars_edges() {
        // half a bar rounds up to one; under it is unknown
        assert_eq!(loop_bars(1.0, 120.0, 4), 1);
        assert_eq!(loop_bars(0.99, 120.0, 4), 0);
        // rounds to the nearest whole bar
        assert_eq!(loop_bars(2.8, 120.0, 4), 1);
        assert_eq!(loop_bars(3.2, 120.0, 4), 2);
        // another bar length
        assert_eq!(loop_bars(1.5, 120.0, 3), 1);
        // no length, tempo or beats: unknown
        assert_eq!(loop_bars(-1.0, 120.0, 4), 0);
        assert_eq!(loop_bars(2.0, 0.0, 4), 0);
        assert_eq!(loop_bars(2.0, 120.0, 0), 0);
    }

    #[test]
    fn tempo_text_edges() {
        assert_eq!(tempo_text(-5.0), "");
        assert_eq!(tempo_text(120.004), "120");
        assert_eq!(tempo_text(120.006), "120.0");
        assert_eq!(tempo_text(128.44), "128.4");
        assert_eq!(tempo_text(0.4), "0.4");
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
        // a no-op swap or place changes nothing
        assert!(!l.swap(0, 1, 1));
        assert!(!l.place(1, 0, "piano", known));
        // duplicates are dropped, unknown lines and ids are skipped, the grid keeps its size
        let parsed = Layout::from_text(
            "instrument=piano,piano,rock,extra\nbogus=x\nnoequals\n",
            &base,
            known,
        );
        assert_eq!(parsed.order[0], ["piano", "rock"]);
        assert_eq!(parsed.order[1], ["jazz"]);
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

    #[test]
    fn simple_row_detail_edges() {
        let lookup = |id: &str| {
            let (label, category) = match id {
                "all drums" => ("All Drums", KeywordCategory::Instrument),
                "moody" => ("Moody", KeywordCategory::Descriptor),
                _ => ("Other", KeywordCategory::Genre),
            };
            Some(KeywordView { id: id.to_string(), label: label.to_string(), category })
        };
        // no instrument or mood: just the tempo and key
        let info = LoopInfoView { tempo: 120.0, key_root: 7, scale: Scale::Both, ..Default::default() };
        assert_eq!(simple_loop_detail(&info, Some(2.0), false, lookup), ("1 bar \u{b7} 120bpm \u{b7} G".into(), false));
        // a factory loop's length is not read, and an unknown keyword is skipped
        let info = LoopInfoView { tempo: 120.0, keywords: vec!["missing".into()], ..Default::default() };
        assert_eq!(simple_loop_detail(&info, Some(2.0), true, lookup), ("120bpm".into(), false));
        // "all drums" is not a specific instrument; a key alone still shows
        let info = LoopInfoView { keywords: vec!["all drums".into(), "moody".into()], key_root: 9, scale: Scale::Minor, ..Default::default() };
        assert_eq!(simple_loop_detail(&info, Some(2.0), false, lookup), ("Moody \u{b7} Am".into(), false));
        // a row with nothing to say is still a space
        let info = LoopInfoView { keywords: vec!["missing".into()], ..Default::default() };
        assert_eq!(simple_loop_detail(&info, Some(2.0), false, lookup), (" ".into(), false));
    }

    fn item(entry: &MenuEntry) -> (&str, bool, bool, MenuAction) {
        match entry {
            MenuEntry::Item { label, enabled, ticked, action } => (label, *enabled, *ticked, *action),
            other => panic!("not an item: {other:?}"),
        }
    }

    #[test]
    fn places_menu_and_name() {
        let places = ["Downloads".to_string(), "Scores".to_string()];
        let menu = places_menu(&places, -1);
        assert_eq!(item(&menu[0]), ("Show All", true, true, MenuAction::ShowAllPlaces));
        assert_eq!(menu[1], MenuEntry::Separator);
        assert_eq!(item(&menu[2]), ("Downloads", true, false, MenuAction::Place(0)));
        assert_eq!(item(&menu[3]), ("Scores", true, false, MenuAction::Place(1)));
        let menu = places_menu(&places, 1);
        assert!(!item(&menu[0]).2);
        assert!(item(&menu[3]).2);
        assert_eq!(loop_place_name(&places, 0), "Downloads");
        assert_eq!(loop_place_name(&places, 1), "Scores");
        assert_eq!(loop_place_name(&places, -1), "Show All");
        assert_eq!(loop_place_name(&places, 2), "Show All");
    }

    #[test]
    fn tempo_menu_marks_the_choice() {
        let menu = tempo_menu(1, 125.4);
        // 7 ranges and one separator after the second
        assert_eq!(menu.len(), 8);
        assert_eq!(item(&menu[0]), ("Any", true, false, MenuAction::TempoChoice(0)));
        assert_eq!(item(&menu[1]), ("Near the project tempo (125 BPM)", true, true, MenuAction::TempoChoice(1)));
        assert_eq!(menu[2], MenuEntry::Separator);
        assert_eq!(item(&menu[3]).0, "Up to 90");
        assert_eq!(item(&menu[7]).3, MenuAction::TempoChoice(6));
        assert_eq!(tempo_choice(-2, 7), 0);
        assert_eq!(tempo_choice(9, 7), 6);
        assert_eq!(tempo_choice(3, 0), 0);
    }

    #[test]
    fn scale_and_types_menus() {
        let menu = scale_menu(Scale::Minor, None, true);
        assert_eq!(menu.len(), 7);
        assert_eq!(item(&menu[0]), ("Any", true, false, MenuAction::SetScale(Scale::Any)));
        assert_eq!(item(&menu[1]), ("Minor", true, true, MenuAction::SetScale(Scale::Minor)));
        assert_eq!(item(&menu[4]).0, "Good for Both");
        assert_eq!(menu[5], MenuEntry::Separator);
        let near = item(&menu[6]);
        assert!(!near.1); // no project key: disabled
        assert!(near.2);
        assert_eq!(near.3, MenuAction::ToggleNearKey);
        assert!(item(&scale_menu(Scale::Any, Some(7), false)[6]).1);

        let menu = types_menu(ALL_TYPES);
        assert_eq!(menu[0], MenuEntry::Header("Loop Types".into()));
        assert_eq!(item(&menu[1]), ("All Loops", true, true, MenuAction::TypesAll));
        assert_eq!(item(&menu[2]), ("Audio Loops", true, true, MenuAction::ToggleTypes(AUDIO)));
        let menu = types_menu(MIDI);
        assert!(!item(&menu[1]).2);
        assert!(!item(&menu[2]).2);
        assert!(item(&menu[3]).2);
        assert!(!item(&menu[4]).2);
    }

    #[test]
    fn categories_keep_one_and_places_gate_factory_loops() {
        assert_eq!(loop_categories(0), 1);
        assert_eq!(loop_categories(9), 7);
        assert_eq!(loop_categories(3), 3);
        assert!(factory_loops_shown(-1, true));
        assert!(!factory_loops_shown(-1, false));
        assert!(!factory_loops_shown(0, true));
    }

    #[test]
    fn described_loops_skip_non_loops_and_strip_the_place() {
        let paths = [
            "/s/Drums/Kick.wav".to_string(),
            "/s/readme.txt".to_string(),
            "C:\\Packs\\Hat.mid".to_string(),
        ];
        let roots = ["/s".to_string()];
        let described = describe_loops(
            &paths,
            &roots,
            |name| name.ends_with(".wav") || name.ends_with(".mid"),
            |path, below| (path.to_string(), below.to_string()),
        );
        assert_eq!(described, vec![
            ("/s/Drums/Kick.wav".to_string(), "Drums/Kick.wav".to_string()),
            ("C:\\Packs\\Hat.mid".to_string(), "C:\\Packs\\Hat.mid".to_string()),
        ]);
        // the C++ compares the root as a plain prefix, without a folder boundary
        let described = describe_loops(&["/samples/a.wav".to_string()], &roots, |_| true, |_, below| below.to_string());
        assert_eq!(described, vec!["mples/a.wav".to_string()]);
        // a root as long as the path is not stripped
        let described = describe_loops(&["/s".to_string()], &roots, |_| true, |_, below| below.to_string());
        assert_eq!(described, vec!["/s".to_string()]);
        // no paths, or no places: nothing to strip
        let none: Vec<String> = Vec::new();
        let described: Vec<String> = describe_loops(&none, &roots, |_| true, |_, below| below.to_string());
        assert!(described.is_empty());
        let described = describe_loops(&["/s/a.wav".to_string()], &none, |_| true, |_, below| below.to_string());
        assert_eq!(described, vec!["/s/a.wav".to_string()]);
    }

    #[derive(Clone, Copy, Debug, PartialEq, Eq)]
    enum Kind {
        Samples,
        Presets,
        Music,
        FlMidi,
        User,
    }

    #[test]
    fn loop_places_are_the_present_sound_roots() {
        let roots: Vec<String> = ["/packs", "/presets", "/music", "/scores", "/hidden"].iter().map(|s| s.to_string()).collect();
        let kinds = [Kind::Samples, Kind::Presets, Kind::Music, Kind::FlMidi, Kind::User];
        let shows = |k: Kind| matches!(k, Kind::Samples | Kind::Music);
        let places = loop_places(&roots, &kinds, |p| p != "/hidden", shows, Kind::FlMidi);
        assert_eq!(places, ["/packs", "/music", "/scores"]);
        // a root this Browser does not show is skipped
        assert_eq!(
            loop_places(&roots, &kinds, |p| p != "/packs", shows, Kind::FlMidi),
            ["/music", "/scores"]
        );
        // the kinds stop at the shorter array (the C++ loops over both)
        assert_eq!(loop_places(&roots, &kinds[..2], |_| true, |_| true, Kind::FlMidi), ["/packs", "/presets"]);
        assert!(loop_places(&[], &[], |_| true, |_| true, Kind::FlMidi).is_empty());
    }

    fn detail_lookup(id: &str) -> Option<KeywordView> {
        let (label, category) = match id {
            "piano" => ("Piano", KeywordCategory::Instrument),
            _ => ("Moody", KeywordCategory::Descriptor),
        };
        Some(KeywordView { id: id.to_string(), label: label.to_string(), category })
    }

    #[test]
    fn arriving_lengths_update_simple_rows_in_place() {
        let infos = vec![
            LoopInfoView { path: "/a".into(), tempo: 120.0, keywords: vec!["piano".into()], ..Default::default() },
            LoopInfoView { path: "/b".into(), tempo: 120.0, ..Default::default() },
            LoopInfoView { path: "/c".into(), ..Default::default() }, // no tempo: not looked up
            LoopInfoView { path: "/a".into(), tempo: 90.0, ..Default::default() }, // a duplicate: the first wins
            LoopInfoView { path: "/f".into(), tempo: 120.0, ..Default::default() },
        ];
        let mut rows = vec![
            DetailRow { path: Some("/a".into()), detail: "Piano \u{b7} 120bpm".into() },
            DetailRow { path: Some("/b".into()), detail: "waiting".into() },
            DetailRow { path: Some("/c".into()), detail: "C".into() },
            DetailRow { path: None, detail: "factory".into() },
            DetailRow { path: Some("/missing".into()), detail: "M".into() },
            DetailRow { path: Some("/f".into()), detail: "F".into() },
        ];
        let seconds = |p: &str| match p {
            "/a" => Some(2.0),
            "/b" => None,
            _ => Some(8.0),
        };
        let changed = loop_lengths_arrived(&mut rows, &infos, |p| p == "/f", seconds, detail_lookup);
        assert_eq!(changed, 2);
        assert_eq!(rows[0].detail, "1 bar \u{b7} Piano \u{b7} 120bpm");
        assert_eq!(rows[1].detail, "waiting"); // its length is still being read
        assert_eq!(rows[2].detail, "C"); // no tempo known
        assert_eq!(rows[3].detail, "factory"); // not a file row
        assert_eq!(rows[4].detail, "M"); // no such loop
        // a factory loop's length is not read: its detail is final
        assert_eq!(rows[5].detail, "120bpm");
        // nothing more to tell: no change a second time
        assert_eq!(loop_lengths_arrived(&mut rows, &infos, |p| p == "/f", seconds, detail_lookup), 0);
    }

    #[test]
    fn arriving_lengths_edges() {
        let infos = vec![
            LoopInfoView { path: "/a".into(), tempo: 120.0, ..Default::default() },
            // a duplicate path with another tempo: the first one is used
            LoopInfoView { path: "/a".into(), tempo: 90.0, keywords: vec!["piano".into()], ..Default::default() },
            LoopInfoView { path: "/f".into(), tempo: 120.0, ..Default::default() },
        ];
        let mut rows = vec![
            DetailRow { path: Some("/a".into()), detail: "old".into() },
            DetailRow { path: Some("/f".into()), detail: "F".into() },
            DetailRow { path: None, detail: "X".into() },
        ];
        let seconds = |p: &str| (p == "/a").then_some(2.0);
        let changed = loop_lengths_arrived(&mut rows, &infos, |p| p == "/f", seconds, |_| None);
        assert_eq!(changed, 2);
        // the first /a: 2 s at 120 BPM is one bar (not the second's 90 BPM)
        assert_eq!(rows[0].detail, "1 bar \u{b7} 120bpm");
        // a factory loop's length is not read: no wait, its detail is final
        assert_eq!(rows[1].detail, "120bpm");
        assert_eq!(rows[2].detail, "X");
        // the details are now up to date
        assert_eq!(loop_lengths_arrived(&mut rows, &infos, |p| p == "/f", seconds, |_| None), 0);
    }

    #[test]
    fn loops_answered_edges() {
        use std::cell::Cell;
        let calls = Cell::new(0);
        let mut slow = loop_info("/s/b.wav");
        slow.tempo = 90.0; // a tempo, no key
        let out = loops_answered(
            vec![slow, loop_info("/s/a.wav")],
            false, // LYNX's own content is not listed here
            || {
                calls.set(calls.get() + 1);
                Vec::new()
            },
            |_| vec!["t1".to_string()],
            |_| Some("kick".to_string()),
            |v| v.sort_by(|a, b| a.name.cmp(&b.name)),
            |p| p.starts_with("/lynx/"),
            1,
        );
        assert_eq!(calls.get(), 0); // the factory source is not asked
        assert_eq!(out.infos.len(), 2);
        // a tag that names a keyword gives it and what it implies
        assert!(out.infos.iter().all(|i| i.keywords.contains("kick") && i.keywords.contains("all drums")));
        // the request is capped, in the sorted order (both have an unknown tempo or key)
        assert_eq!(out.analysis, ["/s/a.wav"]);
    }

    #[test]
    fn row_detail_tempo_and_key() {
        assert_eq!(loop_row_detail("98", "Am", false), Some("98  \u{b7}  Am".into()));
        assert_eq!(loop_row_detail("98", "", false), Some("98".into()));
        assert_eq!(loop_row_detail("", "Am", false), Some("Am".into()));
        assert_eq!(loop_row_detail("", "", true), Some(" ".into()));
        assert_eq!(loop_row_detail("", "", false), None);
    }

    #[test]
    fn analysis_fills_only_what_is_missing() {
        let mut infos = vec![
            LoopInfoView { path: "/a".into(), ..Default::default() },
            LoopInfoView { path: "/b".into(), tempo: 100.0, ..Default::default() },
            LoopInfoView { path: "/c".into(), key_root: 5, ..Default::default() },
            LoopInfoView { path: "/d".into(), ..Default::default() },
            LoopInfoView { path: "/e".into(), ..Default::default() },
        ];
        let known = |path: &str| match path {
            "/a" => Some(LoopAnalysis { whole_beats: true, bpm: 120.0, key: Some((9, true)) }),
            "/b" => Some(LoopAnalysis { whole_beats: true, bpm: 90.0, key: Some((2, false)) }),
            "/c" => Some(LoopAnalysis { whole_beats: true, bpm: 80.0, key: Some((3, true)) }),
            "/d" => Some(LoopAnalysis { whole_beats: false, bpm: 70.0, key: None }),
            _ => None,
        };
        apply_analysis(&mut infos, known);
        assert_eq!((infos[0].tempo, infos[0].key_root, infos[0].scale), (120.0, 9, Scale::Minor));
        // the name's tempo stays, the key is added
        assert_eq!((infos[1].tempo, infos[1].key_root, infos[1].scale), (100.0, 2, Scale::Major));
        // the name's key stays (and its scale is not changed), the tempo is added
        assert_eq!((infos[2].tempo, infos[2].key_root, infos[2].scale), (80.0, 5, Scale::Any));
        // not a loop of whole beats, no key: nothing
        assert_eq!((infos[3].tempo, infos[3].key_root), (0.0, -1));
        assert_eq!((infos[4].tempo, infos[4].key_root), (0.0, -1));
    }

    #[test]
    fn analysis_edges() {
        use std::cell::Cell;
        let calls = Cell::new(0);
        let mut infos = vec![
            // both known: not looked up
            LoopInfoView { path: "/both".into(), tempo: 100.0, key_root: 5, ..Default::default() },
            // not a loop of whole beats, but its key still fills
            LoopInfoView { path: "/half".into(), ..Default::default() },
            // a root of C (0) is a key; a zero tempo is not a loop
            LoopInfoView { path: "/zero".into(), ..Default::default() },
        ];
        apply_analysis(&mut infos, |path| {
            calls.set(calls.get() + 1);
            match path {
                "/both" => Some(LoopAnalysis { whole_beats: true, bpm: 90.0, key: Some((1, true)) }),
                "/half" => Some(LoopAnalysis { whole_beats: false, bpm: 70.0, key: Some((3, true)) }),
                "/zero" => Some(LoopAnalysis { whole_beats: true, bpm: 0.0, key: Some((0, false)) }),
                _ => None,
            }
        });
        assert_eq!(calls.get(), 2);
        assert_eq!((infos[0].tempo, infos[0].key_root, infos[0].scale), (100.0, 5, Scale::Any));
        assert_eq!((infos[1].tempo, infos[1].key_root, infos[1].scale), (0.0, 3, Scale::Minor));
        assert_eq!((infos[2].tempo, infos[2].key_root, infos[2].scale), (0.0, 0, Scale::Major));
    }

    #[test]
    fn unknown_loops_are_capped_and_skip_factory() {
        let infos = vec![
            LoopInfoView { path: "/a".into(), ..Default::default() },
            LoopInfoView { path: "/factory".into(), ..Default::default() },
            LoopInfoView { path: "/b".into(), tempo: 120.0, ..Default::default() },
            LoopInfoView { path: "/c".into(), tempo: 120.0, key_root: 3, ..Default::default() },
            LoopInfoView { path: "/d".into(), key_root: 3, ..Default::default() },
        ];
        let unknown = unknown_loops(&infos, |path| path == "/factory", 2000);
        assert_eq!(unknown, vec!["/a".to_string(), "/b".to_string(), "/d".to_string()]);
        assert_eq!(unknown_loops(&infos, |_| false, 2), vec!["/a".to_string(), "/factory".to_string()]);
    }

    #[test]
    fn unknown_loops_empty_cases() {
        let none: &[LoopInfoView] = &[];
        assert!(unknown_loops(none, |_| false, 10).is_empty());
        let infos = vec![LoopInfoView { path: "/a".into(), ..Default::default() }];
        assert!(unknown_loops(&infos, |_| false, 0).is_empty());
        assert!(unknown_loops(&infos, |_| true, 10).is_empty());
        let known = vec![LoopInfoView { path: "/a".into(), tempo: 120.0, key_root: 2, ..Default::default() }];
        assert!(unknown_loops(&known, |_| false, 10).is_empty());
    }

    #[test]
    fn factory_loops_merge_only_when_shown() {
        use std::cell::Cell;
        let calls = Cell::new(0);
        let mut infos = vec![loop_info("/s/a.wav")];
        merge_factory_loops(&mut infos, false, || {
            calls.set(calls.get() + 1);
            vec![loop_info("/lynx/Starter Beat.wav")]
        });
        assert_eq!(calls.get(), 0);
        assert_eq!(infos.len(), 1);
        merge_factory_loops(&mut infos, true, || {
            calls.set(calls.get() + 1);
            vec![loop_info("/lynx/Starter Beat.wav")]
        });
        assert_eq!(calls.get(), 1);
        assert_eq!(infos.len(), 2);
        assert_eq!(infos[1].path, "/lynx/Starter Beat.wav");
        // nothing of LYNX's own: the answer stays as it was
        merge_factory_loops(&mut infos, true, || Vec::new());
        assert_eq!(infos.len(), 2);
    }

    #[test]
    fn tags_that_name_a_keyword_give_it() {
        let mut infos = vec![loop_info("/s/a.wav"), loop_info("/s/b.wav")];
        let tags = |path: &str| match path {
            "/s/a.wav" => vec!["t1".to_string(), "t2".to_string(), "t3".to_string()],
            "/s/b.wav" => vec!["t4".to_string()],
            _ => Vec::new(),
        };
        let name = |key: &str| match key {
            "t1" => Some("piano".to_string()),
            "t2" => Some("kick".to_string()),
            "t3" => Some("nonsense".to_string()), // not a keyword
            "t4" => Some("Dark".to_string()),      // any case
            _ => None,                            // a tag with no name
        };
        apply_tag_keywords(&mut infos, tags, name);
        assert!(infos[0].keywords.contains("piano"));
        assert!(infos[0].keywords.contains("kick"));
        assert!(infos[0].keywords.contains("all drums")); // what kick implies
        assert!(!infos[0].keywords.contains("nonsense"));
        assert!(infos[1].keywords.contains("dark"));
    }

    #[test]
    fn loops_answered_merges_tags_sorts_and_requests_analysis() {
        let mut slow = loop_info("/s/B.wav");
        slow.tempo = 90.0; // a tempo, no key
        let infos = vec![slow, loop_info("/s/A.wav")];
        let out = loops_answered(
            infos,
            true,
            || vec![loop_info("/lynx/Starter Beat.wav")],
            |path| if path == "/s/A.wav" { vec!["t1".to_string()] } else { Vec::new() },
            |key| (key == "t1").then(|| "piano".to_string()),
            |v| v.sort_by(|a, b| a.name.cmp(&b.name)),
            |path| path.starts_with("/lynx/"),
            2000,
        );
        let names: Vec<&str> = out.infos.iter().map(|i| i.name.as_str()).collect();
        assert_eq!(names, ["A", "B", "Starter Beat"]);
        assert!(out.infos[0].keywords.contains("piano"));
        // the factory loop is not analysed; the limit keeps the first
        assert_eq!(out.analysis, ["/s/A.wav", "/s/B.wav"]);
        let out = loops_answered(
            vec![loop_info("/s/A.wav")],
            false,
            || Vec::new(),
            |_| Vec::new(),
            |_| None,
            |_| {},
            |_| false,
            0,
        );
        assert!(out.analysis.is_empty());
    }

    #[test]
    fn keyword_centres_and_shown_rows() {
        let kw_layout = layout_with([&["a", "b"], &[], &[]]);
        let mut cells = grid_cells(1, &kw_layout, lookup);
        let mut state = PanelState::default();
        layout(Rect::new(0, 0, 200, 400), &mut cells, &mut state);
        assert_eq!(cell_centre(&cells, "a"), cells[0].area.centre());
        assert_eq!(cell_centre(&cells, "b"), cells[1].area.centre());
        assert_eq!(cell_centre(&cells, "missing"), Point { x: -1, y: -1 });
        assert_eq!(keyword_centre(&cells, "b", Point { x: 10, y: 20 }), Point {
            x: cells[1].area.centre().x + 10,
            y: cells[1].area.centre().y + 20,
        });
        assert_eq!(keyword_centre(&cells, "missing", Point { x: 10, y: 20 }), Point { x: 9, y: 19 });
        // a cell scrolled out has no centre
        let long = layout_with([&["a", "b", "c", "d", "e"], &[], &[]]);
        let mut cells = grid_cells(1, &long, lookup);
        let mut state = PanelState { shown_rows: 1, scroll: 1, drag_from: -1 };
        layout(Rect::new(0, 0, 200, 400), &mut cells, &mut state);
        assert_eq!(cell_centre(&cells, "a"), Point { x: -1, y: -1 });
        assert_eq!(cell_centre(&cells, "e"), cells[4].area.centre());
        assert_eq!(num_loops_shown(true, 7), 7);
        assert_eq!(num_loops_shown(false, 7), 0);
    }

    #[test]
    fn result_lines_and_empty_texts() {
        assert_eq!(loop_items_line(1, true, false, 500), "1 item");
        assert_eq!(loop_items_line(0, true, false, 500), "0 items");
        assert_eq!(loop_items_line(4, false, true, 500), "4 items  \u{b7}  indexing...");
        assert_eq!(loop_items_line(4, true, true, 500), "4 items  \u{b7}  the first 500 files searched");
        assert_eq!(loop_items_line(4, true, false, 500), "4 items");
        assert_eq!(empty_loops_text(false, true), tr("No loop matches these keywords."));
        assert_eq!(
            empty_loops_text(true, true),
            tr("No loops in these places: add a sample folder (Browser options > Add folder...).")
        );
        assert_eq!(empty_loops_text(true, false), tr("Looking for loops..."));
    }

    fn loop_info(path: &str) -> LoopKeywordInfo {
        lynx_ui_e::loop_keywords::describe(path, "", &[], &[])
    }

    fn filtered(
        infos: &mut [LoopKeywordInfo],
        filter: &LoopFilter,
        favourite: &[bool],
        simple: bool,
        answer: bool,
        truncated: bool,
        max: usize,
    ) -> LoopFilterRows {
        apply_loop_filter(
            infos,
            filter,
            |i| favourite.get(i).copied().unwrap_or(false),
            |_| None,
            |_| None,
            |_| None,
            simple,
            answer,
            truncated,
            max,
        )
    }

    fn sample_loops() -> Vec<LoopKeywordInfo> {
        [
            "/s/Dark Piano 90 Am.wav",
            "/s/Piano Happy 120 C maj.wav",
            "/s/Dark Pad Loop 70 Dm.wav",
            "/s/Kick 1.wav",
            "/s/Trap Beat 140 bpm.wav",
            "/s/Lead Arp.mid",
        ]
        .iter()
        .map(|p| loop_info(p))
        .collect()
    }

    #[test]
    fn filter_rows_keep_what_passes() {
        let mut loops = sample_loops();
        let mut f = LoopFilter::default();
        assert_eq!(filtered(&mut loops, &f, &[], false, true, false, 100).rows.len(), 6);
        f.keywords = vec!["piano".into()];
        assert_eq!(filtered(&mut loops, &f, &[], false, true, false, 100).rows.len(), 2);
        f.keywords = vec!["piano".into(), "dark".into()];
        assert_eq!(filtered(&mut loops, &f, &[], false, true, false, 100).rows.len(), 1);
        f.keywords = vec!["dark".into()];
        assert_eq!(filtered(&mut loops, &f, &[], false, true, false, 100).rows.len(), 2);
        let mut f = LoopFilter::default();
        f.scale = LoopScale::Minor;
        assert_eq!(filtered(&mut loops, &f, &[], false, true, false, 100).rows.len(), 2);
        f.scale = LoopScale::Major;
        assert_eq!(filtered(&mut loops, &f, &[], false, true, false, 100).rows.len(), 1);
        f.scale = LoopScale::Neither;
        assert_eq!(filtered(&mut loops, &f, &[], false, true, false, 100).rows.len(), 2);
        let mut f = LoopFilter::default();
        f.types = lynx_ui_e::loop_keywords::MIDI;
        assert_eq!(filtered(&mut loops, &f, &[], false, true, false, 100).rows.len(), 1);
        f.types = lynx_ui_e::loop_keywords::AUDIO | lynx_ui_e::loop_keywords::PATTERN;
        assert_eq!(filtered(&mut loops, &f, &[], false, true, false, 100).rows.len(), 5);
        let mut f = LoopFilter::default();
        f.favourites_only = true;
        assert_eq!(filtered(&mut loops, &f, &[false, true, false, false, true], false, true, false, 100).rows.len(), 2);
        let mut f = LoopFilter::default();
        f.text = "dark NOT pad".into();
        assert_eq!(filtered(&mut loops, &f, &[], false, true, false, 100).rows.len(), 1);
    }

    #[test]
    fn keyword_counts_match_the_filter() {
        let mut loops = sample_loops();
        let f = LoopFilter { keywords: vec!["dark".into()], ..LoopFilter::default() };
        let out = filtered(&mut loops, &f, &[], false, true, false, 100);
        assert_eq!(out.counts, keyword_counts(&loops, &f, |_| false));
        assert_eq!((out.counts["piano"], out.counts["kick"], out.counts["dark"]), (1, 0, 2));
        // a favourite loop adds to the counts only when the filter asks for it
        let f = LoopFilter { favourites_only: true, ..LoopFilter::default() };
        let favourites = [false, true, false, false, true];
        let out = filtered(&mut loops, &f, &favourites, false, true, false, 100);
        assert_eq!(out.counts, keyword_counts(&loops, &f, |i| favourites.get(i).copied().unwrap_or(false)));
        assert_eq!(out.rows.len(), 2);
    }

    #[test]
    fn tempo_and_near_key_filters_build_their_rows() {
        let mut loops: Vec<LoopKeywordInfo> =
            ["/s/A 90 bpm Am.wav", "/s/B 120 bpm Em.wav", "/s/C 128 bpm.wav", "/s/Kick.wav"]
                .iter()
                .map(|p| loop_info(p))
                .collect();
        let f = build_loop_filter(&LoopFilter::default(), "", 1, 125.0, false, None);
        let out = filtered(&mut loops, &f, &[], false, true, false, 100);
        let paths: Vec<&str> = out.rows.iter().map(|r| r.path.as_str()).collect();
        assert_eq!(paths, ["/s/B 120 bpm Em.wav", "/s/C 128 bpm.wav"]);
        let f = build_loop_filter(&LoopFilter::default(), "", 0, 125.0, true, Some(7));
        let out = filtered(&mut loops, &f, &[], false, true, false, 100);
        let paths: Vec<&str> = out.rows.iter().map(|r| r.path.as_str()).collect();
        assert_eq!(paths, ["/s/A 90 bpm Am.wav", "/s/Kick.wav"]);
    }

    #[test]
    fn build_filter_takes_text_tempo_and_key() {
        let base = LoopFilter { near_key: 3, ..LoopFilter::default() };
        let f = build_loop_filter(&base, "  dark  ", 1, 125.0, false, Some(7));
        assert_eq!(f.text, "dark");
        assert_eq!((f.tempo_min, f.tempo_max), (117.5, 132.5));
        assert_eq!(f.near_key, 3); // near-key off: the base stays
        let f = build_loop_filter(&base, "", 0, 125.0, true, Some(7));
        assert_eq!(f.near_key, 7);
        assert_eq!((f.tempo_min, f.tempo_max), (0.0, 0.0));
        let f = build_loop_filter(&base, "", 0, 120.0, true, None);
        assert_eq!(f.near_key, 3); // no project key
    }

    #[test]
    fn row_details_and_factory_rows() {
        let mut loops = vec![loop_info("/s/Dark Piano 90 Am.wav"), loop_info("/s/Plain.wav")];
        let out = filtered(&mut loops, &LoopFilter::default(), &[], false, true, false, 100);
        assert_eq!(out.rows[0].detail, "90  \u{b7}  Am");
        assert_eq!(out.rows[1].detail, " ");
        assert_eq!(out.rows[0].factory, None);
        // LYNX's own content: no file, so nothing to say gives an empty detail
        let mut own = vec![loop_info("/lynx/Starter Beat.wav")];
        let out = apply_loop_filter(
            &mut own,
            &LoopFilter::default(),
            |_| false,
            |_| None,
            |p| (p == "/lynx/Starter Beat.wav").then(|| "Starter Beat".to_string()),
            |_| None,
            false,
            true,
            false,
            100,
        );
        assert_eq!(out.rows[0].factory.as_deref(), Some("Starter Beat"));
        assert_eq!(out.rows[0].detail, "");
    }

    #[test]
    fn simple_rows_wait_for_their_length() {
        let path = "/s/Piano 120 Cmaj.wav";
        let mut loops = vec![loop_info(path)];
        let out = filtered(&mut loops, &LoopFilter::default(), &[], true, true, false, 100);
        assert!(out.rows[0].length_pending);
        assert_eq!(out.unread, vec![path.to_string()]);
        assert_eq!(out.rows[0].detail, "Piano \u{b7} 120bpm \u{b7} C");
        let mut loops = vec![loop_info(path)];
        let out = apply_loop_filter(
            &mut loops,
            &LoopFilter::default(),
            |_| false,
            |_| None,
            |_| None,
            |_| Some(2.0),
            true,
            true,
            false,
            100,
        );
        assert!(!out.rows[0].length_pending);
        assert!(out.unread.is_empty());
        assert_eq!(out.rows[0].detail, "1 bar \u{b7} Piano \u{b7} 120bpm \u{b7} C");
        // a factory loop's length is not read
        let mut own = vec![loop_info("/lynx/Starter Beat.wav")];
        let out = apply_loop_filter(
            &mut own,
            &LoopFilter::default(),
            |_| false,
            |_| None,
            |p| (p == "/lynx/Starter Beat.wav").then(|| "Starter Beat".to_string()),
            |_| None,
            true,
            true,
            false,
            100,
        );
        assert!(!out.rows[0].length_pending);
        assert!(out.unread.is_empty());
    }

    #[test]
    fn analysis_fills_the_row_before_filtering() {
        let mut loops = vec![loop_info("/s/Beat.wav")];
        let out = apply_loop_filter(
            &mut loops,
            &LoopFilter::default(),
            |_| false,
            |p| {
                (p == "/s/Beat.wav").then(|| LoopAnalysis { whole_beats: true, bpm: 128.0, key: Some((9, true)) })
            },
            |_| None,
            |_| None,
            false,
            true,
            false,
            100,
        );
        assert_eq!((loops[0].tempo, loops[0].key_root, loops[0].scale), (128.0, 9, LoopScale::Minor));
        assert_eq!(out.rows[0].detail, "128  \u{b7}  Am");
        // the filter sees the filled tempo
        let f = LoopFilter { tempo_min: 127.0, tempo_max: 129.0, ..LoopFilter::default() };
        let mut loops = vec![loop_info("/s/Beat.wav")];
        let out = apply_loop_filter(
            &mut loops,
            &f,
            |_| false,
            |_| Some(LoopAnalysis { whole_beats: true, bpm: 128.0, key: None }),
            |_| None,
            |_| None,
            false,
            true,
            false,
            100,
        );
        assert_eq!(out.rows.len(), 1);
    }

    #[test]
    fn messages_follow_the_rows() {
        let mut none: Vec<LoopKeywordInfo> = Vec::new();
        let out = filtered(&mut none, &LoopFilter::default(), &[], false, false, false, 100);
        assert_eq!(out.message, tr("Looking for loops..."));
        assert_eq!(out.items_line, "0 items  \u{b7}  indexing...");
        let mut loops = sample_loops();
        let f = LoopFilter { keywords: vec!["nonsense".into()], ..LoopFilter::default() };
        let out = filtered(&mut loops, &f, &[], false, true, false, 100);
        assert!(out.rows.is_empty());
        assert_eq!(out.message, tr("No loop matches these keywords."));
        let out = filtered(&mut loops, &LoopFilter::default(), &[], false, true, true, 100);
        assert_eq!(out.message, "");
        assert_eq!(out.items_line, "6 items  \u{b7}  the first 100 files searched");
    }
}
