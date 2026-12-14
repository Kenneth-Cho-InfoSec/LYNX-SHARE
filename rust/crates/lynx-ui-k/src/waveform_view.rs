//! Detailed waveforms: the waveform cache's state, the display geometry (view, region, handles, locator), and the
//! per-pixel column envelopes the drawing reads.
//!
//! Port of the non-drawing logic of `src/ui/WaveformView.h` / `.cpp`. JUCE painting (paths, images, colours) is host
//! glue; the analysis it draws ([`crate::wave_analysis`]) and the numbers below are here. `SampleData` is
//! `lynx_engine::time_stretch::SampleData`.

use std::collections::{HashMap, HashSet};

use crate::wave_analysis::{self, Point, Summary};
use lynx_engine::time_stretch::SampleData;

/// Frames per pixel below which the clean style draws the samples themselves.
pub const SAMPLE_DETAIL_FRAMES: f64 = 16.0;
/// Pixels of the fading trail behind the locator (FL's).
pub const LOCATOR_TRAIL: i32 = 20;
/// The smallest part of the file a view shows.
pub const MIN_VIEW: f64 = 1.0 / 512.0;

// --- the cache's state ---

/// What a view gets for a path.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Lookup {
    /// The analysis is ready (its entry).
    Ready(usize),
    /// Still being analysed (or nothing to analyse).
    Pending,
    /// Could not be read.
    Failed,
}

/// The waveform cache's bookkeeping, without its threads: one entry per path.
#[derive(Clone, Debug, Default)]
pub struct WaveformCacheState {
    ready: HashMap<String, usize>,
    /// true = pending, false = failed.
    state: HashMap<String, bool>,
    /// Forgotten while pending: that analysis is dropped when it ends.
    stale: HashSet<String>,
}

impl WaveformCacheState {
    /// The waveform of `path`, or [`Lookup::Pending`] while it is being analysed (the first call starts it).
    pub fn find(&mut self, path: &str) -> Lookup {
        if path.is_empty() {
            return Lookup::Pending;
        }
        if let Some(entry) = self.ready.get(path) {
            return Lookup::Ready(*entry);
        }
        match self.state.get(path) {
            Some(_) => Lookup::Pending,
            None => {
                self.state.insert(path.to_string(), true);
                Lookup::Pending
            }
        }
    }

    /// The analysis of `path` ended (none: it could not be read).
    pub fn finished(&mut self, path: &str, summary: Option<usize>) {
        if self.stale.remove(path) {
            // (made from the file as it was before a reload)
            self.state.remove(path);
        } else if let Some(summary) = summary {
            self.ready.insert(path.to_string(), summary);
            self.state.remove(path);
        } else {
            self.state.insert(path.to_string(), false);
        }
    }

    /// The file changed on disk (Channel settings › Reload): the waveform held for `path` goes, and one still being
    /// analysed is dropped when it ends; the next find() analyses the file again.
    pub fn forget(&mut self, path: &str) {
        self.ready.remove(path);
        match self.state.get(path) {
            Some(true) => {
                self.stale.insert(path.to_string());
            }
            _ => {
                self.state.remove(path);
            }
        }
    }

    pub fn is_pending(&self, path: &str) -> bool {
        self.state.get(path) == Some(&true)
    }

    pub fn has_failed(&self, path: &str) -> bool {
        self.state.get(path) == Some(&false)
    }
}

// --- geometry ---

/// A waveform display's state: the region, the view, the loop and the marks.
#[derive(Clone, Debug, PartialEq)]
pub struct DisplayState {
    pub region_start: f32,
    pub region_end: f32,
    pub reversed: bool,
    pub start_offset: f32,
    pub locator: f32,
    pub loop_start: f32,
    pub loop_end: f32,
    pub view_start: f64,
    pub view_end: f64,
    pub zoom_enabled: bool,
    pub handles_editable: bool,
}

impl Default for DisplayState {
    fn default() -> Self {
        Self {
            region_start: 0.0,
            region_end: 1.0,
            reversed: false,
            start_offset: 0.0,
            locator: -1.0,
            loop_start: -1.0,
            loop_end: -1.0,
            view_start: 0.0,
            view_end: 1.0,
            zoom_enabled: false,
            handles_editable: false,
        }
    }
}

/// A draggable handle of the display.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Handle {
    None,
    Start,
    LoopStart,
    LoopEnd,
}

impl DisplayState {
    pub fn new() -> Self {
        Self::default()
    }

    /// The x of a display-order fraction of the file, through the view.
    pub fn display_x(&self, fraction: f64, inner_x: f32, inner_width: f32) -> f32 {
        inner_x + inner_width * ((fraction - self.view_start) / (self.view_end - self.view_start).max(1.0e-9)) as f32
    }

    /// The x of a play-order fraction of the region.
    pub fn region_x(&self, fraction: f32, inner_x: f32, inner_width: f32) -> f32 {
        let a = if self.reversed { 1.0 - self.region_end } else { self.region_start } as f64;
        let b = if self.reversed { 1.0 - self.region_start } else { self.region_end } as f64;
        let x0 = self.display_x(a.clamp(0.0, 1.0), inner_x, inner_width);
        let x1 = self.display_x(b.clamp(0.0, 1.0), inner_x, inner_width);
        x0 + (x1 - x0) * fraction.clamp(0.0, 1.0)
    }

    /// The file fraction under x (through the view and the play order).
    pub fn file_fraction_at(&self, x: f32, inner_x: f32, inner_width: f32) -> f64 {
        let shown = self.view_start + ((x - inner_x) / inner_width.max(1.0)) as f64 * (self.view_end - self.view_start);
        (if self.reversed { 1.0 - shown } else { shown }).clamp(0.0, 1.0)
    }

