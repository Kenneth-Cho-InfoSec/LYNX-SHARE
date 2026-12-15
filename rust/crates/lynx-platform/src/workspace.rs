//! Port of `src/core/Workspace.h` / `Workspace.cpp`: the workspace desktop's layout model.
//!
//! Where each floating panel sits, which are visible, maximised or detached, their stacking
//! order, snapping, and the text form saved in the user settings. No JUCE; the UI draws and
//! moves the panels.

use std::fmt::Write as _;

pub const PANEL_COUNT: usize = 5;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Panel {
    Playlist,
    ChannelRack,
    PianoRoll,
    Mixer,
    Browser,
}

const PANEL_IDS: [&str; PANEL_COUNT] = ["playlist", "channelRack", "pianoRoll", "mixer", "browser"];

impl Panel {
    pub const ALL: [Panel; PANEL_COUNT] =
        [Panel::Playlist, Panel::ChannelRack, Panel::PianoRoll, Panel::Mixer, Panel::Browser];

    pub fn index(self) -> usize {
        self as usize
    }

    /// The saved-layout key: "playlist", "channelRack"...
    pub fn id(self) -> &'static str {
        PANEL_IDS[self.index()]
    }

    pub fn from_id(id: &str) -> Option<Panel> {
        PANEL_IDS.iter().position(|name| *name == id).map(|i| Panel::ALL[i])
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Rect {
    pub x: i32,
    pub y: i32,
    pub w: i32,
    pub h: i32,
}

impl Rect {
    pub const fn new(x: i32, y: i32, w: i32, h: i32) -> Rect {
        Rect { x, y, w, h }
    }

    pub const fn right(self) -> i32 {
        self.x + self.w
    }

    pub const fn bottom(self) -> i32 {
        self.y + self.h
    }

    pub const fn is_empty(self) -> bool {
        self.w <= 0 || self.h <= 0
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct PanelState {
    /// Inside the desktop (also kept while hidden, maximised or detached).
    pub bounds: Rect,
    pub visible: bool,
    /// Fills the desktop.
    pub maximised: bool,
    /// Lives in its own OS window.
    pub detached: bool,
    /// Detached: the window on screen (0 size = let the UI choose).
    pub window_bounds: Rect,
}

/// Smallest panel size the UI allows when resizing.
pub const MIN_WIDTH: i32 = 220;
pub const MIN_HEIGHT: i32 = 120;
/// Default layout: room left for the Playlist's pattern picker and track names, and the smallest
/// heights the Mixer and a Piano Roll tiled above it are given.
pub const PLAYLIST_HEADER_WIDTH: i32 = 260;
pub const MIXER_MIN_HEIGHT: i32 = 400;
pub const PIANO_ROLL_MIN_HEIGHT: i32 = 300;
/// Default Channel Rack width: at most its usual width (a bar of steps), at least this much beside
/// the track names.
pub const RACK_MAX_WIDTH: i32 = 720;
pub const RACK_MIN_WIDTH: i32 = 420;

/// #229: a panel's title bar when the panel is narrow. FL's Channel rack drops its caption first
/// and keeps every tool. `caption_end` = where the menu button + caption end, `tools` = the title
/// tools' full width, `buttons_left` = the left edge of the close / maximise / dock buttons.
pub const fn title_caption_fits(caption_end: i32, tools: i32, buttons_left: i32) -> bool {
    tools <= 0 || caption_end + tools <= buttons_left
}

/// The width the title tools get from `left`: all of it, or what is left before the buttons (the
/// tools hide what doesn't fit; they never run under the buttons).
pub const fn title_tools_room(left: i32, tools: i32, buttons_left: i32) -> i32 {
    let room = buttons_left - left;
    if tools < room {
        tools
    } else if room > 0 {
        room
    } else {
        0
    }
}

/// Only the Browser stays behind the others. The Playlist is a window like the others.
pub const fn is_background(panel: Panel) -> bool {
    matches!(panel, Panel::Browser)
}

/// Issue #192: where the Browser is docked. FL 2026 docks its Browser in the main window's left or
/// right dock site: a docked Browser is not part of the desktop the other windows use.
/// `None`: a Browser placed freely inside the desktop (layouts saved before round 190jz where it
/// was moved off its side); it docks again at a side.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Dock {
    Left,
    Right,
    None,
}

impl Dock {
    /// The saved-layout value.
    pub fn id(self) -> &'static str {
        match self {
            Dock::Left => "left",
            Dock::Right => "right",
            Dock::None => "none",
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Layout {
    pub panels: [PanelState; PANEL_COUNT],
    pub browser_dock: Dock,
    /// Stacking order, back to front (always all panels).
    pub order: Vec<Panel>,
    pub focused: Panel,
    /// Desktop size the rects refer to.
    pub width: i32,
    pub height: i32,
}

impl std::ops::Index<Panel> for Layout {
    type Output = PanelState;
    fn index(&self, panel: Panel) -> &PanelState {
        &self.panels[panel.index()]
    }
}

impl std::ops::IndexMut<Panel> for Layout {
    fn index_mut(&mut self, panel: Panel) -> &mut PanelState {
        &mut self.panels[panel.index()]
    }
}

fn clamp_into(mut r: Rect, width: i32, height: i32) -> Rect {
    r.w = r.w.clamp(MIN_WIDTH.min(width.max(1)), width.max(1));
    r.h = r.h.clamp(MIN_HEIGHT.min(height.max(1)), height.max(1));
    r.x = r.x.clamp(0, (width - r.w).max(0));
    r.y = r.y.clamp(0, (height - r.h).max(0));
    r
}

/// A panel counts as off-screen when less than this much of its title strip is reachable.
fn is_reachable(r: Rect, width: i32, height: i32) -> bool {
    const GRAB: i32 = 40;
    r.right() >= GRAB && r.x <= width - GRAB && r.y >= 0 && r.y <= height - 20 && r.w > 0 && r.h > 0
}

impl Layout {
    /// LYNX's default arrangement for a desktop of this size (FL's fresh-install desktop): Browser on
    /// the left, the Playlist filling the rest (at the back of the stacking order), the Channel Rack
    /// floating over the Playlist; Piano Roll and Mixer hidden with sensible rects for when they are
    /// first shown (Mixer at the bottom, Piano Roll above).
    pub fn make_default(width: i32, height: i32) -> Layout {
        let mut l = Layout {
            panels: [PanelState::default(); PANEL_COUNT],
            browser_dock: Dock::Left,
            order: Vec::new(),
            focused: Panel::Playlist,
            width: width.max(1),
            height: height.max(1),
        };
        let w = l.width;
        let h = l.height;
        let state = |bounds, visible| PanelState { bounds, visible, ..PanelState::default() };

        let browser_width = (w * 17 / 100).clamp(MIN_WIDTH, 260);
        l[Panel::Browser] = state(Rect::new(0, 0, browser_width, h), true);
        l[Panel::Playlist] = state(Rect::new(browser_width, 0, w - browser_width, h), true);

        // The Channel Rack floats over the Playlist (FL's View > Arrange windows > Desktop (default):
        // the Browser at the left, the Playlist filling the rest, the rack a window above it; UI fits
        // its size to the rows afterwards), below the Playlist's toolbar row and to the right of its
        // pattern picker and track names, so the arrangement stays readable. On a small desktop (a
        // laptop at 125/150 % scaling) it gets narrower (its steps scroll) rather than covering the
        // track names and the whole arrangement (round 167v); only when even rackMinWidth does not fit
        // there does it move left over the track names.
        const GAP: i32 = 16;
        let beside_headers = w - GAP - (browser_width + PLAYLIST_HEADER_WIDTH);
        let rack_width = if beside_headers >= RACK_MIN_WIDTH {
            beside_headers.min(RACK_MAX_WIDTH)
        } else {
            (w - browser_width - 2 * GAP).min(RACK_MIN_WIDTH)
        };
        let rack_height = (h - 2 * GAP).min(240.max(h * 55 / 100));
        let rack_top = 40.min(h / 10);
        let rack_left = (browser_width + GAP).max((browser_width + PLAYLIST_HEADER_WIDTH).min(w - GAP - rack_width));
        l[Panel::ChannelRack] = state(Rect::new(rack_left, rack_top, rack_width, rack_height.min(h - rack_top - GAP)), true);

        // Hidden until called (F7, F9), with rects that tile when both are shown on a tall enough
        // desktop: the Mixer along the bottom, the Piano Roll above it. On a short desktop the Piano
        // Roll keeps a usable height and overlaps the Mixer, as floating windows do.
        let mixer_height = (h - 2 * GAP).min(MIXER_MIN_HEIGHT.max(h * 45 / 100));
        let mixer_top = h - mixer_height - GAP / 2;
        l[Panel::Mixer] = state(Rect::new(browser_width + GAP / 2, mixer_top, w - browser_width - GAP, mixer_height), false);

        let roll_top = 2 * GAP;
        let tiled_roll = mixer_top - GAP / 2 - roll_top;
        let roll_height = if tiled_roll >= PIANO_ROLL_MIN_HEIGHT { tiled_roll } else { MIN_HEIGHT.max(h * 58 / 100) };
        l[Panel::PianoRoll] = state(Rect::new(browser_width + 2 * GAP, roll_top, w - browser_width - 4 * GAP, roll_height), false);

        for p in &mut l.panels {
            p.bounds = clamp_into(p.bounds, w, h);
        }

        l.order = vec![Panel::Playlist, Panel::Browser, Panel::Mixer, Panel::PianoRoll, Panel::ChannelRack];
        l.focused = Panel::ChannelRack;
        l
    }

    /// The Browser takes its side now: docked, shown and not in its own window.
    pub fn browser_docked(&self) -> bool {
        let b = self[Panel::Browser];
        self.browser_dock != Dock::None && b.visible && !b.detached
    }

    /// The desktop the other panels use: all of it but a docked Browser's column.
    pub fn free_area(&self) -> Rect {
        let mut r = Rect::new(0, 0, self.width.max(1), self.height.max(1));
        if !self.browser_docked() {
            return r;
        }
        let bw = self[Panel::Browser].bounds.w.clamp(0, (r.w - 1).max(0));
        r.w -= bw;
        if self.browser_dock == Dock::Left {
            r.x = bw;
        }
        r
    }

    /// Where a maximized panel goes: the free area (the Browser itself: the whole desktop).
    pub fn maximised_area(&self, panel: Panel) -> Rect {
        if panel == Panel::Browser {
            Rect::new(0, 0, self.width.max(1), self.height.max(1))
        } else {
            self.free_area()
        }
    }

    /// Puts a docked Browser back at its edge, full height, its width kept between minWidth and what
    /// leaves the other panels minWidth (after a resize or a parse).
    pub fn place_docked_browser(&mut self) {
        if self.browser_dock == Dock::None {
            return;
        }
        let w = self.width.max(1);
        let h = self.height.max(1);
        let at_left = self.browser_dock == Dock::Left;
        let b = &mut self[Panel::Browser].bounds;
        b.w = b.w.clamp(MIN_WIDTH.min(w), MIN_WIDTH.min(w).max(w - MIN_WIDTH));
        b.h = h;
        b.y = 0;
        b.x = if at_left { 0 } else { w - b.w };
    }

    /// The floating (attached, not maximized) panels other than the Browser kept inside the free
    /// area: those that reach into the docked Browser's column move out of it, narrower only when
    /// they don't fit. Returns how many moved.
    pub fn keep_out_of_docked_browser(&mut self) -> i32 {
        if !self.browser_docked() {
            return 0;
        }
        let area = self.free_area();
        let mut moved = 0;
        for i in 0..PANEL_COUNT {
            let panel = Panel::ALL[i];
            let state = &mut self.panels[i];
            if panel == Panel::Browser || state.detached {
                continue;
            }
            let mut r = state.bounds;
            r.w = r.w.min(area.w);
            r.x = r.x.clamp(area.x, area.right() - r.w);
            if r != state.bounds {
                state.bounds = r;
                moved += 1;
            }
        }
        moved
    }

    /// The free area changed from `before` (the Browser shown, closed, docked elsewhere, detached or
    /// made wider): the other panels move with it, as FL's windows do with its desktop.
    pub fn follow_free_area(&mut self, before: Rect) {
        let after = self.free_area();
        if before == after || before.w <= 0 {
            return;
        }
        let dx = after.x - before.x;
        for i in 0..PANEL_COUNT {
            let state = &mut self.panels[i];
            if Panel::ALL[i] == Panel::Browser || state.detached {
                continue;
            }
            let r = &mut state.bounds;
            let x = r.x + dx;
            // (glued to the right edge)
            let right = if r.right() >= before.right() - 1 { after.right() } else { r.right() + dx };
            r.x = x;
            r.w = MIN_WIDTH.min(after.w).max(right - x);
        }
        self.keep_out_of_docked_browser();
    }

    /// Docks the Browser at `side` (`None`: left where it is), full height at that edge, keeping its
    /// width; the floating panels move out of its column.
    pub fn dock_browser(&mut self, side: Dock) {
        let before = self.free_area();
        self.browser_dock = side;
        self.place_docked_browser();
        self.follow_free_area(before);
    }

    /// The desktop changed size while the layout is still the untouched default: take the default
    /// rects for the new size (instead of scaling), keeping what is shown, maximised, the order and
    /// the focus.
    pub fn relayout_default(&mut self, new_width: i32, new_height: i32) {
        let fresh = Layout::make_default(new_width, new_height);
        for i in 0..PANEL_COUNT {
            self.panels[i].bounds = fresh.panels[i].bounds;
        }
        self.width = fresh.width;
        self.height = fresh.height;
    }

    pub fn bring_to_front(&mut self, panel: Panel) {
        self.order.retain(|p| *p != panel);
        self.order.push(panel);
    }

    /// Topmost visible, attached panel.
    pub fn is_frontmost(&self, panel: Panel) -> bool {
        for p in self.order.iter().rev() {
            if self[*p].visible && !self[*p].detached {
                return *p == panel;
            }
        }
        false
    }

    /// The attached panels as they are drawn, back to front: the background panels first, then the
    /// others in `order`.
    pub fn stacking(&self) -> Vec<Panel> {
        let mut out = Vec::new();
        for background in [true, false] {
            for p in &self.order {
                if !self[*p].detached && is_background(*p) == background {
                    out.push(*p);
                }
            }
        }
        out
    }

    pub fn show(&mut self, panel: Panel) {
        self[panel].visible = true;
        self.bring_to_front(panel);
        self.focused = panel;
    }

    pub fn hide(&mut self, panel: Panel) {
        self[panel].visible = false;
        if self.focused == panel {
            for p in self.order.iter().rev() {
                if self[*p].visible {
                    self.focused = *p;
                    break;
                }
            }
        }
    }

    /// F-key behaviour: a hidden panel is shown and focused; a visible panel that is not focused is
    /// brought to front and focused; the focused panel is hidden (focus moves to the next visible
    /// one). Returns true if the panel is visible afterwards.
    pub fn toggle(&mut self, panel: Panel) -> bool {
        if self[panel].visible && self.focused == panel {
            self.hide(panel);
            return false;
        }
        self.show(panel);
        true
    }

    pub fn toggle_maximised(&mut self, panel: Panel) {
        let maximised = !self[panel].maximised;
        self[panel].maximised = maximised;
        if maximised {
            self.show(panel);
        }
    }

    /// The desktop changed size: rects scale with it (proportionally), then are clamped back in.
    pub fn resize(&mut self, new_width: i32, new_height: i32) {
        let new_width = new_width.max(1);
        let new_height = new_height.max(1);
        let docked_playlist = self.width > 0 && self.browser_docks_playlist();
        // (issue #192: a docked Browser keeps its width, as FL's dock site)
        let docked_width = self[Panel::Browser].bounds.w;

        if self.width > 0 && self.height > 0 && (new_width != self.width || new_height != self.height) {
            let sx = new_width as f64 / self.width as f64;
            let sy = new_height as f64 / self.height as f64;
            for p in &mut self.panels {
                // edges that touched the desktop border keep touching it
                let r = p.bounds;
                let x0 = (r.x as f64 * sx).round() as i32;
                let y0 = (r.y as f64 * sy).round() as i32;
                let x1 = if r.right() >= self.width { new_width } else { (r.right() as f64 * sx).round() as i32 };
                let y1 = if r.bottom() >= self.height { new_height } else { (r.bottom() as f64 * sy).round() as i32 };
                p.bounds = Rect::new(x0, y0, x1 - x0, y1 - y0);
            }
        }

        self.width = new_width;
        self.height = new_height;

        for p in &mut self.panels {
            p.bounds = clamp_into(p.bounds, self.width, self.height);
        }

        if self.browser_dock != Dock::None {
            self[Panel::Browser].bounds.w = docked_width;
            self.place_docked_browser();
        }
        if docked_playlist {
            self.redock_playlist();
        }
    }

    /// The Browser at the desktop's left edge with the Playlist starting where it ends (the default
    /// arrangement): they stay side by side however the desktop is resized.
    pub fn browser_docks_playlist(&self) -> bool {
        let b = self[Panel::Browser].bounds;
        let p = self[Panel::Playlist].bounds;
        b.x == 0 && p.x == b.right() && p.right() >= self.width
    }

    /// The Playlist starts where the Browser (at the left edge) ends and fills the rest of the width.
    pub fn redock_playlist(&mut self) {
        let width = self.width;
        let b = self[Panel::Browser].bounds;
        if b.x != 0 || b.right() > width - MIN_WIDTH {
            return;
        }
        let p = &mut self[Panel::Playlist].bounds;
        p.x = b.right();
        p.w = width - p.x;
    }

    /// Brings panels that ended up (mostly) outside the desktop back inside. Returns how many moved.
    pub fn bring_back_offscreen(&mut self) -> i32 {
        let mut moved = 0;
        for p in &mut self.panels {
            if !is_reachable(p.bounds, self.width, self.height) {
                p.bounds = clamp_into(p.bounds, self.width, self.height);
                moved += 1;
            }
        }
        moved
    }

    /// Text form (one line per panel, positions as fractions of the desktop so a layout saved on one
    /// window size loads on another).
    pub fn serialise(&self) -> String {
        let mut out = String::from("lynx-layout 1\n");
        for i in 0..PANEL_COUNT {
            let p = &self.panels[i];
            let fw = self.width.max(1) as f64;
            let fh = self.height.max(1) as f64;
            let mut line = format!(
                "panel {} {} {} {} {:.5} {:.5} {:.5} {:.5} {} {} {} {}\n",
                PANEL_IDS[i],
                p.visible as i32,
                p.maximised as i32,
                p.detached as i32,
                p.bounds.x as f64 / fw,
                p.bounds.y as f64 / fh,
                p.bounds.w as f64 / fw,
                p.bounds.h as f64 / fh,
                p.window_bounds.x,
                p.window_bounds.y,
                p.window_bounds.w,
                p.window_bounds.h
            );
            // (issue #62: a plugin's GTK may switch the C locale to one with a decimal comma: the file stays the same)
            if line.contains(',') {
                line = line.replace(',', ".");
            }
            out.push_str(&line);
        }
        out.push_str("order");
        for p in &self.order {
            let _ = write!(out, " {}", p.id());
        }
        let _ = writeln!(out, "\nfocus {}", self.focused.id());
        // (issue #192; LYNX 0.1.29 and earlier skip the line)
        let _ = writeln!(out, "dock {}", self.browser_dock.id());
        out
    }

    /// Returns nothing for unreadable text.
    pub fn parse(text: &str, width: i32, height: i32) -> Option<Layout> {
        let mut layout = Layout::make_default(width, height);
        let mut lines = text.lines();
        let mut first = lines.next()?.split_whitespace();
        let header = first.next()?;
        let version: i32 = first.next()?.parse().ok()?;
        if header != "lynx-layout" || version != 1 {
            return None;
        }

        let mut panels_read = 0;
        let mut dock: Option<Dock> = None;

        for raw in lines {
            // (a file written with a decimal comma, issue #62)
            let line = raw.replace(',', ".");
            let mut words = line.split_whitespace();
            let Some(kind) = words.next() else { continue };

            match kind {
                "panel" => {
                    let id = words.next()?;
                    let visible: i32 = words.next()?.parse().ok()?;
                    let maximised: i32 = words.next()?.parse().ok()?;
                    let detached: i32 = words.next()?.parse().ok()?;
                    let x: f64 = words.next()?.parse().ok()?;
                    let y: f64 = words.next()?.parse().ok()?;
                    let w: f64 = words.next()?.parse().ok()?;
                    let h: f64 = words.next()?.parse().ok()?;
                    let window = Rect::new(
                        words.next()?.parse().ok()?,
                        words.next()?.parse().ok()?,
                        words.next()?.parse().ok()?,
                        words.next()?.parse().ok()?,
                    );

                    let panel = Panel::from_id(&id)?;
                    if !(x + y + w + h).is_finite() {
                        return None;
                    }

                    let bounds = clamp_into(
                        Rect::new(
                            (x * layout.width as f64).round() as i32,
                            (y * layout.height as f64).round() as i32,
                            (w * layout.width as f64).round() as i32,
                            (h * layout.height as f64).round() as i32,
                        ),
                        layout.width,
                        layout.height,
                    );
                    let p = &mut layout[panel];
                    p.visible = visible != 0;
                    p.maximised = maximised != 0;
                    p.detached = detached != 0;
                    p.window_bounds = window;
                    p.bounds = bounds;
                    panels_read += 1;
                }
                "order" => {
                    let mut order: Vec<Panel> = Vec::new();
                    for id in words {
                        if let Some(p) = Panel::from_id(id) {
                            if !order.contains(&p) {
                                order.push(p);
                            }
                        }
                    }
                    // any missing panel goes to the back
                    for i in 0..PANEL_COUNT {
                        let p = Panel::ALL[i];
                        if !order.contains(&p) {
                            order.insert(0, p);
                        }
                    }
                    layout.order = order;
                }
                "focus" => {
                    if let Some(id) = words.next() {
                        if let Some(p) = Panel::from_id(id) {
                            layout.focused = p;
                        }
                    }
                }
                "dock" => {
                    if let Some(id) = words.next() {
                        dock = Some(match id {
                            "right" => Dock::Right,
                            "none" => Dock::None,
                            _ => Dock::Left,
                        });
                    }
                }
                _ => {}
            }
        }

        if panels_read == 0 {
            return None;
        }

        // Issue #192: a layout saved before round 190jz has no dock line: a Browser at the full
        // height of the left (or right) edge was LYNX's docked one; one moved elsewhere stays where
        // it is (none).
        let dock = dock.unwrap_or_else(|| {
            let b = layout[Panel::Browser].bounds;
            let full_height = b.y <= 1 && b.bottom() >= layout.height - 1;
            if full_height && b.x <= 1 {
                Dock::Left
            } else if full_height && b.right() >= layout.width - 1 {
                Dock::Right
            } else {
                Dock::None
            }
        });
        layout.browser_dock = dock;
        layout.place_docked_browser();

        // A layout saved by 0.1.21 or earlier could have the Browser (at the left edge) wider than
        // where the Playlist starts, covering its pattern picker: the Playlist starts where the
        // Browser ends again.
        {
            let b = layout[Panel::Browser].bounds;
            let p = layout[Panel::Playlist].bounds;
            if b.x == 0 && p.x > 0 && p.x < b.right() && p.right() >= layout.width {
                layout.redock_playlist();
            }
        }

        Some(layout)
    }
}

/// Edges for [`snap`]'s `edges` bitmask.
pub const EDGE_LEFT: i32 = 1;
pub const EDGE_TOP: i32 = 2;
pub const EDGE_RIGHT: i32 = 4;
pub const EDGE_BOTTOM: i32 = 8;

/// Snapping a moved panel: each edge of `moving` that is within `threshold` px of an edge of another
/// rect or of the desktop is pulled onto it (left/right to vertical edges, top/bottom to horizontal).
/// `resizing`: only the edges in `edges` move (bitmask of [`EDGE_LEFT`] and friends) and the size
/// changes; otherwise the whole rect moves.
pub fn snap(mut r: Rect, others: &[Rect], desktop_width: i32, desktop_height: i32, threshold: i32, edges: i32) -> Rect {
    let mut xs = vec![0, desktop_width];
    let mut ys = vec![0, desktop_height];

    for o in others {
        // only edges the moving rect could meet (overlapping on the other axis, give or take the threshold)
        let overlaps_vertically = r.y < o.bottom() + threshold && r.bottom() > o.y - threshold;
        let overlaps_horizontally = r.x < o.right() + threshold && r.right() > o.x - threshold;
        if overlaps_vertically {
            xs.push(o.x);
            xs.push(o.right());
        }
        if overlaps_horizontally {
            ys.push(o.y);
            ys.push(o.bottom());
        }
    }

    fn nearest(value: i32, lines: &[i32], threshold: i32, best: &mut i32) -> i32 {
        let mut best_distance = threshold + 1;
        for &line in lines {
            let distance = (line - value).abs();
            if distance < best_distance {
                best_distance = distance;
                *best = line;
            }
        }
        if best_distance <= threshold { best_distance } else { -1 }
    }

    if edges == 0 {
        // move: the closer of the two edges on each axis wins
        let (mut a, mut b) = (0, 0);
        let da = nearest(r.x, &xs, threshold, &mut a);
        let db = nearest(r.right(), &xs, threshold, &mut b);
        if da >= 0 && (db < 0 || da <= db) {
            r.x = a;
        } else if db >= 0 {
            r.x = b - r.w;
        }

        let ta = nearest(r.y, &ys, threshold, &mut a);
        let tb = nearest(r.bottom(), &ys, threshold, &mut b);
        if ta >= 0 && (tb < 0 || ta <= tb) {
            r.y = a;
        } else if tb >= 0 {
            r.y = b - r.h;
        }
        return r;
    }

    let mut line = 0;
    if edges & EDGE_LEFT != 0 && nearest(r.x, &xs, threshold, &mut line) >= 0 {
        r.w += r.x - line;
        r.x = line;
    }
    if edges & EDGE_RIGHT != 0 && nearest(r.right(), &xs, threshold, &mut line) >= 0 {
        r.w = line - r.x;
    }
    if edges & EDGE_TOP != 0 && nearest(r.y, &ys, threshold, &mut line) >= 0 {
        r.h += r.y - line;
        r.y = line;
    }
    if edges & EDGE_BOTTOM != 0 && nearest(r.bottom(), &ys, threshold, &mut line) >= 0 {
        r.h = line - r.y;
    }
    r
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bugs190nq_229_narrow_title_bar_drops_the_caption_then_hides_tools() {
        // wide: caption and every tool
        assert!(title_caption_fits(130, 460, 700));
        assert_eq!(title_tools_room(130, 460, 700), 460);
        // narrower: the caption goes first (FL's Channel rack), the tools keep their full width
        assert!(!title_caption_fits(130, 460, 520));
        assert_eq!(title_tools_room(32, 460, 520), 460);
        // narrower still: the tools get only the room before the buttons, never more
        assert_eq!(title_tools_room(32, 460, 400), 368);
        assert_eq!(title_tools_room(32, 460, 20), 0);
        // a panel without title tools always shows its caption
        assert!(title_caption_fits(900, 0, 300));
    }

    #[test]
    fn firstrun167v_default_rack_leaves_the_track_names_visible() {
        // desktops of a maximized/88 % window at 1366x768 and 1920x1080 with 100/125/150 % Windows scaling
        for (w, h) in [(945, 440), (1093, 520), (1186, 540), (1280, 600), (1350, 600), (1690, 820), (1920, 960), (2560, 1340)] {
            let l = Layout::make_default(w, h);
            let browser = l[Panel::Browser].bounds;
            let playlist = l[Panel::Playlist].bounds;
            let rack = l[Panel::ChannelRack].bounds;
            // the Playlist fills the rest
            assert!(browser.x == 0 && playlist.x == browser.right() && playlist.right() == w);
            assert!(rack.right() <= w - 16 && rack.bottom() <= h && rack.w >= RACK_MIN_WIDTH && rack.w <= RACK_MAX_WIDTH);
            // the pattern picker and track names stay in view
            assert!(rack.x >= browser.right() + PLAYLIST_HEADER_WIDTH);
            assert!(l.focused == Panel::ChannelRack && l[Panel::ChannelRack].visible && !l[Panel::Mixer].visible && !l[Panel::PianoRoll].visible);
            if w >= 1690 {
                // a big desktop: the usual width
                assert_eq!(rack.w, RACK_MAX_WIDTH);
            }
        }

        // a desktop too small for that: the rack keeps a usable width and stays on the desktop
        let tiny = Layout::make_default(780, 400);
        assert!(tiny[Panel::ChannelRack].bounds.w >= RACK_MIN_WIDTH - 64 && tiny[Panel::ChannelRack].bounds.right() <= 780);
    }

    #[test]
    fn firstrun167v_browser_and_playlist_stay_side_by_side() {
        // a layout moved by hand (not the pristine default) scaled down past the Browser's minimum
        // width and back up
        let mut l = Layout::make_default(1690, 820);
        l[Panel::ChannelRack].bounds.x += 30;
        for (w, h) in [(1180, 560), (900, 420), (1690, 820), (2560, 1340)] {
            l.resize(w, h);
            assert!(l[Panel::Playlist].bounds.x == l[Panel::Browser].bounds.right() && l[Panel::Playlist].bounds.right() == w);
        }

        // a Playlist undocked by hand stays where the user put it
        let mut u = Layout::make_default(1690, 820);
        u[Panel::Playlist].bounds = Rect::new(600, 100, 800, 500);
        u.resize(1180, 560);
        assert!(u[Panel::Playlist].bounds.x != u[Panel::Browser].bounds.right());
    }

    #[test]
    fn firstrun167v_saved_layout_with_the_browser_over_the_playlist_is_repaired() {
        // workspace.txt as 0.1.21 saved it on a first run (Windows, 1705x947 window)
        let saved = "lynx-layout 1\n\
                     panel playlist 1 0 0 0.15453 0.00000 0.84547 1.00000 0 0 0 0\n\
                     panel channelRack 1 0 0 0.30787 0.04621 0.39372 0.26185 0 0 0 0\n\
                     panel pianoRoll 0 0 0 0.17288 0.03791 0.80876 0.46919 0 0 0 0\n\
                     panel mixer 0 0 0 0.15867 0.51777 0.83600 0.47393 0 0 0 0\n\
                     panel browser 1 0 0 0.00000 0.00000 0.18650 1.00000 0 0 0 0\n\
                     order playlist browser mixer pianoRoll channelRack\n\
                     focus channelRack\n";
        for (w, h) in [(1180, 560), (1690, 820)] {
            let l = Layout::parse(saved, w, h).expect("saved layout parses");
            assert!(l[Panel::Playlist].bounds.x == l[Panel::Browser].bounds.right() && l[Panel::Playlist].bounds.right() == w);
            assert!(l[Panel::ChannelRack].visible && l.focused == Panel::ChannelRack);
        }

        // a sound layout reads back unchanged at the size it was saved at
        let fresh = Layout::make_default(1690, 820);
        let again = Layout::parse(&fresh.serialise(), 1690, 820).expect("fresh layout parses");
        assert!(again[Panel::Playlist].bounds == fresh[Panel::Playlist].bounds && again[Panel::Browser].bounds == fresh[Panel::Browser].bounds);
    }

    #[test]
    fn issues171a_detached_windows_survive_a_restart() {
        let mut layout = Layout::make_default(1600, 900);
        for p in [Panel::Mixer, Panel::ChannelRack, Panel::PianoRoll, Panel::Playlist, Panel::Browser] {
            layout.show(p);
            layout[p].detached = true;
            layout[p].window_bounds = Rect::new(100 + 10 * p.index() as i32, 120, 900 + p.index() as i32, 500);
        }
        let text = layout.serialise();
        let back = Layout::parse(&text, 1600, 900).expect("round trips");
        for p in [Panel::Mixer, Panel::ChannelRack, Panel::PianoRoll, Panel::Playlist, Panel::Browser] {
            let s = back[p];
            assert!(s.detached && s.visible && s.window_bounds.x == 100 + 10 * p.index() as i32 && s.window_bounds.w == 900 + p.index() as i32 && s.window_bounds.h == 500);
        }

        // the same file with decimal commas
        let comma = text.replace("0.", "0,");
        assert!(comma != text);
        let from_comma = Layout::parse(&comma, 1600, 900).expect("decimal comma parses");
        assert!(from_comma[Panel::Mixer].detached && from_comma[Panel::Mixer].window_bounds.x == 100 + 10 * Panel::Mixer.index() as i32);
    }

    #[test]
    fn issues190jz_maximized_panels_fill_what_the_docked_browser_leaves() {
        let mut l = Layout::make_default(1600, 900);
        let bw = l[Panel::Browser].bounds.w;
        assert!(l.browser_dock == Dock::Left && l.browser_docked() && bw >= MIN_WIDTH);
        // FL: a maximized Playlist / Piano roll / Channel rack / Mixer beside the docked Browser
        assert_eq!(l.free_area(), Rect::new(bw, 0, 1600 - bw, 900));
        for p in [Panel::Playlist, Panel::ChannelRack, Panel::PianoRoll, Panel::Mixer] {
            assert_eq!(l.maximised_area(p), Rect::new(bw, 0, 1600 - bw, 900));
        }
        // the Browser closed (Alt+F8) or detached: the whole desktop
        l.hide(Panel::Browser);
        assert!(!l.browser_docked() && l.free_area() == Rect::new(0, 0, 1600, 900));
        l.show(Panel::Browser);
        l[Panel::Browser].detached = true;
        assert_eq!(l.maximised_area(Panel::Playlist), Rect::new(0, 0, 1600, 900));
        l[Panel::Browser].detached = false;
        // docked at the right: full height at the right edge, the free area at the left
        l.dock_browser(Dock::Right);
        assert_eq!(l[Panel::Browser].bounds, Rect::new(1600 - bw, 0, bw, 900));
        assert_eq!(l.maximised_area(Panel::PianoRoll), Rect::new(0, 0, 1600 - bw, 900));
        // the floating panels moved out of its column
        for p in [Panel::Playlist, Panel::ChannelRack, Panel::PianoRoll, Panel::Mixer] {
            assert!(l[p].bounds.right() <= 1600 - bw && l[p].bounds.x >= 0);
        }
        assert!(l[Panel::Playlist].bounds.w <= 1600 - bw);
        // back at the left
        l.dock_browser(Dock::Left);
        assert!(l[Panel::Browser].bounds.x == 0 && l[Panel::Browser].bounds.h == 900);
        for p in [Panel::Playlist, Panel::ChannelRack, Panel::PianoRoll, Panel::Mixer] {
            assert!(l[p].bounds.x >= bw);
        }
        // the Browser maximized itself: the whole desktop (it stays behind the others)
        assert_eq!(l.maximised_area(Panel::Browser), Rect::new(0, 0, 1600, 900));
    }

    #[test]
    fn issues190jz_panels_move_with_the_free_area_as_fl_windows_do() {
        // FL 2026: Alt+F8 moved the Mixer left by the Browser's width, and the Playlist that touched
        // the right edge kept that edge (wider); Alt+F8 again put them back
        let mut l = Layout::make_default(1600, 900);
        let bw = l[Panel::Browser].bounds.w;
        let rack = l[Panel::ChannelRack].bounds;
        let playlist = l[Panel::Playlist].bounds;
        let mut before = l.free_area();
        l.hide(Panel::Browser);
        l.follow_free_area(before);
        assert_eq!(l[Panel::ChannelRack].bounds, Rect::new(rack.x - bw, rack.y, rack.w, rack.h));
        assert_eq!(l[Panel::Playlist].bounds, Rect::new(0, 0, 1600, 900));
        before = l.free_area();
        l.show(Panel::Browser);
        l.follow_free_area(before);
        assert!(l[Panel::ChannelRack].bounds == rack && l[Panel::Playlist].bounds == playlist);
        // a docked Browser made wider pushes the panels at its side along
        before = l.free_area();
        l[Panel::Browser].bounds.w = bw + 40;
        l.place_docked_browser();
        l.follow_free_area(before);
        assert!(l[Panel::ChannelRack].bounds.x == rack.x + 40 && l[Panel::Playlist].bounds.x == bw + 40 && l[Panel::Playlist].bounds.right() == 1600);
        // a free Browser (a layout from before round 190jz with the Browser moved off its side) moves nothing
        l.browser_dock = Dock::None;
        let frozen = l.panels;
        before = l.free_area();
        l.hide(Panel::Browser);
        l.follow_free_area(before);
        for i in 0..PANEL_COUNT {
            assert_eq!(l.panels[i].bounds, frozen[i].bounds);
        }
    }

    #[test]
    fn issues190jz_docked_browser_survives_resize_and_restart() {
        let mut l = Layout::make_default(1600, 900);
        l[Panel::Browser].bounds.w = 300;
        l.dock_browser(Dock::Right);
        // a docked Browser keeps its width, at its edge, full height
        l.resize(1200, 700);
        assert_eq!(l[Panel::Browser].bounds, Rect::new(900, 0, 300, 700));
        // its width never leaves the other panels less than their minimum
        l[Panel::Browser].bounds.w = 5000;
        l.place_docked_browser();
        assert!(l[Panel::Browser].bounds.w == 1200 - MIN_WIDTH && l[Panel::Browser].bounds.x == MIN_WIDTH);
        l[Panel::Browser].bounds.w = 300;
        l.place_docked_browser();
        // the saved layout keeps the side (a "dock" line; 0.1.29 and earlier skip it)
        let text = l.serialise();
        assert!(text.contains("\ndock right\n"));
        let back = Layout::parse(&text, 1200, 700).expect("round trips");
        assert!(back.browser_dock == Dock::Right && back[Panel::Browser].bounds == Rect::new(900, 0, 300, 700));
        // a layout saved before: a full-height Browser at the left edge was docked; one moved off its side stays free
        let old = &text[..text.find("dock ").unwrap()];
        let from_old = Layout::parse(old, 1200, 700).expect("old layout parses");
        assert_eq!(from_old.browser_dock, Dock::Right); // (at the right edge, full height)
        let mut moved = Layout::make_default(1600, 900);
        moved[Panel::Browser].bounds = Rect::new(300, 120, 260, 500);
        let moved_text = moved.serialise();
        let moved_text = &moved_text[..moved_text.find("dock ").unwrap()];
        let free_layout = Layout::parse(moved_text, 1600, 900).expect("moved layout parses");
        assert!(free_layout.browser_dock == Dock::None && !free_layout.browser_docked());
        assert_eq!(free_layout[Panel::Browser].bounds, Rect::new(300, 120, 260, 500));
        assert_eq!(free_layout.maximised_area(Panel::Playlist), Rect::new(0, 0, 1600, 900)); // (as before)
        let fresh_text = Layout::make_default(1600, 900).serialise();
        let fresh_text = &fresh_text[..fresh_text.find("dock ").unwrap()];
        let fresh = Layout::parse(fresh_text, 1600, 900).expect("fresh layout parses");
        assert_eq!(fresh.browser_dock, Dock::Left);
        // an unknown value reads as the default side
        let mut with_unknown = old.to_string();
        with_unknown.push_str("dock sideways\n");
        assert_eq!(Layout::parse(&with_unknown, 1200, 700).unwrap().browser_dock, Dock::Left);
    }

    #[test]
    fn snap_pulls_the_nearer_edge_onto_a_neighbour_or_the_desktop() {
        let others = [Rect::new(100, 100, 200, 200)];
        // free move: left edge to the neighbour's left edge, top edge to its top
        assert_eq!(snap(Rect::new(104, 97, 50, 50), &others, 800, 600, 8, 0), Rect::new(100, 100, 50, 50));
        // right edge to the neighbour's left edge
        assert_eq!(snap(Rect::new(54, 300, 50, 50), &others, 800, 600, 8, 0), Rect::new(50, 300, 50, 50));
        // the desktop's edges (a tie between the two edges picks the first one)
        assert_eq!(snap(Rect::new(795, 595, 10, 10), &others, 800, 600, 8, 0), Rect::new(800, 600, 10, 10));
        // resizing: only the asked edges move, the size follows
        assert_eq!(snap(Rect::new(96, 150, 100, 100), &others, 800, 600, 8, EDGE_LEFT), Rect::new(100, 150, 96, 100));
        assert_eq!(snap(Rect::new(100, 150, 204, 100), &others, 800, 600, 8, EDGE_RIGHT), Rect::new(100, 150, 200, 100));
        // nothing near: unchanged
        assert_eq!(snap(Rect::new(400, 400, 50, 50), &others, 800, 600, 8, 0), Rect::new(400, 400, 50, 50));
    }
}
