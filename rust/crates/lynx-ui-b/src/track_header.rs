//! Port of `src/core/TrackHeaderGestures.h`: FL Studio 2026's Playlist track-header mouse rules (the selection a
// press makes, the range a drag adds or removes, the resize band and heights, the side strips). The JUCE header
// widget stays the host.

use lynx_platform::playlist_view::{even_track_height, MAX_TRACK_HEIGHT, MIN_TRACK_HEIGHT};

/// FUN_012e83e0's modes that a header press uses: 0 add, 1 only this one, 2 toggle, 3 remove.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum SelMode {
    Add,
    #[default]
    Only,
    Toggle,
    Remove,
}

/// `selected` is kept sorted and without duplicates.
pub fn apply_selection(selected: &mut Vec<i32>, track: i32, mode: SelMode) {
    if track < 0 {
        return;
    }
    let at = selected.partition_point(|&t| t < track);
    let has = at < selected.len() && selected[at] == track;
    match mode {
        SelMode::Only => *selected = vec![track],
        SelMode::Add => {
            if !has {
                selected.insert(at, track);
            }
        }
        SelMode::Remove => {
            if has {
                selected.remove(at);
            }
        }
        SelMode::Toggle => {
            if has {
                selected.remove(at);
            } else {
                selected.insert(at, track);
            }
        }
    }
}

/// FUN_012e8740: every track from the anchor to the one under the mouse is added (or removed); a range only grows.
pub fn apply_range(selected: &mut Vec<i32>, anchor: i32, track: i32, adding: bool) {
    for t in anchor.min(track)..=anchor.max(track) {
        apply_selection(selected, t, if adding { SelMode::Add } else { SelMode::Remove });
    }
}

/// The clips a press on the header selects (the clips of the tracks it crosses).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum ClipPick {
    #[default]
    None,
    Replace,
    Add,
}

/// What a drag across the headers does after the press.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum RangeDrag {
    #[default]
    None,
    Select,
    Deselect,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PressPlan {
    pub mode: SelMode,
    pub clips: ClipPick,
    /// Ctrl+Shift: the drag selects when the press left the track selected, else deselects.
    pub range_follows_result: bool,
    pub drag: RangeDrag,
    /// LYNX's own Shift+click: the tracks from the last clicked one.
    pub lynx_shift_range: bool,
    /// With Ctrl alone a click toggles (the drag does FL's Ctrl press).
    pub ctrl_click_toggles: bool,
}

impl Default for PressPlan {
    fn default() -> Self {
        Self {
            mode: SelMode::Only,
            clips: ClipPick::None,
            range_follows_result: false,
            drag: RangeDrag::None,
            lynx_shift_range: false,
            ctrl_click_toggles: false,
        }
    }
}

/// A left press on the header's plain area. `ctrl` is FL's Ctrl (Cmd on a Mac).
pub fn plan_press(ctrl: bool, shift: bool, alt: bool) -> PressPlan {
    let mut p = PressPlan::default();
    if ctrl && !alt {
        if shift {
            p.mode = SelMode::Toggle;
            p.clips = ClipPick::Add;
            p.range_follows_result = true;
        } else {
            p.mode = SelMode::Only;
            p.clips = ClipPick::Replace;
            p.drag = RangeDrag::Select;
            p.ctrl_click_toggles = true;
        }
        return p;
    }
    if shift && !ctrl && !alt {
        p.lynx_shift_range = true;
    }
    p
}

pub fn drag_after(plan: &PressPlan, track_now_selected: bool) -> RangeDrag {
    if plan.range_follows_result {
        return if track_now_selected { RangeDrag::Select } else { RangeDrag::Deselect };
    }
    plan.drag
}

// --- the resize band ---

/// A quarter of the row, 4 to 14 px. Rows of 6 px or less have none.
pub fn resize_band(row_height: i32) -> i32 {
    (row_height / 4).clamp(4, 14)
}

