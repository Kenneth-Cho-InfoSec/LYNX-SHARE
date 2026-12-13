//! Port of `src/core/WarpView.h`.
//!
//! The audio editor's beat-time view of a warped clip: beat ↔ file time through the markers, what a held marker drag
//! draws (plain: stretch, Shift: slide), the ruler's labels, and the waveform columns with their cache.

use lynx_core::song::WarpPoint;

/// Beat at file time `seconds` (binary search; the WarpEdit version walks the markers).
pub fn beat_at(w: &[WarpPoint], seconds: f64) -> f64 {
    if w.len() < 2 {
        return seconds;
    }
    // the segment [i-1, i]: the first marker past `seconds`
    let i = 1 + w[1..w.len() - 1].partition_point(|p| p.seconds < seconds);
    let a = w[i - 1];
    let b = w[i];
    a.beats + (seconds - a.seconds) * (b.beats - a.beats) / (b.seconds - a.seconds).max(1.0e-12)
}

pub fn seconds_at(w: &[WarpPoint], beats: f64) -> f64 {
    if w.len() < 2 {
        return beats;
    }
    let i = 1 + w[1..w.len() - 1].partition_point(|p| p.beats < beats);
    let a = w[i - 1];
    let b = w[i];
    a.seconds + (beats - a.beats) * (b.seconds - a.seconds) / (b.beats - a.beats).max(1.0e-12)
}

/// The axis of the view: markers, the file (frames at rate), where unit 0 is (beat0) and units per beat.
#[derive(Clone, Debug)]
pub struct BeatAxis {
    pub markers: Vec<WarpPoint>,
    pub rate: f64,
    pub frames: f64,
    pub beat0: f64,
    pub units_per_beat: f64,
}

impl Default for BeatAxis {
    fn default() -> Self {
        Self { markers: Vec::new(), rate: 44100.0, frames: 0.0, beat0: 0.0, units_per_beat: 1.0 }
    }
}

impl BeatAxis {
    pub fn valid(&self) -> bool {
        self.markers.len() >= 2 && self.frames > 0.0 && self.rate > 0.0 && self.units_per_beat > 0.0
    }
    pub fn beat_of_frame(&self, frame: f64) -> f64 {
        beat_at(&self.markers, frame / self.rate)
    }
    pub fn frame_of_beat(&self, beat: f64) -> f64 {
        seconds_at(&self.markers, beat) * self.rate
    }
    pub fn unit_of_beat(&self, beat: f64) -> f64 {
        (beat - self.beat0) * self.units_per_beat
    }
    pub fn beat_of_unit(&self, unit: f64) -> f64 {
        self.beat0 + unit / self.units_per_beat
    }
    pub fn unit_of_frame(&self, frame: f64) -> f64 {
        self.unit_of_beat(self.beat_of_frame(frame))
    }
    pub fn frame_of_unit(&self, unit: f64) -> f64 {
        self.frame_of_beat(self.beat_of_unit(unit))
    }
}

/// The axis of markers `w` over a file of `frames` at `rate`: the file's start is unit 0 and its end unit `frames`.
pub fn make_axis(w: &[WarpPoint], frames: f64, rate: f64) -> BeatAxis {
    let mut a = BeatAxis { markers: w.to_vec(), frames, rate, ..Default::default() };
    if w.len() < 2 || !(frames > 0.0) || !(rate > 0.0) {
        a.units_per_beat = 0.0;
        return a;
    }
    a.beat0 = beat_at(w, 0.0);
    let span = beat_at(w, frames / rate) - a.beat0;
    a.units_per_beat = if span > 1.0e-9 { frames / span } else { 0.0 };
    a
}

/// The same scale as `fixed` (where unit 0 is, units per beat) with other markers.
pub fn with_scale_of(fixed: &BeatAxis, w: &[WarpPoint]) -> BeatAxis {
    BeatAxis { markers: w.to_vec(), ..fixed.clone() }
}

/// Where the view stands after the axis changes from `from` to `to`: the beat at the left edge and the beats per
/// pixel are kept. `view_start` / `units_per_pixel` are in `from`'s units.
pub fn keep_view(from: &BeatAxis, to: &BeatAxis, view_start: &mut f64, units_per_pixel: &mut f64) {
    if !from.valid() || !to.valid() {
        return;
    }
    let left_beat = from.beat_of_unit(*view_start);
    let beats_per_pixel = *units_per_pixel / from.units_per_beat;
    *view_start = to.unit_of_beat(left_beat);
    *units_per_pixel = beats_per_pixel * to.units_per_beat;
}

/// A plain drag: marker `index` on beat `beat` (between its neighbours); its audio goes with it.
pub fn stretch_preview(before: &[WarpPoint], index: i32, beat: f64) -> Vec<WarpPoint> {
    let mut w = before.to_vec();
    if index <= 0 || index >= w.len() as i32 {
        return w;
    }
    let i = index as usize;
    let lo = w[i - 1].beats + crate::warp_edit::MIN_BEAT_GAP;
    let hi = if i + 1 < w.len() { w[i + 1].beats - crate::warp_edit::MIN_BEAT_GAP } else { 1.0e6 };
    w[i].beats = beat.clamp(lo, hi.max(lo));
    w
}

