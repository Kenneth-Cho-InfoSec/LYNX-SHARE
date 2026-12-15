//! The audio editor's warp-lane painting decisions.
//!
//! Port of `paintWarpLane` in `src/ui/AudioEditor.cpp`: the attack ticks, the pseudo marker under the mouse, and
//! each marker's shown file time, x, fill and bar.beat label (in file time, while stretching, while sliding, and in
//! the beat-time view). The JUCE drawing stays with the host.

use lynx_core::song::WarpPoint;
use lynx_engine_g::{warp_edit, warp_view};

/// A marker flag's fill: the fixed first marker, the selected one, or a normal one.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum WarpFill {
    First,
    Selected,
    Normal,
}

/// One flag the lane draws.
#[derive(Clone, Debug, PartialEq)]
pub struct WarpFlag {
    pub index: usize,
    pub seconds: f64,
    pub beat: f64,
    pub x: f32,
    pub selected: bool,
    pub fill: WarpFill,
    pub label: String,
}

/// What the lane paints.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct WarpLane {
    pub flags: Vec<WarpFlag>,
    /// The attack tick xs inside the lane.
    pub attacks: Vec<f32>,
    /// The ghost marker's x at the hovered attack, while not dragging.
    pub pseudo: Option<f32>,
    /// The "No warp markers…" text (the markers are empty).
    pub empty: bool,
}

/// Everything `paintWarpLane` reads.
pub struct WarpLaneInput<'a> {
    pub markers: &'a [WarpPoint],
    pub attacks: &'a [f64],
    pub axis: Option<&'a warp_view::BeatAxis>,
    /// The dragged marker index, or -1.
    pub drag: i32,
    pub drag_before: &'a [WarpPoint],
    pub drag_slides: bool,
    pub drag_beat: f64,
    pub drag_seconds: f64,
    pub selected: i32,
    pub hover: i32,
    pub seconds_to_x: &'a dyn Fn(f64) -> f32,
    /// The lane rectangle: `(x, y, width, height)`.
    pub lane: (f32, f32, f32, f32),
    pub beats_per_bar: i32,
}

fn label(beat: f64, per_bar: i32) -> String {
    let per_bar = per_bar.max(1);
    let bar = (beat / per_bar as f64).floor() as i32 + 1;
    let in_bar = beat - (bar - 1) as f64 * per_bar as f64 + 1.0;
    if (in_bar - in_bar.round()).abs() < 0.005 {
        format!("{bar}.{}", in_bar.round() as i32)
    } else {
        format!("{bar}.{in_bar:.2}")
    }
}

