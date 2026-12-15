//! The pure half of `src/ui/ClipGridComponent.cpp`: the drag descriptions (and whether a drag still holds
//! the clip it started on) and the grid's selection bookkeeping. The JUCE component itself is not ported.

use std::collections::BTreeSet;

use lynx_core::song::clip::{Clip, ClipKind};
use lynx_core::song::cliplauncher::{clip_at, MAX_TRACKS};
use lynx_core::song::project::{
    ClipFollow, ClipGrid, ClipGridSlot, FollowKind, Groove, LaunchMode, LaunchQuant,
};
use lynx_core::song::sessionops::copy_of;
use lynx_core::song::song::Song;
use lynx_core::song::trackstates;
use lynx_engine::comping;

/// The prefix of a clip dragged out of a grid slot.
pub const GRID_DRAG_DESCRIPTION: &str = "lynx-grid-clip";
/// The prefix of a clip dragged out of the Playlist.
pub const PLAYLIST_DRAG_DESCRIPTION: &str = "lynx-playlist-clip";

// juce::String::getIntValue: leading whitespace, an optional sign, the digits up to the first other character.
fn int_value(s: &str) -> i32 {
    let b = s.as_bytes();
    let mut i = 0;
    while i < b.len() && (b[i] as char).is_ascii_whitespace() {
        i += 1;
    }
    let mut negative = false;
    if i < b.len() && (b[i] == b'-' || b[i] == b'+') {
        negative = b[i] == b'-';
        i += 1;
    }
    let mut value: i64 = 0;
    while i < b.len() && b[i].is_ascii_digit() {
        value = value.wrapping_mul(10).wrapping_add((b[i] - b'0') as i64);
        i += 1;
    }
    (if negative { -value } else { value }) as i32
}

// juce::String::getHexValue64: the hex digits up to the first other character.
fn hex_value64(s: &str) -> u64 {
    let mut value: u64 = 0;
    for c in s.chars() {
        match c.to_digit(16) {
            Some(d) => value = value.wrapping_shl(4) | d as u64,
            None => break,
        }
    }
    value
}

fn parts(text: &str) -> Vec<&str> {
    text.split('|').collect()
}

/// The description a grid slot's drag carries (the clip's uid included).
pub fn grid_drag_description(track: i32, scene: i32, uid: u64) -> String {
    format!("{GRID_DRAG_DESCRIPTION}|{track}|{scene}|{uid:x}")
}

/// The grid slot a drag description names, or None when it is not one (or a negative slot).
pub fn clip_grid_drag(description: &str) -> Option<(i32, i32)> {
    if !description.starts_with(&format!("{GRID_DRAG_DESCRIPTION}|")) {
        return None;
    }
    let p = parts(description);
    if p.len() != 3 && p.len() != 4 {
        return None;
    }
    let track = int_value(p[1]);
    let scene = int_value(p[2]);
    (track >= 0 && scene >= 0).then_some((track, scene))
}

/// Whether the slot still holds the clip the drag started on (a description without a uid holds).
pub fn clip_grid_drag_holds(song: &Song, description: &str) -> bool {
    let Some((track, scene)) = clip_grid_drag(description) else {
        return false;
    };
    let p = parts(description);
    let uid = if p.len() == 4 { hex_value64(p[3]) } else { 0 };
    if uid == 0 {
        return true;
    }
    copy_of(song, track, scene).map_or(false, |now| now.clip.uid == uid)
}

/// The description a Playlist clip's drag carries (its uid only when it has one).
pub fn playlist_clip_drag_description(index: i32, uid: u64) -> String {
    if uid != 0 {
        format!("{PLAYLIST_DRAG_DESCRIPTION}|{index}|{uid:x}")
    } else {
        format!("{PLAYLIST_DRAG_DESCRIPTION}|{index}")
    }
}

/// The Playlist clip index a drag description names, or None when it is not one (or negative).
pub fn playlist_clip_drag(description: &str) -> Option<i32> {
    if !description.starts_with(&format!("{PLAYLIST_DRAG_DESCRIPTION}|")) {
        return None;
    }
    let index = int_value(&description[description.find('|').unwrap() + 1..]);
    (index >= 0).then_some(index)
}

/// Whether the Playlist clip at the drag's index is still the one dragged (by uid; true without one).
pub fn playlist_clip_drag_holds(song: &Song, description: &str) -> bool {
    let Some(index) = playlist_clip_drag(description) else {
        return false;
    };
    let p = parts(description);
    let uid = if p.len() >= 3 { hex_value64(p[2]) } else { 0 };
    if index as usize >= song.playlist.size() {
        return false;
    }
    uid == 0 || song.playlist[index as usize].uid == uid
}

/// The grid's columns skip take lanes (Live shows them only in the Arrangement) and hidden tracks.
/// `column_tracks[c]` is the Playlist track of column c; `track_columns[t]` the column of track t (−1: no column).
pub const MIN_COLUMNS: i32 = 8;
/// The grid shows at least this many scene rows.
pub const MIN_ROWS: i32 = 8;

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ColumnMap {
    pub column_tracks: Vec<i32>,
    pub track_columns: Vec<i32>,
}

impl ColumnMap {
    pub fn build(song: &Song, grid: &ClipGrid, show_hidden: bool) -> Self {
        let mut m = Self::default();
        let mut bound = song.playlist_tracks.len() as i32;
        let mut holds_clips = vec![false; MAX_TRACKS as usize];
        for c in &grid.clips {
            if c.track >= 0 && c.track < MAX_TRACKS {
                bound = bound.max(c.track + 1);
                holds_clips[c.track as usize] = true;
            }
        }
        let mut t = 0;
        while t < MAX_TRACKS && (t < bound || (m.column_tracks.len() as i32) < MIN_COLUMNS) {
            // (a lane that holds grid clips keeps its column: nothing in the grid is ever out of reach)
            let lane = (!holds_clips[t as usize] && comping::is_take_lane(song, t))
                || (!show_hidden && trackstates::is_hidden(song, t));
            m.track_columns.push(if lane { -1 } else { m.column_tracks.len() as i32 });
            if !lane {
                m.column_tracks.push(t);
            }
            t += 1;
        }
        m
    }

    /// The tracks the grid covers, lanes included.
    pub fn column_count(&self) -> i32 {
        self.track_columns.len() as i32
    }

    /// The columns on screen (the tracks without the lanes).
    pub fn shown_columns(&self) -> i32 {
        self.column_tracks.len() as i32
    }

    pub fn track_of_column(&self, c: i32) -> i32 {
        if c >= 0 && (c as usize) < self.column_tracks.len() {
            self.column_tracks[c as usize]
        } else {
            -1
        }
    }

    pub fn column_of_track(&self, t: i32) -> i32 {
        if t >= 0 && (t as usize) < self.track_columns.len() {
            self.track_columns[t as usize]
        } else {
            -1
        }
    }

    /// The shown track next to `t` (step −1 / +1), or `t` at an end.
    pub fn step_track(&self, t: i32, step: i32) -> i32 {
        let c = self.column_of_track(t);
        if c < 0 {
            let first = self.track_of_column(0);
            return if first >= 0 { first } else { t };
        }
        let next = self.track_of_column((c + step).clamp(0, self.shown_columns() - 1));
        if next >= 0 {
            next
        } else {
            t
        }
    }
}

/// The scene rows the grid shows.
pub fn row_count(grid: &ClipGrid) -> i32 {
    MIN_ROWS.max(grid.scenes.len() as i32)
}

/// A cell under a point: the track and scene, −1 for none.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Cell {
    pub track: i32,
    pub scene: i32,
}

/// The grid's on-screen geometry (the layout metrics and scroll of the component).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct GridGeometry {
    pub column_width: i32,
    pub row_height: i32,
    pub header_height: i32,
    pub launch_zone: i32,
    pub scroll_x: i32,
    pub scroll_y: i32,
    pub cells_right: i32,
    pub cells_bottom: i32,
    pub status_height: i32,
    pub scene_x: i32,
    pub rows: i32,
}

impl GridGeometry {
    pub fn x_of_column(&self, c: i32) -> i32 {
        c * self.column_width - self.scroll_x
    }

    /// The left of track `t`'s column (a lane, which has none, far left of the screen).
    pub fn column_x(&self, map: &ColumnMap, t: i32) -> i32 {
        let c = map.column_of_track(t);
        if c >= 0 {
            c * self.column_width - self.scroll_x
        } else if t >= 0 && t >= map.column_count() {
            (map.shown_columns() + t - map.column_count()) * self.column_width - self.scroll_x
        } else {
            -(1 << 24)
        }
    }

    /// The track whose column is at x (any height), or −1.
    pub fn track_at_x(&self, map: &ColumnMap, x: i32) -> i32 {
        if x < 0 || x >= self.cells_right {
            return -1;
        }
        map.track_of_column((x + self.scroll_x) / self.column_width.max(1))
    }

    pub fn row_y(&self, r: i32) -> i32 {
        self.header_height + r * self.row_height - self.scroll_y
    }

    pub fn header_track_at(&self, map: &ColumnMap, x: i32, y: i32) -> i32 {
        if y < 0 || y >= self.header_height || x < 0 || x >= self.cells_right {
            return -1;
        }
        self.track_at_x(map, x)
    }

    /// The track whose status cell (stop and arm buttons) is at the point, or −1.
    pub fn status_track_at(&self, map: &ColumnMap, x: i32, y: i32) -> i32 {
        if y < self.cells_bottom || y >= self.cells_bottom + self.status_height || x < 0 || x >= self.cells_right {
            return -1;
        }
        self.track_at_x(map, x)
    }

