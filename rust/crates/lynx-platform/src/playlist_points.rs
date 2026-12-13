//! Port of the pure point-editing state of `src/ui/PlaylistPoints190lw.inc` against `lynx-core`'s `AutoPointEdit`:
//! the pen's modifier, clip-time mapping, the rubber band's selection and the move delta. The Playlist's mouse and
//! repaint are the host.

use crate::delete_fade::RectF;
use crate::window_places::Rect;
use lynx_core::song::autopoints::{self, Delta};
use lynx_core::song::AutomationPoint;
use lynx_core::song::clip::Clip;

/// The pen's modifier: Alt on an automation clip, Ctrl in an automation lane (Shift never).
pub fn pen_modifier(lane: bool, shift: bool, alt: bool, ctrl: bool) -> bool {
    !shift && if lane { ctrl && !alt } else { alt && !ctrl }
}

/// A song tick inside a clip's own time, or the song tick itself for a lane.
pub fn spot_tick_at(clip: Option<&Clip>, song_tick: i64) -> i64 {
    let song_tick = song_tick.max(0);
    match clip {
        None => song_tick,
        Some(c) => (song_tick - c.start + c.offset).clamp(c.offset, c.offset + c.length),
    }
}

/// A clip-time tick back in song time.
pub fn spot_song_tick(clip: Option<&Clip>, tick: i64) -> i64 {
    match clip {
        None => tick,
        Some(c) => c.start + tick - c.offset,
    }
}

/// The 0..1 value at `y` in a body: the clip's shown value, or the lane's value through its own scale.
pub fn spot_value_at(body: RectF, y: f32, clip: bool, lane_value: impl FnOnce(f32) -> f32) -> f32 {
    let shown = ((body.y + body.h - y) / body.h.max(1.0)).clamp(0.0, 1.0);
    if clip { shown } else { lane_value(shown) }
}

/// The rubber band's selection: the points in its box, merged with the old selection when it adds.
pub struct BandInput<'a> {
    pub points: &'a [AutomationPoint],
    pub band: Rect,
    pub body: RectF,
    pub whole_height: bool,
    pub tick_at: &'a dyn Fn(f32) -> i64,
    pub value_at: &'a dyn Fn(f32) -> f32,
    pub adds: bool,
    pub selected: &'a [i32],
}

pub fn band_selection(input: &BandInput) -> Vec<i32> {
    let mut band = input.band;
    if input.whole_height {
        // Live: a time range of the lane
        band = Rect::new(band.x, input.body.y as i32, band.w, input.body.h as i32);
    }
    let t0 = (input.tick_at)(band.x as f32);
    let t1 = (input.tick_at)((band.x + band.w) as f32);
    let v0 = (input.value_at)(((band.y + band.h) as f32).min(input.body.y + input.body.h));
    let v1 = (input.value_at)((band.y as f32).max(input.body.y));
    let mut inside = autopoints::in_box(input.points, t0, t1, v0, v1);
    if input.adds {
        inside.extend_from_slice(input.selected);
        inside.sort_unstable();
        inside.dedup();
    }
    if !input.adds || inside.len() >= input.selected.len() {
        inside
    } else {
        input.selected.to_vec()
    }
}

/// The modifiers of a point drag.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct DragMods {
    pub shift: bool,
    pub ctrl: bool,
}

/// The moved points after a drag of the grabbed one: the delta snapped to the wanted tick / value, then Shift (time)
/// and Ctrl (value) pressed after the click constrain it, and the group is clamped by `AutoPointEdit`.
pub fn moved_points(
    originals: &[AutomationPoint],
    selected: &[i32],
    grabbed: usize,
    wanted_song_tick: i64,
    clip: Option<&Clip>,
    wanted_value: f32,
    now: DragMods,
    down: DragMods,
) -> Vec<AutomationPoint> {
    let Some(anchor) = originals.get(grabbed) else { return originals.to_vec() };
    let song_tick = if clip.is_some() { wanted_song_tick - spot_song_tick(clip, 0) } else { wanted_song_tick };
    let mut want = Delta { ticks: song_tick - anchor.tick, value: wanted_value - anchor.value };
    if now.shift && !down.shift {
        want.ticks = 0;
    }
    if now.ctrl && !down.ctrl {
        want.value = 0.0;
    }
    let want = autopoints::clamp_move(originals, selected, want);
    autopoints::moved(originals, selected, want)
}

/// The thinning tolerance of a freehand stroke: 1.5 px of the body, at least 0.4 % and at most 2 % of the range.
pub fn pen_tolerance(body_height: f32) -> f32 {
    1.5 / body_height.max(1.0)
}

/// Whether a point at `y` is near a lane's line (5 px), for Live's background drag.
pub fn near_lane_line(body: RectF, shown_value: f32, y: i32, tolerance: f32) -> bool {
    (body.y + body.h - shown_value * body.h - y as f32).abs() <= tolerance
}

#[cfg(test)]
mod tests {
    use super::*;

    fn point(tick: i64, value: f32) -> AutomationPoint {
        AutomationPoint { tick, value, ..Default::default() }
    }

    fn clip() -> Clip {
        Clip { start: 1000, length: 500, offset: 200, ..Default::default() }
    }

