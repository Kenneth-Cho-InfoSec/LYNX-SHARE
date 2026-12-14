//! Port of the JUCE-free logic of `src/ui/PluginPickerView.cpp` and `core/PickerView.h`: the
//! tile size within FL's picture budget, the search that dims tiles and jumps the pointer, the
//! tab order and the keyboard helpers. Building the tiles, loading pictures and drawing are
//! host glue.

use crate::thumbs::{MAX_HEIGHT, MAX_WIDTH, PICTURE_SCALE};

/// The search box keeps this many characters.
pub const MAX_SEARCH: usize = 70;

/// The list's star column width and column count (Name, Vendor, Format, Bits, Category).
pub const STAR_WIDTH: i32 = 26;
pub const COLUMN_COUNT: i32 = 5;

/// The x/y/w/h of list column `index` (0 = Name … 4 = Category) inside `width` × `height`.
/// `bits` is false where 32-bit plugins do not run (Windows x64 only): the Bits column has no width.
pub fn list_column(index: i32, width: i32, height: i32, bits: bool) -> (i32, i32, i32, i32) {
    let with_bits = [0.0f32, 0.38, 0.58, 0.76, 0.83, 1.0];
    let without_bits = [0.0f32, 0.40, 0.62, 0.81, 0.81, 1.0];
    let splits = if bits { &with_bits } else { &without_bits };
    let i = index.clamp(0, COLUMN_COUNT - 1) as usize;
    let rest = (width - STAR_WIDTH) as f32;
    let x0 = STAR_WIDTH + (rest * splits[i]) as i32;
    let x1 = STAR_WIDTH + (rest * splits[i + 1]) as i32;
    (x0 + 6, 0, (x1 - x0 - 8).max(0), height)
}

/// A picture's size fitted into the picker's budget (FL: half the editor, at most 258 × 128),
/// never enlarged. (0, 0) for an empty size.
pub fn budgeted(width: i32, height: i32) -> (i32, i32) {
    if width <= 0 || height <= 0 {
        return (0, 0);
    }
    let k = (PICTURE_SCALE as f64)
        .min(MAX_WIDTH as f64 / width as f64)
        .min(MAX_HEIGHT as f64 / height as f64);
    (
        ((width as f64 * k).round() as i32).max(1),
        ((height as f64 * k).round() as i32).max(1),
    )
}

fn upper_ascii(s: &str) -> String {
    s.chars().map(|c| c.to_ascii_uppercase()).collect()
}

/// FL's search: the typed text anywhere in the name, ignoring case (ASCII); an empty query
/// matches. The tiles that do not match are dimmed, not removed.
pub fn name_matches(query: &str, name: &str) -> bool {
    query.is_empty() || upper_ascii(name).contains(&upper_ascii(query))
}

/// Where the pointed-at tile jumps as the text changes: the first name (in the list's order)
/// that starts with it, else the last one that contains it; -1 = none.
pub fn search_jump(query: &str, names: &[String]) -> i32 {
    if query.is_empty() {
        return -1;
    }
    let q = upper_ascii(query);
    let mut last = -1;
    for (i, name) in names.iter().enumerate() {
        let n = upper_ascii(name);
        if n.starts_with(&q) {
            return i as i32;
        }
        if n.contains(&q) {
            last = i as i32;
        }
    }
    last
}

/// The tab order: `first` (the generators) first, `last` ("All") last, the rest by name
/// ignoring case; exact duplicates removed.
pub fn order_tabs(names: Vec<String>, first: &str, last: &str) -> Vec<String> {
    let rank = |n: &str| if n == first { 0 } else if n == last { 2 } else { 1 };
    let mut names = names;
    names.sort_by(|a, b| {
        rank(a)
            .cmp(&rank(b))
            .then_with(|| a.to_lowercase().cmp(&b.to_lowercase()))
    });
    names.dedup();
    names
}

/// Ctrl+Backspace: the trailing spaces, then back to the previous space (the space stays).
pub fn drop_last_word(text: &str) -> String {
    let mut t = text;
    while t.ends_with(' ') {
        t = &t[..t.len() - 1];
    }
    while !t.is_empty() && !t.ends_with(' ') {
        t = &t[..t.len() - 1];
    }
    t.to_owned()
}

/// Up / Down and Ctrl+wheel: the next / previous usable entry, wrapping around; `at` < 0 starts
/// before the first (down) or after the last (up). -1 when none is usable.
pub fn step_wrapping(usable: &[bool], at: i32, delta: i32) -> i32 {
    let n = usable.len() as i32;
    if n == 0 || delta == 0 {
        return at;
    }
    let mut k = if at < 0 { if delta > 0 { -1 } else { n } } else { at };
    let dir = if delta > 0 { 1 } else { -1 };
    for _ in 0..delta.abs() {
        let mut tries = 0;
        loop {
            k = ((k + dir) % n + n) % n;
            if usable[k as usize] {
                break;
            }
            tries += 1;
            if tries >= n {
                return -1;
            }
        }
    }
    k
}

// --- the tab strip and the tile flow (round 169k) ----------------------------------------------------

/// The tab strip: generator categories, "All", effect categories (each list in the picker's
/// order, empty ones left out by the caller).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Tabs {
    pub generators: Vec<String>,
    pub effects: Vec<String>,
}

impl Tabs {
    pub fn count(&self) -> i32 {
        (self.generators.len() + self.effects.len()) as i32 + 1
    }
    /// The "All" tab's index (after the generator categories).
    pub fn all(&self) -> i32 {
        self.generators.len() as i32
    }
    pub fn is_generator(&self, tab: i32) -> bool {
        tab >= 0 && tab < self.all()
    }
    pub fn is_effect(&self, tab: i32) -> bool {
        tab > self.all() && tab < self.count()
    }
    pub fn name(&self, tab: i32) -> &str {
        if self.is_generator(tab) {
            &self.generators[tab as usize]
        } else if self.is_effect(tab) {
            &self.effects[(tab - self.all() - 1) as usize]
        } else {
            "All"
        }
    }
}

