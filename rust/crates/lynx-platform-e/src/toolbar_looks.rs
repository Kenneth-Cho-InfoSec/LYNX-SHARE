//! Pure decisions ported from `src/ui/ToolbarLooks.inc` (round 190iv), minus the JUCE widgets and
//! painting, which stay in the host. The look/group/bar layout itself lives in `core/ToolbarLayout.h`
//! (ported in `lynx-ui-n`); what remains here is the glue logic that file only used: the FL tile box,
//! the metronome popover's count-in toggles and volume text, the Cycle switch's bar, Live's control-bar
//! spacing and transport centring, the Simple top bar's centred project-name strip, the field toggle
//! states the timer keeps, and the tiles' backdrop stamp hash.

pub const LIVE_GAP: i32 = 2;
pub const LIVE_SECTION_GAP: i32 = 14;
pub const LIVE_LOOP_SECTION_WIDTH: i32 = 234;

// livebar::Item indices (core/ToolbarLayout.h's livebar order)
pub const LB_TAP: usize = 2;
pub const LB_KEY: usize = 9;
pub const LB_PLAY: usize = 12;
pub const LB_OVERDUB: usize = 15;
pub const LB_SESSION_VIEW: usize = 29;

/// Round 190jo: the glyph box of a tiled Pattern-toolbar button.
pub fn fl_tile_icon_box(row_height: i32) -> f32 {
    (row_height as f32 * 0.78).floor()
}

/// The count-in popover's toggled button for `bars` (Off / 1 Bar / 2 Bars): 3 or more bars light "2 Bars".
pub fn count_in_toggle(bars: i32) -> Option<usize> {
    (0..3).find(|&i| bars == i as i32 || (i == 2 && bars > 2))
}

/// The metronome popover's volume text.
pub fn metronome_volume_text(gain: f32) -> String {
    if gain <= 0.0 {
        "-inf dB".to_string()
    } else {
        let s = format!("{:.1}", 20.0 * (gain as f64).log10());
        format!("{} dB", s.replace("-0.0", "0.0"))
    }
}

/// What the Cycle switch does now: with a loop range it toggles looping; without one it sets a bar at
/// the song position.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CycleAction {
    ToggleLoopOff,
    SetBar { from: i64, to: i64 },
}

pub fn cycle_action(has_loop: bool, position_ticks: f64, bar_ticks: i64) -> CycleAction {
    if has_loop {
        return CycleAction::ToggleLoopOff;
    }
    let bar = bar_ticks.max(1);
    let from = ((position_ticks / bar as f64).floor() as i64) * bar;
    CycleAction::SetBar { from, to: from + bar }
}

/// Live's spacing (CL-2, measured): the extra gap before an item in a run.
pub fn live_extra_before(item: usize) -> i32 {
    if item == LB_TAP || item == LB_KEY || item == LB_SESSION_VIEW {
        LIVE_SECTION_GAP
    } else if item == LB_PLAY || item == LB_OVERDUB {
        8
    } else {
        0
    }
}

/// A run's width over `widths[from..=to]` (only shown items, `width > 0`), with Live's gaps.
pub fn live_run_width(widths: &[i32], from: usize, to: usize) -> i32 {
    let mut w = 0;
    let mut first = true;
    for i in from..=to.min(widths.len().saturating_sub(1)) {
        if widths[i] > 0 {
            w += widths[i] + if first { 0 } else { LIVE_GAP + live_extra_before(i) };
            first = false;
        }
    }
    w
}

/// Where the transport run starts: centred with the loop/punch group after it, clamped so it never
/// overlaps the left run or the right run (ToolbarLooks.inc's `layoutLiveControlBar`).
pub fn live_centre_x(bar_centre: i32, centre_w: i32, right_w: i32, punch_w: i32, left_end: i32, right_end: i32) -> i32 {
    let tail = if punch_w > 0 { LIVE_SECTION_GAP + punch_w } else { 0 };
    let x = bar_centre - (centre_w + LIVE_SECTION_GAP + LIVE_LOOP_SECTION_WIDTH) / 2;
    let x = x.min(right_end - right_w - LIVE_SECTION_GAP - centre_w - tail);
    x.max(left_end + LIVE_SECTION_GAP)
}

