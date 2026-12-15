//! The audio editor's clip-lane (loop brace) view and painting.
//!
//! Port of the pure parts of `braceFrameOfTick` / `braceTickToX` / `braceXToTick` / `braceGridTicks` and the
//! geometry of `paintClipLane` / `paintBraceLines` in `src/ui/AudioEditor.cpp`. The brace's marks and hit test are
//! [`crate::clip_brace`]; the JUCE drawing stays with the host.

use crate::audio_editor_time::time_ruler_step;
use crate::clip_brace::Marks;
use lynx_engine_g::warp_view;

/// Content tick ↔ file frame / view x. Through the warp axis when it is valid, else the warped length, else the song
/// tempo.
pub struct BraceScale<'a> {
    pub axis: Option<&'a warp_view::BeatAxis>,
    /// The channel's `sampler.stretchBeats` (0: none).
    pub stretch_beats: f32,
    pub frames: i64,
    pub sample_rate: f64,
    pub bpm: f64,
    pub view_start: f64,
    pub fpp: f64,
    pub ppq: i64,
    pub beats_per_bar: i32,
    /// The editor's time format is bars (the ruler step doubles beats).
    pub bars_format: bool,
}

impl BraceScale<'_> {
    fn axis(&self) -> Option<&warp_view::BeatAxis> {
        self.axis.filter(|a| a.valid())
    }

    /// `braceFrameOfTick`.
    pub fn frame_of_tick(&self, tick: f64) -> f64 {
        let ppq = self.ppq as f64;
        if let Some(a) = self.axis() {
            return a.frame_of_beat(tick / ppq);
        }
        if self.stretch_beats > 0.0 {
            return tick / ppq / self.stretch_beats as f64 * self.frames as f64;
        }
        tick / ppq * 60.0 / self.bpm.max(1.0) * self.sample_rate
    }

    /// `braceTickToX`.
    pub fn tick_to_x(&self, tick: f64, wave_x: f32) -> f32 {
        let unit = match self.axis() {
            Some(a) => a.unit_of_beat(tick / self.ppq as f64),
            None => self.frame_of_tick(tick),
        };
        wave_x + ((unit - self.view_start) / self.fpp) as f32
    }

    /// `braceXToTick`.
    pub fn x_to_tick(&self, x: i32, wave_x: f32) -> f64 {
        let unit = self.view_start + (x as f64 - wave_x as f64) * self.fpp;
        let ppq = self.ppq as f64;
        if let Some(a) = self.axis() {
            return a.beat_of_unit(unit) * ppq;
        }
        if self.stretch_beats > 0.0 && self.frames > 0 {
            return unit / self.frames as f64 * self.stretch_beats as f64 * ppq;
        }
        unit / self.sample_rate.max(1.0) * self.bpm.max(1.0) / 60.0 * ppq
    }

    /// `braceGridTicks`: the ruler's step in content ticks, at least one.
    pub fn grid_ticks(&self) -> i64 {
        if self.frames <= 0 {
            return self.ppq.max(1);
        }
        if let Some(a) = self.axis() {
            let per_bar = self.beats_per_bar.max(1);
            let pixels_per_beat = a.units_per_beat / self.fpp;
            let step = warp_view::ruler_step(pixels_per_beat, per_bar, 72.0);
            return crate::clip_brace::grid_ticks(step, pixels_per_beat, per_bar, self.ppq);
        }
        let step = time_ruler_step(self.sample_rate, self.fpp, self.bars_format, self.bpm);
        crate::clip_brace::grid_ticks_time(step, self.bpm, self.ppq)
    }
}

/// `paintClipLane`'s brace box: `(x, y, width, height)`.
pub fn brace_box(loop_start_x: f32, loop_end_x: f32, top: f32, mid: f32) -> (f32, f32, f32, f32) {
    let (left, right) = (loop_start_x.floor(), loop_end_x.floor() + 1.0);
    (left, top + 1.0, (right - left).max(0.0), (mid - (top + 1.0)).max(0.0))
}

