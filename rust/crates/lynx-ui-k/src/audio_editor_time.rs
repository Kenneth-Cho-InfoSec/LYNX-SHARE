//! The audio editor's view and time laws: the ruler step, the time texts, the snap caption and the snapping the
//! mouse uses.
//!
//! Port of the pure parts of `src/ui/AudioEditor.cpp` (`formatSeconds`, `timeRulerStep`, `barBeatTick`,
//! `formatTime`, `snapCaption`, `snapToRegions`, `markerAt`, `warpMarkerAtX`, `warpAttackAtX` and the FL-grid branch
//! of `snapToGrid`). The editor window, its painting and its document edits stay with the host; the grid itself is
//! [`crate::edison_view`].

use crate::edison_view;
use lynx_engine::audio_edit as ae;

/// The editor's time display choice.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum TimeFormat {
    Samples,
    #[default]
    Seconds,
    Bars,
    /// Samples while zoomed past one frame per pixel, seconds otherwise.
    Automatic,
}

/// `m:ss.mmm`, minutes then the seconds padded to six characters (`0:05.500`); a negative time keeps its sign.
pub fn format_seconds(s: f64) -> String {
    let negative = s < 0.0;
    let s = s.abs();
    let minutes = (s / 60.0) as i32;
    let rest = s - minutes as f64 * 60.0;
    format!("{}{}:{}", if negative { "-" } else { "" }, minutes, pad_left(&format!("{rest:.3}"), 6))
}

fn pad_left(s: &str, width: usize) -> String {
    if s.len() >= width {
        s.to_string()
    } else {
        format!("{}{}", "0".repeat(width - s.len()), s)
    }
}

/// The time text for `frames`: the sample count, seconds, FL's bar:beat:tick, or the automatic choice.
pub fn format_time(frames: i64, rate: f64, format: TimeFormat, fpp: f64, bpm: f64, per_bar: i32) -> String {
    match format {
        TimeFormat::Samples => frames.to_string(),
        TimeFormat::Bars => {
            let beats = frames as f64 / rate * bpm / 60.0;
            let per_bar = per_bar.max(1);
            let bar = (beats / per_bar as f64) as i32;
            let beat = beats as i32 - bar * per_bar;
            let tick = ((beats - beats.floor()) * 96.0) as i32;
            format!("{}:{}:{}", bar + 1, beat + 1, pad_left(&tick.to_string(), 2))
        }
        TimeFormat::Automatic if fpp < 1.0 => frames.to_string(),
        TimeFormat::Automatic | TimeFormat::Seconds => format_seconds(frames as f64 / rate),
    }
}

/// FL's bar:beat:tick (`003:01:000`): bars and beats of the song's tempo and meter, ticks at FL's 96 per quarter
/// note (held in 0…95).
pub fn bar_beat_tick(frames: i64, rate: f64, bpm: f64, per_bar: i32) -> String {
    let rate = rate.max(1.0);
    let beats = frames as f64 / rate * bpm / 60.0;
    let per_bar = per_bar.max(1);
    let bar = (beats / per_bar as f64) as i32;
    let beat = beats as i32 - bar * per_bar;
    let tick = (((beats - beats.floor()) * 96.0) as i32).clamp(0, 95);
    format!(
        "{}:{}:{}",
        pad_left(&(bar + 1).to_string(), 3),
        pad_left(&(beat + 1).to_string(), 2),
        pad_left(&tick.to_string(), 3)
    )
}

/// The time ruler's step in seconds: the first listed step that leaves about 90 px between labels. In the bar format
/// a beat doubles until it does.
pub fn time_ruler_step(rate: f64, fpp: f64, bars: bool, bpm: f64) -> f64 {
    let seconds_per_pixel = fpp / rate;
    let mut step = 0.001;
    for s in [
        0.0001, 0.0002, 0.0005, 0.001, 0.002, 0.005, 0.01, 0.02, 0.05, 0.1, 0.2, 0.5, 1.0, 2.0, 5.0,
        10.0, 15.0, 30.0, 60.0, 120.0, 300.0, 600.0,
    ] {
        if s / seconds_per_pixel >= 90.0 {
            step = s;
            break;
        }
    }
    if bars {
        step = 60.0 / bpm.max(1.0);
        while step / seconds_per_pixel < 90.0 {
            step *= 2.0;
        }
    }
    step
}

