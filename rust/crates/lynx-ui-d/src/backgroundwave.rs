//! The Piano roll's background waveform layout. Port of the pure part of
//! `PianoRollComponent::paintBackgroundWave` (`src/ui/PianoRollComponent.cpp`, round 168g):
//! an audio file's stored peaks mapped to one-pixel columns of the grid at the song tempo.
//! Reading the audio file and the final drawing stay with the host.
//!
//! FL: from the pattern's start, as long as the audio lasts at the song tempo, across the whole
//! grid height (centred, 90% of the half height).

use lynx_core::song::meter::PPQ;
use lynx_platform::window_places::Rect;

/// Samples per stored peak (a minimum and a maximum), over every channel (`BackgroundWave::perPeak`).
pub const PER_PEAK: usize = 256;

/// The peaks of an audio file: for each block, the lowest and highest sample over every channel.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct BackgroundWave {
    pub lo: Vec<f32>,
    pub hi: Vec<f32>,
    pub sample_rate: f64,
}

/// One column of the drawn waveform: a 1 px bar at `x` from `top`, `height` tall (at least 1).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct WaveBar {
    pub x: i32,
    pub top: f32,
    pub height: f32,
}

/// How many ticks one stored peak spans at `bpm`: the song's ticks a second times the block's
/// seconds (`perPeak / sampleRate`). The tempo is at least 1 BPM, as the C++ `jmax (1.0, bpm)`.
pub fn ticks_per_peak(wave: &BackgroundWave, bpm: f64) -> f64 {
    let ticks_per_second = bpm.max(1.0) / 60.0 * PPQ as f64;
    PER_PEAK as f64 / wave.sample_rate * ticks_per_second
}

/// The waveform bars over `grid`: one per pixel column, clipped to the grid and to the audio's
/// length, with the peak range of every block the column covers. Empty when there is nothing to
/// draw (no peaks, or an empty intersection).
pub fn layout(
    wave: &BackgroundWave,
    grid: Rect,
    bpm: f64,
    tick_to_x: impl Fn(f64) -> f64,
    x_to_tick: impl Fn(i32) -> f64,
) -> Vec<WaveBar> {
    let mut bars = Vec::new();
    if wave.lo.is_empty() {
        return bars;
    }
    let ticks_per_peak = ticks_per_peak(wave, bpm);
    if !(ticks_per_peak > 0.0) {
        return bars;
    }
    let centre = grid.y as f32 + grid.h as f32 * 0.5;
    let amplitude = grid.h as f32 * 0.5 * 0.9;
    let x0 = grid.x.max(tick_to_x(0.0).floor() as i32);
    let x1 = (grid.x + grid.w).min(tick_to_x(wave.lo.len() as f64 * ticks_per_peak).ceil() as i32);
    if x1 <= x0 {
        return bars;
    }
    for x in x0..x1 {
        let p0 = (x_to_tick(x) / ticks_per_peak).floor() as i64;
        let p1 = (x_to_tick(x + 1) / ticks_per_peak).floor() as i64;
        let p1 = p0.saturating_add(1).max(p1);
        let (mut lo, mut hi) = (0.0f32, 0.0f32);
        let mut p = p0.max(0);
        let to = p1.min(wave.lo.len() as i64);
        while p < to {
            lo = lo.min(wave.lo[p as usize]);
            hi = hi.max(wave.hi.get(p as usize).copied().unwrap_or(0.0));
            p += 1;
        }
        let top = centre - hi.clamp(0.0, 1.0) * amplitude;
        let bottom = centre - lo.clamp(-1.0, 0.0) * amplitude;
        bars.push(WaveBar { x, top, height: (bottom - top).max(1.0) });
    }
    bars
}

#[cfg(test)]
mod tests {
    use super::*;

    fn wave(lo: &[f32], hi: &[f32], sample_rate: f64) -> BackgroundWave {
        BackgroundWave { lo: lo.to_vec(), hi: hi.to_vec(), sample_rate }
    }

    // PianoRollComponent.cpp paintBackgroundWave(): ticksPerSecond = jmax (1, bpm) / 60 * ppq,
    // ticksPerPeak = perPeak / sampleRate * ticksPerSecond.
    #[test]
    fn ticks_per_peak_follows_the_song_tempo() {
        let w = wave(&[0.0], &[0.0], 44100.0);
        let ticks_per_second = 120.0 / 60.0 * PPQ as f64;
        assert_eq!(ticks_per_peak(&w, 120.0), PER_PEAK as f64 / 44100.0 * ticks_per_second);
        // the tempo floor: 0, negative and NaN read as 1 BPM
        let slow = PER_PEAK as f64 / 44100.0 * (1.0 / 60.0 * PPQ as f64);
        assert_eq!(ticks_per_peak(&w, 0.0), slow);
        assert_eq!(ticks_per_peak(&w, -5.0), slow);
        assert_eq!(ticks_per_peak(&w, f64::NAN), slow);
        // a higher tempo spreads the same audio over more ticks
        assert!(ticks_per_peak(&w, 140.0) > ticks_per_peak(&w, 120.0));
    }

