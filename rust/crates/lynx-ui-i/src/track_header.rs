//! Port of `src/core/TrackHeaderGestures.h`: FL's Playlist track-header mouse rules (the track selection a press
//! makes, the range a drag across the headers adds or removes, the bottom-edge resize band, the heights a resize gives,
//! grouping past the top, the two side strips). Plain functions on track indices. Tests from
//! `tests/Issues190ftTests.inc`.

use lynx_platform::playlist_view::{even_track_height, MIN_TRACK_HEIGHT};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SelMode {
    Add,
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
    let has = selected.get(at) == Some(&track);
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

/// Every track from the anchor to the one under the mouse is added (or removed); a range only grows.
pub fn apply_range(selected: &mut Vec<i32>, anchor: i32, track: i32, adding: bool) {
    for t in anchor.min(track)..=anchor.max(track) {
        apply_selection(selected, t, if adding { SelMode::Add } else { SelMode::Remove });
    }
}

/// The clips a press on the header selects.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ClipPick {
    None,
    Replace,
    Add,
}

/// What a drag across the headers does after the press.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RangeDrag {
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
    /// LYNX's Shift+click: the tracks from the last clicked one.
    pub lynx_shift_range: bool,
    /// LYNX extra: with Ctrl alone nothing changes on the press; a click without a drag toggles.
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

/// A left press on the header's plain area (not the LED, a button, the group arrow or the resize band).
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
        if track_now_selected { RangeDrag::Select } else { RangeDrag::Deselect }
    } else {
        plan.drag
    }
}

/// The band at the bottom of a header that resizes the track: a quarter of the row, 4 to 14 px.
pub fn resize_band(row_height: i32) -> i32 {
    (row_height / 4).clamp(4, 14)
}

pub fn in_resize_band(row_height: i32, y_from_top: i32) -> bool {
    row_height > 6 && y_from_top < row_height && y_from_top >= row_height - resize_band(row_height)
}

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

/// FL's quick lock flip: the locked size is negated (−1, "never locked", becomes 1 = the smallest row).
pub fn flipped_lock(locked_height: i32) -> i32 {
    let locked_height = if locked_height == 0 { -1 } else { locked_height };
    -locked_height
}

/// One track: its row follows the mouse, even and within FL's limits.
pub fn dragged_height(start_height: i32, dy: i32) -> i32 {
    even_track_height(start_height + dy)
}

/// The dragged track is one of several selected: the distance from the first selected top shared down to it. 0 when
/// that is not above the smallest row.
pub fn selected_height(selected: &[i32], dragged: i32, first_top: i32, mouse_y: i32) -> i32 {
    let index = selected.iter().position(|&t| t == dragged).map(|i| i + 1).unwrap_or(1) as i32;
    let h = ((mouse_y - first_top) as f64 / index as f64).round() as i32;
    if h > MIN_TRACK_HEIGHT { even_track_height(h) } else { 0 }
}

pub const GROUP_GESTURE_DISTANCE: i32 = 32;

/// The drag goes on past the top of a row already at its smallest: 32 px above it groups the track with the one above.
pub fn group_gesture(new_height: i32, mouse_y: i32, row_top: i32) -> bool {
    new_height <= MIN_TRACK_HEIGHT && mouse_y - row_top <= -GROUP_GESTURE_DISTANCE
}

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

/// FL's mode 5 (only <-> all): when the track is the only one selected, every track; otherwise the track alone.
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

