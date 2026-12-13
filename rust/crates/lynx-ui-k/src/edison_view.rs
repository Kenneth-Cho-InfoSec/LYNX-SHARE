//! FL Edison's view laws: the dual view's layer strengths, the time grid, snap to grid / pitch period,
//! grid-slicing, the Scrub button's speed and detect-pitch-regions.
//!
//! Port of `src/core/EdisonView.h` / `.cpp` (from a static study of FL Studio's Edison; behaviour in our own words).
//! Everything here is JUCE-free; the editor's drawing is host glue.

use lynx_engine::audio_edit as ae;

// Delphi's Round (FL's): to the nearest, halves to even.
fn fl_round(v: f64) -> i64 {
    v.round_ties_even() as i64
}

// --- Dual view ---

/// The strength (0 … 256, 256 = opaque) the spectrogram and the waveform are drawn with. Without dual view the
/// chosen view is drawn alone. With it, `f = 2 / samples-per-pixel` held in `[0, 1]`: in the spectrogram view the
/// spectrogram gets `256 − round(256·f)` and the waveform `round(164·f) + 92` over it; in the waveform view the
/// spectrogram gets `92 − round(92·f)` under the full waveform.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Layers {
    pub spectrum: i32,
    pub wave: i32,
}

impl Default for Layers {
    fn default() -> Self {
        Self { spectrum: 0, wave: 256 }
    }
}

pub fn layers(spectrum_view: bool, dual_view: bool, samples_per_pixel: f64) -> Layers {
    if !dual_view {
        return if spectrum_view {
            Layers { spectrum: 256, wave: 0 }
        } else {
            Layers { spectrum: 0, wave: 256 }
        };
    }
    let f = (if samples_per_pixel > 0.0 { 2.0 / samples_per_pixel } else { 1.0 }).clamp(0.0, 1.0) as f32;
    if spectrum_view {
        Layers {
            spectrum: 256 - fl_round((f * 256.0) as f64) as i32,
            wave: fl_round((f * 164.0) as f64) as i32 + 92,
        }
    } else {
        Layers {
            spectrum: 92 - fl_round((f * 92.0) as f64) as i32,
            wave: 256,
        }
    }
}

// --- the time grid ---

/// Whether the time axis runs in beats of the sample's own tempo (tempo-synced, 10 … 999 BPM).
pub fn beat_mode(props: &ae::SampleProps) -> bool {
    props.tempo_sync && props.tempo >= 10.0 && props.tempo <= 999.0
}

/// Frames in one unit: half a second in seconds mode, one beat in beats mode.
pub fn frames_per_unit(beats: bool, sample_rate: f64, tempo: f64) -> f64 {
    if beats && tempo > 0.0 {
        sample_rate * 60.0 / tempo
    } else {
        sample_rate * 0.5
    }
}

/// The three base steps in units.
#[derive(Clone, Copy, Debug, PartialEq, Default)]
pub struct GridBase {
    pub small: f64,
    pub medium: f64,
    pub large: f64,
}

/// Seconds mode: small 0.2 (0.1 s), medium 2 (1 s), no large.
pub fn seconds_base() -> GridBase {
    GridBase { small: 2.0 / 10.0, medium: 2.0, large: 0.0 }
}

/// Beats mode: small `1 / steps_per_beat`, medium 1 beat, large one bar (a whole number of beats).
pub fn beats_base(steps_per_bar: i32, steps_per_beat: i32) -> GridBase {
    let spb = steps_per_beat.max(1);
    GridBase {
        small: 1.0 / spb as f64,
        medium: 1.0,
        large: (steps_per_bar.max(0) / spb) as f64,
    }
}

/// The drawn / snapped grid.
#[derive(Clone, Copy, Debug, PartialEq, Default)]
pub struct Grid {
    pub step: f64,
    /// Every how many lines a medium line is drawn.
    pub medium_every: i32,
    /// Every how many lines a large line is drawn (0 = none).
    pub large_every: i32,
}