/// Shift + drag: marker `index` keeps its beat and is tied to file time `seconds` (between its neighbours).
pub fn slide_preview(before: &[WarpPoint], index: i32, seconds: f64) -> Vec<WarpPoint> {
    let mut w = before.to_vec();
    if index <= 0 || index >= w.len() as i32 {
        return w;
    }
    let i = index as usize;
    let lo = w[i - 1].seconds + crate::warp_edit::MIN_SECOND_GAP;
    let hi = if i + 1 < w.len() { w[i + 1].seconds - crate::warp_edit::MIN_SECOND_GAP } else { 1.0e9 };
    w[i].seconds = seconds.clamp(lo, hi.max(lo));
    w
}

/// The file time a Shift + drag ties the marker to. The pointer went from beat `downBeat` to `pointerBeat` on the
/// screen (fixed scale); the audio under the marker moves by the file time that stretch of the screen held before.
pub fn slide_drag_seconds(before: &[WarpPoint], index: i32, down_beat: f64, pointer_beat: f64) -> f64 {
    if index <= 0 || index >= before.len() as i32 {
        return 0.0;
    }
    let moved = seconds_at(before, pointer_beat) - seconds_at(before, down_beat);
    slide_preview(before, index, before[index as usize].seconds - moved)[index as usize].seconds
}

/// Live's labels: "1" on a bar, "1.2" on a beat, "1.2.3" on a sixteenth (content beat 0 = 1.1.1).
pub fn beat_label(beat: f64, beats_per_bar: i32) -> String {
    let per_bar = beats_per_bar.max(1) as i64;
    let sixteenths = (beat * 4.0 + 1.0e-6).floor() as i64;
    let per_bar_sixteenths = per_bar * 4;
    let bar = sixteenths.div_euclid(per_bar_sixteenths);
    let in_bar = sixteenths - bar * per_bar_sixteenths;
    let beat_in_bar = in_bar / 4;
    let sixteenth = in_bar % 4;
    let mut text = (bar + 1).to_string();
    if beat_in_bar != 0 || sixteenth != 0 {
        text += &format!(".{}", beat_in_bar + 1);
    }
    if sixteenth != 0 {
        text += &format!(".{}", sixteenth + 1);
    }
    text
}

/// The labelled step in beats for `pixels_per_beat`: the smallest of 1/4 beat, 1/2, 1 beat, a bar, 2, 4, 8 … bars
/// that leaves at least `min_pixels` between labels.
pub fn ruler_step(pixels_per_beat: f64, beats_per_bar: i32, min_pixels: f64) -> f64 {
    let per_bar = beats_per_bar.max(1) as f64;
    if !(pixels_per_beat > 0.0) {
        return per_bar;
    }
    for step in [0.25, 0.5, 1.0] {
        if step * pixels_per_beat >= min_pixels {
            return step;
        }
    }
    let mut step = per_bar;
    while step * pixels_per_beat < min_pixels && step < 1.0e6 {
        step *= 2.0;
    }
    step
}

/// Each pixel column of the view covers a stretch of the file; its min / max are kept with that stretch.
#[derive(Default, Clone, Debug)]
pub struct Columns {
    pub view_start: f64,
    pub units_per_pixel: f64,
    pub width: i32,
    pub version: u64, // the audio's version (an edit measures everything again)
    pub from: Vec<f64>,
    pub to: Vec<f64>,
    pub lo: Vec<f32>,
    pub hi: Vec<f32>,
    pub valid: Vec<u8>,
}

impl Columns {
    pub fn clear(&mut self) {
        self.width = 0;
    }
}

/// Fills `c` for the view (view_start, units_per_pixel, width) of audio version `version`. `peak(from, to, &mut lo,
/// &mut hi)` measures one stretch (false: past the audio). Returns how many columns were measured.
pub fn column_peaks<F: FnMut(f64, f64, &mut f32, &mut f32) -> bool>(
    axis: &BeatAxis,
    view_start: f64,
    units_per_pixel: f64,
    width: i32,
    version: u64,
    c: &mut Columns,
    mut peak: F,
) -> i32 {
    let width = width.max(0);
    let same = c.width == width
        && c.view_start == view_start
        && c.units_per_pixel == units_per_pixel
        && c.version == version
        && c.from.len() == width as usize;
    if !same {
        c.view_start = view_start;
        c.units_per_pixel = units_per_pixel;
        c.width = width;
        c.version = version;
        c.from = vec![-1.0; width as usize];
        c.to = vec![-1.0; width as usize];
        c.lo = vec![0.0; width as usize];
        c.hi = vec![0.0; width as usize];
        c.valid = vec![0u8; width as usize];
    }
    let mut measured = 0;
    let mut left = axis.frame_of_unit(view_start);
    for x in 0..width as usize {
        let right = axis.frame_of_unit(view_start + (x + 1) as f64 * units_per_pixel);
        if c.from[x] != left || c.to[x] != right {
            let mut lo = 0.0f32;
            let mut hi = 0.0f32;
            c.valid[x] = if peak(left, right, &mut lo, &mut hi) { 1 } else { 0 };
            c.lo[x] = lo;
            c.hi[x] = hi;
            c.from[x] = left;
            c.to[x] = right;
            measured += 1;
        }
        left = right;
    }
    measured
}