/// The wheel: one tab per notch, down (negative delta) to the right; it stops at both ends.
pub fn step_tab(tabs: &Tabs, tab: i32, notches_down: i32) -> i32 {
    (tab + notches_down).clamp(0, tabs.count() - 1)
}

/// Tiles flowing in rows: the largest tile width tried.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Flow {
    pub tile_width: i32,
    pub tile_height: i32,
    pub columns: i32,
    pub rows: i32,
}

/// The largest tile width (from `max_width` down to `min_width`, in steps of 4, `aspect` =
/// height / width) at which `n` tiles fit in `width` × `height` with `gap` between them. When even
/// the smallest size does not fit, the smallest size (the caller scrolls).
pub fn fit_tiles(n: i32, width: i32, height: i32, gap: i32, min_width: i32, max_width: i32, aspect: f64) -> Flow {
    let mut f = Flow::default();
    if n <= 0 || width <= 0 || height <= 0 {
        return f;
    }
    let mut w = min_width.max(max_width);
    while w >= min_width {
        let h = ((w as f64 * aspect) as i32).max(1);
        let columns = ((width + gap) / (w + gap)).max(1);
        let rows = (n + columns - 1) / columns;
        f = Flow { tile_width: w, tile_height: h, columns, rows };
        if rows * h + (rows - 1) * gap <= height {
            return f;
        }
        w -= 4;
    }
    f
}

// --- FL's tile packing (round 175b) ------------------------------------------------------------------

/// One tile to pack: its picture's size (the tile is 2 px bigger), whether it is in the shown tab
/// and whether it is a generator (FL's single-row quirk).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct PackTile {
    pub w: i32,
    pub h: i32,
    pub shown: bool,
    pub generator: bool,
}

/// A packed tile: the picture + 2, top-left; empty when not shown.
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
    pub rows: i32,
    /// max (tile bottom + 2 × its row height): where FL's tab strip may go
    pub reach: i32,
}

/// Delphi's Round: halves to even.
fn round_fl(v: f64) -> i32 {
    v.round_ties_even() as i32
}

/// FL's row packing: tiles left to right with a gap, a new row past the right edge; rows as tall
/// as their tallest tile; a finished row spread over the whole width (with FL's exceptions for a
/// single tile and the only row), the rows stacked with at most `row_gap_max` and the block
/// centred in the box.
pub fn pack_rows(input: &[PackTile], bx: PackBox, gap: i32, row_gap_max: i32, spread_max: i32) -> PackResult {
    let mut out = PackResult { tiles: vec![Packed::default(); input.len()], ..Default::default() };
    let mut cx = vec![0.0f64; input.len()];
    let mut cy = vec![0.0f64; input.len()];

    // 1. rows: a shown tile that would pass the right edge starts a new one
    let mut groups: Vec<(Vec<usize>, i32)> = Vec::new(); // (tiles, x after the last tile + gap)
    let mut current: Vec<usize> = Vec::new();
    let mut x = bx.left;
    for (i, t) in input.iter().enumerate() {
        let mut tile = Packed::default();
        if t.shown {
            tile.w = t.w + 2;
            tile.h = t.h + 2;
            if bx.right < x + tile.w {
                groups.push((std::mem::take(&mut current), x));
                x = bx.left;
            }
            x += tile.w + gap;
        }
        out.tiles[i] = tile;
        current.push(i);
    }
    groups.push((current, x));

    // 2. each row: centres, the height, and the horizontal spread
    let mut row_top = 0;
    let mut total = 0;
    for (row, (items, end)) in groups.iter().enumerate() {
        let mut row_h = 0;
        let mut n = 0;
        for &i in items {
            if input[i].shown {
                row_h = row_h.max(out.tiles[i].h);
                n += 1;
            }
        }
        for &i in items {
            if input[i].shown {
                cy[i] = round_fl(row_top as f64 + row_h as f64 * 0.5) as f64;
                total = total.max(round_fl(cy[i] + out.tiles[i].h as f64 * 0.5));
                out.tiles[i].row_height = row_h;
                out.tiles[i].row = row as i32;
                out.tiles[i].shown = true;
            }
        }
        if n > 0 {
            let last = row + 1 == groups.len();
            let mut dx = (bx.right - (end - gap)) as f64 / (n - 1).max(1) as f64;
            let mut start = bx.left as f64;
            if n == 1 {
                if last && row == 0 {
                    start += dx * 0.5;
                } else if items.last().is_some_and(|&i| input[i].generator) {
                    start += dx;
                }
            } else if last && row == 0 && dx > spread_max as f64 {
                start += (n - 1) as f64 * (dx - spread_max as f64) * 0.5;
                dx = spread_max as f64;
            }
            for &i in items {
                if input[i].shown {
                    let w = out.tiles[i].w;
                    let l = round_fl(start);
                    cx[i] = round_fl((l + l + w) as f64 * 0.5) as f64;
                    start += w as f64 + gap as f64 + dx;
                }
            }
        }
        row_top += row_h;
    }

    // 3. the rows stacked, the block centred
    let rows = groups.len() as i32;
    let mut spare = (bx.bottom - bx.top) - total;
    let mut row_gap = 0;
    if rows > 1 {
        row_gap = row_gap_max.min(spare / (rows - 1));
        spare -= row_gap * (rows - 1);
    }
    let y0 = bx.top + spare / 2;
    for i in 0..input.len() {
        let (shown, w, h, row, row_height) = {
            let t = &out.tiles[i];
            (t.shown, t.w, t.h, t.row, t.row_height)
        };
        if !shown {
            continue;
        }
        let centre_x = cx[i] as i32;
        let centre_y = round_fl(cy[i] + y0 as f64 + row as f64 * row_gap as f64);
        out.tiles[i].x = centre_x - w / 2;
        out.tiles[i].y = centre_y - h / 2;
        out.reach = out.reach.max(out.tiles[i].y + h + row_height * 2);
    }
    out.rows = rows;
    out
}