/// The snap modes' captions, in FL's order (0 grid, 1 regions, 2 samples, 3 zero crossing, 4 pitch period).
pub fn snap_caption(mode: i32) -> &'static str {
    const NAMES: [&str; 5] = [
        "Snap to grid",
        "Snap to regions",
        "Snap to samples",
        "Snap to zero-crossing",
        "Snap to pitch period",
    ];
    NAMES[mode.clamp(0, 4) as usize]
}

/// FL's region snapping: the nearest region edge within 12 pixels of `f`, other than the region being moved.
/// `markers` are (start, end); `frame_to_x` is the view's mapping.
pub fn snap_to_regions(f: i64, skip: i32, markers: &[(i64, i64)], frame_to_x: impl Fn(f64) -> f32) -> i64 {
    let mut best = f;
    let mut best_px = 12.0f32;
    let fx = frame_to_x(f as f64);
    for (i, &(start, end)) in markers.iter().enumerate() {
        if i as i32 == skip {
            continue;
        }
        for edge in [start, end] {
            let px = (frame_to_x(edge as f64) - fx).abs();
            if px <= best_px {
                best = edge;
                best_px = px;
            }
        }
    }
    best
}

/// The region whose start is within 5 pixels of `x`, or −1. Regions are only hit while their lane is shown; the
/// nearest (last) one wins.
pub fn marker_at(x: i32, starts: &[i64], view_regions: bool, frame_to_x: impl Fn(f64) -> f32) -> i32 {
    if !view_regions {
        return -1;
    }
    for i in (0..starts.len()).rev() {
        if (frame_to_x(starts[i] as f64) - x as f32).abs() < 5.0 {
            return i as i32;
        }
    }
    -1
}

/// `warpMarkerAtX`: the warp marker nearest `x` within 5 pixels (`xs`: each marker's x), or −1. A later marker wins
/// a tie.
pub fn warp_marker_at(xs: &[f64], x: f64) -> i32 {
    let mut best = -1;
    let mut best_dx = 5.0;
    for (k, &mx) in xs.iter().enumerate() {
        let dx = (mx - x).abs();
        if dx <= best_dx {
            best_dx = dx;
            best = k as i32;
        }
    }
    best
}

/// `warpAttackAtX`: the attack nearest `x` within 5 pixels (`xs`), or −1. No pseudo marker is offered where a warp
/// marker already sits.
pub fn warp_attack_at(marker_xs: &[f64], attack_xs: &[f64], x: f64) -> i32 {
    if warp_marker_at(marker_xs, x) >= 0 {
        return -1;
    }
    let mut best = -1;
    let mut best_dx = 5.0;
    for (k, &ax) in attack_xs.iter().enumerate() {
        let dx = (ax - x).abs();
        if dx <= best_dx {
            best_dx = dx;
            best = k as i32;
        }
    }
    best
}

/// The editor's snap mode (`snapMode`, FL's Snap menu tags 0…4). Picking a mode in C++ also turns snapping on;
/// that switch is the host's button state, so here the mode is stored clamped (`setSnapMode` uses `jlimit(0, 4)`).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum SnapMode {
    #[default]
    Grid,
    Regions,
    Samples,
    ZeroCrossing,
    PitchPeriod,
}

impl SnapMode {
    pub fn from_i32(mode: i32) -> Self {
        match mode.clamp(0, 4) {
            1 => Self::Regions,
            2 => Self::Samples,
            3 => Self::ZeroCrossing,
            4 => Self::PitchPeriod,
            _ => Self::Grid,
        }
    }

    pub fn as_i32(self) -> i32 {
        match self {
            Self::Grid => 0,
            Self::Regions => 1,
            Self::Samples => 2,
            Self::ZeroCrossing => 3,
            Self::PitchPeriod => 4,
        }
    }

    pub fn caption(self) -> &'static str {
        snap_caption(self.as_i32())
    }
}

/// `FlGrid`, the FL time grid at the current zoom: its unit in frames, the base steps it came from and the
/// picked step. `offset_units` is FL's grid offset; the C++ editor never sets it, so it stays 0.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct FlGrid {
    pub frames_per_unit: f64,
    pub offset_units: f64,
    pub base: edison_view::GridBase,
    pub grid: edison_view::Grid,
}