    pub fn hit_test_cell(&self, map: &ColumnMap, x: i32, y: i32) -> Cell {
        let mut out = Cell { track: -1, scene: -1 };
        if y < self.header_height || y >= self.cells_bottom {
            return out;
        }
        let r = (y - self.header_height + self.scroll_y) / self.row_height.max(1);
        if r >= 0 && r < self.rows {
            out.scene = r;
        }
        if x >= self.cells_right && x < self.scene_x {
            out.scene = -1; // (the return columns hold no slots)
        }
        if x < self.cells_right {
            out.track = self.track_at_x(map, x);
        }
        out
    }

    /// The first track shown at the grid's left edge.
    pub fn first_column(&self, map: &ColumnMap) -> i32 {
        let t = map.track_of_column((self.scroll_x / self.column_width.max(1)).max(0));
        if t >= 0 {
            t
        } else {
            map.column_count()
        }
    }

    /// The shown track after `t` (lanes skipped; `column_count()` past the last).
    pub fn next_shown(&self, map: &ColumnMap, t: i32) -> i32 {
        let c = map.column_of_track(t);
        if c < 0 {
            return t + 1;
        }
        let next = map.track_of_column(c + 1);
        if next >= 0 {
            next
        } else {
            map.column_count()
        }
    }

    pub fn first_row(&self) -> i32 {
        (self.scroll_y / self.row_height.max(1)).max(0)
    }
}

/// The button under the pointer (Live's look grows it by 2 px).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum HoverButton {
    #[default]
    None,
    Slot,
    TrackStop,
    Scene,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct HoverState {
    pub button: HoverButton,
    pub track: i32,
    pub scene: i32,
}

impl HoverState {
    pub fn new() -> Self {
        Self { button: HoverButton::None, track: -1, scene: -1 }
    }

    /// Sets the hovered button; true when it changed.
    pub fn set(&mut self, button: HoverButton, track: i32, scene: i32) -> bool {
        if button == self.button && track == self.track && scene == self.scene {
            return false;
        }
        self.button = button;
        self.track = track;
        self.scene = scene;
        true
    }

    pub fn hovering(&self, button: HoverButton, track: i32, scene: i32) -> bool {
        self.button == button && self.track == track && self.scene == scene
    }
}

/// The hover for a point: a slot's launch button, a track's Stop, a scene's ▶, or nothing.
/// `on_scene_field`: the point is over a selected scene's tempo / signature field.
pub fn hover_at(
    map: &ColumnMap,
    geom: &GridGeometry,
    x: i32,
    y: i32,
    live_look: bool,
    on_scene_field: bool,
) -> HoverState {
    let mut hover = HoverState::new();
    if !live_look {
        return hover;
    }
    let t = geom.status_track_at(map, x, y);
    if t >= 0 {
        let b = if x - geom.column_x(map, t) < geom.launch_zone { HoverButton::TrackStop } else { HoverButton::None };
        hover.set(b, t, -1);
        return hover;
    }
    let hit = geom.hit_test_cell(map, x, y);
    if hit.scene >= 0 && hit.track < 0 {
        if x < geom.scene_x + geom.launch_zone && !on_scene_field {
            hover.set(HoverButton::Scene, -1, hit.scene);
        }
        return hover;
    }
    if hit.track >= 0 && hit.scene >= 0 && x - geom.column_x(map, hit.track) < geom.launch_zone {
        hover.set(HoverButton::Slot, hit.track, hit.scene);
    }
    hover
}

// --- menus -------------------------------------------------------------------------------------------------------------------

/// One item of a menu, without its JUCE callback.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct MenuItem {
    pub text: String,
    pub enabled: bool,
    pub checked: bool,
    pub shortcut: Option<String>,
    pub submenu: Option<Vec<MenuItem>>,
    pub separator: bool,
}

impl MenuItem {
    pub fn label(text: impl Into<String>) -> Self {
        Self { text: text.into(), enabled: true, ..Self::default() }
    }

    pub fn enabled(mut self, enabled: bool) -> Self {
        self.enabled = enabled;
        self
    }

    pub fn checked(mut self, checked: bool) -> Self {
        self.checked = checked;
        self
    }

    pub fn shortcut(mut self, shortcut: &str) -> Self {
        self.shortcut = Some(shortcut.to_owned());
        self
    }

    pub fn submenu(text: impl Into<String>, items: Vec<MenuItem>) -> Self {
        Self { text: text.into(), enabled: true, submenu: Some(items), ..Self::default() }
    }

    pub fn separator() -> Self {
        Self { separator: true, ..Self::default() }
    }

    /// The text as the menu shows it (the shortcut after a tab).
    pub fn shown_text(&self) -> String {
        match &self.shortcut {
            Some(s) => format!("{}\t{s}", self.text),
            None => self.text.clone(),
        }
    }
}

/// A menu's items, in order.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct MenuModel {
    pub items: Vec<MenuItem>,
}

impl MenuModel {
    pub fn texts(&self) -> Vec<String> {
        self.items
            .iter()
            .filter(|i| !i.separator)
            .map(|i| i.shown_text())
            .collect()
    }

    pub fn find(&self, text: &str) -> Option<&MenuItem> {
        self.items.iter().find(|i| i.text == text)
    }
}

/// The slot menu: Live's clip items in Live's order (Live's look), or LYNX's own order.
pub fn slot_menu_model(
    song: &Song,
    grid: &ClipGrid,
    sel: &ClipGridSelection,
    track: i32,
    scene: i32,
    ctx: &MenuContext,
    bar_ticks: i64,
) -> MenuModel {
    use crate::colour_picker::colour_menu_model;
    let clip = clip_at(grid, track, scene);
    let mut items: Vec<MenuItem> = Vec::new();
    if ctx.live_look && clip.is_some() {
        let slot = slot_settings(grid, track, scene);
        items.push(MenuItem::label("Cut").shortcut("Ctrl+X"));
        items.push(MenuItem::label("Copy").shortcut("Ctrl+C"));
        items.push(MenuItem::label("Duplicate").shortcut("Ctrl+D"));
        items.push(MenuItem::label("Delete").shortcut("Del"));
        items.push(MenuItem::separator());
        items.push(MenuItem::label("Rename"));
        items.extend(groove_items(song, grid, track, scene, false, true, ctx.sample_loaded));
        let active = slot.map_or(true, |s| s.active);
        items.push(MenuItem::label(if active { "Deactivate Clip" } else { "Activate Clip" }));
        items.push(MenuItem::separator());
        if ctx.can_crop {
            items.push(MenuItem::label("Crop Clip"));
            items.push(MenuItem::separator());
        }
        if let Some((t0, s0, t1, s1)) = sel.range_around(track, scene) {
            if follow_chain_count(grid, t0, s0, t1, s1) > 0 {
                items.push(MenuItem::label("Create Follow Action Chain"));
                items.push(MenuItem::separator());
            }
        }
        let colour = slot.map_or(0, |s| s.colour);
        items.push(MenuItem::submenu("Change color", colour_menu_model(colour).items));
        items.push(MenuItem::separator());
        items.extend(clip_options(song, grid, track, scene, bar_ticks));
        if let Some(item) = edit_in_tracker(song, grid, track, scene) {
            items.push(item);
        }
        items.push(MenuItem::label("Paste").shortcut("Ctrl+V").enabled(ctx.can_paste));
        items.push(MenuItem::separator());
        items.push(MenuItem::label("Select on Launch (Pref)").checked(ctx.select_on_launch));
        items.push(MenuItem::separator());
        items.extend(grid_options_menu(ctx, grid).items);
        return MenuModel { items };
    }

    let patterns: Vec<MenuItem> = song.patterns.iter().map(|p| MenuItem::label(p.name.clone())).collect();
    items.push(MenuItem::submenu("Put a pattern here", patterns));
    match clip {
        Some(_) => {
            if let Some(slot) = slot_settings(grid, track, scene) {
                items.extend(launch_options(slot));
                items.push(MenuItem::label(if slot.active { "Deactivate Clip" } else { "Activate Clip" }));
                items.push(MenuItem::submenu(
                    "Follow action",
                    follow_menu_model(grid, track, scene, &slot.follow, bar_ticks).items,
                ));
            }
            if let Some((t0, s0, t1, s1)) = sel.range_around(track, scene) {
                if follow_chain_count(grid, t0, s0, t1, s1) > 0 {
                    items.push(MenuItem::label("Create Follow Action Chain"));
                }
            }
            items.push(MenuItem::label("Rename"));
            let colour = slot_settings(grid, track, scene).map_or(0, |s| s.colour);
            items.push(MenuItem::submenu("Change color", colour_menu_model(colour).items));
            items.extend(groove_items(song, grid, track, scene, true, true, ctx.sample_loaded));
            if let Some(item) = edit_in_tracker(song, grid, track, scene) {
                items.push(item);
            }
            items.push(MenuItem::separator());
            items.push(MenuItem::label("Cut").shortcut("Ctrl+X"));
            items.push(MenuItem::label("Copy").shortcut("Ctrl+C"));
            items.push(MenuItem::label("Paste").shortcut("Ctrl+V").enabled(ctx.can_paste));
            items.push(MenuItem::label("Duplicate").shortcut("Ctrl+D"));
            items.push(MenuItem::label("Delete").shortcut("Del"));
        }
        None => {
            items.push(MenuItem::label("Paste").shortcut("Ctrl+V").enabled(ctx.can_paste));
            items.push(MenuItem::label("Insert empty MIDI clip"));
            items.push(
                MenuItem::label("Stop button (a scene stops this track here)")
                    .checked(lynx_core::song::cliplauncher::has_stop_button(grid, track, scene)),
            );
        }
    }
    items.push(MenuItem::separator());
    items.extend(grid_options_menu(ctx, grid).items);
    MenuModel { items }
}

