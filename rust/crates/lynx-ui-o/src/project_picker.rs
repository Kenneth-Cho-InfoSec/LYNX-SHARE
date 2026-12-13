//! Non-drawing logic of `src/ui/ProjectPickerView.cpp` (FL's Project picker, Ctrl+F8): the tiles the project's
//! patterns and channels make, their order, sizes and search, FL's row packing (from `core/PickerView.h`) and the tab
//! layout. The window, the backdrop capture and the painting stay with the host.

use crate::geom::{Point, Rect};
use lynx_core::song::pattern::Pattern;
use lynx_core::song::{ChannelDef, InstrumentKind, Song};

// FL's Project picker at 100 %: the Plugin picker's form and box, a pattern tile 188 × 106 (2 more than its picture),
// a sample channel 39 px tall, a generator its plugin's picture 64 px tall.
pub const EDGE_X: i32 = 32;
pub const EDGE_TOP: i32 = 56;
pub const EDGE_BOTTOM: i32 = 96;
pub const HALVES_GAP: i32 = 80;
pub const TILE_GAP: i32 = 8;
pub const ROW_GAP: i32 = 24;
pub const PATTERN_W: i32 = 186;
pub const PATTERN_H: i32 = 104;
pub const SAMPLE_H: i32 = 37;
pub const SAMPLE_MIN_W: i32 = 50;
pub const SAMPLE_MAX_W: i32 = 190;
pub const GENERATOR_H: i32 = 64;
pub const GENERATOR_MAX_W: i32 = 128;
/// A sample channel's width for its sound's length: FL's widths against the samples' lengths.
pub const SAMPLE_PIXELS_PER_SECOND: f64 = 60.0;

// --- FL's row packing (core/PickerView.h, round 175b) --------------------------------------------------------------