/// A toolbar child's bounds relevant to the Simple top bar's project-name strip.
#[derive(Clone, Copy, Debug)]
pub struct StripChild {
    pub x: i32,
    pub right: i32,
    pub visible: bool,
    /// Intersects the strip and its bottom is within the toolbar height.
    pub in_strip: bool,
}

/// The centred project-name area (round 190oo), or `None` when there is no room for it.
pub fn simple_name_area(bar: (i32, i32, i32, i32), strip_y: i32, strip_height: i32, children: &[StripChild]) -> Option<(i32, i32, i32, i32)> {
    let (bx, _by, bw, _bh) = bar;
    let centre = bx + bw / 2;
    let (mut left_edge, mut right_edge) = (bx + 8, bx + bw - 8);
    for c in children {
        if !c.visible || !c.in_strip {
            continue;
        }
        if c.x <= centre && c.right >= centre {
            left_edge = centre;
            right_edge = centre;
            break;
        }
        if c.right < centre {
            left_edge = left_edge.max(c.right + 8);
        } else {
            right_edge = right_edge.min(c.x - 8);
        }
    }
    let half = (centre - left_edge).min(right_edge - centre).min(220);
    (half >= 30 && strip_height >= 10).then_some((centre - half, strip_y, 2 * half, strip_height))
}

/// The palette/title fallback name shown in the title area.
pub fn toolbar_title_name(project_name: &str) -> &str {
    if project_name.is_empty() {
        "Untitled"
    } else {
        project_name
    }
}

/// What updateLookFields keeps in sync: (session toggle, arrangement toggle) for a grid view
/// (0 = song/arrangement, 1 = grid/session; any other value lights both, as the C++ comparisons do).
pub fn view_toggle_states(grid_view: i32) -> (bool, bool) {
    (grid_view != 0, grid_view != 1)
}

/// Round 190kn: Undo/Redo enabled in the Simple bar (always on in the other looks).
pub fn undo_redo_enabled(is_simple: bool, can_undo: bool, can_redo: bool) -> (bool, bool) {
    (!is_simple || can_undo, !is_simple || can_redo)
}

fn stamp_mix(h: u64, v: u64) -> u64 {
    (h ^ v).wrapping_mul(0x100000001b3)
}