    /// The handle at a point (the loop's lines first; the nearer one when both are in reach).
    pub fn handle_at(&self, p: (f32, f32), inner_x: f32, inner_width: f32, height: f32, has_file: bool) -> Handle {
        if !self.handles_editable || !has_file {
            return Handle::None;
        }
        const REACH: f32 = 4.0;
        if self.loop_start >= 0.0 && self.loop_end >= self.loop_start {
            let xa = self.display_x(if self.reversed { 1.0 - self.loop_end as f64 } else { self.loop_start as f64 }, inner_x, inner_width);
            let xb = self.display_x(if self.reversed { 1.0 - self.loop_start as f64 } else { self.loop_end as f64 }, inner_x, inner_width);
            let da = (p.0 - xa).abs();
            let db = (p.0 - xb).abs();
            if da.min(db) <= REACH {
                // (start = end: the lower half takes the start)
                let on_a = da < db || (da == db && p.1 > height * 0.5);
                return if on_a != self.reversed { Handle::LoopStart } else { Handle::LoopEnd };
            }
        }
        if (p.0 - self.region_x(self.start_offset, inner_x, inner_width)).abs() <= REACH {
            return Handle::Start;
        }
        Handle::None
    }

    /// Where a handle is drawn (−1: none).
    pub fn handle_x_for_snapshot(&self, h: Handle, inner_x: f32, inner_width: f32) -> f32 {
        if h == Handle::Start {
            return self.region_x(self.start_offset, inner_x, inner_width);
        }
        if self.loop_start < 0.0 || self.loop_end < self.loop_start {
            return -1.0;
        }
        let at_start = (h == Handle::LoopStart) != self.reversed;
        let f = if self.reversed {
            1.0 - if at_start { self.loop_end } else { self.loop_start } as f64
        } else if at_start {
            self.loop_start as f64
        } else {
            self.loop_end as f64
        };
        self.display_x(f, inner_x, inner_width)
    }

    /// Sets the shown part of the file (display-order fractions): at least 1/512 shown, inside the file.
    pub fn set_view(&mut self, start: f64, end: f64) {
        let width = (end - start).clamp(MIN_VIEW, 1.0);
        let start = start.clamp(0.0, 1.0 - width);
        if start == self.view_start && start + width == self.view_end {
            return;
        }
        self.view_start = start;
        self.view_end = start + width;
    }

    /// A mouse wheel over the display: `delta_y` as JUCE gives it, the fraction under `x` staying where it is.
    pub fn wheel_zoom(&mut self, delta_y: f32, x: f32, inner_x: f32, inner_width: f32) {
        if !self.zoom_enabled || delta_y == 0.0 {
            return;
        }
        let at = ((x - inner_x) / inner_width.max(1.0)) as f64;
        let anchor = self.view_start + at * (self.view_end - self.view_start);
        let factor = 0.8f64.powf(delta_y as f64 * 4.0); // (wheel up = closer)
        let width = ((self.view_end - self.view_start) * factor).clamp(MIN_VIEW, 1.0);
        self.set_view(anchor - at * width, anchor - at * width + width);
    }

    /// A touchpad pinch (`scale` = JUCE's magnify scale, 1 = no change), limited to ×2 per event.
    pub fn pinch_zoom(&mut self, scale: f64, x: f32, inner_x: f32, inner_width: f32) {
        if !self.zoom_enabled {
            return;
        }
        let factor = if !(scale > 0.0) || !scale.is_finite() { 1.0 } else { scale.clamp(0.5, 2.0) };
        let at = ((x - inner_x) / inner_width.max(1.0)) as f64;
        let anchor = self.view_start + at * (self.view_end - self.view_start);
        let width = ((self.view_end - self.view_start) / factor).clamp(MIN_VIEW, 1.0);
        self.set_view(anchor - at * width, anchor - at * width + width);
    }

    /// The value a handle drag gives (`shift`: move the loop's ends together).
    pub fn handle_drag(&self, h: Handle, x: f32, shift: bool, inner_x: f32, inner_width: f32) -> Option<(Handle, f64, bool)> {
        match h {
            Handle::None => None,
            Handle::Start => {
                let x0 = self.region_x(0.0, inner_x, inner_width);
                let x1 = self.region_x(1.0, inner_x, inner_width);
                let span = if (x1 - x0).abs() < 1.0 { 1.0 } else { x1 - x0 };
                Some((h, (((x - x0) / span) as f64).clamp(0.0, 1.0), shift))
            }
            _ => Some((h, self.file_fraction_at(x, inner_x, inner_width), shift)),
        }
    }

    /// The repaint area of the locator at a fraction (empty when it is not shown).
    pub fn locator_area(&self, fraction: f32, inner_x: f32, inner_width: f32, height: i32) -> Option<(i32, i32, i32, i32)> {
        if fraction < 0.0 {
            return None;
        }
        let x = self.region_x(fraction, inner_x, inner_width) as i32;
        Some((x - LOCATOR_TRAIL - 1, 0, LOCATOR_TRAIL + 4, height))
    }

    /// Sets the locator (clamped to −1 … 1). Returns whether it moved.
    pub fn set_locator(&mut self, fraction: f32) -> bool {
        let fraction = if fraction < 0.0 { -1.0 } else { fraction.min(1.0) };
        if fraction == self.locator {
            return false;
        }
        self.locator = fraction;
        true
    }
}

// --- the drawing numbers ---

/// The display gain that makes the file's peak fill the height (at most +24 dB, so silence stays silent).
pub fn normalising_gain(peak: f32) -> f32 {
    if peak > 0.0 { (1.0 / peak).min(15.85) } else { 1.0 }
}

/// One pixel column of the clean waveform.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Column {
    pub valid: bool,
    /// The peak envelope, after the light smoothing.
    pub peak: f32,
}