pub fn in_resize_band(row_height: i32, y_from_top: i32) -> bool {
    row_height > 6 && y_from_top < row_height && y_from_top >= row_height - resize_band(row_height)
}

/// What a left press on the band does.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BandPress {
    Resize,
    ToggleLock,
    Reset,
}

pub fn band_press(locked: bool, double_click: bool, alt: bool) -> BandPress {
    if locked || double_click {
        return BandPress::ToggleLock;
    }
    if alt { BandPress::Reset } else { BandPress::Resize }
}

/// FL's quick lock flip: the locked size is negated.
pub fn flipped_lock(locked_height: i32) -> i32 {
    let locked = if locked_height == 0 { -1 } else { locked_height };
    -locked
}

// --- the drag ---

/// One track: its row follows the mouse, within FL's limits and even.
pub fn dragged_height(start_height: i32, dy: i32) -> i32 {
    even_track_height(start_height + dy)
}

/// The dragged track is one of several selected: they all take the distance from the first selected track's top to
/// the mouse, shared by the selected tracks down to the dragged one. 0 when not above the smallest row.
pub fn selected_height(selected: &[i32], dragged: i32, first_top: i32, mouse_y: i32) -> i32 {
    let mut index = 1;
    for (i, &t) in selected.iter().enumerate() {
        if t == dragged {
            index = i as i32 + 1;
            break;
        }
    }
    let h = ((mouse_y - first_top) as f64 / index as f64).round() as i32;
    if h > MIN_TRACK_HEIGHT { even_track_height(h) } else { 0 }
}

/// 32 px above a row already at its smallest flips "Group with above track".
pub const GROUP_GESTURE_DISTANCE: i32 = 32;

pub fn group_gesture(new_height: i32, mouse_y: i32, row_top: i32) -> bool {
    new_height <= MIN_TRACK_HEIGHT && mouse_y - row_top <= -GROUP_GESTURE_DISTANCE
}

// --- the header's two side strips ---

pub const LOCK_STRIP_WIDTH: i32 = 10;
pub const SELECTION_STRIP_WIDTH: i32 = 9;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum HeaderZone {
    LockStrip,
    Plate,
    SelectionStrip,
}

pub fn zone_at(x: i32, header_width: i32) -> HeaderZone {
    if x >= header_width - SELECTION_STRIP_WIDTH {
        return HeaderZone::SelectionStrip;
    }
    if x < LOCK_STRIP_WIDTH { HeaderZone::LockStrip } else { HeaderZone::Plate }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum StripAction {
    Only,
    Toggle,
    CtrlPress,
    OnlyOrAll,
}

pub fn strip_press(ctrl: bool, shift: bool, right_button: bool, double_click: bool) -> StripAction {
    if right_button {
        return StripAction::Toggle;
    }
    if double_click && !ctrl && !shift {
        return StripAction::OnlyOrAll;
    }
    if ctrl {
        return StripAction::CtrlPress;
    }
    if shift { StripAction::Toggle } else { StripAction::Only }
}

/// FL's mode 5 (only <-> all).
pub fn apply_only_or_all(selected: &mut Vec<i32>, track: i32, count: i32) {
    if track < 0 {
        return;
    }
    if selected.len() == 1 && selected[0] == track && count > 1 {
        *selected = (0..count).collect();
    } else {
        *selected = vec![track];
    }
}

/// LYNX's Ctrl+click toggle: the track's clips join when it becomes selected and leave when it is deselected.
pub fn toggle_track_clips(clip_selection: &mut Vec<i32>, clip_tracks: &[i32], track: i32, now_selected: bool) {
    for (i, &t) in clip_tracks.iter().enumerate() {
        if t != track {
            continue;
        }
        let i = i as i32;
        let at = clip_selection.iter().position(|&c| c == i);
        if now_selected && at.is_none() {
            clip_selection.push(i);
        } else if !now_selected {
            if let Some(at) = at {
                clip_selection.remove(at);
            }
        }
    }
}

/// The row height a resize keeps inside FL's limits.
pub fn clamp_row_height(h: i32) -> i32 {
    h.clamp(MIN_TRACK_HEIGHT, MAX_TRACK_HEIGHT)
}

// --- the header drag state machines ---

/// A press on a header and the drag that follows it: the selection it made, the range the drag adds or
/// removes, and (on the resize band) the height the drag would give the row.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct HeaderDrag {
    pub plan: PressPlan,
    pub anchor: i32,
    pub selected: Vec<i32>,
    /// Whether the range drag adds (decided at the press, for Ctrl+Shift).
    pub adding: bool,
    pub active: bool,
    // resize
    pub track: i32,
    pub start_height: i32,
    pub down_y: i32,
    pub row_top: i32,
    pub first_top: i32,
}