/// A track title's menu.
pub fn header_menu_model(song: &Song, track: i32, ctx: &MenuContext) -> MenuModel {
    use crate::colour_picker::colour_menu_model;
    use lynx_core::song::links::PlaylistTrackMode;
    let chain = trackstates::for_track(song, track);
    let channel = chain.channel;
    let valid = channel >= 0 && (channel as usize) < song.channels.size();
    let grid_clips = song
        .clip_grid
        .as_ref()
        .map_or(false, |g| g.clips.iter().any(|c| c.track == track));
    let info = song.playlist_tracks.get(track as usize);
    let can_duplicate = info.map_or(false, |i| {
        !i.name.is_empty() || i.colour != 0 || i.mode != PlaylistTrackMode::Unassigned
    }) || song.playlist.iter().any(|c| c.track == track);
    let frozen = valid && song.channels[channel as usize].freeze.on();
    let mut items = vec![
        MenuItem::label("Duplicate").enabled(can_duplicate),
        MenuItem::label("Delete"),
        MenuItem::separator(),
        MenuItem::label("Rename"),
        MenuItem::separator(),
        MenuItem::label(if frozen { "Unfreeze Track" } else { "Freeze Track" }).enabled(valid),
    ];
    if frozen && (ctx.freeze_out_of_date || ctx.frozen_audio_missing) {
        items.push(MenuItem::label("Re-freeze"));
    }
    items.push(MenuItem::label("Bounce Track in Place").enabled(valid));
    items.push(MenuItem::separator());
    items.push(MenuItem::label("Insert Audio Track"));
    items.push(MenuItem::label("Insert MIDI Track"));
    items.push(MenuItem::label("Insert Return Track").enabled(ctx.return_count < ctx.max_returns));
    items.push(MenuItem::separator());
    items.push(MenuItem::label("Select Track Content").enabled(ctx.row_count > 0));
    items.push(MenuItem::separator());
    let colour = info.map_or(0, |i| i.colour);
    items.push(MenuItem::submenu("Change color", colour_menu_model(colour).items));
    items.push(MenuItem::label("Assign Track Color to Clips").enabled(grid_clips));
    items.push(MenuItem::separator());
    let units = trackstates::units_of_track(song, track);
    let off = trackstates::track_deactivated(song, &units);
    items.push(MenuItem::label(if off { "Reactivate Track" } else { "Deactivate Track" }).enabled(!units.empty()).checked(off));
    items.push(MenuItem::label("Hide Track").checked(trackstates::is_hidden(song, track)));
    MenuModel { items }
}

/// The Main track (scene) menu in the classic look.
pub fn scene_menu_model(grid: &ClipGrid, scene: i32, bpm: f64, ctx: &MenuContext, bar_ticks: i64) -> MenuModel {
    use crate::colour_picker::colour_menu_model;
    let info = grid.scenes.get(scene as usize).cloned().unwrap_or_default();
    let mut items = vec![
        MenuItem::label("Cancel Scene Launch").enabled(ctx.queued_scene >= 0),
        MenuItem::separator(),
        MenuItem::label("Insert scene"),
        MenuItem::label("Add scene below"),
        MenuItem::label("Capture and insert scene"),
        MenuItem::label("Duplicate").shortcut("Ctrl+D"),
        MenuItem::label("Delete scene").enabled(grid.scenes.len() > 1),
        MenuItem::separator(),
        MenuItem::label("Rename scene..."),
        MenuItem::submenu("Change color", colour_menu_model(info.colour).items),
        MenuItem::label(if info.tempo > 0.0 {
            format!("Scene tempo: {:.2} (remove)", info.tempo)
        } else {
            format!("Scene tempo: take {bpm:.2} when launched")
        }),
    ];
    if info.beats_per_bar > 0 {
        items.push(MenuItem::label("Disable scene time signature"));
    }
    items.push(MenuItem::submenu("Follow Action", follow_menu_model(grid, -1, scene, &info.follow, bar_ticks).items));
    items.push(MenuItem::separator());
    items.extend(grid_options_menu(ctx, grid).items);
    MenuModel { items }
}


/// The shortcuts `sessionkeys` gives are left out (that table is another crate); `Ctrl+D` is literal.
pub fn live_scene_menu_model(
    grid: &ClipGrid,
    scene: i32,
    bpm: f64,
    bar_ticks: i64,
    ctx: &MenuContext,
) -> MenuModel {
    use crate::colour_picker::colour_menu_model;
    let info = if scene >= 0 { grid.scenes.get(scene as usize) } else { None };
    let info = info.cloned().unwrap_or_default();
    let mut items = vec![
        MenuItem::label("Duplicate").shortcut("Ctrl+D"),
        MenuItem::label("Delete").enabled(grid.scenes.len() > 1),
        MenuItem::separator(),
        MenuItem::label("Rename"),
        MenuItem::separator(),
        MenuItem::label("Insert Scene"),
        MenuItem::label("Capture and Insert Scene"),
        MenuItem::separator(),
        MenuItem::label("Cancel Scene Launch"),
        MenuItem::separator(),
        MenuItem::label("Select Next Scene on Launch (Pref)").checked(ctx.select_next_on_launch),
        MenuItem::label("Trigger Recording on Launch (Pref)").checked(ctx.record_on_launch),
        MenuItem::separator(),
        MenuItem::submenu("Change color", colour_menu_model(info.colour).items),
        MenuItem::separator(),
        MenuItem::label("Add scene below"),
        MenuItem::label(if info.tempo > 0.0 {
            format!("Scene tempo: {:.2} (remove)", info.tempo)
        } else {
            format!("Scene tempo: take {bpm:.2} when launched")
        }),
    ];
    if info.beats_per_bar > 0 {
        items.push(MenuItem::label("Disable scene time signature"));
    }
    items.push(MenuItem::submenu("Follow Action", follow_menu_model(grid, -1, scene, &info.follow, bar_ticks).items));
    items.push(MenuItem::separator());
    items.extend(grid_options_menu(ctx, grid).items);
    MenuModel { items }
}

/// The engine-side facts the ClipGrid menus read, kept explicit so the item models stay pure.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct MenuContext {
    pub live_look: bool,
    pub can_paste: bool,
    pub select_on_launch: bool,
    pub scene_fields_on: bool,
    pub slot_record_bars: i32,
    pub section_count: i32,
    pub queued_scene: i32,
    pub select_next_on_launch: bool,
    pub record_on_launch: bool,
    pub sample_loaded: bool,
    pub can_crop: bool,
    pub freeze_out_of_date: bool,
    pub frozen_audio_missing: bool,
    pub return_count: i32,
    pub max_returns: i32,
    pub row_count: i32,
    /// The items the Session mixer's View menu adds.
    pub mixer_items: Vec<MenuItem>,
}

fn slot_settings<'a>(grid: &'a ClipGrid, track: i32, scene: i32) -> Option<&'a ClipGridSlot> {
    let clip = clip_at(grid, track, scene)?;
    grid.slots.get(clip.grid_slot as usize)
}

fn follow_chain_count(grid: &ClipGrid, t0: i32, s0: i32, t1: i32, s1: i32) -> i32 {
    let mut copy = grid.clone();
    lynx_core::song::cliplauncher::create_follow_chain(&mut copy, t0, s0, t1, s1)
}

const QUANT_NAMES: [(LaunchQuant, &str); 15] = [
    (LaunchQuant::Global, "Global"),
    (LaunchQuant::None, "None"),
    (LaunchQuant::Bars8, "8 bars"),
    (LaunchQuant::Bars4, "4 bars"),
    (LaunchQuant::Bars2, "2 bars"),
    (LaunchQuant::Bar, "1 bar"),
    (LaunchQuant::Half, "1/2"),
    (LaunchQuant::HalfTriplet, "1/2T"),
    (LaunchQuant::Quarter, "1/4"),
    (LaunchQuant::QuarterTriplet, "1/4T"),
    (LaunchQuant::Eighth, "1/8"),
    (LaunchQuant::EighthTriplet, "1/8T"),
    (LaunchQuant::Sixteenth, "1/16"),
    (LaunchQuant::SixteenthTriplet, "1/16T"),
    (LaunchQuant::ThirtySecond, "1/32"),
];

const MODE_NAMES: [(LaunchMode, &str); 4] =
    [(LaunchMode::Trigger, "Trigger"), (LaunchMode::Gate, "Gate"), (LaunchMode::Toggle, "Toggle"), (LaunchMode::Repeat, "Repeat")];