    // One bar per pixel column from the pattern's start to the audio's end, centred, 90 % of the
    // half height, peaks clamped to -1..1.
    #[test]
    fn layout_maps_peaks_to_columns_centred_in_the_grid() {
        // sampleRate chosen so one peak is one tick at 120 BPM
        let sample_rate = PER_PEAK as f64 * (120.0 / 60.0 * PPQ as f64);
        let w = wave(&[-1.0, -0.5, 0.0, 0.5], &[1.0, 0.5, 0.0, 0.0], sample_rate);
        let grid = Rect::new(0, 0, 100, 50);
        let bars = layout(&w, grid, 120.0, |t| t, |x| x as f64);
        assert_eq!(bars.len(), 4); // the audio is 4 peaks long, not the grid's 100 px
        assert_eq!(bars.iter().map(|b| b.x).collect::<Vec<_>>(), vec![0, 1, 2, 3]);
        let centre = 25.0;
        let amplitude = 50.0 * 0.5 * 0.9;
        assert_eq!(bars[0].top, centre - amplitude);
        assert_eq!(bars[0].height, amplitude * 2.0);
        assert!((bars[1].top - (centre - amplitude * 0.5)).abs() < 1e-6);
        assert!((bars[1].height - amplitude).abs() < 1e-6);
        // silence: a 1 px bar on the centre line
        assert_eq!((bars[2].top, bars[2].height), (centre, 1.0));
        // a positive lo and a negative hi are clamped away
        assert_eq!((bars[3].top, bars[3].height), (centre, 1.0));

        // out of range peaks clamp to the grid's edges
        let w = wave(&[-2.0], &[2.0], sample_rate);
        let bars = layout(&w, grid, 120.0, |t| t, |x| x as f64);
        assert_eq!(bars[0].top, centre - amplitude);
        assert_eq!(bars[0].top + bars[0].height, centre + amplitude);
    }

    #[test]
    fn layout_clips_to_the_grid_and_merges_the_peaks_of_a_column() {
        let mut lo = vec![0.0f32; 40];
        let mut hi = vec![0.0f32; 40];
        for i in 0..10 {
            lo[i] = -0.1 * (i as f32 + 1.0);
            hi[i] = 0.1 * (i as f32 + 1.0);
        }
        for i in 10..20 {
            lo[i] = -0.05;
            hi[i] = 0.05;
        }
        let w = wave(&lo, &hi, 5_000_000.0);
        // a few peaks per tick: one column covers several blocks
        let ticks_per_peak = ticks_per_peak(&w, 120.0);
        assert!(ticks_per_peak < 0.25);
        let grid = Rect::new(0, 10, 2, 20);
        let bars = layout(&w, grid, 120.0, |t| t, |x| x as f64);
        assert_eq!(bars.len(), 2);
        let p1 = (1.0 / ticks_per_peak).floor() as i64;
        assert!(p1 >= 4);
        let centre = 20.0;
        let amplitude = 20.0 * 0.5 * 0.9;
        assert_eq!(bars[0].top, centre - amplitude); // the largest hi of the span
        assert_eq!(bars[0].top + bars[0].height, centre + amplitude); // the smallest lo
        assert!((bars[1].top - (centre - 0.05 * amplitude)).abs() < 1e-4);
        assert_eq!(bars[1].height, 1.0); // 0.1 * amplitude is under the 1 px floor

        // the grid's left edge clips the start, its right edge the end
        let grid = Rect::new(1, 10, 1, 20);
        let bars = layout(&w, grid, 120.0, |t| t, |x| x as f64);
        assert_eq!(bars.iter().map(|b| b.x).collect::<Vec<_>>(), vec![1]);

        // a zoomed view: tickToX scales, xToTick inverts it
        let grid = Rect::new(0, 0, 100, 20);
        let zoom = 2.0;
        let bars = layout(&w, grid, 120.0, |t| t * zoom, |x| x as f64 / zoom);
        assert_eq!(bars.len(), 8); // 40 peaks at ~0.1 tick each, 2 px a tick
    }

    #[test]
    fn degenerate_inputs_never_panic() {
        let empty = BackgroundWave::default();
        let grid = Rect::new(0, 0, 10, 10);
        assert!(layout(&empty, grid, 120.0, |t| t, |x| x as f64).is_empty());
        // no sample rate, a negative one, an empty grid, a negative size, odd tempo and mapping
        let w = wave(&[-1.0, 1.0], &[1.0, 1.0], 0.0);
        for rate in [0.0, -44100.0, f64::NAN, f64::INFINITY] {
            let mut w = w.clone();
            w.sample_rate = rate;
            let _ = layout(&w, grid, 120.0, |t| t, |x| x as f64);
            let _ = layout(&w, grid, f64::NAN, |t| t, |x| x as f64);
        }
        for g in [Rect::new(0, 0, 0, 0), Rect::new(0, 0, -5, 10), Rect::new(-4, -4, 8, 8)] {
            let _ = layout(&w, g, 120.0, |t| t, |x| x as f64);
        }
        let _ = layout(&w, grid, 120.0, |_| f64::NAN, |_| f64::NAN);
        // mismatched hi: the missing entries read as 0, never indexing past the end
        let w = BackgroundWave { lo: vec![-0.5, -0.5], hi: vec![0.5], sample_rate: 44100.0 };
        let bars = layout(&w, grid, 120.0, |t| t, |x| x as f64);
        assert!(bars.iter().all(|b| b.top.is_finite() && b.height.is_finite()));
    }
}
