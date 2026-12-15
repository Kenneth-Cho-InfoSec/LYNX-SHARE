//! Small layout helpers for the Piano roll's MPE tab (stacked lanes) and lane id mapping.
//! Pure layout math; no JUCE. Used by `mpe`.

use crate::editorfeel;
use crate::mpe::{self, LANE_MPE_PITCH, LANE_MPE_PRESSURE, LANE_MPE_SLIDE, LANE_RELEASE, LANE_VELOCITY};
use crate::pianoroll::{LaneProperty, PianoRoll, DEFAULT_VELOCITY_HEIGHT, HEADER_HEIGHT, KEYBOARD_WIDTH};
use lynx_platform::stacked_lanes;
use lynx_platform::window_places::Rect;

/// Live: a 1 px #242424 line + 17 px of #363636 (capture y 977..994).
pub const LIVE_FOOTER_BAR: i32 = 18;

/// Docked in the Clip-launch detail view: Live's short lane (the reference's ~30 px).
pub const COMPACT_VELOCITY_HEIGHT: i32 = 30;

/// Switches the MPE tab. Leaving it restores the compact lane height.
pub fn set_mpe_view(pr: &mut PianoRoll, on: bool) {
    pr.mpe_view = on;
    if !on {
        pr.velocity_height = if pr.docked { COMPACT_VELOCITY_HEIGHT } else { DEFAULT_VELOCITY_HEIGHT };
    }
}

/// Docks the Piano roll in the Clip-launch detail view (or sends it home). Docked, it keeps
/// Live's short lane and fits the keys to the notes; going home brings the key height back.
pub fn set_docked(pr: &mut PianoRoll, docked: bool) {
    if pr.docked == docked {
        return;
    }
    pr.docked = docked;
    if !docked {
        pr.mpe_view = false; // (the MPE tab's stacked lanes are the dock's)
    }
    pr.velocity_height = if docked { COMPACT_VELOCITY_HEIGHT } else { DEFAULT_VELOCITY_HEIGHT };
    if docked {
        pr.undocked_row_height = pr.row_height;
    } else {
        pr.row_height = pr.undocked_row_height;
    }
}

/// The docked editor's lane area: the MPE tab's stacked lanes, else the added controller lanes
/// (40 px each, at most half the dock), else the short lane. No divider is laid out in the dock.
pub fn layout_event_pane(pr: &mut PianoRoll, stacked_lanes: usize, live_notes: bool) {
    if !pr.docked {
        return;
    }
    let available = (pr.height - HEADER_HEIGHT).max(0);
    if pr.mpe_view {
        pr.velocity_height = mpe::area_height(mpe::count_of(pr.mpe_shown_lanes), available);
    } else if stacked_lanes > 0 {
        pr.velocity_height = (40 * (stacked_lanes as i32 + 1))
            .clamp(COMPACT_VELOCITY_HEIGHT, (available / 2).max(COMPACT_VELOCITY_HEIGHT));
    }
    pr.live_footer = live_footer_height(live_notes, pr.mpe_view, pr.velocity_height, pr.lane == LaneProperty::Velocity);
    pr.event_pane_bar = 0;
}

/// The event-editor divider's area: none in the dock, else the bar over the lane.
pub fn event_pane_bar_area(pr: &PianoRoll) -> Option<Rect> {
    if pr.docked {
        return None;
    }
    let top = pr.height - pr.velocity_height - pr.event_pane_bar - pr.live_footer;
    Some(Rect::new(0, top, pr.width, pr.event_pane_bar))
}

/// The event editor's lanes: the bottom lane alone, or every stacked lane (added ones on top, then
/// the bottom lane) sharing the pane's height by their weights.
pub fn lane_areas(pr: &PianoRoll, weights: &[f32]) -> Vec<Rect> {
    let pane = pr.event_pane_area();
    if weights.is_empty() {
        return vec![pane];
    }
    let mut y = pane.y;
    stacked_lanes::heights(weights, pane.h, 0)
        .into_iter()
        .map(|h| {
            let r = Rect::new(pane.x, y, pane.w, h);
            y += h;
            r
        })
        .collect()
}

