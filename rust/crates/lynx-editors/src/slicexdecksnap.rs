//! Port of `src/core/SlicexDeckSnap.h`: Slicex's deck Snap menu (round 190jd; live check 190iw Q2, the magnet
//! button of the deck toolbar): a radio list
//!   Snap to grid (1, the default) · Snap to regions (2) · Snap to samples (3) · Snap to zero-crossing (4) ·
//!   Snap to pitch period (5)
//! (the digits are its shortcuts). It acts on the deck's selection edges; a region tag still moves by the mouse's
//! distance exactly (REA_rodada190ac §2). Alt held: no snap while dragging (LYNX; FL's Alt-bypass convention).
//!
//! What each mode does here:
//!  - grid: the selection follows the mouse to the pixel. FL's deck draws no beat grid, and its own selection drags with
//!    "Snap to grid" on (the default) came out unsnapped, to the pixel (REA_rodada190aj §2, aj_4 / aj_12…20): kept so;
//!  - regions: the nearest region start or end within 12 px (as LYNX's Edison);
//!  - samples: whole samples;
//!  - zero-crossing: the nearest frame where the (mono sum of the) wave changes sign;
//!  - pitch period: the nearest rising zero crossing (where a period of a pitched sound starts), looked for within the
//!    local pitch period (autocorrelation, 40 Hz…1 kHz); without a pitch, the nearest zero crossing. FL's own period
//!    detector is not decoded: this is the closest honest behaviour.
//! The last four were not measured in FL's deck (the manual: the Snap menu acts on selections).

/// The deck's Snap modes, in FL menu order (grid is the default).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DeckSnap {
    Grid = 0,
    Regions,
    Samples,
    ZeroCrossing,
    PitchPeriod,
}

/// FL's menu has five modes.
pub const DECK_SNAP_COUNT: i32 = 5;

/// A mono reader of the deck's sample (left, right or null = mono).
///
/// Where the C++ holds raw pointers, the port holds slices; a slice shorter than `frames` reads as 0 beyond its
/// end instead of reading out of bounds (the C++ would be undefined there).
#[derive(Clone, Copy, Debug)]
pub struct DeckWave<'a> {
    pub left: Option<&'a [f32]>,
    pub right: Option<&'a [f32]>,
    pub frames: i64,
    pub sample_rate: f64,
}

impl<'a> DeckWave<'a> {
    pub fn new(left: Option<&'a [f32]>, right: Option<&'a [f32]>, frames: i64, sample_rate: f64) -> Self {
        Self { left, right, frames, sample_rate }
    }

    /// The sample at frame `i`: the sum of both channels when a right channel is present, else the left (mono).
    pub fn at(&self, i: i64) -> f32 {
        let get = |ch: Option<&[f32]>| -> f32 {
            ch.and_then(|s| s.get(i as usize).copied()).unwrap_or(0.0)
        };
        if self.right.is_some() {
            get(self.left) + get(self.right)
        } else {
            get(self.left)
        }
    }
}

impl Default for DeckWave<'_> {
    fn default() -> Self {
        Self { left: None, right: None, frames: 0, sample_rate: 44100.0 }
    }
}

/// A crossing "at i": the sign changes between i − 1 and i (or the sample is exactly 0); rising: from below 0 to 0 or above.
pub fn crosses_at(w: &DeckWave, i: i64, rising_only: bool) -> bool {
    if i <= 0 || i >= w.frames {
        return i == 0 || i == w.frames;
    }
    let a = w.at(i - 1);
    let b = w.at(i);
    if rising_only {
        a < 0.0 && b >= 0.0
    } else {
        b == 0.0 || (a < 0.0) != (b < 0.0)
    }
}

/// The nearest crossing within `radius` frames; `frame` itself when there is none.
pub fn nearest_crossing(w: &DeckWave, frame_in: i64, radius: i64, rising_only: bool) -> i64 {
    if w.left.is_none() || w.frames < 2 {
        return frame_in;
    }
    let frame = frame_in.clamp(0, w.frames);
    let mut d = 0;
    while d <= radius {
        if frame - d >= 0 && crosses_at(w, frame - d, rising_only) {
            return frame - d;
        }
        if frame + d <= w.frames && crosses_at(w, frame + d, rising_only) {
            return frame + d;
        }
        d += 1;
    }
    frame
}