/// The clean style's columns for one lane: per physical pixel the peak envelope of `summary`, lightly smoothed (a
/// 1-2-1 blend that never goes below the true peak). `visible_x` / `visible_width` are the part of the body drawn,
/// `body_x` where the body starts, `scale` the physical pixel scale, `lane` the lane (−1 merged) and `lanes` how many.
pub fn clean_columns(
    summary: &Summary,
    start_frame: f64,
    frames_per_pixel: f64,
    scale: f32,
    body_x: f32,
    visible_x: f32,
    visible_width: f32,
    lane: i32,
    gain: f32,
    envelope: Option<&dyn Fn(f32) -> f32>,
) -> Vec<Column> {
    let columns = (visible_width * scale).ceil() as i32 + 1;
    let frames_per_column = frames_per_pixel / scale as f64;
    let first_frame = start_frame + (visible_x - body_x) as f64 * frames_per_pixel;
    let mut peak = vec![0.0f32; columns.max(0) as usize];
    let mut valid = vec![false; columns.max(0) as usize];

    for x in 0..columns.max(0) {
        let mut from = first_frame + x as f64 * frames_per_column;
        let mut to = from + frames_per_column;
        if to < from {
            std::mem::swap(&mut from, &mut to);
        }
        // zoomed in closer than the summary's finest columns: look at least one column wide, centred
        let min_width = summary.bucket as f64 * 1.5;
        if to - from < min_width {
            let centre = (from + to) * 0.5;
            let end = summary.frames as f64;
            let inside = centre >= 0.0 && centre < end;
            from = (centre - min_width * 0.5).max(0.0);
            to = (centre + min_width * 0.5).min(end);
            if !inside {
                from = -1.0;
                to = -1.0;
            }
        }
        let p = if from < 0.0 { Point::default() } else { summary.query(from, to, lane) };
        let x = x as usize;
        valid[x] = p.valid;
        peak[x] = if p.valid { (p.hi.abs().max(p.lo.abs()) * gain).min(1.0) } else { 0.0 };
        if let Some(env) = envelope {
            if p.valid {
                peak[x] *= env(visible_x + x as f32 / scale).clamp(0.0, 1.0);
            }
        }
    }
    let mut out = vec![Column::default(); columns.max(0) as usize];
    for x in 0..columns.max(0) as usize {
        let l = peak[x.saturating_sub(1)];
        let c = peak[x];
        let r = peak[(x + 1).min(peak.len().saturating_sub(1))];
        out[x] = Column { valid: valid[x], peak: c.max((l + 2.0 * c + r) * 0.25) };
    }
    out
}

/// One pixel column of the sample-level waveform.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct SampleColumn {
    pub valid: bool,
    pub hi: f32,
    pub lo: f32,
}

/// The samples themselves, zoomed far in: per lane and physical pixel column the highest and lowest value the
/// signal takes over the column (its frames, and the line between frames at the column's edges).
#[allow(clippy::too_many_arguments)]
pub fn sample_columns(
    data: &SampleData,
    start_frame: f64,
    frames_per_pixel: f64,
    scale: f32,
    body_x: f32,
    visible_x: f32,
    visible_width: f32,
    stereo: bool,
    lane: i32,
    gain: f32,
    envelope: Option<&dyn Fn(f32) -> f32>,
) -> Vec<SampleColumn> {
    let columns = (visible_width * scale).ceil() as i32 + 1;
    let frames_per_column = frames_per_pixel / scale as f64;
    let first_frame = start_frame + (visible_x - body_x) as f64 * frames_per_pixel;
    let stereo_data = stereo && data.is_stereo();
    let frames = data.frames();
    let left = data.left_data();
    let right = data.right_data();
    let mut out = vec![SampleColumn::default(); columns.max(0) as usize];
    if frames < 1 {
        return out;
    }
    let at = |f: i64| -> f32 {
        let f = f.clamp(0, frames - 1);
        if stereo_data {
            if lane == 0 { left[f as usize] } else { right[f as usize] }
        } else {
            (left[f as usize] + right.get(f as usize).copied().unwrap_or(left[f as usize])) * 0.5
        }
    };
    let at_fraction = |f: f64| -> f32 {
        let i = f.floor() as i64;
        let t = (f - i as f64) as f32;
        at(i) + (at(i + 1) - at(i)) * t
    };
    for x in 0..columns.max(0) {
        let mut from = first_frame + x as f64 * frames_per_column;
        let mut to = from + frames_per_column;
        if to < from {
            std::mem::swap(&mut from, &mut to);
        }
        if to < 0.0 || from > (frames - 1) as f64 || frames < 2 {
            continue;
        }
        from = from.max(0.0);
        to = to.min((frames - 1) as f64);
        let mut top = at_fraction(from).max(at_fraction(to));
        let mut bottom = at_fraction(from).min(at_fraction(to));
        let mut f = from.ceil() as i64;
        while (f as f64) <= to {
            top = top.max(at(f));
            bottom = bottom.min(at(f));
            f += 1;
        }
        let mut g = gain;
        if let Some(env) = envelope {
            g *= env(visible_x + x as f32 / scale).clamp(0.0, 1.0);
        }
        out[x as usize] = SampleColumn { valid: true, hi: (top * g).clamp(-1.0, 1.0), lo: (bottom * g).clamp(-1.0, 1.0) };
    }
    out
}

/// The bin of a spectrogram row `y` (0 at the top) of `height` rows for `bins` bins: frequency up, the bottom row 0 Hz.
pub fn spectrum_bin(y: i32, height: i32, bins: i32) -> i32 {
    if height <= 0 || bins <= 0 {
        return 0;
    }
    (((height - 1 - y) as f64 / height as f64 * bins as f64) as i32).clamp(0, bins - 1)
}

/// What a spectrogram image shows: the file, view, size and order it was made for.
pub fn spectrum_key(path: &str, frames: i64, view_start: f64, view_end: f64, width: i32, height: i32, reversed: bool) -> String {
    format!(
        "{path}|{frames}|{view_start:.6}|{view_end:.6}|{width}x{height}{}",
        if reversed { "|r" } else { "" }
    )
}