/// The stacked lane under a point (the bottom lane is not a stacked one): −1 = none.
pub fn stacked_lane_at(pr: &PianoRoll, weights: &[f32], x: i32, y: i32) -> i32 {
    if weights.is_empty() {
        return -1;
    }
    let areas = lane_areas(pr, weights);
    for (i, a) in areas.iter().take(areas.len() - 1).enumerate() {
        // (the C++ test widens the lane over the keyboard: x from 0 to its right)
        if x >= 0 && x < a.x + a.w && y >= a.y && y < a.y + a.h {
            return i as i32;
        }
    }
    -1
}

/// The line between stacked lane `k` and `k + 1` under a point (within 2 px of it, right of the
/// keyboard): k, else −1.
pub fn lane_boundary_at(pr: &PianoRoll, weights: &[f32], x: i32, y: i32) -> i32 {
    if weights.is_empty() || x < KEYBOARD_WIDTH {
        return -1;
    }
    let areas = lane_areas(pr, weights);
    for (i, a) in areas.iter().take(areas.len() - 1).enumerate() {
        if (y - (a.y + a.h)).abs() <= 2 && a.x + a.w > x {
            return i as i32;
        }
    }
    -1
}

/// The docked editor's key height: every note's row fits the short view, as far as the key height
/// allows, then the view centres on the notes and goes back to the start in time.
pub fn fit_keys_row_height(pr: &mut PianoRoll, low: i32, high: i32) {
    let grid_height = pr.grid_area().h;
    if !pr.docked || high < 0 || grid_height <= 0 {
        return;
    }
    let span = (pr.row_for(low) - pr.row_for(high)).abs() + 3;
    pr.row_height = (grid_height / span.max(1)).clamp(editorfeel::MIN_KEY_HEIGHT, pr.undocked_row_height);
    let centre_key = (low + high) / 2;
    pr.scroll_y = pr.row_for(centre_key) * pr.row_height - grid_height / 2;
    pr.scroll_ticks = 0.0;
}

/// The lanes shown now: (top, height, lane id) stacked over the footer. Empty outside the MPE tab.
pub fn mpe_lane_areas(pr: &PianoRoll) -> Vec<(i32, i32, i32)> {
    if !pr.mpe_view {
        return Vec::new();
    }
    let grid = pr.grid_area();
    let top0 = grid.y + grid.h + pr.event_pane_bar;
    let available = (pr.height - HEADER_HEIGHT).max(0);
    let lanes = mpe::shown_lanes(pr.mpe_shown_lanes);
    let n = lanes.len() as i32;
    if n <= 0 {
        return Vec::new();
    }
    let total = mpe::area_height(n, available);
    let per = ((total - mpe::FOOTER_HEIGHT).max(0)) / n;
    let mut out = Vec::with_capacity(lanes.len());
    for (i, lane) in lanes.iter().enumerate() {
        let top = top0 + i as i32 * per;
        // last lane gets the remainder so it meets the footer exactly
        let h = if i as i32 + 1 == n { (top0 + total - mpe::FOOTER_HEIGHT - top).max(0) } else { per };
        out.push((top, h, lane.lane_id()));
    }
    out
}

/// The bottom lane's property as a lane id (for the value lanes of the MPE tab).
pub fn lane_id(p: LaneProperty) -> i32 {
    match p {
        LaneProperty::Velocity => LANE_VELOCITY,
        LaneProperty::Release => LANE_RELEASE,
        LaneProperty::ModX => LANE_MPE_SLIDE,
        LaneProperty::ModY => LANE_MPE_PRESSURE,
        LaneProperty::FinePitch => LANE_MPE_PITCH,
        // No dedicated MPE lane id; keep them as velocity-lane values.
        LaneProperty::Pan
        | LaneProperty::Chance
        | LaneProperty::VelocityRange
        | LaneProperty::Ratchets
        | LaneProperty::RatchetVelocity => LANE_VELOCITY,
    }
}