/// The step the grid is drawn and snapped with at `pixels_per_unit`.
pub fn grid(base: &GridBase, pixels_per_unit: f64, min_pixels: f64) -> Grid {
    let mut g = Grid::default();
    if !(base.small > 0.0) || !(pixels_per_unit > 0.0) {
        g.step = if base.small > 0.0 { base.small } else { 65536.0 };
        return g;
    }
    let s = base.small;
    let medium_count = fl_round(base.medium / s) as i32;
    let large_count = fl_round(base.large / s) as i32;
    let most = large_count.max(medium_count);
    let medium = medium_count.max(1);
    let large = large_count.max(1);
    // m divides or is a multiple of both counts, and m steps are at least min_pixels wide
    let fits = |m: i32| {
        (medium % m == 0 || m % medium == 0)
            && (large % m == 0 || m % large == 0)
            && s * m as f64 * pixels_per_unit >= min_pixels
    };
    let mut m = most;
    if most != 0 {
        if !fits(most) {
            let mut guard = 0;
            while guard < 40 && !fits(m) {
                m *= 2;
                guard += 1;
            }
        } else {
            m = 1;
            while m < most && !fits(m) {
                m += 1;
            }
        }
    }
    g.step = s * m.max(1) as f64;
    if !(g.step > 0.0) {
        g.step = 65536.0;
    }
    g.medium_every = fl_round(base.medium / g.step).max(1) as i32;
    g.large_every = if base.large == 0.0 { 0 } else { fl_round(base.large / g.step).max(1) as i32 };
    g
}

/// 2 large, 1 medium, 0 small for the line at index `i`.
pub fn line_class(i: i64, g: &Grid) -> i32 {
    if g.large_every != 0 && i % g.large_every as i64 == 0 {
        return 2;
    }
    if g.medium_every > 0 && i % g.medium_every as i64 == 0 { 1 } else { 0 }
}

/// Snap to grid: `round((pos − offset) / step) · step + offset`.
pub fn snap_to_step(pos: f64, step: f64, offset: f64) -> f64 {
    if !(step > 0.0) {
        return pos;
    }
    fl_round((pos - offset) / step) as f64 * step + offset
}

// --- Snap to pitch period ---

/// The period in frames of the sample's pitch: `440 · 2^((middle note + fine / 100 − 57) / 12)` Hz (Edison's note 57
/// = "A4" = 440 Hz).
pub fn pitch_period_frames(sample_rate: f64, middle_note: i32, fine_cents: f64) -> f64 {
    let hz = 440.0 * ((middle_note as f64 + fine_cents / 100.0 - 57.0) / 12.0).exp2();
    if hz > 0.0 { 1000.0 / hz * sample_rate * 0.001 } else { 0.0 }
}

/// `round(frame / period) · period` (from the sample's start; no offset).
pub fn snap_to_period(frame: i64, period_frames: f64) -> i64 {
    if !(period_frames > 0.0) {
        return frame;
    }
    fl_round(fl_round(frame as f64 / period_frames) as f64 * period_frames)
}

// --- Grid-slicing ---

/// size 0 small, 1 medium, 2 large (a missing large step uses the medium one): the base step, not the zoomed one.
pub fn slice_step(base: &GridBase, size: i32) -> f64 {
    let step = match size {
        0 => base.small,
        1 => base.medium,
        _ => base.large,
    };
    if step <= 0.0 { base.medium } else { step }
}

/// FL's markers: start, start + step, … while ≤ end (rounded to whole frames).
pub fn grid_slice_positions(start: i64, end: i64, step_frames: f64) -> Vec<i64> {
    let mut out = Vec::new();
    if !(step_frames > 0.0) || end < start {
        return out;
    }
    let mut p = start as f64;
    while p <= end as f64 && out.len() < 1_000_000 {
        out.push(fl_round(p));
        p += step_frames;
    }
    out
}