/// The tab labels' font size: the largest from 19 down to 12 (× the UI scale) at which the
/// labels, each with 2 × the size around it, fit in `room`. `text_width(size)` is the labels'
/// summed width at that size.
pub fn tab_font_size(text_width: impl Fn(i32) -> i32, count: i32, room: i32, ui_scale: f64) -> i32 {
    let mut size = round_fl(ui_scale * 19.0);
    while size > 12 {
        if text_width(size) + count * size * 2 < room {
            break;
        }
        size -= 1;
    }
    size
}

/// The tab strip's centre line: just under the tiles (`reach` + 80), at most the form's height;
/// half the tallest tab + 21 above it.
pub fn tab_centre_y(reach: i32, form_height: i32, tab_height: i32, ui_scale: f64) -> i32 {
    let base = form_height.min(reach + round_fl(80.0 * ui_scale));
    base - (tab_height / 2 + round_fl(21.0 * ui_scale))
}

// --- pictures: loading and the fade-in -----------------------------------------------------------------

/// The size of a PNG in its file header (big-endian width and height), read from the first bytes.
pub fn png_size(header: &[u8]) -> Option<(i32, i32)> {
    if header.len() < 24 || &header[1..4] != b"PNG" {
        return None;
    }
    let be = |at: usize| {
        i32::from_be_bytes([header[at], header[at + 1], header[at + 2], header[at + 3]])
    };
    let (w, h) = (be(16), be(20));
    if w <= 0 || h <= 0 { None } else { Some((w, h)) }
}

/// A picture's size as the tile shows it: half its pixels at `scale`, at least 1.
pub fn shown_picture_size(png: (i32, i32), scale: f64) -> (i32, i32) {
    (
        (1).max((png.0 as f64 * 0.5 * scale).round() as i32),
        (1).max((png.1 as f64 * 0.5 * scale).round() as i32),
    )
}

/// A tile's picture state (`Tile::Thumb`).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Thumb {
    #[default]
    Unknown,
    Missing,
    Loaded,
}

/// The parts of a tile the picture loading looks at.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct TileLoad {
    pub bounds_empty: bool,
    pub queued: bool,
    pub thumb: Thumb,
    pub scaled_at: f64,
    pub native: bool,
    pub next_look: f64,
}

/// What the picker's timer does for one tile.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LoadAction {
    /// nothing to do for it
    None,
    /// decode and scale it on a worker
    Queue,
    /// look for the file again
    LookAgain,
    /// no file: show the plain tile, look again in 400 ms
    MarkMissing,
    /// it may still come (a picture is being drawn): keep the timer running
    Wait,
}

/// One tile's step of the picker's timer: the C++ loop's decisions for a tile with a laid-out
/// bounds. `waiting` says whether the timer must keep running for it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct LoadStep {
    pub action: LoadAction,
    pub waiting: bool,
    /// a native picture is missing: the background drawing is asked to start
    pub native_missing: bool,
}

/// How many pictures may be decoded at once.
pub const MAX_IN_FLIGHT: i32 = 6;
/// How long a missing picture waits before it is looked for again.
pub const LOOK_AGAIN_MS: f64 = 400.0;
/// A running background drawing counts as alive this long after it was last seen.
pub const RENDERING_SEEN_MS: f64 = 2000.0;
/// The picker's fade-in.
pub const FADE_MS: f64 = 140.0;

pub fn tile_load_step(
    t: &TileLoad,
    now: f64,
    paint_scale: f64,
    file_exists: bool,
    in_flight: i32,
    rendering: bool,
    last_rendering_seen: f64,
) -> LoadStep {
    let none = LoadStep { action: LoadAction::None, waiting: false, native_missing: false };
    if t.bounds_empty || t.queued {
        return none;
    }
    match t.thumb {
        Thumb::Loaded => {
            if t.scaled_at != paint_scale {
                LoadStep { action: LoadAction::Queue, waiting: true, native_missing: false }
            } else {
                none
            }
        }
        Thumb::Missing => {
            if t.native && (rendering || now - last_rendering_seen < RENDERING_SEEN_MS) {
                if now >= t.next_look {
                    LoadStep { action: LoadAction::LookAgain, waiting: true, native_missing: false }
                } else {
                    LoadStep { action: LoadAction::Wait, waiting: true, native_missing: false }
                }
            } else {
                none
            }
        }
        Thumb::Unknown => {
            if in_flight >= MAX_IN_FLIGHT {
                return LoadStep { action: LoadAction::Wait, waiting: true, native_missing: false };
            }
            if file_exists {
                LoadStep { action: LoadAction::Queue, waiting: true, native_missing: false }
            } else {
                // (a native picture may be drawn by the background process)
                LoadStep { action: LoadAction::MarkMissing, waiting: true, native_missing: t.native }
            }
        }
    }
}

/// The fade-in's alpha.
pub fn fade_alpha(now: f64, opened_at: f64, fade_ms: f64) -> f32 {
    ((now - opened_at) / fade_ms).clamp(0.0, 1.0) as f32
}

/// FL waits for 75 % of the fade before the mouse acts (or while dragging).
pub fn ready(alpha: f32, dragging: bool) -> bool {
    alpha >= 0.75 || dragging
}

/// Whether the timer must keep running: the fade, a decode, or a tile still waiting.
pub fn timer_waits(alpha: f32, in_flight: i32, any_waiting: bool) -> bool {
    alpha < 1.0 || in_flight > 0 || any_waiting
}

// --- tile drawing (PluginPickerView::paintTile / paintTextTile / labelBox) ------------------------