impl HeaderDrag {
    /// A plain-area press: applies the press plan's selection rule to `selected` (LYNX's Shift+click
    /// ranges from `last_clicked`). Returns the plan.
    pub fn press(&mut self, selected: &[i32], track: i32, ctrl: bool, shift: bool, alt: bool, last_clicked: i32) -> PressPlan {
        self.plan = plan_press(ctrl, shift, alt);
        self.anchor = track;
        self.selected = selected.to_vec();
        if self.plan.lynx_shift_range && last_clicked >= 0 {
            apply_range(&mut self.selected, last_clicked, track, true);
        } else {
            apply_selection(&mut self.selected, track, self.plan.mode);
        }
        let now = self.selected.contains(&track);
        self.adding = drag_after(&self.plan, now) == RangeDrag::Select;
        self.active = true;
        self.plan
    }

    /// The drag crosses `track`: the range from the anchor is added or removed. Returns the drag kind.
    pub fn drag_to(&mut self, track: i32) -> RangeDrag {
        if !self.active {
            return RangeDrag::None;
        }
        let kind = if self.plan.range_follows_result {
            if self.adding { RangeDrag::Select } else { RangeDrag::Deselect }
        } else {
            self.plan.drag
        };
        if kind != RangeDrag::None {
            apply_range(&mut self.selected, self.anchor, track, kind == RangeDrag::Select);
        }
        kind
    }

    /// A press on the resize band of `track` at `mouse_y` (its row's top, and the first selected row's top).
    pub fn begin_resize(&mut self, selected: &[i32], track: i32, start_height: i32, mouse_y: i32, row_top: i32, first_top: i32) {
        self.selected = selected.to_vec();
        self.track = track;
        self.start_height = start_height;
        self.down_y = mouse_y;
        self.row_top = row_top;
        self.first_top = first_top;
        self.active = true;
    }

    /// The height the resize drag gives at `mouse_y`: shared over the selected rows when the dragged one is
    /// among several selected, else the one row following the mouse. None above the smallest shared row.
    pub fn drag_resize(&self, mouse_y: i32) -> Option<i32> {
        if !self.active {
            return None;
        }
        if self.selected.len() > 1 && self.selected.contains(&self.track) {
            let h = selected_height(&self.selected, self.track, self.first_top, mouse_y);
            return if h > 0 { Some(h) } else { None };
        }
        Some(dragged_height(self.start_height, mouse_y - self.down_y))
    }

    /// The "Group with above track" gesture at `mouse_y` under this resize drag.
    pub fn group_gesture_at(&self, mouse_y: i32) -> bool {
        self.drag_resize(mouse_y).is_some_and(|h| group_gesture(h, mouse_y, self.row_top))
    }