/// LYNX's Ctrl+click toggle: the track's clips join the clip selection when it becomes selected and leave when not.
pub fn toggle_track_clips(clip_selection: &mut Vec<i32>, clip_tracks: &[i32], track: i32, now_selected: bool) {
    for (i, &t) in clip_tracks.iter().enumerate() {
        if t != track {
            continue;
        }
        let at = clip_selection.iter().position(|&c| c == i as i32);
        if now_selected && at.is_none() {
            clip_selection.push(i as i32);
        } else if !now_selected {
            if let Some(at) = at {
                clip_selection.remove(at);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn header_selection_follows_fl() {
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
        assert!(plain.mode == SelMode::Only && plain.clips == ClipPick::None && drag_after(&plain, true) == RangeDrag::None && !plain.lynx_shift_range);
        let c = plan_press(true, false, false);
        assert!(c.mode == SelMode::Only && c.clips == ClipPick::Replace && drag_after(&c, true) == RangeDrag::Select && c.ctrl_click_toggles);
        assert!(!plan_press(true, true, false).ctrl_click_toggles && !plan_press(false, false, false).ctrl_click_toggles && !plan_press(true, false, true).ctrl_click_toggles);

        let clip_tracks = [0, 2, 2, 1, -1, 2];
        let mut clips = vec![3];
        toggle_track_clips(&mut clips, &clip_tracks, 2, true);
        assert_eq!(clips, vec![3, 1, 2, 5]);
        toggle_track_clips(&mut clips, &clip_tracks, 2, true);
        assert_eq!(clips, vec![3, 1, 2, 5]);
        toggle_track_clips(&mut clips, &clip_tracks, 2, false);
        assert_eq!(clips, vec![3]);

        let cs = plan_press(true, true, false);
        assert!(cs.mode == SelMode::Toggle && cs.clips == ClipPick::Add);
        assert!(drag_after(&cs, true) == RangeDrag::Select && drag_after(&cs, false) == RangeDrag::Deselect);
        assert!(plan_press(false, false, true).mode == SelMode::Only && plan_press(true, false, true).clips == ClipPick::None);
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
    fn resize_band_and_presses() {
        assert_eq!(resize_band(38), 9);
        assert_eq!(resize_band(8), 4);
        assert_eq!(resize_band(200), 14);
        assert!(in_resize_band(38, 37) && in_resize_band(38, 29) && !in_resize_band(38, 28) && !in_resize_band(38, 38));
        assert!(!in_resize_band(6, 5) && in_resize_band(16, 15) && !in_resize_band(16, 11));
        assert_eq!(band_press(false, false, false), BandPress::Resize);
        assert_eq!(band_press(false, false, true), BandPress::Reset);
        assert_eq!(band_press(false, true, false), BandPress::ToggleLock);
        assert!(band_press(true, false, false) == BandPress::ToggleLock && band_press(true, false, true) == BandPress::ToggleLock);
        assert!(flipped_lock(-1) == 1 && flipped_lock(1) == -1 && flipped_lock(60) == -60 && flipped_lock(-60) == 60 && flipped_lock(0) == 1);
    }

    #[test]
    fn resize_heights() {
        assert_eq!(dragged_height(38, 40), 78);
        assert_eq!(dragged_height(38, 41), 78);
        assert_eq!(dragged_height(38, -100), 16);
        assert_eq!(dragged_height(38, 5000), 528);
        let sel = [1, 2, 3];
        assert_eq!(selected_height(&sel, 2, 100, 200), 50);
        assert_eq!(selected_height(&sel, 3, 100, 250), 50);
        assert_eq!(selected_height(&sel, 1, 100, 160), 60);
        assert_eq!(selected_height(&sel, 2, 100, 132), 0);
        assert_eq!(selected_height(&sel, 9, 100, 150), 50);
        assert!(group_gesture(16, 68, 100) && !group_gesture(16, 69, 100) && !group_gesture(40, 0, 100));
    }

    #[test]
    fn the_header_strips() {
        assert_eq!(zone_at(0, 100), HeaderZone::LockStrip);
        assert_eq!(zone_at(50, 100), HeaderZone::Plate);
        assert_eq!(zone_at(91, 100), HeaderZone::SelectionStrip);
        assert_eq!(strip_press(false, false, true, false), StripAction::Toggle);
        assert_eq!(strip_press(false, false, false, true), StripAction::OnlyOrAll);
        assert_eq!(strip_press(true, false, false, false), StripAction::CtrlPress);
        assert_eq!(strip_press(false, true, false, false), StripAction::Toggle);
        assert_eq!(strip_press(false, false, false, false), StripAction::Only);
        let mut sel = vec![2];
        apply_only_or_all(&mut sel, 2, 5);
        assert_eq!(sel, vec![0, 1, 2, 3, 4]);
        apply_only_or_all(&mut sel, 2, 5);
        assert_eq!(sel, vec![2]);
    }
}