/// FL's drop shadow around a picture, px.
pub const TILE_SHADOW: f32 = 3.0;
pub const TEXT_TILE_SIZE: f32 = 17.0;
pub const LABEL_NAME_SIZE: f32 = 25.0;
pub const LABEL_CATEGORY_SIZE: f32 = 20.0;
pub const LABEL_PAD_X: f32 = 10.0;
pub const LABEL_PAD_Y: f32 = 4.0;
/// A non-matching (dimmed) tile's alpha.
pub const TILE_DIM_ALPHA: f32 = 0.22;
/// One shadow pass's alpha (black), before the tile alpha.
pub const TILE_SHADOW_ALPHA: f32 = 0.16;

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct RectF {
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub h: f32,
}
impl RectF {
    pub fn right(&self) -> f32 {
        self.x + self.w
    }
    pub fn bottom(&self) -> f32 {
        self.y + self.h
    }
    pub fn reduced(&self, by: f32) -> RectF {
        RectF { x: self.x + by, y: self.y + by, w: self.w - 2.0 * by, h: self.h - 2.0 * by }
    }
    pub fn expanded(&self, by: f32) -> RectF {
        self.reduced(-by)
    }
    pub fn translated(&self, dx: f32, dy: f32) -> RectF {
        RectF { x: self.x + dx, y: self.y + dy, w: self.w, h: self.h }
    }
    pub fn with_size_keeping_centre(&self, w: f32, h: f32) -> RectF {
        RectF { x: self.x + (self.w - w) / 2.0, y: self.y + (self.h - h) / 2.0, w, h }
    }
}

/// What a tile's painting draws, in order: the box, the shadow passes (outer first), then the
/// picture/placeholder or the text tile, and on hover the label under the tile.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum TilePaint {
    /// a loaded picture blit into `picture` at `alpha`
    Picture,
    /// the placeholder fill (picture not loaded yet)
    Placeholder,
    /// the text tile (no picture)
    Text,
}