/// `flGrid()`: empty audio or no positive frames-per-pixel gives the zero grid. Otherwise the unit is half a
/// second, or one beat of a tempo-synced sample (then the base steps are FL's host's: 4 steps per beat).
/// `beats_per_bar` is the song's (its quarter notes per bar, at least 1).
pub fn fl_grid(audio_empty: bool, fpp: f64, props: &ae::SampleProps, sample_rate: f64, beats_per_bar: i32) -> FlGrid {
    if audio_empty || !(fpp > 0.0) {
        return FlGrid::default();
    }
    let beats = edison_view::beat_mode(props);
    let frames_per_unit = edison_view::frames_per_unit(beats, sample_rate, props.tempo);
    let base = if beats {
        edison_view::beats_base(beats_per_bar.max(1) * 4, 4) // (FL's host: 4 steps per beat)
    } else {
        edison_view::seconds_base()
    };
    let grid = edison_view::grid(&base, frames_per_unit / fpp, 12.0);
    FlGrid { frames_per_unit, offset_units: 0.0, base, grid }
}

/// `snapFrame`: with snapping off the frame stands. Grid is the FL branch of `snapToGrid` (the beat-time
/// warp-axis branch needs the editor's axis, host state); regions skip `skip_marker`; samples are whole
/// already; pitch period snaps to multiples of the sample pitch's period, held inside the audio; anything
/// else is the nearest zero crossing within `max(8, 6·fpp)` frames.
#[allow(clippy::too_many_arguments)]
pub fn snap_frame(
    f: i64,
    mode: SnapMode,
    snap_on: bool,
    skip_marker: i32,
    markers: &[(i64, i64)],
    frame_to_x: impl Fn(f64) -> f32,
    audio: &ae::Audio,
    props: &ae::SampleProps,
    grid: &FlGrid,
    fpp: f64,
) -> i64 {
    if !snap_on {
        return f;
    }
    match mode {
        SnapMode::Grid => snap_fl_grid(f, audio.frames(), grid.frames_per_unit, grid.grid.step, grid.offset_units),
        SnapMode::Regions => snap_to_regions(f, skip_marker, markers, frame_to_x),
        SnapMode::Samples => f,
        SnapMode::PitchPeriod => {
            let period = edison_view::pitch_period_frames(audio.sample_rate, props.middle_note, props.fine_tune);
            edison_view::snap_to_period(f, period).clamp(0, audio.frames())
        }
        SnapMode::ZeroCrossing => {
            ae::nearest_zero_crossing(audio, f, (fpp * 6.0).max(8.0) as i64)
        }
    }
}