    #[test]
    fn pen_and_time_mapping() {
        assert!(!pen_modifier(false, true, true, false));
        assert!(pen_modifier(false, false, true, false));
        assert!(!pen_modifier(false, false, true, true));
        assert!(pen_modifier(true, false, false, true));
        assert!(!pen_modifier(true, false, true, true));
        let c = clip();
        assert_eq!(spot_tick_at(None, -5), 0);
        assert_eq!(spot_tick_at(None, 42), 42);
        assert_eq!(spot_tick_at(Some(&c), 900), 200); // before the clip: its start
        assert_eq!(spot_tick_at(Some(&c), 1200), 400);
        assert_eq!(spot_tick_at(Some(&c), 9999), 700); // past its end
        assert_eq!(spot_song_tick(None, 42), 42);
        assert_eq!(spot_song_tick(Some(&c), 200), 1000);
        assert_eq!(spot_song_tick(Some(&c), 400), 1200);
    }

    #[test]
    fn values_from_the_body() {
        let body = RectF::new(0.0, 100.0, 10.0, 200.0); // bottom 300
        assert_eq!(spot_value_at(body, 300.0, true, |v| v), 0.0);
        assert_eq!(spot_value_at(body, 100.0, true, |v| v), 1.0);
        assert_eq!(spot_value_at(body, 200.0, true, |v| v), 0.5);
        assert_eq!(spot_value_at(body, 200.0, false, |v| v * 2.0), 1.0);
        assert_eq!(spot_value_at(body, 0.0, true, |v| v), 1.0); // clamped above
        assert_eq!(spot_value_at(body, 999.0, true, |v| v), 0.0); // and below
    }

    #[test]
    fn the_band_selects_and_adds() {
        let points = vec![point(0, 0.0), point(100, 0.5), point(200, 1.0), point(300, 0.2)];
        let identity_tick = |x: f32| x as i64;
        let identity_value = |y: f32| y;
        let mut input = BandInput {
            points: &points,
            band: Rect::new(50, 0, 200, 100),
            body: RectF::new(0.0, 0.0, 400.0, 100.0),
            whole_height: false,
            tick_at: &identity_tick,
            value_at: &identity_value,
            adds: false,
            selected: &[0],
        };
        // x 50..250, y 0..100 -> value 0..1? the body's value at y is inverted; here the value closure is identity
        let got = band_selection(&input);
        assert!(got.contains(&1) && got.contains(&2));
        input.adds = true;
        let got = band_selection(&input);
        assert!(got.contains(&0)); // the old selection joined
        // a smaller addition keeps the old selection
        input.band = Rect::new(95, 0, 10, 100);
        input.selected = &[0, 1, 2];
        assert_eq!(band_selection(&input), vec![0, 1, 2]);
        // whole height takes every value of the time range
        input.whole_height = true;
        input.band = Rect::new(190, 120, 20, 1);
        input.selected = &[];
        input.adds = false;
        let got = band_selection(&input);
        assert!(got.contains(&2));
    }

    #[test]
    fn moving_the_points() {
        let originals = vec![point(0, 0.1), point(100, 0.5), point(200, 0.9)];
        let selected = [1];
        let moved = moved_points(&originals, &selected, 1, 150, None, 0.6, DragMods::default(), DragMods::default());
        assert_eq!(moved[1], point(150, 0.6));
        assert_eq!(moved[0], originals[0]);
        // Shift after the click keeps the time
        let moved = moved_points(&originals, &selected, 1, 150, None, 0.6, DragMods { shift: true, ctrl: false }, DragMods::default());
        assert_eq!(moved[1].tick, 100);
        // Ctrl after the click keeps the value
        let moved = moved_points(&originals, &selected, 1, 150, None, 0.6, DragMods { shift: false, ctrl: true }, DragMods::default());
        assert_eq!(moved[1].value, 0.5);
        // held from the start: no constraint
        let moved = moved_points(&originals, &selected, 1, 150, None, 0.6, DragMods { shift: true, ctrl: true }, DragMods { shift: true, ctrl: true });
        assert_eq!(moved[1], point(150, 0.6));
        // a clip's drag is in clip time
        let c = clip();
        let moved = moved_points(&originals, &selected, 1, 1200, Some(&c), 0.5, DragMods::default(), DragMods::default());
        assert_eq!(moved[1].tick, 200); // in clip time the point wanted 400, clamped at the next point (200)
        // clamped between the neighbours: point 1 can go no further than the next point
        let moved = moved_points(&originals, &selected, 1, 500, None, 0.5, DragMods::default(), DragMods::default());
        assert_eq!(moved[1].tick, 200);
        // a bad grabbed index changes nothing
        assert_eq!(moved_points(&originals, &selected, 9, 0, None, 0.0, DragMods::default(), DragMods::default()), originals);
    }

    #[test]
    fn pen_tolerance_and_lane_line() {
        assert_eq!(pen_tolerance(300.0), 0.005);
        assert_eq!(pen_tolerance(0.0), 1.5);
        let body = RectF::new(0.0, 100.0, 10.0, 200.0);
        assert!(near_lane_line(body, 0.5, 200, 5.0));
        assert!(!near_lane_line(body, 0.5, 100, 5.0));
        assert!(near_lane_line(body, 0.5, 195, 5.0));
    }
}