/// The MPE tab's footer strip (the ▾ "Show Lane" button row) at the bottom of the lane area.
/// Empty when the MPE tab is not active.
pub fn mpe_footer_area(pr: &PianoRoll) -> Option<Rect> {
    if !pr.mpe_view {
        return None;
    }
    let grid = pr.grid_area();
    let top0 = grid.y + grid.h + pr.event_pane_bar;
    let available = (pr.height - HEADER_HEIGHT).max(0);
    let n = mpe::count_of(pr.mpe_shown_lanes).max(1);
    let total = mpe::area_height(n, available);
    Some(Rect::new(grid.x, top0 + total - mpe::FOOTER_HEIGHT, grid.w, mpe::FOOTER_HEIGHT))
}

/// Live look footer height (Velocity Controls bar). 0 when the footer is not shown.
/// Pure rule: shown only for docked Live notes, no MPE stacked lanes, a real velocity lane,
/// and the velocity lane selected.
pub fn live_footer_height(live_notes: bool, mpe_stacked: bool, velocity_height: i32, velocity_lane_selected: bool) -> i32 {
    if live_notes && !mpe_stacked && velocity_height >= 24 && velocity_lane_selected {
        LIVE_FOOTER_BAR
    } else {
        0
    }
}

/// Default for "Allow resizing from left": off in Pattern layout, on in Clip-launch/Simple.
pub fn resize_from_left_default(is_pattern_layout: bool) -> bool {
    !is_pattern_layout
}

/// Resolve the resize-from-left choice (menu/key override wins over the layout default).
pub fn resolve_resize_from_left(choice: Option<bool>, is_pattern_layout: bool) -> bool {
    choice.unwrap_or_else(|| resize_from_left_default(is_pattern_layout))
}

// --- the lane override scope (round 190on, P10) -------------------------------------------------

/// The C++ `noPaintLane` sentinel: the lane box's choice is read once for a paint pass.
pub const NO_PAINT_LANE: i32 = -2147483647 - 1;

/// The lane fields a gesture or a paint pass overrides (`laneOverride`, `paintingLane`,
/// `laneAreaOverride`). The C++ keeps them on the component; here they are their own state so the
/// scope can be tested without the editor.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct LaneState {
    pub lane_override: i32,
    pub painting_lane: i32,
    pub lane_area_override: Option<Rect>,
}

impl Default for LaneState {
    fn default() -> Self {
        Self { lane_override: 0, painting_lane: -1, lane_area_override: None }
    }
}

impl LaneState {
    pub fn new() -> Self {
        Self::default()
    }

    /// `enterLane(index)`: the lane's id and area, or no override when `index` is not a stacked lane.
    pub fn enter_lane(&mut self, index: i32, stacked_ids: &[i32], areas: &[Rect]) {
        if index < 0 || index as usize >= stacked_ids.len() {
            self.lane_override = 0;
            self.lane_area_override = None;
            return;
        }
        self.lane_override = stacked_ids[index as usize];
        self.lane_area_override = areas.get(index as usize).copied();
    }

    /// `LaneScope`: sets `paintingLane` and the entered lane, and restores all three fields on drop.
    pub fn scope<'a>(&'a mut self, index: i32, stacked_ids: &[i32], areas: &[Rect]) -> LaneScope<'a> {
        let saved = *self;
        self.painting_lane = index;
        self.enter_lane(index, stacked_ids, areas);
        LaneScope { state: self, saved }
    }

    /// `laneId()`: the override, else the paint pass's box, else the bottom lane box.
    pub fn lane_id(&self, paint_lane_box_id: i32, bottom_box_id: i32) -> i32 {
        if self.lane_override != 0 {
            self.lane_override
        } else if paint_lane_box_id != NO_PAINT_LANE {
            paint_lane_box_id
        } else {
            bottom_box_id
        }
    }
}

/// Restores the lane fields when it drops (the C++ `LaneScope` destructor).
pub struct LaneScope<'a> {
    state: &'a mut LaneState,
    saved: LaneState,
}

impl LaneScope<'_> {
    pub fn state(&self) -> &LaneState {
        self.state
    }
}

impl Drop for LaneScope<'_> {
    fn drop(&mut self) {
        *self.state = self.saved;
    }
}