    pub fn release(&mut self) {
        self.active = false;
        self.plan = PressPlan::default();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    // tests/Issues190ftTests.inc
    #[test]
    fn issues190ft_header_selection_follows_fl() {
        let mut sel = vec![2, 5];
        apply_selection(&mut sel, 3, SelMode::Only);
        assert_eq!(sel, vec![3]);
        apply_selection(&mut sel, 1, SelMode::Toggle);
        apply_selection(&mut sel, 7, SelMode::Toggle);
        assert_eq!(sel, vec![1, 3, 7]);
        apply_selection(&mut sel, 3, SelMode::Toggle);
        assert_eq!(sel, vec![1, 7]);
        apply_selection(&mut sel, 7, SelMode::Add);
        apply_selection(&mut sel, 4, SelMode::Add);
        assert_eq!(sel, vec![1, 4, 7]);
        apply_selection(&mut sel, 4, SelMode::Remove);
        apply_selection(&mut sel, 9, SelMode::Remove);
        assert_eq!(sel, vec![1, 7]);

        let plain = plan_press(false, false, false);
        assert_eq!((plain.mode, plain.clips, drag_after(&plain, true), plain.lynx_shift_range), (SelMode::Only, ClipPick::None, RangeDrag::None, false));
        let c = plan_press(true, false, false);
        assert_eq!((c.mode, c.clips, drag_after(&c, true), c.ctrl_click_toggles), (SelMode::Only, ClipPick::Replace, RangeDrag::Select, true));
        assert!(!plan_press(true, true, false).ctrl_click_toggles);
        assert!(!plan_press(false, false, false).ctrl_click_toggles);
        assert!(!plan_press(true, false, true).ctrl_click_toggles);
        let clip_tracks = [0, 2, 2, 1, -1, 2];
        let mut clips = vec![3];
        toggle_track_clips(&mut clips, &clip_tracks, 2, true);
        assert_eq!(clips, vec![3, 1, 2, 5]);
        toggle_track_clips(&mut clips, &clip_tracks, 2, true);
        assert_eq!(clips, vec![3, 1, 2, 5]);
        toggle_track_clips(&mut clips, &clip_tracks, 2, false);
        assert_eq!(clips, vec![3]);
        let cs = plan_press(true, true, false);
        assert_eq!((cs.mode, cs.clips), (SelMode::Toggle, ClipPick::Add));
        assert_eq!((drag_after(&cs, true), drag_after(&cs, false)), (RangeDrag::Select, RangeDrag::Deselect));
        assert_eq!(plan_press(false, false, true).mode, SelMode::Only);
        assert_eq!(plan_press(true, false, true).clips, ClipPick::None);
        assert!(plan_press(false, true, false).lynx_shift_range);

        let mut r = vec![0];
        apply_range(&mut r, 0, 3, true);
        assert_eq!(r, vec![0, 1, 2, 3]);
        apply_range(&mut r, 0, 1, true);
        assert_eq!(r, vec![0, 1, 2, 3]);
        apply_range(&mut r, 3, 2, false);
        assert_eq!(r, vec![0, 1]);
    }

    #[test]
    fn issues190ft_resize_band_and_presses() {
        assert_eq!((resize_band(38), resize_band(8), resize_band(200)), (9, 4, 14));
        assert!(in_resize_band(38, 37) && in_resize_band(38, 29) && !in_resize_band(38, 28) && !in_resize_band(38, 38));
        assert!(!in_resize_band(6, 5) && in_resize_band(16, 15) && !in_resize_band(16, 11));
        assert_eq!(band_press(false, false, false), BandPress::Resize);
        assert_eq!(band_press(false, false, true), BandPress::Reset);
        assert_eq!(band_press(false, true, false), BandPress::ToggleLock);
        assert_eq!(band_press(true, false, false), BandPress::ToggleLock);
        assert_eq!(band_press(true, false, true), BandPress::ToggleLock);
        assert_eq!((flipped_lock(-1), flipped_lock(1), flipped_lock(60), flipped_lock(-60), flipped_lock(0)), (1, -1, -60, 60, 1));
    }

    #[test]
    fn issues190ft_resize_heights() {
        assert_eq!((MIN_TRACK_HEIGHT, MAX_TRACK_HEIGHT), (16, 528));
        assert_eq!((dragged_height(38, 40), dragged_height(38, 41), dragged_height(38, -100), dragged_height(38, 5000)), (78, 78, 16, 528));
        let sel = [1, 2, 3];
        assert_eq!(selected_height(&sel, 2, 100, 200), 50);
        assert_eq!(selected_height(&sel, 3, 100, 250), 50);
        assert_eq!(selected_height(&sel, 1, 100, 160), 60);
        assert_eq!(selected_height(&sel, 2, 100, 132), 0);
        assert_eq!(selected_height(&sel, 9, 100, 150), 50);
        assert!(group_gesture(16, 68, 100) && !group_gesture(16, 69, 100) && !group_gesture(40, 0, 100));
    }

    #[test]
    fn the_header_strips_and_resize_clamp() {
        assert_eq!(zone_at(0, 100), HeaderZone::LockStrip);
        assert_eq!(zone_at(50, 100), HeaderZone::Plate);
        assert_eq!(zone_at(92, 100), HeaderZone::SelectionStrip);
        assert_eq!(strip_press(false, false, true, false), StripAction::Toggle);
        assert_eq!(strip_press(false, false, false, true), StripAction::OnlyOrAll);
        assert_eq!(strip_press(true, false, false, true), StripAction::CtrlPress);
        assert_eq!(strip_press(false, true, false, false), StripAction::Toggle);
        assert_eq!(strip_press(false, false, false, false), StripAction::Only);
        let mut sel = vec![3];
        apply_only_or_all(&mut sel, 3, 5);
        assert_eq!(sel, vec![0, 1, 2, 3, 4]);
        apply_only_or_all(&mut sel, 2, 5);
        assert_eq!(sel, vec![2]);
        assert_eq!(clamp_row_height(1), 16);
        assert_eq!(clamp_row_height(9999), 528);
    }

    #[test]
    fn the_header_drag_selects_ranges_and_resizes() {
        let mut drag = HeaderDrag::default();
        // Ctrl press: only this track, then the drag adds the range
        drag.press(&[0], 2, true, false, false, -1);
        assert_eq!(drag.selected, vec![2]);
        assert_eq!(drag.drag_to(4), RangeDrag::Select);
        assert_eq!(drag.selected, vec![2, 3, 4]);
        assert_eq!(drag.drag_to(3), RangeDrag::Select);
        assert_eq!(drag.selected, vec![2, 3, 4]); // a range only grows
        drag.release();
        assert_eq!(drag.drag_to(0), RangeDrag::None);
        // Ctrl+Shift on a selected track toggles it out, so the drag deselects
        drag.press(&[1, 2], 2, true, true, false, -1);
        assert_eq!(drag.selected, vec![1]);
        assert!(!drag.adding);
        assert_eq!(drag.drag_to(0), RangeDrag::Deselect);
        assert!(drag.selected.is_empty());
        // LYNX's Shift+click ranges from the last clicked track
        drag.press(&[1], 3, false, true, false, 1);
        assert_eq!(drag.selected, vec![1, 2, 3]);
        assert_eq!(drag.drag_to(5), RangeDrag::None); // no range drag on a plain press

        // the resize band: one row follows the mouse, several share it
        drag.begin_resize(&[2], 2, 38, 100, 100, 100);
        assert_eq!(drag.drag_resize(140), Some(78));
        assert_eq!(drag.drag_resize(0), Some(MIN_TRACK_HEIGHT));
        drag.begin_resize(&[1, 2, 3], 2, 38, 200, 138, 100);
        assert_eq!(drag.drag_resize(200), Some(50));
        assert_eq!(drag.drag_resize(132), None); // above the smallest shared row
        drag.begin_resize(&[2], 2, MIN_TRACK_HEIGHT, 100, 100, 100);
        assert!(drag.group_gesture_at(100 - GROUP_GESTURE_DISTANCE));
        assert!(!drag.group_gesture_at(100 - GROUP_GESTURE_DISTANCE + 1));
        drag.release();
        assert_eq!(drag.drag_resize(200), None);
    }
}