/// The box's two chevrons: the start's ">" and the end's "<", three points each.
pub fn brace_chevrons(r: (f32, f32, f32, f32)) -> [[(f32, f32); 3]; 2] {
    let (x, y, w, h) = r;
    let cy = y + h * 0.5;
    [
        [(x + 1.5, cy - 4.0), (x + 6.0, cy), (x + 1.5, cy + 4.0)],
        [(x + w - 1.5, cy - 4.0), (x + w - 6.0, cy), (x + w - 1.5, cy + 4.0)],
    ]
}

/// The Start marker's triangle (right of its place) and, with Loop off, the End marker's (left of its place).
pub fn brace_markers(start_x: f32, end_x: Option<f32>, mid: f32) -> ([(f32, f32); 3], Option<[(f32, f32); 3]>) {
    let xs = start_x.floor() + 0.5;
    let start = [(xs, mid + 1.5), (xs + 6.0, mid + 5.5), (xs, mid + 9.5)];
    let end = end_x.map(|x| {
        let xe = x.floor() + 0.5;
        [(xe, mid + 1.5), (xe - 6.0, mid + 5.5), (xe, mid + 9.5)]
    });
    (start, end)
}

/// `paintBraceLines`: the played span `(left, right)` and the marker/loop line xs down the waveform.
pub fn brace_lines(marks: &Marks, tick_to_x: impl Fn(i64) -> f32) -> (f32, f32, Vec<f32>) {
    let xa = tick_to_x(marks.loop_start).floor();
    let xb = tick_to_x(marks.loop_end).floor();
    let xs = tick_to_x(marks.start).floor();
    (xa, xb, vec![xa, xb, xs])
}

/// The colour role of a painted brace piece (the host maps it to the theme's colour).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BraceTone {
    /// `braceOff`: the grey frame with Loop off.
    Off,
    /// `braceOn`: the teal of Loop on.
    On,
    /// `clipMarker`: the marker/brace colour.
    Marker,
    /// `selectionFocused`: the accent of a selected brace.
    Selected,
}

/// `paintClipLane`'s look for the brace's state.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct BraceStyle {
    /// The box is filled (else it is a 1 px outline in [`BraceTone::Off`]).
    pub filled: bool,
    pub fill: BraceTone,
    /// The 1 px top and bottom lines over the fill.
    pub edges: bool,
    pub chevrons: BraceTone,
    pub markers: BraceTone,
    /// The End marker is drawn (Loop off).
    pub end_marker: bool,
}