#[derive(Clone, Debug, PartialEq)]
pub struct TileDraw {
    pub alpha: f32,
    pub paint: TilePaint,
    /// the (possibly hover-grown) box the tile is painted in
    pub bx: RectF,
    /// picture rect (picture/placeholder only)
    pub picture: Option<RectF>,
    /// shadow passes: (rect, corner radius); alpha is `TILE_SHADOW_ALPHA * alpha`
    pub shadows: Vec<(RectF, f32)>,
    /// the hover label, sized from the measured name/category widths
    pub label: Option<RectF>,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct TileDrawInput {
    pub bounds: (i32, i32, i32, i32),
    pub matching: bool,
    pub hover: bool,
    pub has_picture: bool,
    pub thumb_loaded: bool,
    pub name_width: f32,
    pub category_width: f32,
    pub mouse_x: f32,
    pub highlight_bottom: f32,
    pub view: (f32, f32),
}

/// The geometry of `paintTile`/`labelBox` for one tile (text widths are measured by the host).
pub fn tile_draw(t: &TileDrawInput) -> TileDraw {
    let alpha = if t.matching { 1.0 } else { TILE_DIM_ALPHA };
    let grow = if t.hover { 1.06 } else { 1.0 };
    let mut bx = RectF { x: t.bounds.0 as f32, y: t.bounds.1 as f32, w: t.bounds.2 as f32, h: t.bounds.3 as f32 }
        .reduced(1.0);
    if t.hover {
        bx = bx.with_size_keeping_centre(bx.w * grow, bx.h * grow);
    }
    let mut shadows = Vec::new();
    let (mut picture, paint) = (None, if t.has_picture {
        let p = bx.reduced(TILE_SHADOW * grow);
        for k in (1..=TILE_SHADOW as i32).rev() {
            shadows.push((p.expanded(k as f32 - 0.5).translated(0.0, 1.0), k as f32));
        }
        if t.thumb_loaded {
            TilePaint::Picture
        } else {
            TilePaint::Placeholder
        }
    } else {
        TilePaint::Text
    });
    if t.has_picture {
        picture = Some(bx.reduced(TILE_SHADOW * grow));
    }
    let label = t.hover.then(|| {
        let half_w = (t.name_width.max(t.category_width) + 2.0) * 0.5 + LABEL_PAD_X;
        let h = LABEL_NAME_SIZE + LABEL_CATEGORY_SIZE + 2.0 * LABEL_PAD_Y;
        let c = t.mouse_x.clamp(t.bounds.0 as f32, t.bounds.0 as f32 + t.bounds.2 as f32);
        let mid = t.view.0 * 0.5;
        let shift = (c - mid) / mid.max(1.0) * half_w * 0.5;
        let r = RectF { x: c - half_w - shift, y: t.highlight_bottom - 3.0, w: 2.0 * half_w, h };
        // constrainedWithin the view
        let x = r.x.clamp(0.0, (t.view.0 - r.w).max(0.0));
        let y = r.y.clamp(0.0, (t.view.1 - r.h).max(0.0));
        RectF { x, y, w: r.w.min(t.view.0.max(0.0)), h: r.h.min(t.view.1.max(0.0)) }
    });
    TileDraw { alpha, paint, bx, picture, shadows, label }
}

/// A text tile's split: the first letter (highlight colour) and the rest.
pub fn text_tile_parts(name: &str) -> (String, String) {
    let mut chars = name.chars();
    match chars.next() {
        Some(first) => (first.to_string(), chars.as_str().to_owned()),
        None => (String::new(), String::new()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tiles_fit_the_budget() {
        assert_eq!(budgeted(1000, 400), (258, 103));
        assert_eq!(budgeted(100, 50), (50, 25)); // never more than half the editor
        assert_eq!(budgeted(0, 50), (0, 0));
        assert_eq!(budgeted(516, 256), (258, 128));
        assert_eq!(budgeted(516, 100), (258, 50));
    }

    #[test]
    fn search_matches_anywhere_ignoring_case() {
        assert!(name_matches("", "Surge XT"));
        assert!(name_matches("surge", "Surge XT"));
        assert!(name_matches("GE x", "Surge XT"));
        assert!(!name_matches("vital", "Surge XT"));
        // ASCII case only, as FL
        assert!(!name_matches("É", "é"));
        assert_eq!(MAX_SEARCH, 70);
    }

    #[test]
    fn search_jump_prefers_a_prefix_then_the_last_containing() {
        let names: Vec<String> = ["Alpha", "Beta", "Alpaca", "Gamma"].iter().map(|s| s.to_string()).collect();
        assert_eq!(search_jump("", &names), -1);
        assert_eq!(search_jump("al", &names), 0);
        assert_eq!(search_jump("a", &names), 0); // Alpha starts with a
        assert_eq!(search_jump("ma", &names), 3);
        assert_eq!(search_jump("zzz", &names), -1);
        let names2: Vec<String> = ["Beta", "Gamma"].iter().map(|s| s.to_string()).collect();
        assert_eq!(search_jump("a", &names2), 1);
    }

    // tests/Picker171cTests.inc: picker171c_search_like_fl
    #[test]
    fn search_and_drop_word_like_fl() {
        assert!(name_matches("del", "Multiband Delay"));
        assert!(name_matches("DEL", "Fruity Delay 3"));
        assert!(!name_matches("del", "Fruity Limiter"));
        assert!(name_matches("", "anything"));
        // the pointed-at tile: the first name that starts with the text, else the last one that contains it
        let names: Vec<String> = ["Fruity Delay 2", "Fruity Delay 3", "Fruity Limiter", "Multiband Delay"]
            .iter()
            .map(|s| s.to_string())
            .collect();
        assert_eq!(search_jump("del", &names), 3);
        assert_eq!(search_jump("fruity", &names), 0);
        assert_eq!(search_jump("LIM", &names), 2);
        assert_eq!(search_jump("xyz", &names), -1);
        assert_eq!(search_jump("", &names), -1);
        // Ctrl+Backspace: back to the previous space
        assert_eq!(drop_last_word("fruity del"), "fruity ");
        assert_eq!(drop_last_word("fruity del  "), "fruity ");
        assert_eq!(drop_last_word("fruity"), "");
        assert_eq!(drop_last_word(""), "");
    }

    #[test]
    fn tabs_put_generators_first_and_all_last() {
        let names = vec!["Misc", "All", "Synth", "Generators", "FX", "Synth"]
            .into_iter()
            .map(str::to_owned)
            .collect();
        assert_eq!(
            order_tabs(names, "Generators", "All"),
            vec!["Generators", "FX", "Misc", "Synth", "All"]
        );
        assert!(order_tabs(Vec::new(), "G", "All").is_empty());
        // tests/Picker171cTests.inc: picker171c_tabs_lynx_first_az_installed_last
        let fx: Vec<String> = ["Misc", "Installed", "Delay reverb", "LYNX SHARE", "dynamics", "Controller", "Misc"]
            .iter()
            .map(|s| s.to_string())
            .collect();
        assert_eq!(
            order_tabs(fx, "LYNX SHARE", "Installed"),
            vec!["LYNX SHARE", "Controller", "Delay reverb", "dynamics", "Misc", "Installed"]
        );
    }

    // tests/Gap169kPickerTests.inc: gap169k_picker_tabs_and_wheel_like_fl
    #[test]
    fn tabs_and_wheel_stop_at_both_ends() {
        let tabs = Tabs {
            generators: ["Synth", "Sampler", "Drum"].iter().map(|s| s.to_string()).collect(),
            effects: ["Delay & reverb", "Distortion", "Dynamics", "EQ & filter"]
                .iter()
                .map(|s| s.to_string())
                .collect(),
        };
        assert_eq!(tabs.count(), 8);
        assert_eq!(tabs.all(), 3);
        assert_eq!(tabs.name(3), "All");
        assert!(tabs.is_generator(0) && tabs.is_generator(2) && !tabs.is_generator(3));
        assert!(tabs.is_effect(4) && tabs.is_effect(7) && !tabs.is_effect(8));
        assert_eq!(tabs.name(5), "Distortion");
        // 3 notches down from All: the third effect category; it stops at both ends
        assert_eq!(step_tab(&tabs, tabs.all(), 3), 6);
        assert_eq!(step_tab(&tabs, tabs.all(), 30), 7);
        assert_eq!(step_tab(&tabs, 1, -5), 0);
    }

    // tests/Gap169kPickerTests.inc: gap169k_picker_tiles_fit
    #[test]
    fn tiles_fit_the_box_at_the_largest_size() {
        // few tiles: the biggest size
        let f = fit_tiles(4, 900, 600, 10, 70, 190, 0.55);
        assert_eq!((f.tile_width, f.columns, f.rows), (190, 4, 1));
        // many tiles: smaller until they fit the height
        let f = fit_tiles(120, 900, 800, 10, 70, 190, 0.55);
        assert!(f.tile_width < 190 && f.tile_width >= 70);
        assert!(f.rows * f.tile_height + (f.rows - 1) * 10 <= 800);
        assert!(f.columns * f.tile_width + (f.columns - 1) * 10 <= 900);
        // nothing to show
        assert_eq!(fit_tiles(0, 900, 600, 10, 70, 190, 0.55).tile_width, 0);
    }

    #[test]
    fn drop_last_word_keeps_the_previous_space() {
        assert_eq!(drop_last_word("one two  "), "one ");
        assert_eq!(drop_last_word("one"), "");
        assert_eq!(drop_last_word(""), "");
        assert_eq!(drop_last_word("a b c"), "a b ");
    }

    #[test]
    fn stepping_wraps_over_usable_entries() {        let usable = [true, false, true, true];
        assert_eq!(step_wrapping(&usable, -1, 1), 0);
        assert_eq!(step_wrapping(&usable, -1, -1), 3);
        assert_eq!(step_wrapping(&usable, 0, 1), 2);
        assert_eq!(step_wrapping(&usable, 0, -1), 3);
        assert_eq!(step_wrapping(&usable, 3, 1), 0);
        assert_eq!(step_wrapping(&usable, 0, 3), 0); // three Ctrl+wheel notches
        assert_eq!(step_wrapping(&usable, 2, 2), 0);
        assert_eq!(step_wrapping(&[false, false], 0, 1), -1);
        assert_eq!(step_wrapping(&[], 0, 1), 0);
        assert_eq!(step_wrapping(&[], 2, 1), 2);
        assert_eq!(step_wrapping(&usable, 1, 0), 1);
    }

    #[test]
    fn tiles_pack_into_rows() {
        let box_ = PackBox { left: 0, top: 0, right: 100, bottom: 100 };
        let tile = |w, h| PackTile { w, h, shown: true, generator: false };

        // two tiles in one row: the gaps share the spare room, the last one ends at the right edge
        let r = pack_rows(&[tile(20, 20), tile(20, 20)], box_, 8, 16, 32);
        // the only row has room to spare: gaps at most 32, the row centred (8 px each side)
        assert_eq!(r.tiles[0].x, 8);
        assert_eq!(r.tiles[1].x + r.tiles[1].w, 92);
        assert_eq!(r.tiles[0].row, 0);
        assert_eq!(r.tiles[0].row_height, 22);

        // one tile in the only row is centred (a generator too: the quirk is for single-tile rows after it)
        let one = pack_rows(&[tile(20, 20)], box_, 8, 16, 32);
        assert_eq!(one.tiles[0].x + one.tiles[0].w / 2, 50);
        let pushed = pack_rows(
            &[tile(40, 10), tile(40, 10), PackTile { generator: true, ..tile(40, 10) }],
            box_,
            8,
            16,
            32,
        );
        assert_eq!(pushed.tiles[2].row, 1);
        assert_eq!(pushed.tiles[2].x + pushed.tiles[2].w, 100);

        // a hidden tile is empty and takes no room
        let hidden = PackTile { shown: false, ..tile(20, 20) };
        let r = pack_rows(&[hidden, tile(20, 20)], box_, 8, 16, 32);
        assert!(!r.tiles[0].shown && r.tiles[0].w == 0);
        assert_eq!(r.tiles[1].row, 0);

        // too many tiles for the width: a second row, stacked below with the block centred
        let many = vec![tile(40, 10); 3];
        let r = pack_rows(&many, box_, 8, 16, 32);
        assert_eq!(r.rows, 2);
        assert_eq!(r.tiles[2].row, 1);
        assert!(r.tiles[2].y > r.tiles[0].y);
        assert!(r.tiles.iter().all(|t| t.x >= 0 && t.x + t.w <= 100));
        assert!(r.reach > 0);
        // nothing shown
        let none = pack_rows(&[hidden], box_, 8, 16, 32);
        assert_eq!(none.rows, 1);
        assert_eq!(none.reach, 0);
    }

    fn fl_tiles(pngs: &[(i32, i32)], generators: bool) -> Vec<PackTile> {
        pngs.iter()
            .map(|&(w, h)| PackTile {
                w: round_fl(w as f64 / 2.0) + 6,
                h: round_fl(h as f64 / 2.0) + 6,
                shown: true,
                generator: generators,
            })
            .collect()
    }

    // tests/Picker175bTests.inc: picker175b_one_row_centred_with_32px_gaps_like_fl
    #[test]
    fn fl_one_row_is_centred_with_32px_gaps() {
        // FL's Dynamics tab at 1920 × 1032: one row, gaps capped at 32, centred; the pictures' left edges as FL
        let tiles = fl_tiles(
            &[(257, 127), (256, 59), (257, 54), (209, 100), (258, 50), (133, 64), (208, 128), (70, 98), (182, 106)],
            false,
        );
        let r = pack_rows(&tiles, PackBox { left: 32, top: 56, right: 1888, bottom: 1032 - 96 }, 8, 16, 32);
        let lefts = [312, 488, 664, 840, 992, 1168, 1282, 1435, 1519];
        assert_eq!(r.rows, 1);
        for (i, t) in tiles.iter().enumerate() {
            assert_eq!(r.tiles[i].x + 4, lefts[i], "tile {i} of {}", t.w);
        }
        assert_eq!(r.tiles[0].y + 4, 464); // the tallest picture's top: the row centred in the box
    }

    // tests/Picker175bTests.inc: picker175b_rows_spread_over_the_width_like_fl
    #[test]
    fn fl_rows_spread_over_the_width() {
        // FL's Synth classic tab at 1280 × 672: two rows, both spread over the width (the second one too)
        let tiles = fl_tiles(
            &[
                (184, 128), (230, 128), (178, 113), (255, 103), (191, 128), (241, 128), (204, 44), (194, 128),
                (210, 128), (185, 128), (187, 125), (242, 128), (196, 128), (149, 128),
            ],
            true,
        );
        let r = pack_rows(&tiles, PackBox { left: 32, top: 56, right: 1248, bottom: 672 - 96 }, 8, 16, 32);
        assert_eq!(r.rows, 2);
        let lefts = [36, 147, 282, 389, 536, 652, 791, 912, 1028, 1152, 36, 404, 798, 1170];
        for i in 0..tiles.len() {
            assert_eq!(r.tiles[i].x + 4, lefts[i], "tile {i}");
        }
        assert_eq!(r.tiles[0].y + 4, 240);
        assert_eq!(r.tiles[10].y + 4, 329); // 16 px between the rows
        // at 1920 the same 14 fit in one row, spread edge to edge
        let wide = pack_rows(&tiles, PackBox { left: 32, top: 56, right: 1888, bottom: 936 }, 8, 16, 32);
        assert_eq!(wide.rows, 1);
        assert_eq!(wide.tiles[0].x, 32);
        assert_eq!(wide.tiles[13].x + wide.tiles[13].w, 1888);
    }

    // tests/Picker175bTests.inc: picker175b_single_tile_rows_and_overflow
    #[test]
    fn fl_single_tile_rows_and_overflow() {
        let box_ = PackBox { left: 0, top: 0, right: 1000, bottom: 600 };
        // a lone tile: centred when it is the only row
        let one = pack_rows(&[PackTile { w: 100, h: 50, shown: true, generator: false }], box_, 8, 16, 32);
        assert_eq!((one.tiles[0].x, one.tiles[0].y), (449, 274));
        // a lone tile in a later row: an effect stays left, a generator goes right (FL)
        let fx = [PackTile { w: 600, h: 50, shown: true, generator: false }; 2];
        let f = pack_rows(&fx, box_, 8, 16, 32);
        assert_eq!(f.rows, 2);
        assert_eq!(f.tiles[1].x, 0);
        let gens = fx.map(|t| PackTile { generator: true, ..t });
        let g = pack_rows(&gens, box_, 8, 16, 32);
        assert_eq!(g.tiles[1].x + g.tiles[1].w, 1000);
        // hidden tiles take no room
        let hidden = pack_rows(
            &[PackTile { w: 100, h: 50, shown: false, generator: false }, PackTile { w: 100, h: 50, shown: true, generator: false }],
            box_,
            8,
            16,
            32,
        );
        assert!(!hidden.tiles[0].shown);
        assert_eq!(hidden.tiles[1].x, 449);
        // too many rows for the box: they overlap (negative gap) and the block starts at the top, never scrolled
        let many = vec![PackTile { w: 400, h: 100, shown: true, generator: false }; 40];
        let m = pack_rows(&many, box_, 8, 16, 32);
        assert_eq!(m.rows, 20);
        assert_eq!(m.tiles[0].y, -7);
        assert!(m.tiles[2].y < m.tiles[0].y + 102);
        assert!(m.tiles[39].y + m.tiles[39].h <= 600 + 102);
    }

    // tests/Picker175bTests.inc: picker175b_tabs_and_picture_budget
    #[test]
    fn fl_tabs_and_picture_budget() {
        // the labels' font: 19 when they fit, smaller down to 12
        let width_at = |total19: i32| move |size: i32| total19 * size / 19;
        assert_eq!(tab_font_size(width_at(514), 9, 960, 1.0), 19);
        assert_eq!(tab_font_size(width_at(514), 9, 640, 1.0), 14);
        assert_eq!(tab_font_size(width_at(536), 11, 640, 1.0), 12);
        assert_eq!(tab_font_size(width_at(5000), 11, 640, 1.0), 12);
        // the strip: under the tiles, at most the form's bottom (FL: tab centre 998 at 1032 high)
        assert_eq!(tab_centre_y(2000, 1032, 26, 1.0), 1032 - 13 - 21);
        assert_eq!(tab_centre_y(500, 1032, 26, 1.0), 580 - 13 - 21);
        // a picture: half the editor, within 258 × 128
        assert_eq!(budgeted(418, 200), (209, 100));
        assert_eq!(budgeted(900, 600), (192, 128));
        assert_eq!(budgeted(1200, 200), (258, 43));
        assert_eq!(budgeted(0, 10), (0, 0));
    }

    #[test]
    fn tab_font_shrinks_to_fit() {
        let labels = |size: i32| 10 * size; // 10 labels
        assert_eq!(tab_font_size(labels, 10, 1000, 1.0), 19);
        assert_eq!(tab_font_size(labels, 10, 500, 1.0), 16);
        assert_eq!(tab_font_size(labels, 10, 10, 1.0), 12); // never below 12
        assert_eq!(tab_font_size(|_| 0, 1, 1000, 2.0), 38); // starts at 2 × 19, fits at once
    }

    #[test]
    fn png_headers_and_shown_sizes() {
        let mut h = vec![0u8; 24];
        h[0] = 0x89;
        h[1..4].copy_from_slice(b"PNG");
        h[16..20].copy_from_slice(&258i32.to_be_bytes());
        h[20..24].copy_from_slice(&128i32.to_be_bytes());
        assert_eq!(png_size(&h), Some((258, 128)));
        assert_eq!(png_size(&h[..23]), None);
        assert_eq!(png_size(b"not a png at all, nope!!"), None);
        h[16..20].copy_from_slice(&0i32.to_be_bytes());
        assert_eq!(png_size(&h), None);

        assert_eq!(shown_picture_size((258, 128), 1.0), (129, 64));
        assert_eq!(shown_picture_size((258, 128), 2.0), (258, 128));
        assert_eq!(shown_picture_size((1, 1), 1.0), (1, 1));
    }

    #[test]
    fn tile_loading_decisions() {
        let now = 10_000.0;
        let mut t = TileLoad::default();
        // a file there: decode it
        assert_eq!(
            tile_load_step(&t, now, 1.0, true, 0, false, 0.0).action,
            LoadAction::Queue
        );
        // no file: show the plain tile; a native one asks for the background drawing
        let s = tile_load_step(&t, now, 1.0, false, 0, false, 0.0);
        assert_eq!((s.action, s.native_missing), (LoadAction::MarkMissing, false));
        t.native = true;
        let s = tile_load_step(&t, now, 1.0, false, 0, false, 0.0);
        assert_eq!((s.action, s.native_missing), (LoadAction::MarkMissing, true));
        // too many decodes already: wait
        t.native = false;
        assert_eq!(tile_load_step(&t, now, 1.0, true, MAX_IN_FLIGHT, false, 0.0).action, LoadAction::Wait);
        // a loaded picture at another scale is decoded again
        t.thumb = Thumb::Loaded;
        t.scaled_at = 1.0;
        assert_eq!(tile_load_step(&t, now, 2.0, true, 0, false, 0.0).action, LoadAction::Queue);
        assert_eq!(tile_load_step(&t, now, 1.0, true, 0, false, 0.0).action, LoadAction::None);
        // a missing native picture, while the drawing runs: look again after 400 ms
        t.thumb = Thumb::Missing;
        t.native = true;
        t.next_look = now + 100.0;
        assert_eq!(tile_load_step(&t, now, 1.0, false, 0, true, now - 10.0).action, LoadAction::Wait);
        assert_eq!(tile_load_step(&t, now + 200.0, 1.0, false, 0, true, now).action, LoadAction::LookAgain);
        // the drawing stopped being seen: give up
        assert_eq!(tile_load_step(&t, now + 5000.0, 1.0, false, 0, false, now).action, LoadAction::None);
        // a queued or unlaid-out tile is left alone
        t.queued = true;
        assert_eq!(tile_load_step(&t, now, 1.0, true, 0, false, 0.0).action, LoadAction::None);
        t.queued = false;
        t.bounds_empty = true;
        assert_eq!(tile_load_step(&t, now, 1.0, true, 0, false, 0.0).action, LoadAction::None);
    }

    #[test]
    fn tile_draw_geometry() {
        let base = TileDrawInput {
            bounds: (100, 50, 102, 52),
            matching: true,
            hover: false,
            has_picture: true,
            thumb_loaded: true,
            view: (800.0, 600.0),
            ..Default::default()
        };
        let d = tile_draw(&base);
        assert_eq!(d.alpha, 1.0);
        assert_eq!(d.paint, TilePaint::Picture);
        assert_eq!(d.bx, RectF { x: 101.0, y: 51.0, w: 100.0, h: 50.0 });
        assert_eq!(d.picture.unwrap(), RectF { x: 104.0, y: 54.0, w: 94.0, h: 44.0 });
        assert_eq!(d.shadows.len(), 3);
        assert_eq!(d.shadows[0].1, 3.0);
        assert_eq!(d.shadows[0].0, RectF { x: 101.5, y: 52.5, w: 99.0, h: 49.0 });
        assert_eq!(d.shadows[2].0, RectF { x: 103.5, y: 54.5, w: 95.0, h: 45.0 });
        assert!(d.label.is_none());

        let dim = tile_draw(&TileDrawInput { matching: false, thumb_loaded: false, ..base.clone() });
        assert_eq!(dim.alpha, 0.22);
        assert_eq!(dim.paint, TilePaint::Placeholder);

        let text = tile_draw(&TileDrawInput { has_picture: false, ..base.clone() });
        assert_eq!(text.paint, TilePaint::Text);
        assert!(text.picture.is_none() && text.shadows.is_empty());
        assert_eq!(text_tile_parts("Surge"), ("S".to_owned(), "urge".to_owned()));
        assert_eq!(text_tile_parts(""), (String::new(), String::new()));
        assert_eq!(text_tile_parts("éx"), ("é".to_owned(), "x".to_owned()));

        // hover grows the box 6% about its centre and puts the label below the highlight
        let hov = tile_draw(&TileDrawInput {
            hover: true,
            name_width: 80.0,
            category_width: 40.0,
            mouse_x: 151.0,
            highlight_bottom: 120.0,
            ..base.clone()
        });
        assert!((hov.bx.w - 106.0).abs() < 0.01 && (hov.bx.h - 53.0).abs() < 0.01);
        let label = hov.label.unwrap();
        assert_eq!(label.h, 53.0);
        assert_eq!(label.w, 102.0); // 2 * ((80+2)/2 + 10)
        assert_eq!(label.y, 117.0);
        // centred under the mouse, nudged toward the middle: c=151, mid=400 -> shift negative
        assert!(label.x > 151.0 - 46.0, "{label:?}");
    }

    #[test]
    fn fade_in_and_readiness() {
        assert_eq!(fade_alpha(1000.0, 1000.0, FADE_MS), 0.0);
        assert_eq!(fade_alpha(1070.0, 1000.0, FADE_MS), 0.5);
        assert_eq!(fade_alpha(2000.0, 1000.0, FADE_MS), 1.0);
        assert!(!ready(0.5, false));
        assert!(ready(0.75, false));
        assert!(ready(0.1, true));
        assert!(timer_waits(0.5, 0, false));
        assert!(timer_waits(1.0, 1, false));
        assert!(timer_waits(1.0, 0, true));
        assert!(!timer_waits(1.0, 0, false));
    }

    #[test]
    fn list_columns_follow_the_picker_layout() {
        // width 1000, star 26, rest 974
        let h = 22;
        assert_eq!(list_column(0, 1000, h, true), (32, 0, 362, h));
        assert_eq!(list_column(1, 1000, h, true), (402, 0, 186, h));
        assert_eq!(list_column(2, 1000, h, true), (596, 0, 168, h));
        assert_eq!(list_column(3, 1000, h, true), (772, 0, 60, h));
        assert_eq!(list_column(4, 1000, h, true), (840, 0, 158, h));

        // no Bits column on non-Windows-x64: the slot collapses, Category moves left
        assert_eq!(list_column(0, 1000, h, false), (32, 0, 381, h));
        assert_eq!(list_column(1, 1000, h, false), (421, 0, 206, h));
        assert_eq!(list_column(2, 1000, h, false), (635, 0, 177, h));
        assert_eq!(list_column(3, 1000, h, false), (820, 0, 0, h));
        assert_eq!(list_column(4, 1000, h, false), (820, 0, 178, h));

        // out-of-range index clamps to the last column
        assert_eq!(list_column(99, 1000, h, true), list_column(4, 1000, h, true));
        assert_eq!(list_column(-1, 1000, h, true), list_column(0, 1000, h, true));
    }
}