/// The frame range a spectrogram of the view analyses.
pub fn spectrum_range(frames: i64, view_start: f64, view_end: f64, reversed: bool) -> (f64, f64) {
    let frames = frames as f64;
    if reversed {
        (frames * (1.0 - view_end), frames * (1.0 - view_start))
    } else {
        (frames * view_start, frames * view_end)
    }
}

/// The final style's colour for a drawn point (spectral colours, or the one classic colour).
pub fn point_colour(p: &Point, spectral: bool, classic: (f32, f32, f32)) -> (f32, f32, f32) {
    if spectral {
        let c = wave_analysis::spectral_colour_of(p);
        (c.r, c.g, c.b)
    } else {
        classic
    }
}

// --- the waveform paths and pixels the painting fills ---

/// One point of a waveform outline.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct PathPoint {
    pub x: f32,
    pub y: f32,
}

/// One closed part of a waveform path: the top edge left to right, then the bottom edge back.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct PathRun {
    pub points: Vec<PathPoint>,
}

/// The clean style's closed outline runs, one per lane and per stretch of valid columns. `body` is where the whole
/// waveform goes, `visible` the part drawn, both as (x, y, width, height); `lanes` is 2 for a stereo view of a stereo
/// file, else 1. With a silence line the centre snaps to a pixel row and silence draws as that row; without one,
/// silence keeps a half-pixel hairline.
#[allow(clippy::too_many_arguments)]
pub fn clean_runs(
    summary: &Summary,
    start_frame: f64,
    frames_per_pixel: f64,
    scale: f32,
    body: (f32, f32, f32, f32),
    visible: (f32, f32, f32, f32),
    lanes: i32,
    gain: f32,
    envelope: Option<&dyn Fn(f32) -> f32>,
    silence_line: bool,
) -> Vec<PathRun> {
    let (body_x, body_y, _body_w, body_h) = body;
    let (visible_x, _visible_y, visible_w, _visible_h) = visible;
    let lanes = lanes.max(1);
    let lane_h = body_h / lanes as f32;
    let mut out = Vec::new();
    for lane in 0..lanes {
        let cols = clean_columns(
            summary,
            start_frame,
            frames_per_pixel,
            scale,
            body_x,
            visible_x,
            visible_w,
            if lanes == 2 { lane } else { -1 },
            gain,
            envelope,
        );
        let mut centre = body_y + lane_h * (lane as f32 + 0.5);
        let half = lane_h * 0.5 - 1.0;
        let mut min_half = 0.5f32; // silence still shows as a hairline
        if silence_line {
            centre = (centre * scale).floor() / scale + 0.5 / scale;
            min_half = 0.0;
        }
        let px = |i: usize| visible_x + i as f32 / scale;
        let top = |c: &Column| centre - (c.peak * half).max(min_half);
        let bottom = |c: &Column| centre + (c.peak * half).max(min_half);
        let mut x = 0usize;
        while x < cols.len() {
            while x < cols.len() && !cols[x].valid {
                x += 1;
            }
            if x >= cols.len() {
                break;
            }
            let run_start = x;
            while x < cols.len() && cols[x].valid {
                x += 1;
            }
            let run_end = x; // exclusive
            let mut points = vec![PathPoint { x: px(run_start), y: top(&cols[run_start]) }];
            for i in run_start + 1..run_end {
                points.push(PathPoint { x: px(i), y: top(&cols[i]) });
            }
            points.push(PathPoint { x: px(run_end), y: top(&cols[run_end - 1]) });
            points.push(PathPoint { x: px(run_end), y: bottom(&cols[run_end - 1]) });
            for i in (run_start..run_end).rev() {
                points.push(PathPoint { x: px(i), y: bottom(&cols[i]) });
            }
            out.push(PathRun { points });
        }
    }
    out
}

/// The sample style's closed outline runs (the frames themselves, zoomed far in), one per lane and valid stretch.
#[allow(clippy::too_many_arguments)]
pub fn sample_runs(
    data: &SampleData,
    start_frame: f64,
    frames_per_pixel: f64,
    scale: f32,
    body: (f32, f32, f32, f32),
    visible: (f32, f32, f32, f32),
    stereo: bool,
    gain: f32,
    envelope: Option<&dyn Fn(f32) -> f32>,
    silence_line: bool,
) -> Vec<PathRun> {
    let (body_x, body_y, _body_w, body_h) = body;
    let (visible_x, _visible_y, visible_w, _visible_h) = visible;
    let lanes = if stereo && data.is_stereo() { 2 } else { 1 };
    let lane_h = body_h / lanes as f32;
    let thick = 1.0 / scale; // at least one physical pixel
    let mut out = Vec::new();
    for lane in 0..lanes {
        let cols = sample_columns(
            data,
            start_frame,
            frames_per_pixel,
            scale,
            body_x,
            visible_x,
            visible_w,
            stereo,
            lane,
            gain,
            envelope,
        );
        let mut centre = body_y + lane_h * (lane as f32 + 0.5);
        if silence_line {
            centre = (centre * scale).floor() / scale + 0.5 / scale;
        }
        let half = lane_h * 0.5 - 1.0;
        let px = |i: usize| visible_x + i as f32 / scale;
        let y_top = |c: &SampleColumn| centre - c.hi * half - thick * 0.5;
        let y_bottom = |c: &SampleColumn| (centre - c.lo * half + thick * 0.5).max(y_top(c) + thick);
        let mut x = 0usize;
        while x < cols.len() {
            while x < cols.len() && !cols[x].valid {
                x += 1;
            }
            if x >= cols.len() {
                break;
            }
            let run_start = x;
            while x < cols.len() && cols[x].valid {
                x += 1;
            }
            let run_end = x;
            let mut points = vec![PathPoint { x: px(run_start), y: y_top(&cols[run_start]) }];
            for i in run_start + 1..run_end {
                points.push(PathPoint { x: px(i), y: y_top(&cols[i]) });
            }
            points.push(PathPoint { x: px(run_end), y: y_top(&cols[run_end - 1]) });
            points.push(PathPoint { x: px(run_end), y: y_bottom(&cols[run_end - 1]) });
            for i in (run_start..run_end).rev() {
                points.push(PathPoint { x: px(i), y: y_bottom(&cols[i]) });
            }
            out.push(PathRun { points });
        }
    }
    out
}