/// The launch settings of a slot: quantisation, mode, legato and loop.
fn launch_options(slot: &ClipGridSlot) -> Vec<MenuItem> {
    let quant = QUANT_NAMES.iter().map(|&(q, n)| MenuItem::label(n).checked(slot.quant == q)).collect();
    let modes = MODE_NAMES.iter().map(|&(m, n)| MenuItem::label(n).checked(slot.mode == m)).collect();
    vec![
        MenuItem::submenu("Launch quantisation", quant),
        MenuItem::submenu("Launch mode", modes),
        MenuItem::label("Legato (keep the position)").checked(slot.legato),
        MenuItem::label("Loop").checked(slot.r#loop),
    ]
}

/// The groove submenu: None, the project's grooves, and the Groove Pool.
fn groove_menu(grooves: &[Groove], current: u32) -> MenuModel {
    let mut items = vec![MenuItem::label("None").checked(current == 0)];
    for g in grooves {
        items.push(MenuItem::label(g.name.clone()).checked(current == g.id));
    }
    items.push(MenuItem::separator());
    items.push(MenuItem::label("Show the Groove Pool"));
    MenuModel { items }
}

/// The groove items of a clip: the Groove submenu and Commit, and Extract Groove(s).
fn groove_items(
    song: &Song,
    grid: &ClipGrid,
    track: i32,
    scene: i32,
    groove_and_commit: bool,
    extract: bool,
    sample_loaded: bool,
) -> Vec<MenuItem> {
    let Some(slot) = slot_settings(grid, track, scene) else {
        return Vec::new();
    };
    let Some(clip) = clip_at(grid, track, scene) else {
        return Vec::new();
    };
    let mut items = Vec::new();
    if clip.kind == ClipKind::Pattern {
        if groove_and_commit {
            items.push(MenuItem::submenu("Groove", groove_menu(&song.grooves.grooves, slot.groove).items));
            items.push(MenuItem::label("Commit groove").enabled(slot.groove != 0));
        }
        if extract {
            items.push(MenuItem::label("Extract Groove(s)"));
        }
    } else if clip.kind == ClipKind::Audio && clip.channel >= 0 && (clip.channel as usize) < song.channels.size() {
        if groove_and_commit {
            items.push(MenuItem::submenu("Groove", groove_menu(&song.grooves.grooves, slot.groove).items));
            items.push(MenuItem::label("Commit groove").enabled(slot.groove != 0 && sample_loaded));
        }
        if extract {
            items.push(MenuItem::label("Extract Groove(s)").enabled(sample_loaded));
        }
    }
    items
}

/// LYNX's clip options: a pattern into the slot, launch settings, follow action, groove.
fn clip_options(song: &Song, grid: &ClipGrid, track: i32, scene: i32, bar_ticks: i64) -> Vec<MenuItem> {
    let patterns: Vec<MenuItem> = song.patterns.iter().map(|p| MenuItem::label(p.name.clone())).collect();
    let mut items = vec![MenuItem::submenu("Put a pattern here", patterns)];
    if let Some(slot) = slot_settings(grid, track, scene) {
        items.extend(launch_options(slot));
        items.push(MenuItem::submenu(
            "Follow action",
            follow_menu_model(grid, track, scene, &slot.follow, bar_ticks).items,
        ));
    }
    items.extend(groove_items(song, grid, track, scene, true, false, true));
    items
}

/// An "Edit in tracker" item for a pattern clip whose pattern exists.
fn edit_in_tracker(song: &Song, grid: &ClipGrid, track: i32, scene: i32) -> Option<MenuItem> {
    let clip = clip_at(grid, track, scene)?;
    if clip.kind != ClipKind::Pattern || clip.pattern < 0 || (clip.pattern as usize) >= song.patterns.len() {
        return None;
    }
    Some(MenuItem::label("Edit in tracker"))
}

/// The grid options every ClipGrid menu ends with.
pub fn grid_options_menu(ctx: &MenuContext, grid: &ClipGrid) -> MenuModel {
    let section_label = if ctx.section_count > 0 {
        format!("Create scenes from sections ({})", ctx.section_count)
    } else {
        "Create scenes from sections".to_owned()
    };
    let fixed: Vec<MenuItem> = std::iter::once(MenuItem::label("Off").checked(ctx.slot_record_bars == 0))
        .chain([1, 2, 4, 8, 16, 32].into_iter().map(|n| {
            MenuItem::label(if n == 1 { "1 bar".to_owned() } else { format!("{n} bars") }).checked(ctx.slot_record_bars == n)
        }))
        .collect();
    MenuModel {
        items: vec![
            MenuItem::label(section_label).enabled(ctx.section_count > 0),
            MenuItem::label("Scene tempo and time signature").checked(ctx.scene_fields_on),
            MenuItem::label("Give tracks back to the Playlist when the transport stops").checked(grid.back_on_stop),
            MenuItem::submenu("Fixed recording length", fixed),
            MenuItem::submenu("Mixer", ctx.mixer_items.clone()),
            MenuItem::label("Follow actions on the whole grid").checked(grid.follow_actions),
        ],
    }
}


pub fn follow_menu_model(grid: &ClipGrid, track: i32, scene: i32, f: &ClipFollow, bar_ticks: i64) -> MenuModel {
    const FOLLOW_NAMES: [(FollowKind, &str); 9] = [
        (FollowKind::None, "No action"),
        (FollowKind::Stop, "Stop"),
        (FollowKind::PlayAgain, "Play again"),
        (FollowKind::Previous, "Previous"),
        (FollowKind::Next, "Next"),
        (FollowKind::First, "First"),
        (FollowKind::Last, "Last"),
        (FollowKind::Any, "Any"),
        (FollowKind::Other, "Other"),
    ];
    let actions = |is_a: bool| {
        let current = if is_a { f.a } else { f.b };
        let jump = if is_a { f.jump_a } else { f.jump_b };
        let mut items: Vec<MenuItem> =
            FOLLOW_NAMES.iter().map(|&(k, name)| MenuItem::label(name).checked(current == k)).collect();
        // jump: to a row of this column that has a clip (a scene: to any other scene)
        for r in 0..grid.scenes.len() as i32 {
            if r != scene && (track < 0 || clip_at(grid, track, r).is_some()) {
                items.push(
                    MenuItem::label(format!("Jump to scene {}", r + 1))
                        .checked(current == FollowKind::Jump && jump == r),
                );
            }
        }
        items
    };
    let mut items = vec![
        MenuItem::label("On").checked(f.enabled),
        MenuItem::submenu("Action A", actions(true)),
        MenuItem::submenu("Action B", actions(false)),
    ];
    let chance: Vec<MenuItem> = [100, 75, 50, 25, 0]
        .iter()
        .map(|&a| MenuItem::label(format!("{a} / {}", 100 - a)).checked(f.chance_a == a && f.chance_b == 100 - a))
        .collect();
    items.push(MenuItem::submenu("Chance A / B", chance));
    let mut after: Vec<MenuItem> = Vec::new();
    if track >= 0 {
        // (a scene has no Linked mode)
        for n in [1, 2, 4, 8] {
            after.push(MenuItem::label(format!("{n} passes of the clip")).checked(f.linked && f.iterations == n));
        }
    }
    for bars in [1, 2, 4, 8] {
        let ticks = bars as i64 * bar_ticks;
        after.push(MenuItem::label(format!("{bars} bars")).checked((track < 0 || !f.linked) && f.ticks == ticks));
    }
    items.push(MenuItem::submenu("After", after));
    MenuModel { items }
}

/// A scene field's menu: the one item that returns it to its default.
pub fn scene_field_menu_model(grid: &ClipGrid, scene: i32, field: i32) -> MenuModel {
    let info = if scene >= 0 { grid.scenes.get(scene as usize) } else { None };
    let enabled = info.map_or(false, |i| if field == 1 { i.tempo > 0.0 } else { i.beats_per_bar > 0 });
    MenuModel { items: vec![MenuItem::label("Return to Default").shortcut("Del").enabled(enabled)] }
}

// --- hover hint --------------------------------------------------------------------------------------------------------------

/// What the part under the pointer is and does, as the hint bar shows it.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct GridHint {
    pub text: String,
    pub value: String,
    pub has_menu: bool,
}

/// A clip's shown name: its slot's, or its pattern's / sample channel's.
pub fn clip_name(song: &Song, grid: &ClipGrid, clip: &Clip, clip_launch_look: bool) -> String {
    if let Some(slot) = grid.slots.get(clip.grid_slot as usize) {
        if !slot.name.is_empty() {
            return slot.name.clone();
        }
        if slot.blank_name && clip_launch_look {
            return String::new();
        }
    }
    if clip.kind == ClipKind::Pattern && clip.pattern >= 0 && (clip.pattern as usize) < song.patterns.len() {
        return song.patterns[clip.pattern as usize].name.clone();
    }
    if clip.kind == ClipKind::Audio && clip.channel >= 0 && (clip.channel as usize) < song.channels.size() {
        return song.channels[clip.channel as usize].name.clone();
    }
    String::new()
}