/// The FL time-grid branch of `snapToGrid`: the frame snapped to `step` units (offset in units), held inside the
/// document.
pub fn snap_fl_grid(f: i64, frames: i64, frames_per_unit: f64, step: f64, offset_units: f64) -> i64 {
    if frames <= 0 || !(frames_per_unit > 0.0) || !(step > 0.0) {
        return f;
    }
    let unit = edison_view::snap_to_step(f as f64 / frames_per_unit, step, offset_units);
    ((unit * frames_per_unit).round() as i64).clamp(0, frames)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn seconds_text_pads_and_keeps_the_sign() {
        assert_eq!(format_seconds(0.0), "0:00.000");
        assert_eq!(format_seconds(5.5), "0:05.500");
        assert_eq!(format_seconds(65.25), "1:05.250");
        assert_eq!(format_seconds(-65.25), "-1:05.250");
        assert_eq!(format_seconds(600.0), "10:00.000");
    }

    #[test]
    fn time_texts_for_each_format() {
        // 1 beat at 120 bpm, 4 beats a bar: half a second
        let frames = 500;
        let (rate, bpm, per_bar) = (1000.0, 120.0, 4);
        assert_eq!(format_time(frames, rate, TimeFormat::Samples, 2.0, bpm, per_bar), "500");
        assert_eq!(format_time(frames, rate, TimeFormat::Seconds, 2.0, bpm, per_bar), "0:00.500");
        assert_eq!(format_time(frames, rate, TimeFormat::Bars, 2.0, bpm, per_bar), "1:2:00");
        assert_eq!(format_time(frames, rate, TimeFormat::Automatic, 0.5, bpm, per_bar), "500");
        assert_eq!(format_time(frames, rate, TimeFormat::Automatic, 2.0, bpm, per_bar), "0:00.500");
        // FL's full bar text: 3 digits of bar, 2 of beat, 3 of tick (96 a quarter note)
        assert_eq!(bar_beat_tick(frames, rate, bpm, per_bar), "001:02:000");
        assert_eq!(bar_beat_tick(0, rate, bpm, per_bar), "001:01:000");
        // a tick is a 96th of a beat, clamped
        assert_eq!(bar_beat_tick(125, 1000.0, 120.0, 4), "001:01:024");
    }

    #[test]
    fn the_ruler_step_leaves_about_ninety_pixels() {
        assert_eq!(time_ruler_step(1000.0, 1.0, false, 120.0), 0.1);
        assert_eq!(time_ruler_step(1000.0, 10.0, false, 120.0), 1.0);
        // the bar format starts at a beat and doubles
        assert_eq!(time_ruler_step(1000.0, 10.0, true, 120.0), 1.0);
        assert_eq!(time_ruler_step(1000.0, 100.0, true, 120.0), 16.0);
    }

    #[test]
    fn snap_modes_and_region_snapping() {
        assert_eq!(snap_caption(-3), "Snap to grid");
        assert_eq!(snap_caption(4), "Snap to pitch period");
        assert_eq!(snap_caption(9), "Snap to pitch period");
        let id = |v: f64| v as f32;
        let markers = [(100, 200), (300, 400)];
        assert_eq!(snap_to_regions(105, -1, &markers, id), 100);
        assert_eq!(snap_to_regions(195, -1, &markers, id), 200);
        assert_eq!(snap_to_regions(250, -1, &markers, id), 250, "no edge within 12 px");
        assert_eq!(snap_to_regions(305, 0, &markers, id), 300, "the moved region is skipped");
        // equal distances: the later edge (end) wins
        assert_eq!(snap_to_regions(106, -1, &[(100, 112)], id), 112);
        // markers are hit only while their lane is shown; the last one wins
        assert_eq!(marker_at(102, &[100, 200], true, id), 0);
        assert_eq!(marker_at(150, &[100, 200], true, id), -1);
        assert_eq!(marker_at(102, &[100, 200], false, id), -1);
        assert_eq!(marker_at(100, &[100, 101], true, id), 1);
    }

    #[test]
    fn the_fl_grid_snaps_and_stays_inside() {
        assert_eq!(snap_fl_grid(37, 1000, 10.0, 1.0, 0.0), 40);
        assert_eq!(snap_fl_grid(37, 1000, 10.0, 0.25, 0.0), 38);
        assert_eq!(snap_fl_grid(99, 95, 10.0, 1.0, 0.0), 95, "clamped to the document");
        assert_eq!(snap_fl_grid(37, 1000, 0.0, 1.0, 0.0), 37, "no grid: unchanged");
        assert_eq!(snap_fl_grid(37, 1000, 10.0, 0.0, 0.0), 37);
    }

    #[test]
    fn the_warp_lane_hits_the_nearest_flag_or_attack() {
        // 5 px is a hit, a later marker wins a tie
        assert_eq!(warp_marker_at(&[100.0], 95.0), 0);
        assert_eq!(warp_marker_at(&[100.0], 94.0), -1);
        assert_eq!(warp_marker_at(&[100.0, 110.0], 105.0), 1);
        assert_eq!(warp_marker_at(&[100.0, 110.0], 103.0), 0);
        // the attack under x, but not where a marker sits
        let markers = [100.0, 108.0];
        let attacks = [130.0, 140.0];
        assert_eq!(warp_attack_at(&markers, &attacks, 131.0), 0);
        assert_eq!(warp_attack_at(&markers, &attacks, 104.0), -1, "a marker is there");
        assert_eq!(warp_attack_at(&markers, &attacks, 120.0), -1, "no attack within 5 px");
        assert_eq!(warp_attack_at(&[200.0], &attacks, 135.0), 1, "the nearest attack");
    }

    fn audio(frames: usize, rate: f64) -> ae::Audio {
        ae::Audio { channels: vec![vec![0.0; frames]], sample_rate: rate }
    }

    #[test]
    fn fl_grid_seconds_beats_and_empty() {
        // seconds mode: half-second units, the small step at this zoom (500 px per unit here)
        let props = ae::SampleProps::default();
        let g = fl_grid(false, 1.0, &props, 1000.0, 4);
        assert_eq!(g.frames_per_unit, 500.0);
        assert_eq!(g.offset_units, 0.0);
        assert_eq!((g.base.small, g.base.medium, g.base.large), (0.2, 2.0, 0.0));
        assert_eq!(g.grid.step, 0.2);
        assert_eq!((g.grid.medium_every, g.grid.large_every), (10, 0));
        // beats mode (tempo-synced at 120 BPM, 4 beats a bar): 4 steps a beat, 16 a bar
        let mut props = ae::SampleProps::default();
        props.tempo_sync = true;
        props.tempo = 120.0;
        let g = fl_grid(false, 10.0, &props, 1000.0, 4);
        assert_eq!(g.frames_per_unit, 500.0);
        assert_eq!((g.base.small, g.base.medium, g.base.large), (0.25, 1.0, 4.0));
        assert_eq!((g.grid.step, g.grid.medium_every, g.grid.large_every), (0.25, 4, 16));
        // a bar count below 1 is one beat a bar
        assert_eq!(fl_grid(false, 10.0, &props, 1000.0, 0).base.large, 1.0);
        // empty audio, or no zoom, gives the zero grid (snap then leaves the frame)
        for g in [fl_grid(true, 1.0, &props, 1000.0, 4), fl_grid(false, 0.0, &props, 1000.0, 4)] {
            assert_eq!(g.frames_per_unit, 0.0);
            assert_eq!(g.grid.step, 0.0);
        }
    }

    #[test]
    fn snap_frame_dispatches_each_mode() {
        let id = |v: f64| v as f32;
        let props = ae::SampleProps::default();
        let sound = audio(2000, 1000.0);
        let g = fl_grid(false, 1.0, &props, 1000.0, 4);
        let markers = [(100, 200), (300, 400)];
        let snap = |f, mode, on, skip, a: &ae::Audio, p: &ae::SampleProps, grid: &FlGrid, fpp| {
            snap_frame(f, mode, on, skip, &markers, id, a, p, grid, fpp)
        };
        // snapping off: every mode leaves the frame
        for mode in [SnapMode::Grid, SnapMode::Regions, SnapMode::Samples, SnapMode::ZeroCrossing, SnapMode::PitchPeriod] {
            assert_eq!(snap(140, mode, false, -1, &sound, &props, &g, 1.0), 140);
        }
        // grid: 0.2 units of 500 frames = a 100-frame step
        assert_eq!(snap(140, SnapMode::Grid, true, -1, &sound, &props, &g, 1.0), 100);
        assert_eq!(snap(160, SnapMode::Grid, true, -1, &sound, &props, &g, 1.0), 200);
        assert_eq!(snap(9999, SnapMode::Grid, true, -1, &sound, &props, &g, 1.0), 2000, "held inside");
        // regions: within 12 px, the moved region skipped
        assert_eq!(snap(105, SnapMode::Regions, true, -1, &sound, &props, &g, 1.0), 100);
        assert_eq!(snap(305, SnapMode::Regions, true, 0, &sound, &props, &g, 1.0), 300);
        assert_eq!(snap(250, SnapMode::Regions, true, -1, &sound, &props, &g, 1.0), 250);
        // samples: positions are whole samples already
        assert_eq!(snap(137, SnapMode::Samples, true, -1, &sound, &props, &g, 1.0), 137);
        // mode numbers clamp as setSnapMode does, and round-trip
        assert_eq!(SnapMode::from_i32(-2), SnapMode::Grid);
        assert_eq!(SnapMode::from_i32(9), SnapMode::PitchPeriod);
        assert_eq!(SnapMode::from_i32(3).caption(), "Snap to zero-crossing");
        assert_eq!(SnapMode::PitchPeriod.as_i32(), 4);
    }

    #[test]
    fn snap_frame_pitch_period_and_zero_crossing() {
        // Natives190kj pitch-period numbers: note 57 at 44100 Hz, period 100.227 frames
        let id = |v: f64| v as f32;
        let mut props = ae::SampleProps::default();
        props.middle_note = 57;
        let sound = audio(2000, 44100.0);
        let g = fl_grid(false, 1.0, &props, 44100.0, 4);
        let at = |f| snap_frame(f, SnapMode::PitchPeriod, true, -1, &[], id, &sound, &props, &g, 1.0);
        assert_eq!(at(1000), 1002);
        assert_eq!(at(40), 0);
        assert_eq!(at(60), 100);
        assert_eq!(at(999_999), 2000, "held inside the audio");
        // zero crossing: sign changes at frames 3 and 6 of this signal
        let mut tone = ae::Audio { channels: vec![vec![1.0, 1.0, 1.0, -1.0, -1.0, -1.0, 1.0, 1.0]], sample_rate: 1000.0 };
        tone.channels[0].resize(40, 1.0);
        let g = fl_grid(false, 1.0, &props, 1000.0, 4);
        let at = |f, fpp| snap_frame(f, SnapMode::ZeroCrossing, true, -1, &[], id, &tone, &props, &g, fpp);
        assert_eq!(at(4, 1.0), 3);
        assert_eq!(at(5, 1.0), 6);
        // the radius is at least 8 frames but no more than reached: a crossing 20 away is out of reach at fpp 1
        assert_eq!(at(23, 1.0), 23);
        assert_eq!(at(23, 5.0), 6, "radius 6*fpp reaches the frame-6 crossing");
    }
}