/// The part of the body a repaint really covers, snapped to the body's physical pixel grid with two columns of
/// margin on each side (the clean style smooths over neighbours), so a scrolled strip draws the same pixels as a
/// full paint. `None` when nothing is left.
pub fn visible_grid(body_x: f32, body_w: f32, visible_x: f32, visible_w: f32, scale: f32) -> Option<(f32, f32)> {
    let first = (((visible_x - body_x) * scale).floor() - 2.0).max(0.0);
    let last = (((visible_x + visible_w - body_x) * scale).ceil() + 2.0).min((body_w * scale).ceil());
    let width = (last - first).max(0.0) / scale;
    if width <= 0.0 {
        None
    } else {
        Some((body_x + first / scale, width))
    }
}

/// One painted pixel, as the image buffer holds it.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Rgba {
    pub r: u8,
    pub g: u8,
    pub b: u8,
    pub a: u8,
}

/// The pixel buffer of a waveform paint: `width` × `height`, row by row.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct PixelImage {
    pub width: i32,
    pub height: i32,
    /// False when no column had audio (the C++ then draws nothing).
    pub drew_any: bool,
    pub pixels: Vec<Rgba>,
}

impl PixelImage {
    pub fn at(&self, x: i32, y: i32) -> Rgba {
        if x < 0 || y < 0 || x >= self.width || y >= self.height {
            return Rgba::default();
        }
        self.pixels[(y * self.width + x) as usize]
    }
}

/// The one-pixel-buffer waveform the spectral style (and the classic one) draws: per physical pixel column and lane
/// the peak hull with a translucent edge and the opaque RMS body, shaded a little brighter where the level is.
/// `body` and `visible` are (x, y, width, height); `lanes` comes from the stereo view and the summary's channels.
#[allow(clippy::too_many_arguments)]
pub fn waveform_pixels(
    summary: &Summary,
    start_frame: f64,
    frames_per_pixel: f64,
    scale: f32,
    body: (f32, f32, f32, f32),
    visible: (f32, f32, f32, f32),
    stereoview: bool,
    gain: f32,
    envelope: Option<&dyn Fn(f32) -> f32>,
    spectral: bool,
    classic: (f32, f32, f32),
) -> PixelImage {
    let (body_x, _body_y, _body_w, body_h) = body;
    let (visible_x, _visible_y, visible_w, _visible_h) = visible;
    let width = (visible_w * scale).ceil() as i32;
    let height = (body_h * scale).ceil() as i32;
    let mut image = PixelImage { width: width.max(0), height: height.max(0), drew_any: false, pixels: Vec::new() };
    if width <= 0 || height <= 0 {
        return image;
    }
    image.pixels = vec![Rgba::default(); (width * height) as usize];
    let lanes = if stereoview && summary.channels > 1 { 2 } else { 1 };
    let lane_h = height as f32 / lanes as f32;
    let frames_per_column = frames_per_pixel / scale as f64;
    let first_frame = start_frame + (visible_x - body_x) as f64 * frames_per_pixel;
    let set = |image: &mut PixelImage, x: i32, y: i32, v: Rgba| {
        image.pixels[(y * image.width + x) as usize] = v;
    };

    for x in 0..width {
        let mut from = first_frame + x as f64 * frames_per_column;
        let mut to = from + frames_per_column;
        if to < from {
            std::mem::swap(&mut from, &mut to);
        }
        for lane in 0..lanes {
            let top = (lane as f32 * lane_h).round() as i32;
            let bottom = ((lane + 1) as f32 * lane_h).round() as i32;
            let mut p = summary.query(from, to, if lanes == 2 { lane } else { -1 });
            if let Some(env) = envelope {
                if p.valid {
                    let k = env(visible_x + x as f32 / scale).clamp(0.0, 1.0);
                    p.hi *= k;
                    p.lo *= k;
                    p.rms *= k;
                }
            }
            if !p.valid {
                for y in top..bottom {
                    set(&mut image, x, y, Rgba::default());
                }
                continue;
            }
            image.drew_any = true;
            let (r, gr, b) = point_colour(&p, spectral, classic);
            let level = (p.rms * gain * 2.5).min(1.0); // louder = a little brighter
            let shade = 0.72 + 0.28 * level;
            let half = (bottom - top) as f32 * 0.5 - 0.5;
            let centre = top as f32 + (bottom - top) as f32 * 0.5;
            let hi = (p.hi * gain).clamp(-1.0, 1.0);
            let lo = (p.lo * gain).clamp(-1.0, 1.0);
            let mut peak_top = centre - hi * half;
            let mut peak_bottom = centre - lo * half;
            if peak_bottom - peak_top < 1.0 {
                // never thinner than one pixel (the centre line)
                let mid = (peak_top + peak_bottom) * 0.5;
                peak_top = mid - 0.5;
                peak_bottom = mid + 0.5;
            }
            let rms = (p.rms * gain).min(1.0) * half;
            let rms_top = peak_top.max(centre - rms);
            let rms_bottom = peak_bottom.min(centre + rms);
            let cover = |y: f32, a: f32, b: f32| ((y + 1.0).min(b) - y.max(a)).clamp(0.0, 1.0);
            for y in top..bottom {
                let fy = y as f32;
                let hull = cover(fy, peak_top, peak_bottom);
                if hull <= 0.0 {
                    set(&mut image, x, y, Rgba::default());
                    continue;
                }
                let body2 = if rms_bottom > rms_top { cover(fy, rms_top, rms_bottom) } else { 0.0 };
                let edge = (cover(fy, peak_top, peak_top + 1.0) + cover(fy, peak_bottom - 1.0, peak_bottom)).min(1.0);
                // RMS body opaque; the peak hull translucent with a brighter one-pixel outline
                let hull_alpha = (hull - body2) * (0.42 + 0.4 * edge);
                let alpha = (body2 + hull_alpha).min(1.0);
                let lift = 1.0 + 0.25 * edge * (1.0 - body2); // the outline is lighter
                let k = alpha * shade;
                let byte = |v: f32| (v.min(alpha) * 255.0).round() as u8;
                set(
                    &mut image,
                    x,
                    y,
                    Rgba { r: byte(r * k * lift), g: byte(gr * k * lift), b: byte(b * k * lift), a: (alpha * 255.0).round() as u8 },
                );
            }
        }
    }
    image
}