/// A tile to pack: its picture (the tile is 2 px bigger).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct PackTile {
    pub w: i32,
    pub h: i32,
    /// In the shown tab.
    pub shown: bool,
    /// A generator (the single-tile row quirk).
    pub generator: bool,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Packed {
    pub x: i32,
    pub y: i32,
    pub w: i32,
    pub h: i32,
    pub row: i32,
    pub row_height: i32,
    pub shown: bool,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct PackBox {
    pub left: i32,
    pub top: i32,
    pub right: i32,
    pub bottom: i32,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct PackResult {
    pub tiles: Vec<Packed>,
    /// Rows used.
    pub rows: i32,
    /// Max (tile bottom + 2 × its row height): where FL's tab strip may go.
    pub reach: i32,
}

/// Delphi's `Round`: halves to even.
pub fn round_fl(v: f64) -> i32 {
    v.round_ties_even() as i32
}

#[allow(clippy::too_many_arguments)]
fn finish_row(
    row_items: &[usize],
    input: &[PackTile],
    tiles: &mut [Packed],
    box_: PackBox,
    gap: i32,
    spread_max: i32,
    is_last: bool,
    row: i32,
    row_top: i32,
    x: i32,
    cx: &mut [f64],
    cy: &mut [f64],
    total: &mut i32,
) -> i32 {
    let mut row_h = 0;
    let mut n = 0;
    for &i in row_items {
        if input[i].shown {
            row_h = row_h.max(tiles[i].h);
            n += 1;
        }
    }
    for &i in row_items {
        if input[i].shown {
            let t = &mut tiles[i];
            cy[i] = round_fl(row_top as f64 + row_h as f64 * 0.5) as f64;
            *total = (*total).max(round_fl(cy[i] + t.h as f64 * 0.5));
            t.row_height = row_h;
        }
    }
    if n > 0 {
        let mut dx = (box_.right - (x - gap)) as f64 / (n - 1).max(1) as f64;
        let mut start = box_.left as f64;
        if n == 1 {
            if is_last && row == 0 {
                start += dx * 0.5;
            } else if row_items.last().is_some_and(|&i| input[i].generator) {
                start += dx;
            }
        } else if is_last && row == 0 && dx > spread_max as f64 {
            start += (n - 1) as f64 * (dx - spread_max as f64) * 0.5;
            dx = spread_max as f64;
        }
        for &i in row_items {
            if input[i].shown {
                let w = tiles[i].w;
                let l = round_fl(start);
                cx[i] = round_fl((l + l + w) as f64 * 0.5) as f64;
                start += w as f64 + gap as f64 + dx;
            }
        }
    }
    row_h
}

/// FL's packing: rows of tiles at their pictures' sizes, spread over the box, centred, rows stacked.
pub fn pack_rows(input: &[PackTile], box_: PackBox, gap: i32, row_gap_max: i32, spread_max: i32) -> PackResult {
    let mut out = PackResult { tiles: vec![Packed::default(); input.len()], ..Default::default() };
    let mut cx = vec![0.0f64; input.len()];
    let mut cy = vec![0.0f64; input.len()];
    let mut x = box_.left;
    let mut row_top = 0;
    let mut row = 0;
    let mut total = 0;
    let mut row_items: Vec<usize> = Vec::new();

    for i in 0..input.len() {
        if input[i].shown {
            out.tiles[i].w = input[i].w + 2;
            out.tiles[i].h = input[i].h + 2;
            if box_.right < x + out.tiles[i].w {
                row_top += finish_row(&row_items, input, &mut out.tiles, box_, gap, spread_max, false, row, row_top, x, &mut cx, &mut cy, &mut total);
                row_items.clear();
                x = box_.left;
                row += 1;
            }
            out.tiles[i].row = row;
            out.tiles[i].shown = true;
            x += out.tiles[i].w + gap;
        }
        row_items.push(i);
    }
    finish_row(&row_items, input, &mut out.tiles, box_, gap, spread_max, true, row, row_top, x, &mut cx, &mut cy, &mut total);

    let mut spare = (box_.bottom - box_.top) - total;
    let mut row_gap = 0;
    if row > 0 {
        row_gap = row_gap_max.min(spare / row);
        spare -= row_gap * row;
    }
    let y0 = box_.top + spare / 2;
    for i in 0..input.len() {
        if !out.tiles[i].shown {
            continue;
        }
        let centre_x = cx[i] as i32;
        let centre_y = round_fl(cy[i] + y0 as f64 + out.tiles[i].row as f64 * row_gap as f64);
        out.tiles[i].x = centre_x - out.tiles[i].w / 2;
        out.tiles[i].y = centre_y - out.tiles[i].h / 2;
        out.reach = out.reach.max(out.tiles[i].y + out.tiles[i].h + out.tiles[i].row_height * 2);
    }
    out.rows = row + 1;
    out
}

/// The tab strip's row: just under the tiles (their reach + 80), at most the form's height; the tabs' centre line is
/// half the tallest tab + 21 above it.
pub fn tab_centre_y(reach: i32, form_height: i32, tab_height: i32, ui_scale: f64) -> i32 {
    let base = form_height.min(reach + round_fl(80.0 * ui_scale));
    base - (tab_height / 2 + round_fl(21.0 * ui_scale))
}

/// Case-insensitive substring match of a picker search.
pub fn name_matches(query: &str, name: &str) -> bool {
    query.is_empty() || name.to_ascii_uppercase().contains(&query.to_ascii_uppercase())
}

/// Where the pointed-at tile jumps as the text changes: the first name that starts with it, else the last that
/// contains it; -1 = none.
pub fn search_jump(query: &str, names: &[String]) -> i32 {
    if query.is_empty() {
        return -1;
    }
    let q = query.to_ascii_uppercase();
    let mut last = -1;
    for (i, n) in names.iter().enumerate() {
        let n = n.to_ascii_uppercase();
        if n.starts_with(&q) {
            return i as i32;
        }
        if n.contains(&q) {
            last = i as i32;
        }
    }
    last
}

// --- the project's tiles ------------------------------------------------------------------------------------------

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TileKind {
    Pattern,
    Add,
    Sample,
    Generator,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Tile {
    pub kind: Option<TileKind>,
    /// Pattern or channel index.
    pub index: i32,
    pub name: String,
    /// The label under the tile pointed at: name, then its length / plugin.
    pub detail: String,
    pub colour: u32,
    /// The channels a pattern plays / the patterns a channel plays in.
    pub related: Vec<i32>,
    /// The picture (packing adds 2).
    pub w: i32,
    pub h: i32,
    /// Shown (empty = not in the tab).
    pub bounds: Rect,
    pub row_height: i32,
    pub matching: bool,
    /// The current pattern / the selected channel.
    pub current: bool,
}

impl Tile {
    fn new(kind: TileKind) -> Self {
        Self { kind: Some(kind), matching: true, ..Default::default() }
    }

    /// A pattern or add tile (the left half).
    pub fn left(&self) -> bool {
        matches!(self.kind, Some(TileKind::Pattern | TileKind::Add))
    }
}

/// The pattern's length in whole bars (at least one).
pub fn pattern_bars(song: &Song, pattern: usize) -> i32 {
    let meter = song.meter();
    let p = &song.patterns[pattern];
    (p.effective_length(meter) as f64 / meter.bar().max(1) as f64).ceil() as i32
}

/// The channels a pattern's notes use, in their order, once each.
pub fn related_channels(pattern: &Pattern) -> Vec<i32> {
    let mut out = Vec::new();
    for n in pattern.notes.iter() {
        if !out.contains(&n.channel) {
            out.push(n.channel);
        }
    }
    out
}

/// The patterns a channel's notes play in.
pub fn related_patterns(song: &Song, channel: i32) -> Vec<i32> {
    let mut out = Vec::new();
    for (p, pattern) in song.patterns.iter().enumerate() {
        if pattern.notes.iter().any(|n| n.channel == channel) {
            out.push(p as i32);
        }
    }
    out
}

/// One pattern tile.
pub fn pattern_tile(song: &Song, pattern: usize, colour: u32) -> Tile {
    let p = &song.patterns[pattern];
    let bars = pattern_bars(song, pattern);
    let mut t = Tile::new(TileKind::Pattern);
    t.index = pattern as i32;
    t.name = p.name.clone();
    t.colour = colour;
    t.w = PATTERN_W;
    t.h = PATTERN_H;
    t.current = pattern as i32 == song.current_pattern;
    t.detail = if bars == 1 { "1 bar".into() } else { format!("{bars} bars") };
    t.related = related_channels(p);
    t
}

/// FL's last tile: the pattern a click adds, named as the next one would be.
pub fn add_tile(song: &Song) -> Tile {
    let mut t = Tile::new(TileKind::Add);
    t.name = format!("Pattern {}", song.patterns.len() as i32 + 1);
    t.detail = "Find first empty".into();
    t.colour = 0xff4b_525a;
    t.w = PATTERN_W;
    t.h = PATTERN_H;
    t
}

/// FL's label for a channel: its plugin ("Audio Clip", "Harmless"...). `generator_label` finds a built-in
/// generator's label by its instrument kind (the generator catalog's entry, excluding folder 3).
pub fn channel_detail(channel: &ChannelDef, generator_label: impl Fn(InstrumentKind) -> Option<String>) -> String {
    match channel.instrument {
        InstrumentKind::AudioClip => "Audio Clip".into(),
        InstrumentKind::Sampler => "Sampler".into(),
        InstrumentKind::Plugin if !channel.plugin.name.is_empty() => channel.plugin.name.clone(),
        kind => generator_label(kind).unwrap_or_default(),
    }
}

/// A sample channel's width: its sound at 60 px a second, but at least its name, in 50..190.
pub fn sample_tile_width(seconds: Option<f64>, name_width: i32) -> i32 {
    let from_sound = seconds.filter(|s| *s > 0.0).map(|s| (s * SAMPLE_PIXELS_PER_SECOND).round() as i32).unwrap_or(0);
    (from_sound.max(name_width + 26)).clamp(SAMPLE_MIN_W, SAMPLE_MAX_W)
}

/// A generator tile's size: its picture 64 px tall (at most 128 wide), else its name in 50..190 by 37.
pub fn generator_tile_size(picture_w: i32, picture_h: i32, name_width: i32) -> (i32, i32) {
    if picture_w > 0 && picture_h > 0 {
        let k = GENERATOR_H as f64 / picture_h.max(1) as f64;
        (((picture_w as f64 * k).round() as i32).min(GENERATOR_MAX_W).max(1), GENERATOR_H)
    } else {
        ((name_width + 16).clamp(SAMPLE_MIN_W, SAMPLE_MAX_W), SAMPLE_H)
    }
}

/// One channel tile. `sample_seconds`: the loaded sample's length (none: not loaded); `picture`: its plugin
/// picture's size (empty: none); `text_width`: the host font's width of a name.
pub fn channel_tile(
    song: &Song,
    channel: usize,
    selected_channel: i32,
    sample_seconds: Option<f64>,
    picture: (i32, i32),
    text_width: impl Fn(&str) -> i32,
    generator_label: impl Fn(InstrumentKind) -> Option<String>,
) -> Tile {
    let ch = &song.channels[channel];
    let mut t = Tile::default();
    t.index = channel as i32;
    t.name = ch.name.clone();
    t.colour = if ch.colour != 0 { ch.colour } else { 0xff5f_6b74 };
    t.current = channel as i32 == selected_channel;
    t.related = related_patterns(song, channel as i32);
    t.detail = channel_detail(ch, generator_label);
    let name_w = text_width(&t.name);
    if matches!(ch.instrument, InstrumentKind::Sampler | InstrumentKind::AudioClip) {
        t.kind = Some(TileKind::Sample);
        t.w = sample_tile_width(sample_seconds, name_w);
        t.h = SAMPLE_H;
    } else {
        t.kind = Some(TileKind::Generator);
        let (w, h) = generator_tile_size(picture.0, picture.1, name_w);
        t.w = w;
        t.h = h;
    }
    t.matching = true;
    t
}

/// FL: the sample channels first, the generators in the last rows (a stable partition).
pub fn order_tiles(tiles: &mut [Tile]) {
    tiles.sort_by_key(|t| t.kind == Some(TileKind::Generator));
}

/// A waveform's one peak per pixel column (64 samples at most per column).
pub fn peaks_of(left: &[f32], columns: i32) -> Vec<f32> {
    let columns = columns.max(1);
    let mut out = vec![0.0f32; columns as usize];
    let frames = left.len();
    if frames == 0 {
        return out;
    }
    for x in 0..columns {
        let from = frames * x as usize / columns as usize;
        let to = (frames * (x as usize + 1) / columns as usize).max(from + 1);
        let mut peak = 0.0f32;
        let stride = ((to - from) / 64).max(1);
        let mut i = from;
        while i < to && i < frames {
            peak = peak.max(left[i].abs());
            i += stride;
        }
        out[x as usize] = peak.min(1.0);
    }
    out
}

// --- the shown view -----------------------------------------------------------------------------------------------

/// The picker's state: tiles, the tab (0 All, 1 Patterns, 2 Channels), the search and the pointed-at tile.
#[derive(Clone, Debug, Default)]
pub struct Picker {
    pub tiles: Vec<Tile>,
    pub tab: i32,
    pub search: String,
    pub hover: i32,
    pub strip_reach: i32,
    pub strip_for: (i32, i32),
    pub width: i32,
    pub height: i32,
}

impl Picker {
    pub fn new(tiles: Vec<Tile>) -> Self {
        Self { tiles, hover: -1, ..Default::default() }
    }

    pub fn resize(&mut self, width: i32, height: i32) {
        self.width = width;
        self.height = height;
        self.layout();
    }

    fn pack(&mut self, which: i32, reach: &mut i32) {
        let all = PackBox { left: EDGE_X, top: EDGE_TOP, right: self.width - EDGE_X, bottom: self.height - EDGE_BOTTOM };
        let half = ((all.right - all.left) - HALVES_GAP) / 2;
        let mut left_box = all;
        let mut right_box = all;
        if which != 1 {
            left_box.right = all.left + half;
        }
        if which != 2 {
            right_box.left = all.right - half;
        }
        for left in [true, false] {
            let mut ids = Vec::new();
            let mut input = Vec::new();
            for (i, t) in self.tiles.iter().enumerate() {
                if t.left() == left {
                    let shown = (which == 0 || (which == 1) == left) && t.matching;
                    input.push(PackTile { w: t.w, h: t.h, shown, generator: t.kind == Some(TileKind::Generator) });
                    ids.push(i);
                }
            }
            let r = pack_rows(&input, if left { left_box } else { right_box }, TILE_GAP, ROW_GAP, 32);
            *reach = (*reach).max(r.reach);
            for (k, &id) in ids.iter().enumerate() {
                let p = r.tiles[k];
                let t = &mut self.tiles[id];
                t.bounds = if p.shown { Rect::new(p.x, p.y, p.w, p.h) } else { Rect::default() };
                t.row_height = p.row_height;
            }
        }
    }

    fn layout(&mut self) {
        if self.width <= 0 || self.height <= 0 {
            return;
        }
        if self.strip_for != (self.width, self.height) {
            let mut reach = 0;
            self.pack(0, &mut reach);
            self.strip_reach = reach;
            self.strip_for = (self.width, self.height);
        }
        let mut unused = 0;
        let tab = self.tab;
        self.pack(tab, &mut unused);
    }

    pub fn show_tab(&mut self, tab: i32) {
        if tab == self.tab {
            return;
        }
        self.tab = tab;
        self.hover = -1;
        self.layout();
    }

    /// The typed search (at most 70 characters): filters the tiles and points at the matching one.
    pub fn set_search(&mut self, text: &str) {
        self.search = text.chars().take(70).collect();
        let query = self.search.clone();
        for t in &mut self.tiles {
            t.matching = query.is_empty() || name_matches(&query, &t.name);
        }
        self.hover = -1;
        self.layout();
        if !query.is_empty() {
            let shown: Vec<&Tile> = self.tiles.iter().filter(|t| !t.bounds.is_empty()).collect();
            let names: Vec<String> = shown.iter().map(|t| t.name.clone()).collect();
            let index: Vec<usize> =
                self.tiles.iter().enumerate().filter(|(_, t)| !t.bounds.is_empty()).map(|(i, _)| i).collect();
            let k = search_jump(&query, &names);
            if k >= 0 {
                self.hover = index[k as usize] as i32;
            }
        }
    }

    /// The tile under a point: the pointed-at one first, else the last drawn.
    pub fn tile_at(&self, p: Point) -> i32 {
        let hover = self.hover;
        if hover >= 0 && (hover as usize) < self.tiles.len() && self.tiles[hover as usize].bounds.contains(p) {
            return hover;
        }
        for i in (0..self.tiles.len()).rev() {
            if self.tiles[i].bounds.contains(p) {
                return i as i32;
            }
        }
        -1
    }

    /// Up / Down: the next / previous shown and matching tile, wrapping.
    pub fn step(&mut self, delta: i32) {
        let order: Vec<i32> = self
            .tiles
            .iter()
            .enumerate()
            .filter(|(_, t)| !t.bounds.is_empty() && t.matching)
            .map(|(i, _)| i as i32)
            .collect();
        if order.is_empty() {
            return;
        }
        let at = order.iter().position(|&i| i == self.hover);
        let k = match at {
            None => if delta > 0 { 0 } else { order.len() as i32 - 1 },
            Some(at) => (at as i32 + delta + order.len() as i32) % order.len() as i32,
        };
        self.hover = order[k as usize];
    }

    /// The tabs' rectangles (All at 26 px, Patterns and Channels at 19), centred as one group.
    pub fn tab_rect(&self, i: usize, label_widths: &[i32; 3]) -> Rect {
        let cy = tab_centre_y(self.strip_reach, self.height, 32, 1.0);
        let widths = [label_widths[0] + 8, label_widths[1] + 8, label_widths[2] + 8];
        let total = widths[0] + 30 + widths[1] + 30 + widths[2];
        let mut x = self.width / 2 - total / 2;
        for w in &widths[..i] {
            x += w + 30;
        }
        Rect::new(x, cy - 16, widths[i], 32)
    }

    pub fn tab_at(&self, p: Point, label_widths: &[i32; 3]) -> i32 {
        for i in 0..3 {
            if self.tab_rect(i, label_widths).expanded(4, 8).contains(p) {
                return i as i32;
            }
        }
        -1
    }

    pub fn tab_label(i: i32) -> &'static str {
        match i {
            0 => "All",
            1 => "Patterns",
            _ => "Channels",
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rounds_halves_to_even() {
        assert_eq!(round_fl(0.5), 0);
        assert_eq!(round_fl(1.5), 2);
        assert_eq!(round_fl(2.5), 2);
        assert_eq!(round_fl(-0.5), 0);
    }

    #[test]
    fn packing_spreads_and_wraps() {
        let input = [PackTile { w: 100, h: 20, shown: true, generator: false }, PackTile { w: 100, h: 20, shown: true, generator: false }];
        let box_ = PackBox { left: 0, top: 0, right: 240, bottom: 60 };
        let r = pack_rows(&input, box_, 8, 16, 32);
        assert_eq!(r.tiles.len(), 2);
        // both on one row (102 + 8 + 102 = 212 <= 240), spread: the first at the left, the last at the right
        assert_eq!(r.tiles[0].row, 0);
        assert_eq!(r.tiles[1].row, 0);
        assert_eq!(r.tiles[0].x, 0);
        assert_eq!(r.tiles[1].x, 138);
        assert_eq!(r.tiles[0].w, 102);
        // one row with room to spare: gaps at most 32
        let wide = PackBox { left: 0, top: 0, right: 400, bottom: 60 };
        let r = pack_rows(&input, wide, 8, 16, 32);
        assert_eq!(r.tiles[1].x - r.tiles[0].x, 102 + 8 + 32);
        // a tile that would pass the right edge starts a new row
        let small = PackBox { left: 0, top: 0, right: 150, bottom: 200 };
        let r = pack_rows(&input, small, 8, 16, 32);
        assert_eq!(r.tiles[0].row, 0);
        assert_eq!(r.tiles[1].row, 1);
        assert_eq!(r.rows, 2);
        // hidden tiles take no room
        let hidden = [PackTile { w: 10, h: 10, shown: false, generator: false }, PackTile { w: 10, h: 10, shown: true, generator: false }];
        let r = pack_rows(&hidden, PackBox { left: 0, top: 0, right: 100, bottom: 50 }, 8, 16, 32);
        assert!(!r.tiles[0].shown && r.tiles[1].shown);
    }

    #[test]
    fn tab_strip_row() {
        // reach 100, form 800: base 180, tabs 32 tall -> 180 - (16 + 21)
        assert_eq!(tab_centre_y(100, 800, 32, 1.0), 143);
        // the form's height caps it
        assert_eq!(tab_centre_y(1000, 200, 32, 1.0), 163);
    }

    #[test]
    fn search_matching_and_jump() {
        assert!(name_matches("", "Kick"));
        assert!(name_matches("ki", "Kick"));
        assert!(name_matches("K", "kick"));
        assert!(!name_matches("sn", "Kick"));
        let names = vec!["Kick".to_owned(), "Snare".to_owned(), "Kick 2".to_owned(), "Clap".to_owned()];
        assert_eq!(search_jump("", &names), -1);
        assert_eq!(search_jump("ki", &names), 0); // starts with it
        assert_eq!(search_jump("ck", &names), 2); // the last that contains it
        assert_eq!(search_jump("zz", &names), -1);
    }

    #[test]
    fn tile_sizes() {
        assert_eq!(sample_tile_width(None, 10), 50);
        assert_eq!(sample_tile_width(None, 40), 66);
        assert_eq!(sample_tile_width(Some(1.0), 10), 60);
        assert_eq!(sample_tile_width(Some(100.0), 10), 190); // capped
        assert_eq!(sample_tile_width(Some(0.0), 10), 50);
        assert_eq!(generator_tile_size(0, 0, 30), (50, SAMPLE_H));
        assert_eq!(generator_tile_size(0, 0, 100), (116, SAMPLE_H));
        assert_eq!(generator_tile_size(128, 64, 0), (128, GENERATOR_H));
        assert_eq!(generator_tile_size(64, 128, 0), (32, GENERATOR_H));
        assert_eq!(generator_tile_size(1000, 64, 0), (GENERATOR_MAX_W, GENERATOR_H));
    }

    #[test]
    fn peaks_one_per_column() {
        let left = [0.0f32, -0.5, 0.25, 1.0, -1.0, 0.0];
        let p = peaks_of(&left, 3);
        assert_eq!(p.len(), 3);
        assert_eq!(p, vec![0.5, 1.0, 1.0]); // the last column is clamped to 1
        assert_eq!(peaks_of(&[], 2), vec![0.0, 0.0]);
        assert_eq!(peaks_of(&left, 0).len(), 1);
    }

    #[test]
    fn tiles_order_and_hit_test() {
        let mut tiles = vec![
            Tile { kind: Some(TileKind::Pattern), index: 0, ..Default::default() },
            Tile { kind: Some(TileKind::Generator), index: 1, ..Default::default() },
            Tile { kind: Some(TileKind::Sample), index: 2, ..Default::default() },
            Tile { kind: Some(TileKind::Add), index: 3, ..Default::default() },
        ];
        order_tiles(&mut tiles);
        let kinds: Vec<_> = tiles.iter().map(|t| t.kind).collect();
        assert_eq!(
            kinds,
            vec![Some(TileKind::Pattern), Some(TileKind::Sample), Some(TileKind::Add), Some(TileKind::Generator)]
        );
        // the pointed-at tile wins, else the last drawn
        let mut p = Picker::new(tiles);
        p.tiles[0].bounds = Rect::new(0, 0, 10, 10);
        p.tiles[1].bounds = Rect::new(0, 0, 10, 10);
        assert_eq!(p.tile_at(Point::new(5, 5)), 1);
        p.hover = 0;
        assert_eq!(p.tile_at(Point::new(5, 5)), 0);
        assert_eq!(p.tile_at(Point::new(50, 50)), -1);
    }
}