/// The local pitch period around `at` in frames (normalised autocorrelation over ~23 ms, lags for 40 Hz…1 kHz,
/// every 2nd frame); 0 = no clear pitch.
pub fn local_pitch_period(w: &DeckWave, at: i64) -> i64 {
    if w.left.is_none() || w.frames < 64 {
        return 0;
    }
    let sr = if w.sample_rate > 0.0 { w.sample_rate } else { 44100.0 };
    let lo = (sr / 1000.0) as i64;
    let lo = lo.max(2);
    let hi = (sr / 40.0) as i64;
    let span = (sr * 0.023) as i64;
    let from = (at - span / 2).clamp(0, (w.frames - span - hi).max(0));
    if from + span + hi > w.frames {
        return 0;
    }
    let mut energy = 0.0f64;
    let mut i = 0;
    while i < span {
        let v = w.at(from + i) as f64;
        energy += v * v;
        i += 2;
    }
    if energy <= 1.0e-9 {
        return 0;
    }
    let mut best = 0.0f64;
    let mut lag = 0i64;
    let mut l = lo;
    while l <= hi {
        let mut acc = 0.0f64;
        let mut e2 = 0.0f64;
        let mut i = 0;
        while i < span {
            let a = w.at(from + i) as f64;
            let b = w.at(from + i + l) as f64;
            acc += a * b;
            e2 += b * b;
            i += 2;
        }
        let r = if e2 > 0.0 { acc / (energy * e2).sqrt() } else { 0.0 };
        if r > best + 1.0e-6 {
            best = r;
            lag = l;
        }
        l += 1;
    }
    if best > 0.6 { lag } else { 0 }
}