#[cfg(test)]
mod tests {
    use super::*;

    const INNER_X: f32 = 1.0;
    const INNER_W: f32 = 100.0;

    #[test]
    fn view_setting_clamps_to_the_file_and_the_minimum() {
        let mut s = DisplayState::new();
        s.set_view(0.25, 0.5);
        assert_eq!((s.view_start, s.view_end), (0.25, 0.5));
        // at least 1/512 shown
        s.set_view(0.5, 0.5);
        assert!((s.view_end - s.view_start - MIN_VIEW).abs() < 1e-12);
        // inside the file
        s.set_view(0.9, 2.0);
        assert_eq!(s.view_end, 1.0);
        // the whole file is the default
        let mut d = DisplayState::new();
        d.set_view(0.0, 1.0);
        assert_eq!((d.view_start, d.view_end), (0.0, 1.0));
    }

    #[test]
    fn displaying_and_hitting_the_region_and_handles() {
        let mut s = DisplayState::new();
        s.region_start = 0.1;
        s.region_end = 0.6;
        s.start_offset = 0.5;
        // display-x is the view's mapping of a file fraction
        assert_eq!(s.display_x(0.0, INNER_X, INNER_W), 1.0);
        assert_eq!(s.display_x(1.0, INNER_X, INNER_W), 101.0);
        s.set_view(0.5, 1.0);
        assert_eq!(s.display_x(0.5, INNER_X, INNER_W), 1.0);
        assert!((s.display_x(0.75, INNER_X, INNER_W) - 51.0).abs() < 1e-4);
        // the region's x goes from its start to its end
        let x0 = s.region_x(0.0, INNER_X, INNER_W);
        let x1 = s.region_x(1.0, INNER_X, INNER_W);
        assert!(x0 < x1);
        assert!((s.region_x(0.5, INNER_X, INNER_W) - (x0 + x1) * 0.5).abs() < 1e-4);
        // reversed: the region is mirrored (its start is at the old end)
        s.reversed = true;
        assert!((s.region_x(0.0, INNER_X, INNER_W) - s.display_x(0.4, INNER_X, INNER_W)).abs() < 1e-4);
        assert!((s.region_x(1.0, INNER_X, INNER_W) - s.display_x(0.9, INNER_X, INNER_W)).abs() < 1e-4);
        s.reversed = false;
        // file fraction under x goes through the view and the play order
        assert!((s.file_fraction_at(1.0, INNER_X, INNER_W) - 0.5).abs() < 1e-5);
        assert!((s.file_fraction_at(101.0, INNER_X, INNER_W) - 1.0).abs() < 1e-5);
        s.reversed = true;
        assert!((s.file_fraction_at(1.0, INNER_X, INNER_W) - 0.5).abs() < 1e-5);
        assert!((s.file_fraction_at(101.0, INNER_X, INNER_W) - 0.0).abs() < 1e-5);
        s.reversed = false;
        // handles: none unless editable
        assert_eq!(s.handle_at((s.region_x(0.5, INNER_X, INNER_W), 10.0), INNER_X, INNER_W, 100.0, true), Handle::None);
        s.handles_editable = true;
        assert_eq!(s.handle_at((s.region_x(0.5, INNER_X, INNER_W), 10.0), INNER_X, INNER_W, 100.0, true), Handle::Start);
        s.loop_start = 0.2;
        s.loop_end = 0.4;
        let xa = s.display_x(0.2, INNER_X, INNER_W);
        assert_eq!(s.handle_at((xa, 10.0), INNER_X, INNER_W, 100.0, true), Handle::LoopStart);
        assert_eq!(s.handle_at((s.display_x(0.4, INNER_X, INNER_W), 10.0), INNER_X, INNER_W, 100.0, true), Handle::LoopEnd);
        // where they are drawn
        assert!((s.handle_x_for_snapshot(Handle::LoopStart, INNER_X, INNER_W) - xa).abs() < 1e-4);
        // a drag gives the region fraction for the start and the file fraction for the loop
        let (h, v, _) = s.handle_drag(Handle::Start, x0, false, INNER_X, INNER_W).unwrap();
        assert_eq!(h, Handle::Start);
        assert!((v - 0.0).abs() < 1e-6);
        let (h, v, _) = s.handle_drag(Handle::LoopEnd, 101.0, true, INNER_X, INNER_W).unwrap();
        assert_eq!(h, Handle::LoopEnd);
        assert!((v - 1.0).abs() < 1e-5);
    }

    #[test]
    fn wheel_and_pinch_zoom_hold_the_fraction_under_the_mouse() {
        let mut s = DisplayState::new();
        s.zoom_enabled = true;
        let before = s.view_start + 0.25 * (s.view_end - s.view_start);
        s.wheel_zoom(1.0, INNER_X + INNER_W * 0.25, INNER_X, INNER_W);
        assert!(s.view_end - s.view_start < 1.0); // closer
        let after = s.view_start + 0.25 * (s.view_end - s.view_start);
        assert!((before - after).abs() < 1e-9);
        s.wheel_zoom(-1.0, INNER_X + INNER_W * 0.25, INNER_X, INNER_W);
        assert!((s.view_end - s.view_start - 1.0).abs() < 1e-9); // back out to the whole file
        // a pinch zooms in when the scale is above 1
        s.pinch_zoom(2.0, INNER_X + INNER_W * 0.5, INNER_X, INNER_W);
        assert!((s.view_end - s.view_start - 0.5).abs() < 1e-9);
        // no zoom when it is off
        let mut off = DisplayState::new();
        off.wheel_zoom(1.0, 50.0, INNER_X, INNER_W);
        assert_eq!((off.view_start, off.view_end), (0.0, 1.0));
    }