/// The hint for a point: a launch button, a stop button, a track status, a scene, a slot.
/// `track_taken` / `track_armed` are the engine's per-track states; `default_key_acts` says the
/// deactivate-clip key is set.
pub fn hover_hint(
    song: &Song,
    grid: &ClipGrid,
    map: &ColumnMap,
    geom: &GridGeometry,
    x: i32,
    y: i32,
    arm_width: i32,
    arms_shown: bool,
    track_taken: impl Fn(i32) -> bool,
    track_armed: impl Fn(i32) -> bool,
    default_key_acts: bool,
    clip_launch_look: bool,
) -> GridHint {
    let mut hint = GridHint::default();
    let t = geom.header_track_at(map, x, y);
    if t >= 0 {
        if x >= geom.column_x(map, t) + geom.column_width - 22 && track_taken(t) {
            hint.text = "Back to Arrangement: [LMB] this track plays its Playlist clips again".to_owned();
            return hint;
        }
        hint.text = "Track title: [LMB] selects the track  [RMB] track menu  [Ctrl][R] renames it".to_owned();
        hint.value = track_title(song, t);
        hint.has_menu = true;
        return hint;
    }
    let t = geom.status_track_at(map, x, y);
    if t >= 0 {
        let ax = x - geom.column_x(map, t);
        if ax >= geom.column_width - arm_width - 6 && !arms_shown {
            hint.text = "Arm Session Recording: [LMB] arms this track (the others disarm)  [Ctrl][LMB] keeps the others armed".to_owned();
        } else if ax < geom.launch_zone {
            hint.text = "Clip Stop button: [LMB] stops the clip playing on this track (at the launch quantisation)".to_owned();
        } else {
            hint.text = "Track status: the playing clip's loop count, position and length (a one-shot clip: the time left)".to_owned();
        }
        return hint;
    }
    let hit = geom.hit_test_cell(map, x, y);
    if hit.scene >= 0 && hit.track < 0 && x >= geom.scene_x {
        hint.text = if x < geom.scene_x + geom.launch_zone {
            "Scene Launch button: [LMB] launches every clip in this row; the next scene is selected  [Ctrl][Enter] launches the selected scene".to_owned()
        } else {
            "Scene: [LMB] selects it  [RMB] scene menu (insert, duplicate, rename, tempo)  [Ctrl][R] renames it".to_owned()
        };
        hint.value = match grid.scenes.get(hit.scene as usize) {
            Some(s) if !s.name.is_empty() => s.name.clone(),
            _ => (hit.scene + 1).to_string(),
        };
        hint.has_menu = true;
        return hint;
    }
    if hit.scene >= 0 && hit.track >= 0 {
        let on_button = x - geom.column_x(map, hit.track) < geom.launch_zone;
        match clip_at(grid, hit.track, hit.scene) {
            None => {
                hint.text = if track_armed(hit.track) {
                    "Clip Record button: [LMB] records a new clip into this slot".to_owned()
                } else if on_button {
                    "Clip Stop button: [LMB] stops the clip playing on this track (at the launch quantisation)".to_owned()
                } else {
                    "Empty slot: drop a clip, a pattern or a sample here  [2xLMB] a new empty MIDI clip  [Alt][2xLMB] the current pattern  [RMB] slot menu".to_owned()
                };
            }
            Some(clip) => {
                hint.text = if on_button {
                    "Clip Launch button: [LMB] launches the clip (at the launch quantisation)  [Enter] launches the selected clip".to_owned()
                } else {
                    let mut text = "Clip: [LMB] selects it, drag moves it ([Ctrl] copies)  [2xLMB] opens it  [RMB] clip menu".to_owned();
                    if default_key_acts {
                        text.push_str("  [0] deactivates / activates it");
                    }
                    text
                };
                hint.value = clip_name(song, grid, clip, clip_launch_look);
                if let Some(slot) = grid.slots.get(clip.grid_slot as usize) {
                    if slot.follow.enabled && (slot.follow.a != FollowKind::None || slot.follow.b != FollowKind::None) {
                        hint.value.push_str("  (Follow Action)");
                    }
                }
                hint.has_menu = true;
            }
        }
    }
    hint
}

fn track_title(song: &Song, track: i32) -> String {
    match song.playlist_tracks.get(track as usize) {
        Some(t) if !t.name.is_empty() => t.name.clone(),
        _ => format!("Track {}", track + 1),
    }
}

/// The grid's selection: the selected slot, the rectangle select started from, and the multi-track set.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ClipGridSelection {
    pub selected_track: i32,
    pub selected_scene: i32,
    pub scene_selected: bool,
    pub title_selected: bool,
    pub range_track0: i32,
    pub range_scene0: i32,
    pub range_end_track: i32,
    pub range_end_scene: i32,
    pub device_drop_track: i32,
    track_set: BTreeSet<i32>,
}

impl ClipGridSelection {
    pub fn new() -> Self {
        Self { range_track0: -1, range_scene0: -1, range_end_track: -1, range_end_scene: -1, device_drop_track: -1, ..Self::default() }
    }

    /// The selected slot.
    pub fn selection(&self) -> (i32, i32) {
        (self.selected_track, self.selected_scene)
    }

    /// The tracks selected together (empty set: only the selected track).
    pub fn selected_tracks(&self) -> Vec<i32> {
        if self.track_set.len() < 2 {
            return vec![self.selected_track];
        }
        self.track_set.iter().copied().collect()
    }

    /// A snapshot's multi-track selection: the last given track is the selected one.
    pub fn select_tracks(&mut self, tracks: &[i32]) {
        let last = tracks.last().copied();
        self.track_set = tracks.iter().copied().collect();
        if let Some(t) = last {
            self.selected_track = t;
        }
    }

    /// A track chosen in the Arrangement becomes the grid's selected track (one selection for both views).
    /// False for a track out of range.
    pub fn select_track_from_arrangement(&mut self, track: i32) -> bool {
        if !(0..MAX_TRACKS).contains(&track) {
            return false;
        }
        self.track_set.clear();
        self.selected_track = track;
        self.scene_selected = false;
        self.title_selected = true;
        true
    }

    pub fn select_slot(&mut self, track: i32, scene: i32) {
        self.selected_track = track;
        self.selected_scene = scene;
        self.scene_selected = false;
        self.title_selected = false;
    }

    pub fn select_scene(&mut self, scene: i32) {
        self.selected_scene = scene;
        self.scene_selected = true;
        self.title_selected = false;
    }

    pub fn scene_selection(&self) -> (i32, bool) {
        (self.selected_scene, self.scene_selected)
    }

    /// The rectangle is live while the selection is still the one it was made with.
    pub fn range_live(&self) -> bool {
        self.range_track0 >= 0 && !self.scene_selected && self.range_end_track == self.selected_track && self.range_end_scene == self.selected_scene
    }

    /// The rectangle selection's corners (t0 <= t1, s0 <= s1) when it is live around (track, scene)
    /// and covers more than one slot.
    pub fn range_around(&self, track: i32, scene: i32) -> Option<(i32, i32, i32, i32)> {
        if !self.range_live() || !self.in_range(track, scene) {
            return None;
        }
        let (t0, t1) = (self.range_track0.min(self.selected_track), self.range_track0.max(self.selected_track));
        let (s0, s1) = (self.range_scene0.min(self.selected_scene), self.range_scene0.max(self.selected_scene));
        (t0 != t1 || s0 != s1).then_some((t0, s0, t1, s1))
    }

    pub fn mark_range_end(&mut self) {
        self.range_end_track = self.selected_track;
        self.range_end_scene = self.selected_scene;
    }

    pub fn clear_range(&mut self) {
        self.range_track0 = -1;
        self.range_scene0 = -1;
    }

    pub fn select_range(&mut self, track0: i32, scene0: i32, track1: i32, scene1: i32) {
        self.scene_selected = false;
        self.title_selected = false;
        self.range_track0 = track0;
        self.range_scene0 = scene0;
        self.selected_track = track1;
        self.selected_scene = scene1;
        self.mark_range_end();
    }

    pub fn in_range(&self, track: i32, row: i32) -> bool {
        if !self.range_live() {
            return track == self.selected_track && row == self.selected_scene && !self.scene_selected;
        }
        track >= self.range_track0.min(self.selected_track)
            && track <= self.range_track0.max(self.selected_track)
            && row >= self.range_scene0.min(self.selected_scene)
            && row <= self.range_scene0.max(self.selected_scene)
    }

    /// How many slots of a `columns` × `rows` grid the selection covers.
    pub fn range_count(&self, columns: i32, rows: i32) -> i32 {
        let mut n = 0;
        for t in 0..columns {
            for r in 0..rows {
                n += self.in_range(t, r) as i32;
            }
        }
        n
    }