/// The FNV-style mix of `MainComponent::toolbarBackdropStamp`, for one rectangle (the caller joins
/// the bars/wells it draws under the tiles). `near` is the button bounds expanded by 2 px.
pub fn backdrop_stamp(width: i32, toolbar_height: i32, separators: bool, grouped: bool, rects: &[(i32, i32, i32, i32)], near: (i32, i32, i32, i32)) -> u64 {
    let mut h = stamp_mix(stamp_mix(0x13198a2e03707344, width as u64), toolbar_height as u64);
    h = stamp_mix(h, if separators { 2 } else { 3 });
    if grouped {
        h = stamp_mix(h, 5);
    }
    for &(x, y, w, hh) in rects {
        let intersects = x < near.0 + near.2 && near.0 < x + w && y < near.1 + near.3 && near.1 < y + hh;
        h = if intersects {
            stamp_mix(stamp_mix(stamp_mix(stamp_mix(h, x as u32 as u64), y as u32 as u64), w as u32 as u64), hh as u32 as u64)
        } else {
            stamp_mix(h, 1)
        };
    }
    if h == 0 {
        1
    } else {
        h
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn toolbar_looks_pure_decisions() {
        assert_eq!(fl_tile_icon_box(31), 24.0);
        assert_eq!(fl_tile_icon_box(20), 15.0);
        assert_eq!(count_in_toggle(0), Some(0));
        assert_eq!(count_in_toggle(1), Some(1));
        assert_eq!(count_in_toggle(2), Some(2));
        assert_eq!(count_in_toggle(7), Some(2));
        assert_eq!(count_in_toggle(-1), None);
        assert_eq!(metronome_volume_text(0.0), "-inf dB");
        assert_eq!(metronome_volume_text(1.0), "0.0 dB");
        assert_eq!(metronome_volume_text(0.5), "-6.0 dB");
        assert_eq!(cycle_action(true, 12345.0, 3840), CycleAction::ToggleLoopOff);
        assert_eq!(cycle_action(false, 5000.0, 3840), CycleAction::SetBar { from: 3840, to: 7680 });
        assert_eq!(cycle_action(false, -100.0, 3840), CycleAction::SetBar { from: -3840, to: 0 });
        assert_eq!(live_extra_before(LB_TAP), LIVE_SECTION_GAP);
        assert_eq!(live_extra_before(LB_PLAY), 8);
        assert_eq!(live_extra_before(LB_KEY), LIVE_SECTION_GAP);
        assert_eq!(live_extra_before(0), 0);
        let widths = [10, 0, 20, 30];
        assert_eq!(live_run_width(&widths, 0, 3), 10 + LIVE_GAP + 20 + LIVE_GAP + LIVE_SECTION_GAP + 30);
        // transport centring clamps against both neighbours
        let x = live_centre_x(960, 100, 200, 0, 400, 1900);
        assert_eq!(x, 960 - (100 + LIVE_SECTION_GAP + LIVE_LOOP_SECTION_WIDTH) / 2);
        let x = live_centre_x(960, 100, 200, 0, 900, 1900);
        assert_eq!(x, 900 + LIVE_SECTION_GAP);
        assert_eq!(view_toggle_states(0), (false, true));
        assert_eq!(view_toggle_states(1), (true, false));
        assert_eq!(undo_redo_enabled(true, true, false), (true, false));
        assert_eq!(undo_redo_enabled(false, false, false), (true, true));
        assert_eq!(toolbar_title_name(""), "Untitled");
        assert_eq!(toolbar_title_name("Song"), "Song");
    }

    #[test]
    fn simple_name_area_strip() {
        // bar 0..1920, strip at y=1 h=14; a left part ending at 500 and a right part starting at 1400
        let kids = [
            StripChild { x: 8, right: 500, visible: true, in_strip: true },
            StripChild { x: 1400, right: 1900, visible: true, in_strip: true },
            StripChild { x: 0, right: 1920, visible: false, in_strip: true },
        ];
        let a = simple_name_area((0, 0, 1920, 72), 1, 14, &kids).unwrap();
        // centre 960; left edge 508, right edge 1392: half = min(452, 432, 220) = 220
        assert_eq!(a, (740, 1, 440, 14));
        // a part over the centre leaves no room
        let kids = [StripChild { x: 900, right: 1000, visible: true, in_strip: true }];
        assert!(simple_name_area((0, 0, 1920, 72), 1, 14, &kids).is_none());
        // too short a strip
        assert!(simple_name_area((0, 0, 1920, 72), 1, 9, &[]).is_none());
    }

    #[test]
    fn backdrop_stamp_is_stable_and_position_sensitive() {
        let rects = [(0, 0, 100, 40), (200, 0, 50, 40)];
        let a = backdrop_stamp(1920, 72, false, false, &rects, (0, 0, 24, 24));
        let b = backdrop_stamp(1920, 72, false, false, &rects, (0, 0, 24, 24));
        assert_eq!(a, b);
        assert_ne!(a, 0);
        let c = backdrop_stamp(1920, 72, true, false, &rects, (0, 0, 24, 24));
        assert_ne!(a, c);
        let d = backdrop_stamp(1920, 72, false, false, &rects, (300, 0, 24, 24));
        assert_ne!(a, d);
    }
}