    #[test]
    fn the_locator_area_follows_it() {
        let mut s = DisplayState::new();
        assert_eq!(s.locator_area(-1.0, INNER_X, INNER_W, 40), None);
        let area = s.locator_area(0.5, INNER_X, INNER_W, 40).unwrap();
        assert_eq!(area.3, 40);
        assert_eq!(area.0, s.region_x(0.5, INNER_X, INNER_W) as i32 - LOCATOR_TRAIL - 1);
        assert!(s.set_locator(0.5));
        assert!(!s.set_locator(0.5)); // no move
        assert!(s.set_locator(-2.0));
        assert_eq!(s.locator, -1.0);
    }

    #[test]
    fn the_cache_states() {
        let mut c = WaveformCacheState::default();
        assert_eq!(c.find("a.wav"), Lookup::Pending);
        assert!(c.is_pending("a.wav"));
        c.finished("a.wav", Some(7));
        assert_eq!(c.find("a.wav"), Lookup::Ready(7));
        assert!(!c.is_pending("a.wav"));
        // forgotten while ready: the next find analyses again
        c.forget("a.wav");
        assert_eq!(c.find("a.wav"), Lookup::Pending);
        // forgotten while pending: that analysis is dropped when it ends
        c.forget("a.wav");
        c.finished("a.wav", Some(9));
        assert!(!c.is_pending("a.wav")); // it was dropped: no entry
        assert_eq!(c.find("a.wav"), Lookup::Pending);
        // a failed read
        c.find("b.wav");
        c.finished("b.wav", None);
        assert!(c.has_failed("b.wav"));
        assert_eq!(c.find("b.wav"), Lookup::Pending); // an entry, so no new job
        assert_eq!(c.find(""), Lookup::Pending);
    }

    #[test]
    fn normalising_gain_and_columns() {
        assert_eq!(normalising_gain(0.5), 2.0);
        assert_eq!(normalising_gain(0.0), 1.0);
        assert_eq!(normalising_gain(1.0e-6), 15.85); // at most +24 dB
        // a full-scale sine: every column's envelope is near its peak
        let frames = 48000;
        let v: Vec<f32> = (0..frames).map(|i| (2.0 * std::f64::consts::PI * 440.0 * i as f64 / 48000.0).sin() as f32).collect();
        let s = wave_analysis::analyse(&v, &[], frames, 48000.0, None);
        let cols = clean_columns(&s, 0.0, 100.0, 1.0, 0.0, 0.0, 100.0, -1, 1.0, None);
        assert!(cols.len() >= 101);
        assert!(cols.iter().all(|c| c.valid && c.peak > 0.2 && c.peak <= 1.0));
        // a fade envelope halves the columns near its start
        let env = |_x: f32| 0.5f32;
        let faded = clean_columns(&s, 0.0, 100.0, 1.0, 0.0, 0.0, 100.0, -1, 1.0, Some(&env));
        assert!(faded.iter().all(|c| c.peak <= 0.5 + 1e-6));
        // sample columns: the hi/lo of the signal in each pixel
        let data = SampleData { sample_rate: 48000.0, left: v.clone(), ..SampleData::default() };
        let sc = sample_columns(&data, 0.0, 10.0, 1.0, 0.0, 0.0, 50.0, false, 0, 1.0, None);
        assert!(sc.len() >= 51);
        assert!(sc.iter().all(|c| c.valid && c.hi >= c.lo && c.hi <= 1.0 && c.lo >= -1.0));
        assert!(sc.iter().any(|c| c.hi > 0.9));
    }

    #[test]
    fn spectrum_mapping() {
        assert_eq!(spectrum_bin(0, 100, 512), 506); // the top row: the highest bin
        assert_eq!(spectrum_bin(99, 100, 512), 0); // the bottom row: 0 Hz
        assert_eq!(spectrum_bin(-10, 100, 512), 511); // off the top: held at the highest bin
        assert_eq!(spectrum_bin(1000, 100, 512), 0);
        assert_eq!(spectrum_bin(0, 0, 0), 0);
        let k = spectrum_key("a.wav", 1000, 0.0, 1.0, 100, 50, false);
        assert_eq!(k, "a.wav|1000|0.000000|1.000000|100x50");
        assert_eq!(spectrum_key("a.wav", 1000, 0.0, 1.0, 100, 50, true), format!("{k}|r"));
        assert_eq!(spectrum_range(1000, 0.25, 0.5, false), (250.0, 500.0));
        assert_eq!(spectrum_range(1000, 0.25, 0.5, true), (500.0, 750.0));
    }

    #[test]
    fn the_point_colour_is_spectral_or_the_classic_one() {
        let p = Point { low: 1.0, mid: 0.0, high: 0.0, valid: true, ..Point::default() };
        let classic = (0.2, 0.3, 0.4);
        assert_eq!(point_colour(&p, false, classic), classic);
        let c = point_colour(&p, true, classic);
        assert!(c.0 > c.1 && c.1 > c.2);
    }

    /// A summary whose level-0 columns are (lo, hi, rms) at full scale.
    fn summary_of(cols: &[(f32, f32, f32)], frames: usize) -> Summary {
        Summary {
            frames,
            channels: 1,
            bucket: 1,
            scale: 1.0,
            peak: 1.0,
            levels: vec![cols
                .iter()
                .map(|&(lo, hi, rms)| wave_analysis::Column {
                    lo: [(lo * 32767.0) as i16; 2],
                    hi: [(hi * 32767.0) as i16; 2],
                    rms: [(rms * 65535.0) as u16; 2],
                    band: [0; 3],
                })
                .collect()],
            ..Summary::default()
        }
    }