/// Where a dragged selection edge lands. `region_edges`: frames of the region starts / ends; `frames_per_pixel`:
/// the zoom shown.
pub fn snap_deck_frame(mode: DeckSnap, frame: f64, w: &DeckWave, frames_per_pixel: f64, region_edges: &[i64]) -> f64 {
    let px = if frames_per_pixel > 0.0 { frames_per_pixel } else { 1.0 };
    match mode {
        DeckSnap::Grid => frame, // (FL: to the pixel, see above)
        DeckSnap::Regions => {
            let mut best = frame;
            let mut best_px = 12.0;
            for &e in region_edges {
                let d = ((e as f64) - frame).abs() / px;
                if d <= best_px {
                    best = e as f64;
                    best_px = d;
                }
            }
            best
        }
        DeckSnap::Samples => frame.round(),
        DeckSnap::ZeroCrossing => {
            let f = frame.round() as i64; // std::llround: half away from zero, as f64::round
            nearest_crossing(w, f, (8.0f64.max(px * 6.0)) as i64, false) as f64
        }
        DeckSnap::PitchPeriod => {
            let f = frame.round() as i64;
            let period = local_pitch_period(w, f);
            if period > 0 {
                return nearest_crossing(w, f, period, true) as f64;
            }
            nearest_crossing(w, f, (8.0f64.max(px * 6.0)) as i64, false) as f64
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    // Livefix190jdATests.inc `livefix190jd_slicex_deck_snap_modes`: a 441 Hz sine at 44.1 kHz — a period of
    // 100 frames, rising crossings at 0, 100, 200 …, falling ones at 50, 150 …
    fn sine441() -> Vec<f32> {
        (0..44100)
            .map(|i| 0.5f32 * (6.283185307179586 * 441.0 * i as f64 / 44100.0).sin() as f32)
            .collect()
    }

    #[test]
    fn deck_snap_modes_match_cpp_test() {
        // FL's menu: five modes, grid first (the default)
        assert_eq!(DECK_SNAP_COUNT, 5);
        assert_eq!(DeckSnap::Grid as i32, 0);
        assert_eq!(DeckSnap::PitchPeriod as i32, 4);

        let s = sine441();
        let w = DeckWave::new(Some(&s), None, s.len() as i64, 44100.0);
        let edges = [1000, 5000];

        // grid: to the pixel, as FL's measured deck drags (REA_rodada190aj §2)
        assert_eq!(snap_deck_frame(DeckSnap::Grid, 1234.4, &w, 4.0, &edges), 1234.4);
        // samples: whole frames only
        assert_eq!(snap_deck_frame(DeckSnap::Samples, 1234.4, &w, 4.0, &edges), 1234.0);
        // zero-crossing: the nearest one either way (1250, falling)
        assert!((snap_deck_frame(DeckSnap::ZeroCrossing, 1234.0, &w, 4.0, &edges) - 1250.0).abs() <= 1.0);
        // pitch period: the nearest rising one (1200), the period found by the autocorrelation
        assert!((local_pitch_period(&w, 1234) - 100).abs() <= 1);
        assert!((snap_deck_frame(DeckSnap::PitchPeriod, 1234.0, &w, 4.0, &edges) - 1200.0).abs() <= 1.0);
        // regions: an edge within 12 px
        assert_eq!(snap_deck_frame(DeckSnap::Regions, 1100.0, &w, 10.0, &edges), 1000.0);
        assert_eq!(snap_deck_frame(DeckSnap::Regions, 1200.0, &w, 10.0, &edges), 1200.0);
        // silence has no pitch
        let quiet = vec![0.0f32; 44100];
        let q = DeckWave::new(Some(&quiet), None, quiet.len() as i64, 44100.0);
        assert_eq!(local_pitch_period(&q, 2000), 0);
    }

    #[test]
    fn crosses_at_edges_and_sign_changes() {
        // hand wave: - + - 0 + ...
        let s = [-1.0f32, 1.0, -1.0, 0.0, 1.0, 1.0];
        let w = DeckWave::new(Some(&s), None, s.len() as i64, 44100.0);
        // i <= 0 or i >= frames counts only the two ends themselves
        assert!(crosses_at(&w, 0, false));
        assert!(crosses_at(&w, 6, false));
        assert!(!crosses_at(&w, -1, false));
        assert!(!crosses_at(&w, 7, false));
        // rising: -1 -> +1 at 1, and -1 -> 0 at 3; not +1 -> -1 at 2
        assert!(crosses_at(&w, 1, true));
        assert!(!crosses_at(&w, 2, true));
        assert!(crosses_at(&w, 3, true));
        // either direction: +1 -> -1 at 2, landing on 0 at 3
        assert!(crosses_at(&w, 2, false));
        assert!(crosses_at(&w, 3, false));
        assert!(!crosses_at(&w, 5, false));
    }

    #[test]
    fn nearest_crossing_without_a_wave_stays() {
        let empty = DeckWave::default();
        assert_eq!(nearest_crossing(&empty, 123, 100, false), 123);
        assert_eq!(local_pitch_period(&empty, 123), 0);
        // a too-short wave has no pitch, and (frames < 2) no crossing search
        let tiny = [0.5f32];
        let w = DeckWave::new(Some(&tiny), None, 1, 44100.0);
        assert_eq!(local_pitch_period(&w, 0), 0);
        assert_eq!(nearest_crossing(&w, 0, 10, false), 0);
    }

    #[test]
    fn stereo_wave_reads_as_the_mono_sum() {
        let left = [0.25f32, -0.5, 0.0];
        let right = [0.25f32, 0.5, 0.0];
        let w = DeckWave::new(Some(&left), Some(&right), 3, 44100.0);
        assert_eq!(w.at(0), 0.5);
        assert_eq!(w.at(1), 0.0);
        // mono (no right channel) is the left alone
        let mono = DeckWave::new(Some(&left), None, 3, 44100.0);
        assert_eq!(mono.at(1), -0.5);
    }

    #[test]
    fn snap_fallbacks_match_cpp() {
        let s = sine441();
        let w = DeckWave::new(Some(&s), None, s.len() as i64, 44100.0);
        // samples rounds half away from zero (std::round / llround)
        assert_eq!(snap_deck_frame(DeckSnap::Samples, 1234.5, &w, 4.0, &[]), 1235.0);
        assert_eq!(snap_deck_frame(DeckSnap::Samples, -1234.5, &w, 4.0, &[]), -1235.0);
        // a non-positive zoom reads as 1 frame per pixel
        assert_eq!(snap_deck_frame(DeckSnap::Regions, 1005.0, &w, 0.0, &[1000]), 1000.0);
        assert_eq!(snap_deck_frame(DeckSnap::Regions, 1020.0, &w, -3.0, &[1000]), 1020.0);
        // regions: exactly 12 px away still snaps (d <= bestPx), and the later edge wins a tie
        assert_eq!(snap_deck_frame(DeckSnap::Regions, 1120.0, &w, 10.0, &[1000]), 1000.0);
        assert_eq!(snap_deck_frame(DeckSnap::Regions, 1000.0, &w, 10.0, &[900, 1100]), 1100.0);
        // silence: every sample is 0, so i = 1 is itself a crossing (b == 0) — pitch period falls back
        // to the plain zero-crossing search and lands there
        let quiet = vec![0.0f32; 44100];
        let q = DeckWave::new(Some(&quiet), None, quiet.len() as i64, 44100.0);
        assert_eq!(snap_deck_frame(DeckSnap::PitchPeriod, 2000.0, &q, 4.0, &[]), 2000.0);
        // no wave at all: zero-crossing / pitch-period snap leave the frame where it was
        let empty = DeckWave::default();
        assert_eq!(snap_deck_frame(DeckSnap::ZeroCrossing, 1234.0, &empty, 4.0, &[]), 1234.0);
        assert_eq!(snap_deck_frame(DeckSnap::PitchPeriod, 1234.0, &empty, 4.0, &[]), 1234.0);
    }
}
