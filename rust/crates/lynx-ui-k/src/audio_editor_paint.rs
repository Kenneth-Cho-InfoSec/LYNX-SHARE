//! The audio editor's painting decisions: the lane, grid, ruler, overview and level geometry.
//!
//! Port of the pure layout laws of `src/ui/AudioEditor.cpp` (`laneBounds`, `paintFlGrid`, `paintBeatGrid`,
//! `paintBeatRuler`, `paintTimeRuler`, `paintOverview`, `paintLevels`). The JUCE drawing calls stay with the host;
//! this gives the lines, ticks, labels and rectangles it draws.

use crate::audio_editor_time::{format_time, TimeFormat};
use crate::edison_view;
use lynx_engine_g::warp_view;

/// `laneBounds`: an even slice of the wave area for a channel lane.
pub fn lane_bounds(lane: i32, channels: usize, area: (f32, f32, f32, f32)) -> (f32, f32, f32, f32) {
    let lanes = channels.max(1) as f32;
    let h = area.3 / lanes;
    (area.0, area.1 + h * lane as f32, area.2, h)
}

/// One vertical grid line in the waveform: its file frame and FL's line class (0 small, 1 medium, 2 large).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct GridLine {
    pub frame: f64,
    pub class: i32,
}

/// `paintFlGrid`: FL's time grid lines from the view's left edge to its right, at most 4096.
pub fn fl_grid_lines(
    view_start: f64,
    fpp: f64,
    width: i32,
    frames_per_unit: f64,
    offset_units: f64,
    step: f64,
    grid: &edison_view::Grid,
) -> Vec<GridLine> {
    if !(frames_per_unit > 0.0) || !(step > 0.0) {
        return Vec::new();
    }
    let step_frames = step * frames_per_unit;
    let first = ((view_start - offset_units * frames_per_unit) / step_frames).floor() as i64;
    let last_frame = view_start + width as f64 * fpp;
    let mut out = Vec::new();
    for i in first..first + 4096 {
        let f = offset_units * frames_per_unit + i as f64 * step_frames;
        if f > last_frame {
            break;
        }
        out.push(GridLine { frame: f, class: edison_view::line_class(i, grid) });
    }
    out
}

/// `paintBeatGrid`: the beat lines behind the waveform in the beat-time view, with whether each is a bar.
pub fn beat_grid_lines(axis: &warp_view::BeatAxis, view_start: f64, fpp: f64, width: i32, beats_per_bar: i32) -> Vec<(f64, bool)> {
    if !axis.valid() || !(fpp > 0.0) {
        return Vec::new();
    }
    let per_bar = beats_per_bar.max(1);
    let step = warp_view::ruler_step(axis.units_per_beat / fpp, per_bar, 72.0);
    let first = axis.beat_of_unit(view_start);
    let last = axis.beat_of_unit(view_start + width as f64 * fpp);
    let mut out = Vec::new();
    let mut b = (first / step).floor() * step;
    while b <= last {
        out.push((b, (b / per_bar as f64 - (b / per_bar as f64).round()).abs() < 1.0e-6));
        b += step;
    }
    out
}

/// `paintBeatRuler`: the labelled step, the tick step and the ticks / labels that start at or right of `ruler_x`.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct BeatRuler {
    pub step: f64,
    pub tick: f64,
    pub ticks: Vec<f64>,
    pub labels: Vec<(f64, String)>,
}

/// `paintBeatRuler`: Live's Clip View ruler ("1", "1.2", "1.2.3"), with sixteenth ticks when there is room.
pub fn beat_ruler(
    axis: &warp_view::BeatAxis,
    view_start: f64,
    fpp: f64,
    width: i32,
    beats_per_bar: i32,
    ruler_x: f32,
    wave_x: f32,
) -> BeatRuler {
    if !axis.valid() || !(fpp > 0.0) {
        return BeatRuler::default();
    }
    let per_bar = beats_per_bar.max(1);
    let pixels_per_beat = axis.units_per_beat / fpp;
    let step = warp_view::ruler_step(pixels_per_beat, per_bar, 72.0);
    let tick = if step <= 1.0 {
        0.25
    } else if step <= per_bar as f64 {
        1.0
    } else {
        per_bar as f64
    };
    let first = axis.beat_of_unit(view_start);
    let last = axis.beat_of_unit(view_start + width as f64 * fpp);
    let x_of = |b: f64| wave_x + ((axis.unit_of_beat(b) - view_start) / fpp) as f32;
    let mut ticks = Vec::new();
    if tick * pixels_per_beat >= 6.0 {
        let mut b = (first / tick).floor() * tick;
        while b <= last {
            if x_of(b) >= ruler_x {
                ticks.push(b);
            }
            b += tick;
        }
    }
    let mut labels = Vec::new();
    let mut b = (first / step).floor() * step;
    while b <= last {
        if x_of(b) >= ruler_x {
            labels.push((b, warp_view::beat_label(b, per_bar)));
        }
        b += step;
    }
    BeatRuler { step, tick, ticks, labels }
}