    #[test]
    fn clean_runs_keep_a_hairline_and_snap_the_silence_line() {
        let s = summary_of(&[(0.0, 0.0, 0.0); 5], 5);
        let body = (0.0, 0.0, 10.0, 100.0);
        let vis = (0.0, 0.0, 10.0, 100.0);
        let runs = clean_runs(&s, 0.0, 1.0, 1.0, body, vis, 1, 1.0, None, false);
        assert_eq!(runs.len(), 1);
        let pts = &runs[0].points;
        // columns 0…4 are inside the file; column 5 is past its end
        assert_eq!(pts[0], PathPoint { x: 0.0, y: 49.5 });
        assert_eq!(pts[5], PathPoint { x: 5.0, y: 49.5 }); // the top edge closes at the run's end
        assert_eq!(pts[6], PathPoint { x: 5.0, y: 50.5 }); // the bottom edge starts there
        assert_eq!(*pts.last().unwrap(), PathPoint { x: 0.0, y: 50.5 });
        // with FL's silence line the centre is a pixel row and silence has no thickness
        let lined = clean_runs(&s, 0.0, 1.0, 1.0, body, vis, 1, 1.0, None, true);
        assert_eq!(lined[0].points[0], PathPoint { x: 0.0, y: 50.5 });
        assert!(lined[0].points.iter().all(|p| p.y == 50.5));
        // columns before the file are skipped
        let shifted = clean_runs(&s, -5.0, 1.0, 1.0, body, vis, 1, 1.0, None, false);
        assert_eq!(shifted[0].points[0].x, 5.0);
    }

    #[test]
    fn sample_runs_are_at_least_one_pixel_thick() {
        let frames = 100;
        let left: Vec<f32> = (0..frames).map(|i| i as f32 / frames as f32).collect();
        let data = SampleData { sample_rate: 48000.0, left, ..SampleData::default() };
        let runs = sample_runs(&data, 0.0, 1.0, 1.0, (0.0, 0.0, 10.0, 100.0), (0.0, 0.0, 10.0, 100.0), false, 1.0, None, false);
        assert_eq!(runs.len(), 1);
        let pts = &runs[0].points;
        let columns = 11; // ceil(10 * 1) + 1, all inside the 100 frames
        assert_eq!(pts.len(), 2 * columns + 2);
        for i in 0..columns {
            let top = pts[i];
            let bottom = pts[pts.len() - 1 - i];
            assert_eq!(top.x, bottom.x);
            assert!(bottom.y - top.y >= 1.0 - 1e-6, "column {i}: {top:?} … {bottom:?}");
        }
        // fewer than two frames: nothing to draw
        let one = SampleData { sample_rate: 48000.0, left: vec![0.0], ..SampleData::default() };
        assert!(sample_runs(&one, 0.0, 1.0, 1.0, (0.0, 0.0, 10.0, 100.0), (0.0, 0.0, 10.0, 100.0), false, 1.0, None, false).is_empty());
    }

    #[test]
    fn the_visible_grid_rounds_to_the_body_and_keeps_a_margin() {
        assert_eq!(visible_grid(0.0, 100.0, 10.0, 40.0, 2.0), Some((9.0, 42.0)));
        assert_eq!(visible_grid(0.0, 100.0, 200.0, 0.0, 2.0), None);
        assert_eq!(visible_grid(0.0, 100.0, -10.0, 5.0, 2.0), None);
        // a body smaller than the margin keeps only what fits
        let (x, w) = visible_grid(0.0, 5.0, 0.0, 5.0, 1.0).unwrap();
        assert_eq!((x, w), (0.0, 5.0));
    }

    #[test]
    fn waveform_pixels_shade_the_hull_and_the_rms_body() {
        let s = summary_of(&[(-0.5, 0.5, 0.25)], 1);
        let body = (0.0, 0.0, 1.0, 10.0);
        let vis = (0.0, 0.0, 1.0, 10.0);
        let img = waveform_pixels(&s, 0.0, 1.0, 1.0, body, vis, false, 1.0, None, false, (1.0, 0.0, 0.0));
        assert_eq!((img.width, img.height), (1, 10));
        assert!(img.drew_any);
        // the centre is the opaque RMS body, shaded by the level
        assert_eq!(img.at(0, 5), Rgba { r: 228, g: 0, b: 0, a: 255 });
        assert_eq!(img.at(0, 0), Rgba::default());
        // the envelope scales the column: at 0 the hull is gone
        let env = |_x: f32| 0.0;
        let faded = waveform_pixels(&s, 0.0, 1.0, 1.0, body, vis, false, 1.0, Some(&env), false, (1.0, 0.0, 0.0));
        assert_eq!(faded.at(0, 3), Rgba::default());
        assert!(img.at(0, 3).a > 0);
        // no audio: the buffer stays empty and nothing is drawn
        let empty = summary_of(&[], 0);
        let none = waveform_pixels(&empty, 0.0, 1.0, 1.0, body, vis, false, 1.0, None, false, (1.0, 0.0, 0.0));
        assert!(!none.drew_any);
        assert!(none.pixels.iter().all(|p| *p == Rgba::default()));
    }

    #[test]
    fn spectral_pixels_use_the_band_colours() {
        let mut s = summary_of(&[(0.0, 1.0, 0.5)], 1);
        s.levels[0][0].band = [0, 0, 65535]; // high band only: a cool colour
        let img = waveform_pixels(&s, 0.0, 1.0, 1.0, (0.0, 0.0, 1.0, 10.0), (0.0, 0.0, 1.0, 10.0), false, 1.0, None, true, (1.0, 1.0, 1.0));
        let c = img.at(0, 4);
        assert_eq!(c.a, 255);
        assert!(c.b >= c.r, "{c:?}");
        assert!(img.at(0, 0).a < c.a); // the hull's anti-aliased edge, lighter than the body
    }
}