    /// The column a dragged device would land in; true when it changed.
    pub fn set_device_drop_track(&mut self, track: i32) -> bool {
        if track == self.device_drop_track {
            return false;
        }
        self.device_drop_track = track;
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use lynx_core::song::cliplauncher;
    use lynx_core::song::clip::{Clip, ClipKind};

    // Round 190rw: a drag moves only the clip the press took (its uid), and nothing when the song changed
    // under it (here, no clip, another clip or the same one).
    #[test]
    fn grid_drag_descriptions_and_holds() {
        assert_eq!(clip_grid_drag("lynx-grid-clip|3|4"), Some((3, 4)));
        assert_eq!(clip_grid_drag("lynx-grid-clip|3|4|ff"), Some((3, 4)));
        assert_eq!(clip_grid_drag("lynx-grid-clip|abc|4"), Some((0, 4))); // (getIntValue: no digits, 0)
        assert_eq!(clip_grid_drag("lynx-grid-clip|3"), None);
        assert_eq!(clip_grid_drag("lynx-grid-clip|-1|4"), None);
        assert_eq!(clip_grid_drag("lynx-grid-clip|3|-1"), None);
        assert_eq!(clip_grid_drag("lynx-grid-clip|3|4|5|6"), None);
        assert_eq!(clip_grid_drag("lynx-playlist-clip|3"), None);

        let mut song = Song::default();
        let uid: u64 = 0xfedc_ba98_7654_3210;
        let mut clip = Clip::default();
        clip.kind = ClipKind::Pattern;
        clip.length = 960;
        clip.uid = uid;
        assert_eq!(cliplauncher::set_clip(&mut song, 2, 3, clip), 0);

        let held = grid_drag_description(2, 3, uid);
        assert_eq!(clip_grid_drag(&held), Some((2, 3)));
        assert!(clip_grid_drag_holds(&song, &held));
        assert!(!clip_grid_drag_holds(&song, &grid_drag_description(2, 3, uid ^ 1)));
        assert!(!clip_grid_drag_holds(&song, &grid_drag_description(2, 4, uid)));
        // no uid: holds whatever the slot holds
        assert!(clip_grid_drag_holds(&song, "lynx-grid-clip|2|3"));
        assert!(clip_grid_drag_holds(&song, &grid_drag_description(9, 9, 0)));
        assert!(!clip_grid_drag_holds(&song, "not-a-drag"));
        cliplauncher::clear_clip(&mut song, 2, 3);
        assert!(!clip_grid_drag_holds(&song, &held));
    }

    // The Playlist's drag: its description, its index, and whether the clip there is still the dragged one.
    #[test]
    fn playlist_drag_descriptions_and_holds() {
        assert_eq!(playlist_clip_drag("lynx-playlist-clip|7|ff"), Some(7));
        assert_eq!(playlist_clip_drag("lynx-playlist-clip|0"), Some(0));
        assert_eq!(playlist_clip_drag("lynx-playlist-clip|-1"), None);
        assert_eq!(playlist_clip_drag("lynx-grid-clip|1"), None);

        let mut song = Song::default();
        let mut clip = Clip::default();
        clip.uid = 0xabc;
        song.playlist.push(clip);
        assert_eq!(playlist_clip_drag_description(0, 0xabc), "lynx-playlist-clip|0|abc");
        assert_eq!(playlist_clip_drag_description(0, 0), "lynx-playlist-clip|0");
        assert!(playlist_clip_drag_holds(&song, &playlist_clip_drag_description(0, 0xabc)));
        assert!(playlist_clip_drag_holds(&song, &playlist_clip_drag_description(0, 0)));
        assert!(!playlist_clip_drag_holds(&song, &playlist_clip_drag_description(0, 0xabd)));
        assert!(!playlist_clip_drag_holds(&song, &playlist_clip_drag_description(1, 0xabc)));
        assert!(!playlist_clip_drag_holds(&song, "not-a-drag"));
    }

    // Round 190lr: the multi-track set, the selected slot, and the rectangle select.
    #[test]
    fn selection_bookkeeping_and_ranges() {
        let mut s = ClipGridSelection::new();
        assert_eq!(s.selection(), (0, 0));
        assert_eq!(s.selected_tracks(), vec![0]);
        s.select_tracks(&[3, 1, 3]);
        assert_eq!(s.selected_tracks(), vec![1, 3]);
        assert_eq!(s.selection(), (3, 0));
        s.select_tracks(&[]);
        assert_eq!(s.selected_tracks(), vec![3]);

        assert!(s.select_track_from_arrangement(5));
        assert_eq!(s.selection(), (5, 0));
        assert!(s.title_selected && !s.scene_selected);
        assert_eq!(s.selected_tracks(), vec![5]); // (the set was cleared)
        assert!(!s.select_track_from_arrangement(-1));
        assert!(!s.select_track_from_arrangement(MAX_TRACKS));
        assert_eq!(s.selection(), (5, 0));

        s.select_slot(2, 4);
        assert_eq!(s.selection(), (2, 4));
        assert!(!s.scene_selected && !s.title_selected);
        s.select_scene(6);
        assert_eq!(s.scene_selection(), (6, true));
        assert!(!s.in_range(6, 6)); // (a scene is not a slot)

        s.select_range(1, 1, 3, 4);
        assert!(s.range_live());
        for (t, r) in [(1, 1), (1, 4), (3, 1), (3, 4), (2, 2)] {
            assert!(s.in_range(t, r), "{t},{r}");
        }
        assert!(!s.in_range(0, 1) && !s.in_range(3, 5));
        assert_eq!(s.range_count(5, 6), 12);
        // any other selection ends the rectangle
        s.select_slot(0, 0);
        assert!(!s.range_live());
        assert!(s.in_range(0, 0));
        assert_eq!(s.range_count(5, 6), 1);
        s.clear_range();
        assert_eq!(s.range_track0, -1);

        assert!(s.set_device_drop_track(4));
        assert!(!s.set_device_drop_track(4));
        assert_eq!(s.device_drop_track, 4);
    }

    // Round qafix190kq: columns skip take lanes and (unless shown) hidden tracks; a lane holding
    // grid clips keeps its column, and a clip past the tracks extends the map.
    #[test]
    fn column_map_skips_lanes_and_hidden_tracks() {
        use lynx_core::song::playlist::PlaylistTrack;
        let mut song = Song::default();
        for _ in 0..12 {
            song.playlist_tracks.push(PlaylistTrack::default());
        }
        song.playlist_tracks[2].grouped = true;
        song.playlist_tracks[2].take_lane = true;
        song.playlist_tracks[4].hidden = true;
        let mut grid = ClipGrid::default();
        let m = ColumnMap::build(&song, &grid, false);
        assert_eq!(m.column_count(), 12);
        assert_eq!(m.shown_columns(), 10);
        assert_eq!(m.track_of_column(0), 0);
        assert_eq!(m.track_of_column(1), 1);
        assert_eq!(m.track_of_column(2), 3);
        assert_eq!(m.track_of_column(3), 5);
        assert_eq!(m.column_of_track(2), -1);
        assert_eq!(m.column_of_track(4), -1);
        assert_eq!(m.column_of_track(3), 2);
        assert_eq!(m.track_of_column(-1), -1);
        assert_eq!(m.track_of_column(10), -1);
        assert_eq!(m.column_of_track(12), -1);
        assert_eq!(m.step_track(1, 1), 3);
        assert_eq!(m.step_track(2, 1), 0); // (a lane: the first column)
        assert_eq!(m.step_track(11, 1), 11);
        assert_eq!(m.step_track(0, -1), 0);

        // Show hidden tracks: the hidden one gets its column back
        let h = ColumnMap::build(&song, &grid, true);
        assert_eq!(h.shown_columns(), 11);
        assert_eq!(h.track_of_column(3), 4);

        // A lane that holds grid clips keeps its column
        grid.clips.push(Clip { track: 2, ..Clip::default() });
        let c = ColumnMap::build(&song, &grid, false);
        assert_eq!(c.shown_columns(), 11);
        assert_eq!(c.column_of_track(2), 2);
        // A clip past the Playlist's tracks extends the map
        grid.clips.push(Clip { track: 20, ..Clip::default() });
        let e = ColumnMap::build(&song, &grid, false);
        assert_eq!(e.column_count(), 21);
        assert_eq!(e.column_of_track(20), 19);
        assert_eq!(e.track_of_column(19), 20);
        // Fewer tracks than columns: the map always has minColumns
        let mut small = Song::default();
        for _ in 0..3 {
            small.playlist_tracks.push(PlaylistTrack::default());
        }
        let s = ColumnMap::build(&small, &ClipGrid::default(), false);
        assert_eq!(s.column_count(), MIN_COLUMNS);
        assert_eq!(s.track_of_column(7), 7);
    }

    fn geometry_map() -> ColumnMap {
        use lynx_core::song::playlist::PlaylistTrack;
        let mut song = Song::default();
        for _ in 0..4 {
            song.playlist_tracks.push(PlaylistTrack::default());
        }
        ColumnMap::build(&song, &ClipGrid::default(), false)
    }

    fn geometry() -> GridGeometry {
        GridGeometry {
            column_width: 100,
            row_height: 18,
            header_height: 20,
            launch_zone: 10,
            scroll_x: 0,
            scroll_y: 0,
            cells_right: 400,
            cells_bottom: 200,
            status_height: 19,
            scene_x: 500,
            rows: 8,
        }
    }

    #[test]
    fn column_and_cell_geometry() {
        let map = geometry_map();
        let g = geometry();
        assert_eq!(row_count(&ClipGrid::default()), MIN_ROWS);
        assert_eq!(g.x_of_column(2), 200);
        assert_eq!(g.column_x(&map, 3), 300);
        assert_eq!(g.column_x(&map, 9), (map.shown_columns() + 9 - map.column_count()) * 100);
        assert_eq!(g.track_at_x(&map, 350), 3);
        assert_eq!(g.track_at_x(&map, 400), -1);
        assert_eq!(g.track_at_x(&map, -1), -1);
        assert_eq!(g.header_track_at(&map, 350, 10), 3);
        assert_eq!(g.header_track_at(&map, 350, 20), -1);
        assert_eq!(g.status_track_at(&map, 350, 205), 3);
        assert_eq!(g.status_track_at(&map, 350, 199), -1);
        assert_eq!(g.row_y(2), 20 + 36);

        assert_eq!(g.hit_test_cell(&map, 350, 57), Cell { track: 3, scene: 2 });
        assert_eq!(g.hit_test_cell(&map, 450, 57), Cell { track: -1, scene: -1 }); // (the scene column's gap)
        assert_eq!(g.hit_test_cell(&map, 350, 181), Cell { track: 3, scene: -1 }); // (the row past the last scene)
        assert_eq!(g.hit_test_cell(&map, 350, 200), Cell { track: -1, scene: -1 });
        assert_eq!(g.hit_test_cell(&map, 350, 10), Cell { track: -1, scene: -1 });

        let scrolled = GridGeometry { scroll_x: 250, scroll_y: 40, ..g };
        assert_eq!(scrolled.first_column(&map), 2);
        assert_eq!(scrolled.next_shown(&map, 1), 2);
        assert_eq!(scrolled.next_shown(&map, 7), 8);
        assert_eq!(scrolled.first_row(), 2);
    }

    // Round 190lr: in Live's look the launch button under the pointer is hovered, nothing else.
    #[test]
    fn hover_classifies_slots_stops_and_scenes() {
        let map = geometry_map();
        let g = geometry();
        assert_eq!(hover_at(&map, &g, 5, 57, false, false), HoverState::new());

        assert!(hover_at(&map, &g, 5, 205, true, false).hovering(HoverButton::TrackStop, 0, -1));
        let none = hover_at(&map, &g, 50, 205, true, false);
        assert!(none.hovering(HoverButton::None, 0, -1));

        // the scene column: its launch zone, unless a field there is grabbed
        assert!(hover_at(&map, &g, 505, 57, true, false).hovering(HoverButton::Scene, -1, 2));
        assert!(hover_at(&map, &g, 550, 57, true, false).hovering(HoverButton::None, -1, -1));
        assert!(hover_at(&map, &g, 505, 57, true, true).hovering(HoverButton::None, -1, -1));

        // a slot: its launch button
        assert!(hover_at(&map, &g, 5, 57, true, false).hovering(HoverButton::Slot, 0, 2));
        assert!(hover_at(&map, &g, 50, 57, true, false).hovering(HoverButton::None, -1, -1));

        let mut s = HoverState::new();
        assert!(s.set(HoverButton::Slot, 1, 2));
        assert!(!s.set(HoverButton::Slot, 1, 2));
        assert!(s.hovering(HoverButton::Slot, 1, 2));
        assert!(s.set(HoverButton::None, -1, -1));
    }

    // The Follow Action menu of a clip and of a scene (core/Song.h's ClipFollow).
    #[test]
    fn follow_menu_items() {
        use lynx_core::song::playlist::PlaylistTrack;
        let mut song = Song::default();
        for _ in 0..2 {
            song.playlist_tracks.push(PlaylistTrack::default());
        }
        let mut clip = Clip::default();
        clip.kind = ClipKind::Pattern;
        clip.length = 960;
        cliplauncher::set_clip(&mut song, 0, 2, clip);
        let grid = song.clip_grid.clone().unwrap();
        let f = ClipFollow::default();
        let bars = 4 * 960;

        let m = follow_menu_model(&grid, 0, 0, &f, bars);
        assert_eq!(m.items[0].text, "On");
        assert!(!m.items[0].checked);
        let a = m.items[1].submenu.as_ref().unwrap();
        assert!(a.iter().any(|i| i.text == "Next" && i.checked));
        // jump: only the rows of this column that have a clip (scene 2 here)
        assert_eq!(a.iter().filter(|i| i.text.starts_with("Jump to scene")).count(), 1);
        assert!(a.iter().any(|i| i.text == "Jump to scene 3" && !i.checked));
        let chance = m.items[3].submenu.as_ref().unwrap();
        assert!(chance.iter().any(|i| i.text == "100 / 0" && i.checked));
        assert!(chance.iter().any(|i| i.text == "75 / 25" && !i.checked));
        let after = m.items[4].submenu.as_ref().unwrap();
        assert!(after.iter().any(|i| i.text == "1 passes of the clip" && i.checked));
        assert!(after.iter().any(|i| i.text == "1 bars" && !i.checked)); // (linked: passes, not bars)

        // a scene: jumps to any other scene, and no Linked mode
        let sm = follow_menu_model(&grid, -1, 2, &f, bars);
        let sa = sm.items[1].submenu.as_ref().unwrap();
        assert_eq!(sa.iter().filter(|i| i.text.starts_with("Jump to scene")).count(), 2);
        let safter = sm.items[4].submenu.as_ref().unwrap();
        assert!(!safter.iter().any(|i| i.text.contains("passes")));
        assert!(safter.iter().any(|i| i.text == "1 bars" && i.checked));

        // the jump target is checked when chosen
        let jump = ClipFollow { a: FollowKind::Jump, jump_a: 2, ..ClipFollow::default() };
        let jm = follow_menu_model(&grid, 0, 0, &jump, bars);
        assert!(jm.items[1].submenu.as_ref().unwrap().iter().any(|i| i.text == "Jump to scene 3" && i.checked));
    }

    #[test]
    fn scene_field_menu_items() {        use lynx_core::song::project::ClipGridScene;
        let mut grid = ClipGrid::default();
        grid.scenes.push(ClipGridScene::default());
        let m = scene_field_menu_model(&grid, 0, 1);
        assert_eq!(m.items.len(), 1);
        assert_eq!(m.items[0].shown_text(), "Return to Default\tDel");
        assert!(!m.items[0].enabled); // (no tempo set)
        grid.scenes[0].tempo = 120.0;
        grid.scenes[0].beats_per_bar = 3;
        assert!(scene_field_menu_model(&grid, 0, 1).items[0].enabled);
        assert!(scene_field_menu_model(&grid, 0, 2).items[0].enabled);
        assert!(!scene_field_menu_model(&grid, 5, 1).items[0].enabled);
    }

    // Live's Main track menu in Live's look: Live's items in order, then LYNX's scene items.
    #[test]
    fn live_scene_menu_items() {
        use lynx_core::song::project::ClipGridScene;
        let mut grid = ClipGrid::default();
        grid.scenes.push(ClipGridScene { tempo: 120.0, beats_per_bar: 3, ..ClipGridScene::default() });
        grid.scenes.push(ClipGridScene::default());
        let m = live_scene_menu_model(
            &grid,
            0,
            130.0,
            4 * 960,
            &MenuContext { select_next_on_launch: true, ..MenuContext::default() },
        );
        assert!(m.items[0].text == "Duplicate" && m.items[0].shortcut.as_deref() == Some("Ctrl+D"));
        assert!(m.find("Delete").unwrap().enabled);
        assert!(m.find("Cancel Scene Launch").unwrap().enabled);
        assert!(m.find("Select Next Scene on Launch (Pref)").unwrap().checked);
        assert!(!m.find("Trigger Recording on Launch (Pref)").unwrap().checked);
        assert!(m.find("Disable scene time signature").is_some());
        let colour = m.find("Change color").unwrap();
        assert_eq!(colour.submenu.as_ref().unwrap()[0].text, "Default");
        assert!(colour.submenu.as_ref().unwrap()[0].checked); // (the scene's colour is 0)
        assert!(m.find("Scene tempo: 120.00 (remove)").is_some());
        let follow = m.find("Follow Action").unwrap().submenu.as_ref().unwrap();
        assert_eq!(follow[0].text, "On");

        let one = ClipGrid::default();
        let o = live_scene_menu_model(
            &one,
            5,
            99.5,
            4 * 960,
            &MenuContext { record_on_launch: true, ..MenuContext::default() },
        );
        assert!(!o.find("Delete").unwrap().enabled); // (one scene: no delete)
        assert!(o.find("Trigger Recording on Launch (Pref)").unwrap().checked);
        assert!(o.find("Scene tempo: take 99.50 when launched").is_some());
        assert!(o.find("Disable scene time signature").is_none());
        // a jump target: the scene menu jumps to any other scene
        let f = ClipFollow { a: FollowKind::Jump, jump_a: 1, ..ClipFollow::default() };
        grid.scenes[0].follow = f;
        let j = live_scene_menu_model(&grid, 0, 130.0, 4 * 960, &MenuContext::default());
        let actions = j.find("Follow Action").unwrap().submenu.as_ref().unwrap()[1].submenu.as_ref().unwrap();
        assert!(actions.iter().any(|i| i.text == "Jump to scene 2" && i.checked));
    }

    #[allow(clippy::too_many_arguments)]
    fn hint(
        song: &Song,
        grid: &ClipGrid,
        map: &ColumnMap,
        g: &GridGeometry,
        x: i32,
        y: i32,
        arms_shown: bool,
        armed: bool,
        taken: bool,
        key_acts: bool,
    ) -> GridHint {
        hover_hint(song, grid, map, g, x, y, 22, arms_shown, |_| taken, |_| armed, key_acts, false)
    }

    // Round 190im: what the part under the mouse is and does, in the hint bar.
    #[test]
    fn hover_hints_for_headers_status_scenes_and_slots() {
        let map = geometry_map();
        let g = geometry();
        let mut song = Song::default();
        for _ in 0..4 {
            song.playlist_tracks.push(Default::default());
        }
        let grid = ClipGrid::default();

        let h = hint(&song, &grid, &map, &g, 350, 10, false, false, false, false);
        assert!(h.text.starts_with("Track title:"));
        assert_eq!(h.value, "Track 4");
        assert!(h.has_menu);
        let h = hint(&song, &grid, &map, &g, 390, 10, false, false, true, false);
        assert!(h.text.starts_with("Back to Arrangement:"));

        let h = hint(&song, &grid, &map, &g, 5, 205, false, false, false, false);
        assert!(h.text.starts_with("Clip Stop button:"));
        let h = hint(&song, &grid, &map, &g, 50, 205, false, false, false, false);
        assert!(h.text.starts_with("Track status:"));
        let h = hint(&song, &grid, &map, &g, 80, 205, false, false, false, false);
        assert!(h.text.starts_with("Arm Session Recording:"));
        let h = hint(&song, &grid, &map, &g, 80, 205, true, false, false, false); // (the arm button hidden)
        assert!(h.text.starts_with("Track status:"));

        let h = hint(&song, &grid, &map, &g, 505, 57, false, false, false, false);
        assert!(h.text.starts_with("Scene Launch button:"));
        assert_eq!(h.value, "3");
        assert!(h.has_menu);
        let h = hint(&song, &grid, &map, &g, 550, 57, false, false, false, false);
        assert!(h.text.starts_with("Scene:"));

        let h = hint(&song, &grid, &map, &g, 5, 57, false, false, false, false);
        assert!(h.text.starts_with("Clip Stop button:"));
        let h = hint(&song, &grid, &map, &g, 5, 57, false, true, false, false);
        assert!(h.text.starts_with("Clip Record button:"));
        let h = hint(&song, &grid, &map, &g, 50, 57, false, false, false, false);
        assert!(h.text.starts_with("Empty slot:"));
        assert_eq!(hint(&song, &grid, &map, &g, 350, 500, false, false, false, false), GridHint::default());
    }

    #[test]
    fn hover_hint_names_a_clip_and_its_follow_action() {
        let map = geometry_map();
        let g = geometry();
        let mut song = Song::default();
        for _ in 0..4 {
            song.playlist_tracks.push(Default::default());
        }
        let mut clip = Clip::default();
        clip.kind = ClipKind::Pattern;
        clip.length = 960;
        let slot = cliplauncher::set_clip(&mut song, 0, 2, clip);
        assert_eq!(slot, 0);
        song.clip_grid.as_mut().unwrap().slots[0].name = "Loop".to_owned();
        {
            let grid = song.clip_grid.as_ref().unwrap();
            let h = hint(&song, grid, &map, &g, 5, 57, false, false, false, false);
            assert!(h.text.starts_with("Clip Launch button:"));
            let h = hint(&song, grid, &map, &g, 50, 57, false, false, false, true);
            assert!(h.text.starts_with("Clip:"));
            assert!(h.text.contains("[0] deactivates"));
            assert_eq!(h.value, "Loop");
        }
        {
            let grid = song.clip_grid.as_mut().unwrap();
            grid.slots[0].follow.enabled = true;
            grid.slots[0].follow.a = FollowKind::Next;
        }
        let grid = song.clip_grid.as_ref().unwrap();
        let h = hint(&song, grid, &map, &g, 50, 57, false, false, false, false);
        assert_eq!(h.value, "Loop  (Follow Action)");
    }

    #[test]
    fn clip_names_come_from_slot_pattern_or_channel() {        use lynx_core::song::pattern::Pattern;
        use lynx_core::song::project::ClipGridSlot;
        let mut song = Song::default();
        let mut clip = Clip::default();
        clip.grid_slot = 0;
        let mut grid = ClipGrid::default();
        grid.slots.push(ClipGridSlot { name: "Named".to_owned(), ..ClipGridSlot::default() });
        assert_eq!(clip_name(&song, &grid, &clip, false), "Named");
        grid.slots[0].name.clear();
        grid.slots[0].blank_name = true;
        assert_eq!(clip_name(&song, &grid, &clip, true), "");
        assert_eq!(clip_name(&song, &grid, &clip, false), "");
        grid.slots[0].blank_name = false;
        clip.kind = ClipKind::Pattern;
        clip.pattern = 0;
        song.patterns.push(Pattern { name: "Pat".to_owned(), ..Pattern::default() });
        assert_eq!(clip_name(&song, &grid, &clip, false), "Pat");
        let mut audio = Clip::default();
        audio.kind = ClipKind::Audio;
        audio.channel = 0;
        let mut channel = lynx_core::song::channel::ChannelDef::default();
        channel.name = "Sample".to_owned();
        song.channels.push(channel);
        assert_eq!(clip_name(&song, &grid, &audio, false), "Sample");
        clip.grid_slot = 99;
        clip.pattern = 9;
        assert_eq!(clip_name(&song, &grid, &clip, false), "");
    }

    fn slot_song() -> Song {
        use lynx_core::song::playlist::PlaylistTrack;
        let mut song = Song::default();
        for _ in 0..3 {
            song.playlist_tracks.push(PlaylistTrack::default());
        }
        song.patterns.push(lynx_core::song::pattern::Pattern { name: "Pat".to_owned(), ..Default::default() });
        let mut clip = Clip::default();
        clip.kind = ClipKind::Pattern;
        clip.length = 960;
        cliplauncher::set_clip(&mut song, 0, 1, clip);
        let mut second = Clip::default();
        second.kind = ClipKind::Pattern;
        second.length = 960;
        cliplauncher::set_clip(&mut song, 0, 2, second);
        song
    }

    // The slot menu: Live's clip items in Live's order, or LYNX's own.
    #[test]
    fn slot_menu_items() {
        let mut song = slot_song();
        let grid = song.clip_grid.clone().unwrap();
        let sel = ClipGridSelection::new();
        let ctx = MenuContext { can_paste: true, ..MenuContext::default() };
        let m = slot_menu_model(&song, &grid, &sel, 0, 1, &ctx, 4 * 960);
        assert!(m.find("Put a pattern here").unwrap().submenu.as_ref().unwrap().iter().any(|i| i.text == "Pat"));
        assert!(m.find("Launch quantisation").is_some());
        assert!(m.find("Launch mode").is_some());
        assert!(m.find("Follow action").is_some());
        assert!(m.find("Deactivate Clip").is_some());
        assert!(m.find("Paste").unwrap().enabled);
        assert!(m.find("Cut").is_some() && m.find("Duplicate").is_some() && m.find("Delete").is_some());
        // an empty slot: paste, a new empty clip, the stop button
        let e = slot_menu_model(&song, &grid, &sel, 1, 0, &MenuContext::default(), 4 * 960);
        assert!(e.find("Insert empty MIDI clip").is_some());
        assert!(e.find("Stop button (a scene stops this track here)").unwrap().checked);
        assert!(!e.find("Paste").unwrap().enabled);
        // the live look: Live's order first
        let live = slot_menu_model(&song, &grid, &sel, 0, 1, &MenuContext { live_look: true, ..MenuContext::default() }, 4 * 960);
        assert_eq!(live.items[0].text, "Cut");
        assert_eq!(live.items[1].text, "Copy");
        assert_eq!(live.items[2].text, "Duplicate");
        assert_eq!(live.items[3].text, "Delete");
        assert!(live.find("Change color").is_some());
        assert!(live.find("Select on Launch (Pref)").is_some());
        // a rectangle of two clips: Create Follow Action Chain
        let mut block = ClipGridSelection::new();
        block.select_range(0, 1, 0, 2);
        let r = slot_menu_model(&song, &grid, &block, 0, 1, &MenuContext::default(), 4 * 960);
        assert!(r.find("Create Follow Action Chain").is_some());
        // the slot's settings drive the launch submenus
        song.clip_grid.as_mut().unwrap().slots[0].legato = true;
        let grid = song.clip_grid.clone().unwrap();
        let l = slot_menu_model(&song, &grid, &sel, 0, 1, &MenuContext::default(), 4 * 960);
        assert!(l.find("Legato (keep the position)").unwrap().checked);
    }

    #[test]
    fn header_menu_items() {
        let mut song = slot_song();
        song.playlist_tracks[0].name = "Drums".to_owned();
        let ctx = MenuContext { row_count: 8, return_count: 0, max_returns: 8, ..MenuContext::default() };
        let m = header_menu_model(&song, 0, &ctx);
        assert!(m.find("Duplicate").unwrap().enabled);
        assert!(m.find("Insert Return Track").unwrap().enabled);
        assert!(m.find("Select Track Content").unwrap().enabled);
        assert!(m.find("Change color").unwrap().submenu.is_some());
        assert!(!m.find("Assign Track Color to Clips").unwrap().enabled);
        assert!(m.find("Hide Track").is_some());
        let full = header_menu_model(&song, 0, &MenuContext { return_count: 8, max_returns: 8, row_count: 0, ..MenuContext::default() });
        assert!(!full.find("Insert Return Track").unwrap().enabled);
        assert!(!full.find("Select Track Content").unwrap().enabled);
        song.playlist_tracks[0].hidden = true;
        assert!(header_menu_model(&song, 0, &ctx).find("Hide Track").unwrap().checked);
    }

    #[test]
    fn scene_menu_items() {
        use lynx_core::song::project::ClipGridScene;
        let mut grid = ClipGrid::default();
        grid.scenes.push(ClipGridScene { tempo: 120.0, beats_per_bar: 3, ..ClipGridScene::default() });
        grid.scenes.push(ClipGridScene::default());
        let ctx = MenuContext { queued_scene: 0, section_count: 2, slot_record_bars: 4, ..MenuContext::default() };
        let m = scene_menu_model(&grid, 0, 130.0, &ctx, 4 * 960);
        assert!(m.find("Cancel Scene Launch").unwrap().enabled);
        assert!(m.find("Delete scene").unwrap().enabled);
        assert!(m.find("Scene tempo: 120.00 (remove)").is_some());
        assert!(m.find("Disable scene time signature").is_some());
        assert!(m.find("Follow Action").is_some());
        assert!(m.find("Create scenes from sections (2)").is_some());
        assert!(m.find("Follow actions on the whole grid").unwrap().checked);
        let fixed = m.find("Fixed recording length").unwrap().submenu.as_ref().unwrap();
        assert!(fixed.iter().any(|i| i.text == "4 bars" && i.checked));
        assert!(fixed.iter().any(|i| i.text == "Off" && !i.checked));
        let one = scene_menu_model(&ClipGrid::default(), 4, 99.5, &MenuContext::default(), 4 * 960);
        assert!(!one.find("Delete scene").unwrap().enabled); // (one scene)
        assert!(!one.find("Cancel Scene Launch").unwrap().enabled);
        assert!(one.find("Scene tempo: take 99.50 when launched").is_some());
        assert!(one.find("Disable scene time signature").is_none());
    }

    #[test]
    fn grid_options_items() {
        let mut grid = ClipGrid::default();
        grid.back_on_stop = true;
        grid.follow_actions = false;
        let ctx = MenuContext {
            scene_fields_on: true,
            section_count: 0,
            slot_record_bars: 0,
            mixer_items: vec![MenuItem::label("Show Mixer")],
            ..MenuContext::default()
        };
        let m = grid_options_menu(&ctx, &grid);
        assert!(!m.find("Create scenes from sections").unwrap().enabled);
        assert!(m.find("Scene tempo and time signature").unwrap().checked);
        assert!(m.find("Give tracks back to the Playlist when the transport stops").unwrap().checked);
        assert!(!m.find("Follow actions on the whole grid").unwrap().checked);
        assert!(m.find("Mixer").unwrap().submenu.as_ref().unwrap().iter().any(|i| i.text == "Show Mixer"));
        let fixed = m.find("Fixed recording length").unwrap().submenu.as_ref().unwrap();
        assert!(fixed.iter().any(|i| i.text == "Off" && i.checked));
        assert!(fixed.iter().any(|i| i.text == "32 bars" && !i.checked));
    }
}