/// One time-ruler tick.
#[derive(Clone, Debug, PartialEq)]
pub struct TimeTick {
    pub seconds: f64,
    pub frame: i64,
    pub text: String,
}

/// `paintTimeRuler`: the ticks of `step` seconds that start at or right of `ruler_x`, labelled through `format`.
#[allow(clippy::too_many_arguments)]
pub fn time_ruler(
    view_start: f64,
    fpp: f64,
    width: i32,
    rate: f64,
    step: f64,
    ruler_x: f32,
    wave_x: f32,
    format: impl Fn(i64) -> String,
) -> Vec<TimeTick> {
    if !(step > 0.0) || !(rate > 0.0) || !(fpp > 0.0) {
        return Vec::new();
    }
    let first = view_start / rate;
    let last = (view_start + width as f64 * fpp) / rate;
    let mut out = Vec::new();
    let mut t = (first / step).floor() * step;
    while t <= last {
        let x = wave_x + ((t * rate - view_start) / fpp) as f32;
        if x >= ruler_x {
            let frame = (t * rate).round() as i64;
            out.push(TimeTick { seconds: t, frame, text: format(frame) });
        }
        t += step;
    }
    out
}

/// `paintTimeRuler`'s label through the editor's time format.
pub fn time_ruler_text(frame: i64, rate: f64, format: TimeFormat, fpp: f64, bpm: f64, per_bar: i32) -> String {
    format_time(frame, rate, format, fpp, bpm, per_bar)
}

/// `paintOverview`'s view window: `(x, y, width, height)`, the width at least 3 px.
pub fn overview_window(
    view_start: f64,
    fpp: f64,
    wave_width: i32,
    frames: i64,
    overview: (f32, f32, f32, f32),
) -> (f32, f32, f32, f32) {
    if frames <= 0 {
        return (overview.0, overview.1, 3.0, overview.3);
    }
    let x0 = overview.0 + (view_start / frames as f64) as f32 * overview.2;
    let w = (wave_width as f64 * fpp / frames as f64) as f32 * overview.2;
    (x0, overview.1, w.max(3.0), overview.3)
}

/// One overview column's drawn line: `(top, bottom)` for the amplitude at `centre`.
pub fn overview_line(centre: f32, half: f32, amplitude: f32) -> (f32, f32) {
    let a = amplitude.clamp(0.0, 1.0);
    (centre - a * half, centre + a * half + 1.0)
}

/// `paintOverview`'s wave: one amplitude a pixel (0…1), stopped at the first column the summary does not cover.
pub fn overview_columns(summary: &crate::wave_analysis::Summary, frames: i64, width: i32, unit_of_frame: impl Fn(f64) -> f64) -> Vec<f32> {
    if frames <= 0 || width <= 0 {
        return Vec::new();
    }
    let per_pixel = frames as f64 / width.max(1) as f64;
    let mut out = Vec::new();
    for x in 0..width {
        let p = summary.query(unit_of_frame(x as f64 * per_pixel), unit_of_frame((x + 1) as f64 * per_pixel), -1);
        if !p.valid {
            break;
        }
        out.push(p.lo.abs().max(p.hi.abs()).min(1.0));
    }
    out
}

/// `paintOverview`'s column geometry: the frames a pixel, the centre line and half the height (1 px inset).
pub fn overview_geometry(frames: i64, overview: (f32, f32, f32, f32)) -> (f64, f32, f32) {
    (frames as f64 / overview.2.max(1.0) as f64, overview.1 + overview.3 * 0.5, overview.3 * 0.5 - 1.0)
}

/// One level-strip label: the lane, the level (-1…1, 0 at the centre) and the text.
#[derive(Clone, Debug, PartialEq)]
pub struct LevelLabel {
    pub lane: i32,
    pub level: f32,
    pub y: f32,
    pub text: &'static str,
}

