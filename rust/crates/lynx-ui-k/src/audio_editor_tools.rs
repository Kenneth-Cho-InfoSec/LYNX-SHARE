//! The audio editor's tool windows: tool titles, the `CurveEditor` point/tension editing state machine and
//! geometry, and the pure-logic spectrum/pitch/match-EQ helpers.
//!
//! Port of the non-drawing logic of `src/ui/AudioEditorTools.cpp` / `AudioEditorTools.h`. JUCE widgets and
//! painting stay with the host.

use lynx_engine::audio_edit::{conform, spectrogram, Audio, EnvPoint, Envelope, Range};
use lynx_engine::audio_edit_tools::{curve_frequency, curve_position, NoiseProfile};

/// The audio editor tools (`lynx::audiotools::Tool`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
#[repr(i32)]
pub enum Tool {
    Amp = 0,
    Equalize = 1,
    MatchSpectrum = 2,
    Blur = 3,
    Reverb = 4,
    Denoise = 5,
    VocalDenoise = 6,
    Claw = 7,
    DrumStretch = 8,
    LoopTuner = 9,
    ScaleLevels = 10,
    Decimate = 11,
    EnvFilter = 12,
    SmoothUp = 13,
    CreateSequence = 14,
    PasteSpectral = 15,
    Stretch = 16,
    Deverb = 17,
}

impl Tool {
    pub const ALL: [Tool; 18] = [
        Tool::Amp,
        Tool::Equalize,
        Tool::MatchSpectrum,
        Tool::Blur,
        Tool::Reverb,
        Tool::Denoise,
        Tool::VocalDenoise,
        Tool::Claw,
        Tool::DrumStretch,
        Tool::LoopTuner,
        Tool::ScaleLevels,
        Tool::Decimate,
        Tool::EnvFilter,
        Tool::SmoothUp,
        Tool::CreateSequence,
        Tool::PasteSpectral,
        Tool::Stretch,
        Tool::Deverb,
    ];

    pub fn from_index(index: i32) -> Option<Self> {
        Self::ALL.get(index as usize).copied()
    }
}

/// English title for each tool (`lynx::audiotools::toolTitle`).
pub fn tool_title(tool: Tool) -> &'static str {
    match tool {
        Tool::Amp => "Amp",
        Tool::Equalize => "Equalizer",
        Tool::MatchSpectrum => "Match spectrum",
        Tool::Blur => "Blur",
        Tool::Reverb => "Convolution reverb",
        Tool::Denoise => "Clean up (denoise)",
        Tool::VocalDenoise => "Vocal denoiser",
        Tool::Claw => "Claw machine",
        Tool::DrumStretch => "Drum(loop) stretcher",
        Tool::LoopTuner => "Loop tuner",
        Tool::ScaleLevels => "Level scaling",
        Tool::Decimate => "Decimate points",
        Tool::EnvFilter => "Envelope filter",
        Tool::SmoothUp => "Smooth up",
        Tool::CreateSequence => "Create sequence",
        Tool::PasteSpectral => "Paste mix (spectral)",
        Tool::Stretch => "Time stretcher / pitch shifter",
        Tool::Deverb => "Deverb",
    }
}