/// The lane areas with the id each edits: stacked lanes top to bottom, then the bottom lane
/// (`laneAreasForTests()`).
pub fn lane_areas_for_tests(pr: &PianoRoll, weights: &[f32], stacked_ids: &[i32], bottom_id: i32) -> Vec<(Rect, i32)> {
    lane_areas(pr, weights)
        .into_iter()
        .enumerate()
        .map(|(i, area)| (area, if i < stacked_ids.len() { stacked_ids[i] } else { bottom_id }))
        .collect()
}

/// What a press in the lane area grabs (`mouseDown`): a lane boundary first, else a stacked lane.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LanePress {
    None,
    Boundary(i32),
    Lane(i32),
}

pub fn lane_press_target(pr: &PianoRoll, weights: &[f32], x: i32, y: i32) -> LanePress {
    let boundary = lane_boundary_at(pr, weights, x, y);
    if boundary >= 0 {
        return LanePress::Boundary(boundary);
    }
    let lane = stacked_lane_at(pr, weights, x, y);
    if lane >= 0 { LanePress::Lane(lane) } else { LanePress::None }
}

/// `stackedlanes::dragBoundary` from the piano roll: the line between lanes `k` and `k + 1` moved
/// by `dy` pixels in the event pane.
pub fn drag_lane_boundary(weights: &mut [f32], pane_height: i32, k: i32, dy: i32) {
    stacked_lanes::drag_boundary(weights, pane_height, k, dy);
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::mpe::{self, MpeLane};

    #[test]
    fn lane_id_maps_properties() {
        assert_eq!(lane_id(LaneProperty::Velocity), LANE_VELOCITY);
        assert_eq!(lane_id(LaneProperty::Release), LANE_RELEASE);
        assert_eq!(lane_id(LaneProperty::ModX), LANE_MPE_SLIDE);
        assert_eq!(lane_id(LaneProperty::ModY), LANE_MPE_PRESSURE);
        assert_eq!(lane_id(LaneProperty::FinePitch), LANE_MPE_PITCH);
    }

    #[test]
    fn mpe_view_toggles_and_restores_compact_height() {
        let mut pr = PianoRoll::new();
        pr.velocity_height = 123;
        set_mpe_view(&mut pr, true);
        assert!(pr.mpe_view);
        // turning off restores the compact (default) lane height
        set_mpe_view(&mut pr, false);
        assert!(!pr.mpe_view);
        assert_eq!(pr.velocity_height, DEFAULT_VELOCITY_HEIGHT);
    }

    #[test]
    fn lane_areas_empty_outside_mpe_and_stacked_inside() {
        let mut pr = PianoRoll::new();
        assert!(mpe_lane_areas(&pr).is_empty());
        pr.set_size(900, 600);
        set_mpe_view(&mut pr, true);
        pr.set_mpe_lanes(mpe::DEFAULT_LANES); // Slide + Pressure
        let areas = mpe_lane_areas(&pr);
        assert_eq!(areas.len(), 2);
        assert_eq!(areas[0].2, MpeLane::Slide.lane_id());
        assert_eq!(areas[1].2, MpeLane::Pressure.lane_id());
        // stacked top to bottom, same height, contiguous
        assert_eq!(areas[0].0 + areas[0].1, areas[1].0);
        assert_eq!(areas[0].1, areas[1].1);
        // sits below the grid
        let grid = pr.grid_area();
        assert_eq!(areas[0].0, grid.y + grid.h + pr.event_pane_bar);
    }

    #[test]
    fn mpe_footer_sits_below_last_lane() {
        let mut pr = PianoRoll::new();
        pr.set_size(900, 600);
        assert!(mpe_footer_area(&pr).is_none());
        set_mpe_view(&mut pr, true);
        pr.set_mpe_lanes(mpe::DEFAULT_LANES);
        let areas = mpe_lane_areas(&pr);
        let footer = mpe_footer_area(&pr).unwrap();
        let last = areas.last().unwrap();
        assert_eq!(last.0 + last.1, footer.y);
        assert_eq!(footer.h, mpe::FOOTER_HEIGHT);
        assert_eq!(footer.x, pr.grid_area().x);
        assert_eq!(footer.w, pr.grid_area().w);
    }

    #[test]
    fn live_footer_height_rule() {
        assert_eq!(live_footer_height(true, false, 72, true), LIVE_FOOTER_BAR);
        assert_eq!(live_footer_height(false, false, 72, true), 0); // not live notes
        assert_eq!(live_footer_height(true, true, 72, true), 0);  // MPE stacked
        assert_eq!(live_footer_height(true, false, 20, true), 0); // too small
        assert_eq!(live_footer_height(true, false, 72, false), 0); // other lane
    }

    // src/ui/PianoRollComponent.h setDocked(): the dock keeps Live's short lane and the key height comes back.
    #[test]
    fn docked_keeps_the_short_lane_and_restores_the_key_height() {
        let mut pr = PianoRoll::new();
        set_docked(&mut pr, true);
        assert!(pr.docked);
        assert_eq!(pr.velocity_height, COMPACT_VELOCITY_HEIGHT);
        assert_eq!(pr.undocked_row_height, 18);
        pr.row_height = 40;
        pr.mpe_view = true;
        set_docked(&mut pr, false);
        assert!(!pr.docked);
        assert!(!pr.mpe_view); // the MPE tab's lanes are the dock's
        assert_eq!(pr.velocity_height, DEFAULT_VELOCITY_HEIGHT);
        assert_eq!(pr.row_height, 18);
        pr.row_height = 25;
        set_docked(&mut pr, true);
        assert_eq!(pr.undocked_row_height, 25);
        set_docked(&mut pr, false);
        assert_eq!(pr.row_height, 25);
        // the same dock state changes nothing
        pr.velocity_height = 55;
        set_docked(&mut pr, false);
        assert_eq!(pr.velocity_height, 55);
    }

    // src/ui/PianoRollComponent.cpp layoutEventPane(), eventPaneBarArea() and liveFooterHeight().
    #[test]
    fn docked_event_pane_follows_the_mpe_tab_and_stacked_lanes() {
        let mut pr = PianoRoll::new();
        pr.set_size(900, 600);
        set_docked(&mut pr, true);
        pr.set_mpe_lanes(mpe::DEFAULT_LANES);
        set_mpe_view(&mut pr, true);
        layout_event_pane(&mut pr, 0, false);
        assert_eq!(pr.velocity_height, mpe::area_height(2, 600 - HEADER_HEIGHT));
        assert_eq!(pr.event_pane_bar, 0);
        assert_eq!(pr.live_footer, 0); // the MPE tab has no Live velocity footer
        assert!(event_pane_bar_area(&pr).is_none());

        set_mpe_view(&mut pr, false);
        assert_eq!(pr.velocity_height, COMPACT_VELOCITY_HEIGHT);
        pr.lane = LaneProperty::Velocity;
        layout_event_pane(&mut pr, 2, true);
        assert_eq!(pr.velocity_height, 120); // (2 + 1) lanes of 40 px
        assert_eq!(pr.live_footer, LIVE_FOOTER_BAR);
        let grid = pr.grid_area();
        assert_eq!(grid.h, 600 - HEADER_HEIGHT - 120 - pr.live_footer);
        // the Velocity lane gone: no footer
        pr.lane = LaneProperty::Pan;
        layout_event_pane(&mut pr, 2, true);
        assert_eq!(pr.live_footer, 0);
    }

    // src/ui/PianoRollComponent.cpp scrollToNotes(): the docked key height fits every note's row.
    #[test]
    fn docked_keys_fit_the_notes() {
        let mut pr = PianoRoll::new();
        pr.set_size(900, 600);
        set_docked(&mut pr, true);
        layout_event_pane(&mut pr, 0, false);
        let grid_height = pr.grid_area().h;
        fit_keys_row_height(&mut pr, 60, 127);
        let span = (pr.row_for(60) - pr.row_for(127)).abs() + 3;
        assert_eq!(pr.row_height, (grid_height / span).clamp(editorfeel::MIN_KEY_HEIGHT, 18));
        assert_eq!(pr.row_height, 7);
        assert_eq!(pr.scroll_y, pr.row_for(93) * 7 - grid_height / 2);
        assert_eq!(pr.scroll_ticks, 0.0);

        // no notes: nothing changes
        pr.row_height = 18;
        fit_keys_row_height(&mut pr, 60, -1);
        assert_eq!(pr.row_height, 18);
        // not docked: the floating panel keeps its zoom
        set_docked(&mut pr, false);
        fit_keys_row_height(&mut pr, 60, 127);
        assert_eq!(pr.row_height, 18);
    }

    // src/ui/PianoRollComponent.cpp laneAreas(), stackedLaneAt() and laneBoundaryAt().
    #[test]
    fn stacked_lane_areas_and_hits() {
        let mut pr = PianoRoll::new();
        pr.set_size(900, 600);
        pr.velocity_height = 100;
        pr.event_pane_bar = 0;
        pr.live_footer = 0;
        let pane = pr.event_pane_area();
        let one = lane_areas(&pr, &[]);
        assert_eq!(one, vec![pane]);
        assert_eq!(stacked_lane_at(&pr, &[], pane.x, pane.y), -1);

        let areas = lane_areas(&pr, &[1.0, 1.0]);
        assert_eq!(areas.len(), 2);
        assert_eq!((areas[0].x, areas[0].y, areas[0].h), (pane.x, pane.y, 50));
        assert_eq!((areas[1].y, areas[1].h), (pane.y + 50, 50));
        assert_eq!(areas[0].y + areas[0].h, areas[1].y); // contiguous, the pane filled
        assert_eq!(areas[1].y + areas[1].h, pane.y + pane.h);

        // the bottom lane is not a stacked one
        assert_eq!(stacked_lane_at(&pr, &[1.0, 1.0], pane.x + 1, pane.y + 1), 0);
        assert_eq!(stacked_lane_at(&pr, &[1.0, 1.0], pane.x + 1, pane.y + 75), -1);
        // the boundary line needs the keyboard's right and a point near it
        let line = areas[0].y + areas[0].h;
        assert_eq!(lane_boundary_at(&pr, &[1.0, 1.0], KEYBOARD_WIDTH + 1, line + 1), 0);
        assert_eq!(lane_boundary_at(&pr, &[1.0, 1.0], KEYBOARD_WIDTH - 1, line), -1);
        assert_eq!(lane_boundary_at(&pr, &[1.0, 1.0], KEYBOARD_WIDTH + 1, line + 3), -1);
    }

    #[test]
    fn resize_from_left_default_and_override() {
        assert!(!resize_from_left_default(true));  // Pattern: off
        assert!(resize_from_left_default(false));  // Clip-launch/Simple: on
        assert_eq!(resolve_resize_from_left(None, true), false);
        assert_eq!(resolve_resize_from_left(None, false), true);
        assert_eq!(resolve_resize_from_left(Some(true), true), true); // override wins
        assert_eq!(resolve_resize_from_left(Some(false), false), false);
    }

    fn lane_fixture() -> (PianoRoll, Vec<Rect>) {
        let mut pr = PianoRoll::new();
        pr.set_size(900, 600);
        pr.velocity_height = 120;
        pr.event_pane_bar = 0;
        pr.live_footer = 0;
        let areas = lane_areas(&pr, &[1.0, 1.0, 1.0]); // two stacked lanes and the bottom one
        (pr, areas)
    }

    // src/ui/PianoRollComponent.cpp enterLane(): a stacked lane's id and area, else no override.
    #[test]
    fn enter_lane_sets_the_override_and_its_area() {
        let (_pr, areas) = lane_fixture();
        let ids = [10, 20];
        let mut st = LaneState::new();
        assert_eq!((st.lane_override, st.painting_lane, st.lane_area_override), (0, -1, None));
        st.enter_lane(0, &ids, &areas);
        assert_eq!((st.lane_override, st.lane_area_override), (10, Some(areas[0])));
        st.enter_lane(1, &ids, &areas);
        assert_eq!((st.lane_override, st.lane_area_override), (20, Some(areas[1])));
        // the bottom lane is not a stacked one; so is nothing negative or past the list
        for i in [2, -1, 99] {
            st.enter_lane(i, &ids, &areas);
            assert_eq!((st.lane_override, st.lane_area_override), (0, None), "index {i}");
        }
    }

    // src/ui/PianoRollComponent.cpp LaneScope: paint index and override set inside, all restored on drop.
    #[test]
    fn lane_scope_restores_the_previous_state() {
        let (_pr, areas) = lane_fixture();
        let ids = [10, 20];
        let mut st = LaneState::new();
        st.enter_lane(0, &ids, &areas);
        st.painting_lane = 5;
        let before = st;
        {
            let scope = st.scope(1, &ids, &areas);
            assert_eq!(scope.state().lane_override, 20);
            assert_eq!(scope.state().painting_lane, 1);
            assert_eq!(scope.state().lane_area_override, Some(areas[1]));
        }
        assert_eq!(st, before);
        // a scope over no stacked lane clears the override inside and restores it after
        {
            let scope = st.scope(-1, &ids, &areas);
            assert_eq!(
                (scope.state().lane_override, scope.state().painting_lane, scope.state().lane_area_override),
                (0, -1, None)
            );
        }
        assert_eq!(st, before);
    }

    // src/ui/PianoRollComponent.cpp laneId(): the override, else the paint pass's box, else the bottom box.
    #[test]
    fn lane_id_prefers_the_override_then_the_paint_box_then_the_bottom_box() {
        assert_eq!(NO_PAINT_LANE, i32::MIN);
        let mut st = LaneState::new();
        assert_eq!(st.lane_id(NO_PAINT_LANE, 4), 4);
        assert_eq!(st.lane_id(6, 4), 6);
        st.lane_override = 20;
        assert_eq!(st.lane_id(6, 4), 20);
        assert_eq!(st.lane_id(NO_PAINT_LANE, 4), 20);
    }

    // src/ui/PianoRollComponent.cpp mouseDown(): a boundary wins over a lane; the bottom lane is no stacked lane.
    #[test]
    fn lane_press_target_picks_a_boundary_before_a_lane() {
        let (pr, areas) = lane_fixture();
        let weights = [1.0, 1.0, 1.0];
        let areas2 = lane_areas(&pr, &weights);
        assert_eq!(areas, areas2);
        let line = areas[0].y + areas[0].h;
        assert_eq!(lane_press_target(&pr, &weights, KEYBOARD_WIDTH + 1, line), LanePress::Boundary(0));
        assert_eq!(lane_press_target(&pr, &weights, KEYBOARD_WIDTH + 1, areas[1].y + 5), LanePress::Lane(1));
        // the last area is the bottom lane
        assert_eq!(lane_press_target(&pr, &weights, KEYBOARD_WIDTH + 1, areas[2].y + 5), LanePress::None);
        // over the keyboard there is no boundary, but a stacked lane is still grabbed (its area starts at 0);
        // the boundary line's y is already the next lane's top
        assert_eq!(lane_press_target(&pr, &weights, KEYBOARD_WIDTH - 1, line), LanePress::Lane(1));
        assert_eq!(lane_press_target(&pr, &weights, KEYBOARD_WIDTH - 1, areas[0].y + 1), LanePress::Lane(0));
    }

    // src/ui/PianoRollComponent.cpp mouseDrag(): the boundary line moves by the pointer's dy.
    #[test]
    fn drag_lane_boundary_moves_the_shared_line() {
        let mut w = vec![1.0f32, 1.0, 1.0];
        let before = stacked_lanes::heights(&w, 300, 0);
        drag_lane_boundary(&mut w, 300, 0, 20);
        let after = stacked_lanes::heights(&w, 300, 0);
        assert!((after[0] - (before[0] + 20)).abs() <= 1);
        assert!((after[1] - (before[1] - 20)).abs() <= 1);
        assert_eq!(after[2], before[2]);
        // an out-of-range line changes nothing
        let saved = w.clone();
        for k in [-1, 2, 99] {
            drag_lane_boundary(&mut w, 300, k, 50);
            assert_eq!(w, saved, "line {k}");
        }
    }
}