/// `paintLevels`: "-6" at ±0.5 on tall lanes, and the centre's "L" / "R" (or "0" for mono).
pub fn level_labels(channels: usize, wave_area: (f32, f32, f32, f32)) -> Vec<LevelLabel> {
    let mut out = Vec::new();
    for lane in 0..channels as i32 {
        let r = lane_bounds(lane, channels, wave_area);
        let half = r.3 * 0.5 - 2.0;
        let centre = r.1 + r.3 * 0.5;
        let mut label = |level: f32, text: &'static str| out.push(LevelLabel { lane, level, y: centre - level * half, text });
        if r.3 > 70.0 {
            label(0.5, "-6");
            label(-0.5, "-6");
        }
        label(0.0, if channels > 1 { if lane == 0 { "L" } else { "R" } } else { "0" });
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn near(a: f64, b: f64) -> bool {
        (a - b).abs() < 1e-9
    }

    #[test]
    fn lanes_split_the_wave_area() {
        assert_eq!(lane_bounds(0, 2, (5.0, 10.0, 100.0, 80.0)), (5.0, 10.0, 100.0, 40.0));
        assert_eq!(lane_bounds(1, 2, (5.0, 10.0, 100.0, 80.0)), (5.0, 50.0, 100.0, 40.0));
        assert_eq!(lane_bounds(0, 0, (0.0, 0.0, 10.0, 30.0)), (0.0, 0.0, 10.0, 30.0), "no channels: one lane");
    }

    #[test]
    fn the_fl_grid_lines_cover_the_view() {
        let base = edison_view::seconds_base();
        let grid = edison_view::grid(&base, 500.0, 72.0);
        // 500 frames a unit, a 0.2 unit step: 100 frames a line; 1000 frames of view
        let lines = fl_grid_lines(0.0, 1.0, 1000, 500.0, 0.0, grid.step, &grid);
        assert_eq!(lines.len(), 11);
        assert_eq!(lines[0], GridLine { frame: 0.0, class: 1 });
        assert_eq!(lines[1].class, 0);
        assert_eq!(lines[10], GridLine { frame: 1000.0, class: 1 });
        // scrolled: the first line is the one left of the view
        let lines = fl_grid_lines(250.0, 1.0, 1000, 500.0, 0.0, grid.step, &grid);
        assert_eq!(lines[0].frame, 200.0);
        assert_eq!(lines.len(), 11);
        // no grid: nothing; and the 4096 cap
        assert!(fl_grid_lines(0.0, 1.0, 1000, 500.0, 0.0, 0.0, &grid).is_empty());
        assert_eq!(fl_grid_lines(0.0, 1.0, 500_000, 500.0, 0.0, grid.step, &grid).len(), 4096);
    }

    #[test]
    fn the_beat_grid_marks_bars() {
        let w = vec![
            lynx_core::song::WarpPoint { seconds: 0.0, beats: 0.0 },
            lynx_core::song::WarpPoint { seconds: 4.0, beats: 8.0 },
        ];
        let axis = warp_view::make_axis(&w, 400.0, 100.0);
        // 100 px for 8 beats: 12.5 px a beat, so the step is a bar (4 beats)
        let lines = beat_grid_lines(&axis, 0.0, 1.0, 400, 4);
        assert!(!lines.is_empty());
        assert_eq!(lines[0], (0.0, true));
        assert_eq!(lines[1], (4.0, true));
        assert!(lines.iter().all(|(_, bar)| *bar), "only bars at this zoom");
        // zoomed in enough for beat lines: the beats between are not bars
        let lines = beat_grid_lines(&axis, 0.0, 0.25, 400, 4);
        assert!(lines.iter().any(|(b, bar)| near(*b, 1.0) && !bar));
        assert!(beat_grid_lines(&warp_view::BeatAxis::default(), 0.0, 1.0, 400, 4).is_empty());
    }

    #[test]
    fn the_beat_ruler_has_ticks_and_labels() {
        let w = vec![
            lynx_core::song::WarpPoint { seconds: 0.0, beats: 0.0 },
            lynx_core::song::WarpPoint { seconds: 4.0, beats: 8.0 },
        ];
        let axis = warp_view::make_axis(&w, 400.0, 100.0);
        let r = beat_ruler(&axis, 0.0, 0.25, 400, 4, 0.0, 0.0);
        assert!(r.step > 0.0 && r.tick > 0.0);
        assert_eq!(r.labels[0], (0.0, "1".to_string()));
        assert!(r.ticks.contains(&0.0) && r.ticks.len() >= r.labels.len());
        // a ruler that starts right of the view skips the left ticks
        let shifted = beat_ruler(&axis, 0.0, 0.25, 400, 4, 50.0, 0.0);
        assert!(shifted.ticks.iter().all(|b| *b > 0.0));
        assert_eq!(beat_ruler(&warp_view::BeatAxis::default(), 0.0, 1.0, 10, 4, 0.0, 0.0), BeatRuler::default());
    }

    #[test]
    fn the_time_ruler_lists_its_ticks() {
        let ticks = time_ruler(0.0, 1.0, 100, 1000.0, 0.01, 0.0, 0.0, |f| f.to_string());
        assert_eq!(ticks.len(), 11);
        assert_eq!(ticks[1], TimeTick { seconds: 0.01, frame: 10, text: "10".into() });
        // a tick left of the ruler is skipped
        let ticks = time_ruler(5.0, 1.0, 100, 1000.0, 0.01, 6.0, 0.0, |f| f.to_string());
        assert_eq!(ticks[0].frame, 20);
        assert!(time_ruler(0.0, 1.0, 100, 1000.0, 0.0, 0.0, 0.0, |f| f.to_string()).is_empty());
        assert_eq!(time_ruler_text(500, 1000.0, TimeFormat::Seconds, 1.0, 120.0, 4), "0:00.500");
    }

    #[test]
    fn the_overview_window_is_the_view_over_the_file() {
        let o = (10.0, 5.0, 200.0, 20.0);
        assert_eq!(overview_window(100.0, 2.0, 100, 1000, o), (30.0, 5.0, 40.0, 20.0));
        // a sliver is at least 3 px
        let thin = overview_window(100.0, 0.001, 100, 1000, o);
        assert_eq!(thin.2, 3.0);
        // the whole file in view: the whole overview
        assert_eq!(overview_window(0.0, 10.0, 100, 1000, o), (10.0, 5.0, 200.0, 20.0));
    }

    #[test]
    fn the_overview_wave_and_its_line() {
        // a constant 0.5 signal: every column is 0.5
        let a = vec![0.5f32; 100];
        let s = crate::wave_analysis::analyse(&a, &[], 100, 1000.0, None);
        let cols = overview_columns(&s, 100, 10, |u| u);
        assert_eq!(cols.len(), 10);
        assert!(cols.iter().all(|c| (*c - 0.5).abs() < 0.02), "{cols:?}");
        // a frame unit maps to the file: halving stays inside, doubling stops at its end
        assert_eq!(overview_columns(&s, 100, 10, |u| u * 0.5).len(), 10);
        assert_eq!(overview_columns(&s, 100, 10, |u| u * 2.0).len(), 5);
        // no audio or no width: nothing
        assert!(overview_columns(&s, 0, 10, |u| u).is_empty());
        assert!(overview_columns(&s, 100, 0, |u| u).is_empty());
        // the amplitude line is symmetric with a one-pixel bottom
        assert_eq!(overview_line(50.0, 48.0, 0.5), (26.0, 75.0));
        assert_eq!(overview_line(50.0, 48.0, 2.0), (2.0, 99.0), "held to full scale");
        // a column's geometry: frames a pixel, the centre and the inset half
        assert_eq!(overview_geometry(1000, (10.0, 5.0, 200.0, 20.0)), (5.0, 15.0, 9.0));
        assert_eq!(overview_geometry(1000, (0.0, 0.0, 0.0, 10.0)), (1000.0, 5.0, 4.0), "no width: a frame a pixel");
    }

    #[test]
    fn the_level_labels_follow_the_lane_height() {
        let short = level_labels(2, (0.0, 0.0, 100.0, 100.0));
        assert_eq!(short.len(), 2, "50 px lanes: only the centre labels");
        assert_eq!((short[0].text, short[0].level), ("L", 0.0));
        assert_eq!((short[1].text, short[1].level), ("R", 0.0));
        let tall = level_labels(1, (0.0, 0.0, 100.0, 200.0));
        assert_eq!(tall.len(), 3, "a 200 px lane has the -6 marks too");
        assert_eq!(tall.iter().map(|l| l.text).collect::<Vec<_>>(), ["-6", "-6", "0"]);
        assert!((tall[0].y - 51.0).abs() < 1e-6 && (tall[1].y - 149.0).abs() < 1e-6 && (tall[2].y - 100.0).abs() < 1e-6);
    }
}