// --- CurveEditor geometry & editing ----------------------------------------------------------------------------

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CurveAxis {
    Time,
    Frequency,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Rect {
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub h: f32,
}

impl Rect {
    pub fn right(&self) -> f32 {
        self.x + self.w
    }

    pub fn bottom(&self) -> f32 {
        self.y + self.h
    }
}

/// The drawing area inside a `width` x `height` `CurveEditor` (`CurveEditor::plotArea`).
pub fn plot_area(width: f32, height: f32, axis: CurveAxis) -> Rect {
    let x = 6.0;
    let y = 6.0;
    let w = (width - 12.0).max(0.0);
    let bottom_trim = if axis == CurveAxis::Frequency { 12.0 } else { 0.0 };
    let h = (height - 12.0 - bottom_trim).max(0.0);
    Rect { x, y, w, h }
}

/// Maps normalised curve coordinates `(x, y)` in `[0, 1]` to screen coordinates in `area`.
pub fn to_screen(area: Rect, x: f64, y: f64) -> (f32, f32) {
    (area.x + (x as f32) * area.w, area.bottom() - (y as f32) * area.h)
}

/// Maps screen coordinates `p` in `area` to normalised curve coordinates clamped to `[0, 1]`.
pub fn from_screen(area: Rect, p: (f32, f32)) -> (f64, f64) {
    let x = (((p.0 - area.x) / area.w) as f64).clamp(0.0, 1.0);
    let y = (((area.bottom() - p.1) / area.h) as f64).clamp(0.0, 1.0);
    (x, y)
}

fn dist(a: (f32, f32), b: (f32, f32)) -> f32 {
    let dx = a.0 - b.0;
    let dy = a.1 - b.1;
    (dx * dx + dy * dy).sqrt()
}

/// Frequency axis grid tick x-positions and labels (`"20k"`, `"500"`, etc.), ordered from high to low frequency
/// with at least 30 px spacing.
pub fn freq_grid_ticks(area: Rect, freq_scale: f64, sample_rate: f64) -> Vec<(f32, String)> {
    const FREQS: [f64; 10] = [
        20000.0, 15000.0, 10000.0, 5000.0, 2000.0, 1000.0, 500.0, 200.0, 100.0, 50.0,
    ];
    let mut ticks = Vec::new();
    let mut last_label = 1.0e9_f32;
    for hz in FREQS {
        if hz >= sample_rate * 0.5 {
            continue;
        }
        let x = area.x + (curve_position(hz, freq_scale, sample_rate) as f32) * area.w;
        if last_label - x < 30.0 {
            continue;
        }
        last_label = x;
        let label = if hz >= 1000.0 {
            format!("{}k", (hz / 1000.0).round() as i32)
        } else {
            format!("{}", hz as i32)
        };
        ticks.push((x, label));
    }
    ticks
}

/// Non-drawing state and mouse interaction logic of `CurveEditor`.
#[derive(Clone, Debug)]
pub struct CurveEditorState {
    pub envelope: Envelope,
    pub axis: CurveAxis,
    pub freq_scale: f64,
    pub sample_rate: f64,
    pub centre_line: bool,
    pub background: Vec<f32>,
    pub dragging: Option<usize>,
    pub bending: Option<usize>,
    pub bend_start_y: f32,
    pub bend_start_tension: f32,
    pub changed: bool,
    pub hover: (f32, f32),
}

impl Default for CurveEditorState {
    fn default() -> Self {
        Self {
            envelope: Envelope::default(),
            axis: CurveAxis::Time,
            freq_scale: 1.0,
            sample_rate: 44100.0,
            centre_line: false,
            background: Vec::new(),
            dragging: None,
            bending: None,
            bend_start_y: 0.0,
            bend_start_tension: 0.0,
            changed: false,
            hover: (0.0, 0.0),
        }
    }
}

impl CurveEditorState {
    /// Index of the point within 7 px of `p`, if any (`CurveEditor::hitPoint`).
    pub fn hit_point(&self, area: Rect, p: (f32, f32)) -> Option<usize> {
        let mut best = None;
        let mut best_d = 7.0_f32;
        for (i, pt) in self.envelope.points.iter().enumerate() {
            let d = dist(to_screen(area, pt.x, pt.y), p);
            if d < best_d {
                best_d = d;
                best = Some(i);
            }
        }
        best
    }

    /// Index of the segment's end point whose hollow tension handle is within 6 px of `p` (`CurveEditor::hitHandle`).
    pub fn hit_handle(&self, area: Rect, p: (f32, f32)) -> Option<usize> {
        for i in 1..self.envelope.points.len() {
            let a = self.envelope.points[i - 1];
            let b = self.envelope.points[i];
            if to_screen(area, b.x, b.y).0 - to_screen(area, a.x, a.y).0 < 14.0 {
                continue;
            }
            let mx = 0.5 * (a.x + b.x);
            if dist(to_screen(area, mx, self.envelope.at(mx)), p) < 6.0 {
                return Some(i);
            }
        }
        None
    }

    /// Handles `mouseDown`. Returns `true` if `envelope` was modified immediately.
    pub fn mouse_down(&mut self, area: Rect, p: (f32, f32), is_popup: bool, is_alt: bool) -> bool {
        self.changed = false;
        let hit = self.hit_point(area, p);
        if let Some(idx) = hit {
            if is_popup || is_alt {
                if self.envelope.points.len() > 1 {
                    self.envelope.points.remove(idx);
                    self.changed = true;
                }
                return self.changed;
            }
        }
        if hit.is_none() {
            if let Some(h) = self.hit_handle(area, p) {
                if h > 0 {
                    if is_popup {
                        self.envelope.points[h].tension = 0.0;
                        self.changed = true;
                        return true;
                    }
                    self.bending = Some(h);
                    self.bend_start_y = p.1;
                    self.bend_start_tension = self.envelope.points[h].tension;
                    return false;
                }
            }
        }
        if let Some(idx) = hit {
            self.dragging = Some(idx);
        } else {
            let (x, y) = from_screen(area, p);
            let idx = self.envelope.insert(x, y, 0.0);
            self.dragging = Some(idx);
            self.changed = true;
        }
        self.changed
    }

    /// Handles `mouseDrag`. Returns `true` if `envelope` was modified.
    pub fn mouse_drag(&mut self, area: Rect, p: (f32, f32), is_shift: bool) -> bool {
        self.hover = p;
        if let Some(b) = self.bending {
            if b > 0 && b < self.envelope.points.len() {
                let rising = self.envelope.points[b].y >= self.envelope.points[b - 1].y;
                let delta = (p.1 - self.bend_start_y) / 120.0 * if rising { 1.0 } else { -1.0 };
                self.envelope.points[b].tension = (self.bend_start_tension + delta).clamp(-1.0, 1.0);
                self.changed = true;
                return true;
            }
        }
        let Some(d) = self.dragging else {
            return false;
        };
        if d >= self.envelope.points.len() {
            return false;
        }
        let (mut x, y) = from_screen(area, p);
        let lo = if d > 0 { self.envelope.points[d - 1].x } else { 0.0 };
        let hi = if d + 1 < self.envelope.points.len() {
            self.envelope.points[d + 1].x
        } else {
            1.0
        };
        x = x.clamp(lo, hi);
        if is_shift {
            x = self.envelope.points[d].x;
        }
        self.envelope.points[d].x = x;
        self.envelope.points[d].y = y;
        self.changed = true;
        true
    }

    /// Handles `mouseUp`. Returns `true` if the gesture committed at least one change.
    pub fn mouse_up(&mut self) -> bool {
        self.dragging = None;
        self.bending = None;
        let committed = self.changed;
        self.changed = false;
        committed
    }

    /// Handles `mouseDoubleClick`. Straightens the segment ending at the hit point.
    pub fn mouse_double_click(&mut self, area: Rect, p: (f32, f32)) -> bool {
        if let Some(hit) = self.hit_point(area, p) {
            self.envelope.points[hit].tension = 0.0;
            return true;
        }
        false
    }

    /// Samples the curve in screen coordinates across `area` (for host path rendering).
    pub fn sample_curve(&self, area: Rect) -> Vec<(f32, f32)> {
        if self.envelope.points.is_empty() {
            return Vec::new();
        }
        let steps = (area.w as i32).max(2);
        let mut out = Vec::with_capacity((steps + 1) as usize);
        for i in 0..=steps {
            let x = (i as f64) / (steps as f64);
            out.push(to_screen(area, x, self.envelope.at(x)));
        }
        out
    }
}

// --- Pure-logic audio analysis helpers -------------------------------------------------------------------------

/// The selection's average spectrum per curve column (`0..1` = `-90..0` dB), for the EQ's background
/// (`ToolPanel::spectrumBackground`).
pub fn spectrum_background(audio: &Audio, range: Range, freq_scale: f64) -> Vec<f32> {
    let mut out = vec![0.0_f32; 256];
    if audio.empty() || range.start >= range.end {
        return out;
    }
    let s = spectrogram(audio, range, 48, 4096);
    if s.columns == 0 || s.bins <= 0 {
        return out;
    }
    let bins = s.bins as usize;
    let mut mean = vec![0.0_f64; bins];
    for c in 0..s.columns {
        for b in 0..s.bins {
            mean[b as usize] += 10.0_f64.powf((s.at(c, b) as f64) / 10.0);
        }
    }
    let n = out.len();
    for (i, slot) in out.iter_mut().enumerate() {
        let hz = curve_frequency((i as f64) / ((n - 1) as f64), freq_scale, audio.sample_rate);
        let bin = ((hz / (audio.sample_rate * 0.5) * (s.bins as f64)).round() as i32).clamp(0, s.bins - 1) as usize;
        let db = 10.0 * (mean[bin] / (s.columns as f64) + 1.0e-12).log10();
        *slot = ((db + 90.0) / 90.0).clamp(0.0, 1.0) as f32;
    }
    out
}

/// Converts a `NoiseProfile` into a 256-column curve background (`0..1` = `-120..0` dB)
/// (`ToolPanel::refreshProfileBackground`). Returns `None` if `profile` is not valid.
pub fn profile_background(profile: &NoiseProfile, freq_scale: f64) -> Option<Vec<f32>> {
    if !profile.valid() || profile.sample_rate <= 0.0 {
        return None;
    }
    let bins = profile.magnitude.len() as i32;
    let mut out = vec![0.0_f32; 256];
    let n = out.len();
    for (i, slot) in out.iter_mut().enumerate() {
        let hz = curve_frequency((i as f64) / ((n - 1) as f64), freq_scale, profile.sample_rate);
        let bin = ((hz / profile.sample_rate * (profile.fft_size as f64)).round() as i32).clamp(0, bins - 1) as usize;
        let db = 20.0 * ((profile.magnitude[bin] as f64) * 2.0 / ((profile.fft_size as f64) * 0.5) + 1.0e-12).log10();
        *slot = ((db + 120.0) / 120.0).clamp(0.0, 1.0) as f32;
    }
    Some(out)
}

/// Autocorrelation (NSDF) fundamental frequency detector over the middle 100 ms of `range` (`40..1000` Hz)
/// (`ToolPanel::detectFundamental`). Returns `0.0` when no clear pitch is found.
pub fn detect_fundamental(audio: &Audio, range: Range) -> f64 {
    if audio.empty() || audio.sample_rate <= 0.0 {
        return 0.0;
    }
    let sr = audio.sample_rate;
    let mid = (range.start + range.end) / 2;
    let half = (0.05 * sr) as i64;
    let from = (mid - half).max(0);
    let to = (mid + half).min(audio.frames());
    let lo = (sr / 1000.0) as usize;
    let hi = (sr / 40.0) as usize;
    if to - from < (2 * hi) as i64 {
        return 0.0;
    }
    let len = (to - from) as usize;
    let mut x = vec![0.0_f64; len];
    for i in from..to {
        let idx = (i - from) as usize;
        for ch in &audio.channels {
            x[idx] += ch[i as usize] as f64;
        }
    }
    let mut e0 = 0.0_f64;
    for i in 0..(len - hi) {
        e0 += x[i] * x[i];
    }
    if e0 <= 1.0e-12 {
        return 0.0;
    }
    let mut nsdf = vec![0.0_f64; hi + 1];
    for l in lo..=hi {
        let mut acc = 0.0_f64;
        let mut e = 0.0_f64;
        for i in 0..(len - hi) {
            acc += x[i] * x[i + l];
            e += x[i] * x[i] + x[i + l] * x[i + l];
        }
        nsdf[l] = if e > 0.0 { 2.0 * acc / e } else { 0.0 };
    }
    let best = nsdf.iter().copied().fold(f64::NEG_INFINITY, f64::max);
    if best < 0.5 {
        return 0.0;
    }
    for l in (lo + 1)..hi {
        if nsdf[l] >= 0.8 * best && nsdf[l] >= nsdf[l - 1] && nsdf[l] >= nsdf[l + 1] {
            let a = nsdf[l - 1];
            let b = nsdf[l];
            let c = nsdf[l + 1];
            let d = a - 2.0 * b + c;
            let shift = if d.abs() > 1.0e-12 { 0.5 * (a - c) / d } else { 0.0 };
            return sr / ((l as f64) + shift);
        }
    }
    0.0
}

/// Match spectrum: the 48-point EQ curve that moves `audio`'s long-term spectrum in `range` to `reference`'s
/// (1/3-octave bands, median-centred, clamped to `±18` dB) (`ToolPanel::matchCurve`).
pub fn match_curve(audio: &Audio, range: Range, reference: &Audio, freq_scale: f64) -> Envelope {
    let ref_conformed = conform(reference, audio.num_channels() as i32, audio.sample_rate);
    let spectrum = |a: &Audio, rr: Range| -> Vec<f64> {
        let s = spectrogram(a, rr, 64, 8192);
        let mut m = vec![0.0_f64; s.bins.max(0) as usize];
        for c in 0..s.columns {
            for b in 0..s.bins {
                m[b as usize] += 10.0_f64.powf((s.at(c, b) as f64) / 10.0);
            }
        }
        m
    };
    let mine = spectrum(audio, range);
    let theirs = spectrum(&ref_conformed, Range { start: 0, end: ref_conformed.frames() });
    let bins = mine.len() as i32;
    if bins <= 1 || theirs.len() != mine.len() || audio.sample_rate <= 0.0 {
        return Envelope::default();
    }
    const POINTS: usize = 48;
    let mut db = vec![0.0_f64; POINTS];
    let lo_factor = 2.0_f64.powf(-1.0 / 6.0);
    let hi_factor = 2.0_f64.powf(1.0 / 6.0);
    for (i, slot) in db.iter_mut().enumerate() {
        let x = (i as f64) / ((POINTS - 1) as f64);
        let hz = curve_frequency(x, freq_scale, audio.sample_rate);
        let b0 = ((hz * lo_factor / (audio.sample_rate * 0.5) * (bins as f64)) as i32).clamp(1, bins - 1);
        let b1 = ((hz * hi_factor / (audio.sample_rate * 0.5) * (bins as f64)) as i32).clamp(b0, bins - 1);
        let mut a = 0.0_f64;
        let mut b = 0.0_f64;
        for k in b0..=b1 {
            a += mine[k as usize];
            b += theirs[k as usize];
        }
        *slot = (10.0 * ((b + 1.0e-20) / (a + 1.0e-20)).log10()).clamp(-18.0, 18.0);
    }
    let mut sorted = db.clone();
    sorted.sort_by(|a, b| a.partial_cmp(b).unwrap_or(std::cmp::Ordering::Equal));
    let median = sorted[POINTS / 2];
    let mut env = Envelope::default();
    for (i, &val) in db.iter().enumerate() {
        let d = (val - median).clamp(-18.0, 18.0);
        let y = if d >= 0.0 {
            0.5 + d / 36.0
        } else {
            0.5 * (10.0_f64.powf(d / 20.0)).sqrt()
        };
        env.points.push(EnvPoint {
            x: (i as f64) / ((POINTS - 1) as f64),
            y,
            tension: 0.0,
        });
    }
    env
}

#[cfg(test)]
mod tests {
    use super::*;
    use lynx_engine::audio_edit_tools::acquire_noise_profile;
    use std::f64::consts::TAU;

    fn sine_audio(hz: f64, sr: f64, seconds: f64, amp: f32) -> Audio {
        let frames = (sr * seconds) as usize;
        let mut ch = Vec::with_capacity(frames);
        for i in 0..frames {
            ch.push(amp * ((TAU * hz * (i as f64) / sr).sin() as f32));
        }
        Audio {
            sample_rate: sr,
            channels: vec![ch],
        }
    }

    #[test]
    fn tool_titles_and_indices() {
        assert_eq!(Tool::ALL.len(), 18);
        assert_eq!(tool_title(Tool::Amp), "Amp");
        assert_eq!(tool_title(Tool::Equalize), "Equalizer");
        assert_eq!(tool_title(Tool::Deverb), "Deverb");
        for (i, &t) in Tool::ALL.iter().enumerate() {
            assert_eq!(Tool::from_index(i as i32), Some(t));
            assert!(!tool_title(t).is_empty());
        }
        assert_eq!(Tool::from_index(-1), None);
        assert_eq!(Tool::from_index(18), None);
    }

    #[test]
    fn curve_editor_geometry_and_ticks() {
        let time_area = plot_area(212.0, 112.0, CurveAxis::Time);
        assert_eq!(time_area, Rect { x: 6.0, y: 6.0, w: 200.0, h: 100.0 });
        let freq_area = plot_area(212.0, 112.0, CurveAxis::Frequency);
        assert_eq!(freq_area, Rect { x: 6.0, y: 6.0, w: 200.0, h: 88.0 });

        assert_eq!(to_screen(time_area, 0.0, 0.0), (6.0, 106.0));
        assert_eq!(to_screen(time_area, 1.0, 1.0), (206.0, 6.0));
        let (x, y) = from_screen(time_area, (106.0, 56.0));
        assert!((x - 0.5).abs() < 1e-6 && (y - 0.5).abs() < 1e-6);

        let ticks = freq_grid_ticks(freq_area, 1.0, 44100.0);
        assert!(!ticks.is_empty());
        assert_eq!(ticks[0].1, "20k");
        for w in ticks.windows(2) {
            assert!(w[0].0 - w[1].0 >= 30.0);
        }
    }

    #[test]
    fn curve_editor_point_and_tension_editing() {
        let area = plot_area(312.0, 112.0, CurveAxis::Time);
        let mut ed = CurveEditorState {
            envelope: Envelope::flat(0.5),
            ..CurveEditorState::default()
        };

        // Click on an empty spot (away from the tension handle at the middle) adds a point and starts dragging.
        let mid = to_screen(area, 0.25, 0.5);
        assert!(ed.mouse_down(area, mid, false, false));
        assert_eq!(ed.envelope.points.len(), 3);
        assert_eq!(ed.dragging, Some(1));

        // Dragging clamps between neighbours (0.0 .. 1.0) and updates y.
        let drag_to = to_screen(area, 0.25, 0.8);
        assert!(ed.mouse_drag(area, drag_to, false));
        assert!((ed.envelope.points[1].x - 0.25).abs() < 1e-3);
        assert!((ed.envelope.points[1].y - 0.8).abs() < 1e-3);

        // Shift drag locks x.
        let shift_to = to_screen(area, 0.75, 0.2);
        assert!(ed.mouse_drag(area, shift_to, true));
        assert!((ed.envelope.points[1].x - 0.25).abs() < 1e-3);
        assert!((ed.envelope.points[1].y - 0.2).abs() < 1e-3);
        assert!(ed.mouse_up());

        // Hollow handle between points 0 and 1 bends tension.
        let h_pos = to_screen(area, 0.125, ed.envelope.at(0.125));
        assert!(!ed.mouse_down(area, h_pos, false, false));
        assert_eq!(ed.bending, Some(1));
        assert!(ed.mouse_drag(area, (h_pos.0, h_pos.1 + 60.0), false));
        assert!(ed.envelope.points[1].tension.abs() > 0.1);
        assert!(ed.mouse_up());

        // Right-click on handle straightens it.
        let h_pos2 = to_screen(area, 0.125, ed.envelope.at(0.125));
        assert!(ed.mouse_down(area, h_pos2, true, false));
        assert_eq!(ed.envelope.points[1].tension, 0.0);

        // Double-click on point straightens it.
        ed.envelope.points[1].tension = 0.7;
        let pt1 = to_screen(area, ed.envelope.points[1].x, ed.envelope.points[1].y);
        assert!(ed.mouse_double_click(area, pt1));
        assert_eq!(ed.envelope.points[1].tension, 0.0);

        // Alt+click deletes point (until 1 point remains).
        assert!(ed.mouse_down(area, pt1, false, true));
        assert_eq!(ed.envelope.points.len(), 2);
    }

    #[test]
    fn detect_fundamental_finds_440_hz_sine() {
        let audio = sine_audio(440.0, 44100.0, 0.25, 0.5);
        let r = Range { start: 0, end: audio.frames() };
        let f0 = detect_fundamental(&audio, r);
        assert!((f0 - 440.0).abs() < 1.0, "expected ~440 Hz, got {f0}");

        let silent = Audio {
            sample_rate: 44100.0,
            channels: vec![vec![0.0; 11025]],
        };
        assert_eq!(detect_fundamental(&silent, Range { start: 0, end: 11025 }), 0.0);
    }

    #[test]
    fn spectrum_and_profile_backgrounds_and_match_curve() {
        let low = sine_audio(220.0, 44100.0, 0.5, 0.5);
        let high = sine_audio(4000.0, 44100.0, 0.5, 0.5);
        let r = Range { start: 0, end: low.frames() };

        let bg = spectrum_background(&low, r, 1.0);
        assert_eq!(bg.len(), 256);
        assert!(bg.iter().any(|&v| v > 0.5));

        let prof = acquire_noise_profile(&low, r, 1024);
        let pbg = profile_background(&prof, 1.0).expect("valid profile");
        assert_eq!(pbg.len(), 256);

        let curve = match_curve(&low, r, &high, 1.0);
        assert_eq!(curve.points.len(), 48);
        let x_low = curve_position(220.0, 1.0, 44100.0);
        let x_high = curve_position(4000.0, 1.0, 44100.0);
        assert!(curve.at(x_high) > curve.at(x_low));
    }
}
