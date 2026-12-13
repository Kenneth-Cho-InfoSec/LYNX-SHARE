//! Small layout helpers for the Piano roll's MPE tab (stacked lanes) and lane id mapping.
//! Pure layout math; no JUCE. Used by `mpe`.

use crate::mpe::{self, LANE_MPE_PITCH, LANE_MPE_PRESSURE, LANE_MPE_SLIDE, LANE_RELEASE, LANE_VELOCITY};
use crate::pianoroll::{LaneProperty, PianoRoll, DEFAULT_VELOCITY_HEIGHT, HEADER_HEIGHT};
use lynx_platform::window_places::Rect;

/// Live: a 1 px #242424 line + 17 px of #363636 (capture y 977..994).
pub const LIVE_FOOTER_BAR: i32 = 18;

/// Switches the MPE tab. Leaving it restores the compact lane height.
pub fn set_mpe_view(pr: &mut PianoRoll, on: bool) {
    pr.mpe_view = on;
    if !on {
        pr.velocity_height = DEFAULT_VELOCITY_HEIGHT;
    }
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

    #[test]
    fn resize_from_left_default_and_override() {
        assert!(!resize_from_left_default(true));  // Pattern: off
        assert!(resize_from_left_default(false));  // Clip-launch/Simple: on
        assert_eq!(resolve_resize_from_left(None, true), false);
        assert_eq!(resolve_resize_from_left(None, false), true);
        assert_eq!(resolve_resize_from_left(Some(true), true), true); // override wins
        assert_eq!(resolve_resize_from_left(Some(false), false), false);
    }
}