/// Grid-slicing on a document: the plain markers inside `[start, end]` go, then one marker per position. Returns how
/// many were put.
pub fn grid_slice(doc: &mut ae::Document, start: i64, end: i64, step_frames: f64) -> i32 {
    let positions = grid_slice_positions(start, end, step_frames);
    if positions.is_empty() {
        return 0;
    }
    // (FL removes its slice markers that lie in the range; regions and the loop stay)
    doc.markers
        .retain(|m| m.is_region() || m.start < start || m.start > end);
    for p in &positions {
        ae::add_marker(doc, *p, "");
    }
    positions.len() as i32
}

// --- Scrub ---

pub const SCRUB_MAX_SPEED: f64 = 16.0;

/// Each move adds `0.025 × the pixels moved right / the UI scale`, held in ±16.
pub fn scrub_speed(speed: f64, pixels_right: f64, ui_scale: f64) -> f64 {
    let scale = if ui_scale > 0.0 { ui_scale } else { 1.0 };
    (speed + pixels_right * 0.025 / scale).clamp(-SCRUB_MAX_SPEED, SCRUB_MAX_SPEED)
}

/// FL's hint: "Paused" at 0, else the direction, |speed| with one decimal and " x".
pub fn scrub_text(speed: f64) -> String {
    if speed.abs() <= 1.0e-7 {
        return "Paused".to_string();
    }
    let text = format!("{:.1} x", speed.abs());
    format!("{} {}", if speed >= 0.0 { "▶" } else { "◀" }, text)
}

// --- Detect pitch regions ---

/// FL's note name of a pitch region: the note letter and `floor(n / 12)` (C5 = 60).
pub fn region_note_name(note: i32) -> String {
    const NAMES: [&str; 12] = ["C", "C#", "D", "D#", "E", "F", "F#", "G", "G#", "A", "A#", "B"];
    let n = note.max(0);
    format!("{}{}", NAMES[n as usize % 12], (n + 1200) / 12 - 100)
}

#[derive(Clone, Copy, Debug, PartialEq, Default)]
pub struct PitchSegment {
    pub start: i64,
    pub end: i64,
    /// MIDI semitones.
    pub pitch: f64,
}