/// `paintWarpLane`'s decisions.
pub fn warp_lane(i: &WarpLaneInput) -> WarpLane {
    let right = i.lane.0 + i.lane.2;
    let attacks: Vec<f32> = i.attacks.iter().map(|a| (i.seconds_to_x)(*a)).filter(|x| *x >= i.lane.0 && *x <= right).collect();
    let pseudo = if i.hover >= 0 && (i.hover as usize) < i.attacks.len() && i.drag < 0 {
        Some((i.seconds_to_x)(i.attacks[i.hover as usize]))
    } else {
        None
    };
    if i.markers.is_empty() {
        return WarpLane { flags: Vec::new(), attacks, pseudo, empty: true };
    }
    let in_beats = i.axis.map(|a| a.valid() && a.markers.len() == i.markers.len()).unwrap_or(false);
    let mut flags = Vec::new();
    for (k, m) in i.markers.iter().enumerate() {
        let stretching = k as i32 == i.drag && !i.drag_slides && !i.drag_before.is_empty();
        let seconds = if in_beats {
            i.axis.map(|a| a.markers[k].seconds).unwrap_or(m.seconds)
        } else if stretching {
            warp_edit::seconds_at(i.drag_before, i.drag_beat)
        } else if k as i32 == i.drag {
            i.drag_seconds
        } else {
            m.seconds
        };
        let x = (i.seconds_to_x)(seconds);
        if x < i.lane.0 - 40.0 || x > right + 2.0 {
            continue;
        }
        let selected = k as i32 == i.selected;
        let fill = if k == 0 {
            WarpFill::First
        } else if selected {
            WarpFill::Selected
        } else {
            WarpFill::Normal
        };
        let beat = if in_beats {
            i.axis.map(|a| a.markers[k].beats).unwrap_or(m.beats)
        } else if stretching {
            i.drag_beat
        } else {
            m.beats
        };
        flags.push(WarpFlag { index: k, seconds, beat, x, selected, fill, label: label(beat, i.beats_per_bar) });
    }
    WarpLane { flags, attacks, pseudo, empty: false }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn wp(seconds: f64, beats: f64) -> WarpPoint {
        WarpPoint { seconds, beats }
    }

    fn input<'a>(markers: &'a [WarpPoint], attacks: &'a [f64], x100: &'a dyn Fn(f64) -> f32) -> WarpLaneInput<'a> {
        WarpLaneInput {
            markers,
            attacks,
            axis: None,
            drag: -1,
            drag_before: &[],
            drag_slides: false,
            drag_beat: 0.0,
            drag_seconds: 0.0,
            selected: -1,
            hover: -1,
            seconds_to_x: x100,
            lane: (0.0, 0.0, 500.0, 20.0),
            beats_per_bar: 4,
        }
    }

    #[test]
    fn flags_carry_their_x_fill_and_bar_beat_label() {
        let x100 = |s: f64| s as f32 * 100.0;
        let markers = [wp(0.0, 0.0), wp(1.0, 3.0), wp(2.0, 5.0)];
        let mut i = input(&markers, &[], &x100);
        i.selected = 1;
        let lane = warp_lane(&i);
        assert_eq!(lane.flags.len(), 3);
        assert_eq!(lane.flags[0], WarpFlag { index: 0, seconds: 0.0, beat: 0.0, x: 0.0, selected: false, fill: WarpFill::First, label: "1.1".into() });
        assert_eq!((lane.flags[1].x, lane.flags[1].selected, lane.flags[1].fill, lane.flags[1].label.as_str()), (100.0, true, WarpFill::Selected, "1.4"));
        assert_eq!(lane.flags[2].label, "2.2");
        assert!(!lane.empty);
    }

    #[test]
    fn flags_far_outside_the_lane_are_left_out() {
        let x100 = |s: f64| s as f32 * 100.0;
        let markers = [wp(0.0, 0.0), wp(10.0, 20.0)];
        let lane = warp_lane(&input(&markers, &[], &x100));
        assert_eq!(lane.flags.len(), 1, "1000 is past the right edge + 2");
        // 40 px left of the lane is still drawn
        let markers = [wp(0.0, 0.0), wp(-0.4, 1.0)];
        let lane = warp_lane(&input(&markers, &[], &x100));
        assert_eq!(lane.flags.len(), 2);
    }

    #[test]
    fn the_beat_view_takes_the_axis_positions() {
        let x100 = |s: f64| s as f32 * 100.0;
        let markers = [wp(0.0, 0.0), wp(1.0, 3.0), wp(2.0, 5.0)];
        let axis_markers = [wp(0.0, 0.0), wp(2.0, 3.0), wp(4.0, 5.0)];
        let axis = warp_view::make_axis(&axis_markers, 400.0, 100.0);
        let mut i = input(&markers, &[], &x100);
        i.axis = Some(&axis);
        let lane = warp_lane(&i);
        assert_eq!(lane.flags.iter().map(|f| f.x).collect::<Vec<_>>(), [0.0, 200.0, 400.0]);
        assert_eq!(lane.flags.iter().map(|f| f.beat).collect::<Vec<_>>(), [0.0, 3.0, 5.0]);
    }

    #[test]
    fn a_held_drag_shows_its_preview_time() {
        let x100 = |s: f64| s as f32 * 100.0;
        let markers = [wp(0.0, 0.0), wp(1.0, 3.0), wp(2.0, 5.0)];
        // sliding: the marker's beat stays, its file time is the drag's
        let mut i = input(&markers, &[], &x100);
        i.drag = 1;
        i.drag_slides = true;
        i.drag_seconds = 1.5;
        let lane = warp_lane(&i);
        assert_eq!((lane.flags[1].x, lane.flags[1].seconds, lane.flags[1].label.as_str()), (150.0, 1.5, "1.4"));
        // stretching: its beat is the drag's, its time where that beat now plays
        let before = [wp(0.0, 0.0), wp(2.0, 3.0), wp(4.0, 5.0)];
        let mut i = input(&markers, &[], &x100);
        i.drag = 1;
        i.drag_before = &before;
        i.drag_beat = 6.0;
        let lane = warp_lane(&i);
        assert_eq!(lane.flags[1].beat, 6.0);
        assert_eq!(lane.flags[1].seconds, warp_edit::seconds_at(&before, 6.0));
        assert_eq!(lane.flags[1].x, warp_edit::seconds_at(&before, 6.0) as f32 * 100.0);
    }

    #[test]
    fn attacks_are_ticks_and_the_hovered_one_is_a_pseudo_marker() {
        let x100 = |s: f64| s as f32 * 100.0;
        let markers = [wp(0.0, 0.0), wp(1.0, 3.0)];
        let attacks = [0.5, 10.0];
        let mut i = input(&markers, &attacks, &x100);
        i.hover = 0;
        let lane = warp_lane(&i);
        assert_eq!(lane.attacks, [50.0], "10 s is outside the lane");
        assert_eq!(lane.pseudo, Some(50.0));
        // a drag hides the pseudo marker
        i.drag = 1;
        assert_eq!(warp_lane(&i).pseudo, None);
        // no markers: the empty text, but the attacks stay
        let none: [WarpPoint; 0] = [];
        let lane = warp_lane(&input(&none, &attacks, &x100));
        assert!(lane.empty && lane.flags.is_empty());
        assert_eq!(lane.attacks, [50.0]);
    }

    #[test]
    fn the_label_formats_sixteenths_too() {
        assert_eq!(label(0.0, 4), "1.1");
        assert_eq!(label(3.5, 4), "1.4.50");
        assert_eq!(label(4.0, 4), "2.1");
        assert_eq!(label(-1.0, 4), "0.4");
        assert_eq!(label(0.0, 0), "1.1", "a bar is at least a beat");
    }
}