/// The brace's appearance: Loop on or a selected brace fills it; its chevrons follow that, its markers follow Loop.
pub fn brace_style(loop_on: bool, selected: bool) -> BraceStyle {
    let filled = loop_on || selected;
    BraceStyle {
        filled,
        fill: if selected { BraceTone::Selected } else { BraceTone::Marker },
        edges: filled,
        chevrons: if filled { BraceTone::On } else { BraceTone::Off },
        markers: if loop_on { BraceTone::On } else { BraceTone::Marker },
        end_marker: !loop_on,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use lynx_core::song::WarpPoint;

    fn near(a: f64, b: f64) -> bool {
        (a - b).abs() < 1e-9
    }

    fn scale<'a>(axis: Option<&'a warp_view::BeatAxis>) -> BraceScale<'a> {
        BraceScale {
            axis,
            stretch_beats: 0.0,
            frames: 4000,
            sample_rate: 1000.0,
            bpm: 120.0,
            view_start: 0.0,
            fpp: 2.0,
            ppq: 960,
            beats_per_bar: 4,
            bars_format: false,
        }
    }

    #[test]
    fn ticks_map_by_axis_length_or_song_tempo() {
        // no axis, no stretch: a beat at 120 bpm is half a second
        let s = scale(None);
        assert!(near(s.frame_of_tick(960.0), 500.0));
        assert_eq!(s.tick_to_x(960.0, 10.0), 260.0, "10 + 500 / 2");
        assert!(near(s.x_to_tick(260, 10.0), 960.0));
        // the warped length: 8 beats over the whole file
        let mut s = scale(None);
        s.stretch_beats = 8.0;
        assert!(near(s.frame_of_tick(960.0), 500.0));
        assert!(near(s.x_to_tick(s.tick_to_x(960.0, 0.0) as i32, 0.0), 960.0));
        // the beat axis wins
        let axis = warp_view::make_axis(&[WarpPoint { seconds: 0.0, beats: 0.0 }, WarpPoint { seconds: 4.0, beats: 8.0 }], 400.0, 100.0);
        let s = scale(Some(&axis));
        assert!(near(s.frame_of_tick(960.0), 50.0), "one beat is 50 frames here");
        assert_eq!(s.tick_to_x(960.0, 0.0), 25.0);
        assert!(near(s.x_to_tick(25, 0.0), 960.0));
        // a tick left of the view gives a negative x
        let mut s = scale(None);
        s.view_start = 600.0;
        assert_eq!(s.tick_to_x(960.0, 0.0), -50.0);
    }

    #[test]
    fn the_grid_is_the_rulers_step_in_ticks() {
        let axis = warp_view::make_axis(&[WarpPoint { seconds: 0.0, beats: 0.0 }, WarpPoint { seconds: 4.0, beats: 8.0 }], 400.0, 100.0);
        let s = scale(Some(&axis));
        // 50 px a beat: the bar (4 beats) is the ruler's step, its tick is one beat
        assert_eq!(s.grid_ticks(), 960);
        // no axis: the time ruler's step (0.1 s at 1000 px a second) in ticks
        let mut s = scale(None);
        s.fpp = 1.0;
        assert_eq!(s.grid_ticks(), 192);
        // empty audio: one beat
        let mut s = scale(None);
        s.frames = 0;
        assert_eq!(s.grid_ticks(), 960);
    }

    #[test]
    fn the_brace_box_and_chevrons() {
        let b = brace_box(10.7, 110.2, 5.0, 15.0);
        assert_eq!(b, (10.0, 6.0, 101.0, 9.0));
        let c = brace_chevrons(b);
        assert_eq!(c[0], [(11.5, 6.5), (16.0, 10.5), (11.5, 14.5)]);
        assert_eq!(c[1], [(109.5, 6.5), (105.0, 10.5), (109.5, 14.5)]);
        // a collapsed box has no negative size
        assert_eq!(brace_box(20.0, 10.0, 0.0, 4.0), (20.0, 1.0, 0.0, 3.0));
    }

    #[test]
    fn the_marker_triangles_are_right_and_left_of_their_places() {
        let (start, end) = brace_markers(10.7, Some(50.2), 15.0);
        assert_eq!(start, [(10.5, 16.5), (16.5, 20.5), (10.5, 24.5)]);
        assert_eq!(end, Some([(50.5, 16.5), (44.5, 20.5), (50.5, 24.5)]));
        // Loop on: no End marker
        assert_eq!(brace_markers(10.0, None, 0.0).1, None);
    }

    #[test]
    fn the_lines_are_the_played_span_and_the_markers() {
        let marks = Marks { r#loop: false, loop_start: 100, loop_end: 300, start: 150, end: 300 };
        let (a, b, lines) = brace_lines(&marks, |t| t as f32 * 0.5);
        assert_eq!((a, b), (50.0, 150.0));
        assert_eq!(lines, [50.0, 150.0, 75.0]);
    }

    #[test]
    fn the_brace_style_follows_loop_and_selection() {
        // Loop off, not selected: the grey outline, grey chevrons, marker-coloured markers, both drawn
        let s = brace_style(false, false);
        assert_eq!(
            s,
            BraceStyle {
                filled: false,
                fill: BraceTone::Marker,
                edges: false,
                chevrons: BraceTone::Off,
                markers: BraceTone::Marker,
                end_marker: true
            }
        );
        // Loop on: filled, teal chevrons and markers, no End marker
        let s = brace_style(true, false);
        assert!(s.filled && s.edges);
        assert_eq!((s.fill, s.chevrons, s.markers, s.end_marker), (BraceTone::Marker, BraceTone::On, BraceTone::On, false));
        // selected: the accent fill, still teal chevrons, markers follow Loop (off here)
        let s = brace_style(false, true);
        assert!(s.filled);
        assert_eq!((s.fill, s.chevrons, s.markers, s.end_marker), (BraceTone::Selected, BraceTone::On, BraceTone::Marker, true));
    }
}