/// Every marker goes, then one region per segment whose rounded pitch lies in 0 … 127, named after it. Returns the
/// number of regions.
pub fn pitch_regions(doc: &mut ae::Document, segments: &[PitchSegment]) -> i32 {
    doc.markers.clear();
    let mut n = 0;
    for s in segments {
        let note = fl_round(s.pitch);
        if note < 0 || note >= 128 || s.end <= s.start {
            continue;
        }
        ae::add_region(doc, ae::Range::new(s.start, s.end), &region_note_name(note as i32));
        n += 1;
    }
    n
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dual_view_strengths() {
        assert_eq!(layers(false, false, 100.0), Layers { spectrum: 0, wave: 256 });
        assert_eq!(layers(true, false, 100.0), Layers { spectrum: 256, wave: 0 });
        // Dual view zoomed out far (f → 0)
        assert_eq!(layers(true, true, 1.0e9), Layers { spectrum: 256, wave: 92 });
        assert_eq!(layers(false, true, 1.0e9), Layers { spectrum: 92, wave: 256 });
        // zoomed in to 2 samples per pixel or closer (f = 1): only the waveform
        assert_eq!(layers(true, true, 2.0), Layers { spectrum: 0, wave: 256 });
        assert_eq!(layers(false, true, 1.0).spectrum, 0);
        // in between: f = 2 / 8 = 0.25
        assert_eq!(layers(true, true, 8.0), Layers { spectrum: 192, wave: 133 });
        assert_eq!(layers(false, true, 8.0).spectrum, 69);
    }

    #[test]
    fn grid_step_law() {
        let sec = seconds_base();
        assert!((sec.small - 0.2).abs() < 1e-12 && sec.medium == 2.0 && sec.large == 0.0);
        assert_eq!(frames_per_unit(false, 44100.0, 0.0), 22050.0);
        assert_eq!(frames_per_unit(true, 44100.0, 120.0), 22050.0);
        // 100 px per unit (0.1 s = 20 px ≥ 12): every small line, a medium one every 10
        let mut g = grid(&sec, 100.0, 12.0);
        assert!((g.step - 0.2).abs() < 1e-12 && g.medium_every == 10 && g.large_every == 0);
        // 40 px per unit: 0.1 s = 8 px is too dense; m = 2 (0.2 s = 16 px; 2 divides 10)
        g = grid(&sec, 40.0, 12.0);
        assert!((g.step - 0.4).abs() < 1e-12 && g.medium_every == 5);
        // 15 px per unit: m = 3, 4 do not divide 10; m = 5 (0.5 s = 37.5 px)
        g = grid(&sec, 15.0, 12.0);
        assert!((g.step - 1.0).abs() < 1e-12 && g.medium_every == 2);
        // 1 px per unit: even 10 small steps (2 px) are too dense → doubled: 20, 40, 80 → 16 units = 16 px
        g = grid(&sec, 1.0, 12.0);
        assert!((g.step - 16.0).abs() < 1e-9 && g.medium_every == 1);
        // beats (4 steps per beat, 16 per bar): small 1/4, medium 1, large 4
        let beats = beats_base(16, 4);
        assert_eq!((beats.small, beats.medium, beats.large), (0.25, 1.0, 4.0));
        g = grid(&beats, 60.0, 12.0); // a step = 15 px
        assert_eq!((g.step, g.medium_every, g.large_every), (0.25, 4, 16));
        assert_eq!((line_class(0, &g), line_class(4, &g), line_class(5, &g), line_class(32, &g)), (2, 1, 0, 2));
        g = grid(&beats, 30.0, 12.0); // 1/4 = 7.5 px → m = 2 (half beats, 15 px)
        assert_eq!((g.step, g.medium_every, g.large_every), (0.5, 2, 8));
        g = grid(&beats, 2.0, 12.0); // a bar = 8 px → doubled to 2 bars (16 px)
        assert_eq!((g.step, g.large_every), (8.0, 1));
        // a tempo-synced sample of 10 … 999 BPM runs in beats
        let mut p = ae::SampleProps::default();
        assert!(!beat_mode(&p));
        p.tempo_sync = true;
        p.tempo = 128.0;
        assert!(beat_mode(&p));
        p.tempo = 5.0;
        assert!(!beat_mode(&p));
        // Snap to grid (halves to even)
        assert_eq!(snap_to_step(0.31, 0.2, 0.0), 0.4);
        assert_eq!(snap_to_step(0.29, 0.2, 0.0), 0.2);
        assert_eq!(snap_to_step(1.3, 1.0, 0.25), 1.25);
        assert_eq!(snap_to_step(0.5, 1.0, 0.0), 0.0);
        assert_eq!(snap_to_step(1.5, 1.0, 0.0), 2.0);
    }

    #[test]
    fn snap_to_pitch_period() {
        // Edison's note 57 ("A4") = 440 Hz: 44100 / 440
        assert!((pitch_period_frames(44100.0, 57, 0.0) - 44100.0 / 440.0).abs() < 1e-9);
        // the default middle note C5 (60) = 523.25 Hz; +100 cents = one semitone higher
        assert!((pitch_period_frames(48000.0, 60, 0.0) - 48000.0 / (440.0 * 2f64.powf(3.0 / 12.0))).abs() < 1e-9);
        assert!((pitch_period_frames(48000.0, 60, 100.0) - pitch_period_frames(48000.0, 61, 0.0)).abs() < 1e-9);
        let period = pitch_period_frames(44100.0, 57, 0.0);
        assert_eq!(snap_to_period(1000, period), (10.0 * period).round_ties_even() as i64);
        assert_eq!(snap_to_period(40, period), 0);
        assert_eq!(snap_to_period(60, period), 100);
    }

    #[test]
    fn grid_slicing() {
        let sec = seconds_base();
        assert!((slice_step(&sec, 0) - 0.2).abs() < 1e-12);
        assert_eq!(slice_step(&sec, 1), 2.0);
        assert_eq!(slice_step(&sec, 2), 2.0); // (no large: medium)
        assert_eq!(slice_step(&beats_base(16, 4), 2), 4.0);
        // markers from the start, every step, while ≤ the end (inclusive)
        let pos = grid_slice_positions(100, 400, 100.0);
        assert_eq!(pos.len(), 4);
        assert_eq!((pos[0], pos[pos.len() - 1]), (100, 400));
        assert!(grid_slice_positions(0, 10, 0.0).is_empty());
        // a 2-second sample: medium grid-slicing over the whole
        let mut d = ae::Document::new();
        d.audio.sample_rate = 1000.0;
        d.audio.channels = vec![vec![0.0f32; 2000]];
        ae::add_marker(&mut d, 500, "old");
        ae::add_region(&mut d, ae::Range::new(100, 300), "keep");
        let frames = d.audio.frames();
        let n = grid_slice(&mut d, 0, frames - 1, slice_step(&sec, 1) * frames_per_unit(false, 1000.0, 0.0));
        assert_eq!(n, 2);
        let plain = d.markers.iter().filter(|m| !m.is_region()).count();
        let regions = d.markers.iter().filter(|m| m.is_region()).count();
        assert_eq!((plain, regions), (2, 1));
        assert!(d.markers.iter().all(|m| m.name != "old"));
    }

    #[test]
    fn scrub_speed_and_text() {
        // a press starts paused; 40 px right = normal speed forward; left goes backward; held in ±16
        let mut s = scrub_speed(0.0, 40.0, 1.0);
        assert!((s - 1.0).abs() < 1e-12);
        s = scrub_speed(s, -80.0, 1.0);
        assert!((s + 1.0).abs() < 1e-12);
        assert_eq!(scrub_speed(0.0, 10000.0, 1.0), 16.0);
        assert_eq!(scrub_speed(0.0, -10000.0, 1.0), -16.0);
        assert!((scrub_speed(0.0, 40.0, 2.0) - 0.5).abs() < 1e-12);
        assert_eq!(scrub_text(0.0), "Paused");
        assert!(scrub_text(1.25).contains("1.2 x") || scrub_text(1.25).contains("1.3 x"));
        assert!(scrub_text(-2.0).contains("2.0 x"));
        assert_ne!(scrub_text(-2.0), scrub_text(2.0));
    }

    #[test]
    fn note_names_and_pitch_regions() {
        assert_eq!(region_note_name(60), "C5");
        assert_eq!(region_note_name(69), "A5");
        assert_eq!(region_note_name(0), "C0");
        assert_eq!(region_note_name(61), "C#5");
        // segments → named regions; out-of-range pitches skipped; every old marker goes
        let mut d = ae::Document::new();
        d.audio.sample_rate = 1000.0;
        d.audio.channels = vec![vec![0.0f32; 1000]];
        ae::add_marker(&mut d, 10, "");
        let n = pitch_regions(
            &mut d,
            &[
                PitchSegment { start: 0, end: 400, pitch: 69.2 },
                PitchSegment { start: 400, end: 900, pitch: 71.6 },
                PitchSegment { start: 900, end: 950, pitch: -3.0 },
            ],
        );
        assert_eq!(n, 2);
        assert_eq!(d.markers.len(), 2);
        assert_eq!((d.markers[0].name.as_str(), d.markers[0].start, d.markers[0].end), ("A5", 0, 400));
        assert_eq!((d.markers[1].name.as_str(), d.markers[1].start), ("C6", 400));
    }
}
