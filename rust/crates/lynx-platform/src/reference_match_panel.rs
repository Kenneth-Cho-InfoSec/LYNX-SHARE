//! The Reference match panel's analysis display: the LUFS / peak / width / correlation texts, the frequency axis, the
//! two plots' rectangles, their vertical ranges and grid, and the tone-normalised curves. Port of the JUCE-free logic of
//! `src/ui/ReferenceMatchPanel.cpp`; measuring audio and painting are host glue.

use crate::window_places::Rect;

/// The left axis's width in a plot.
pub const LEFT_AXIS: i32 = 34;

/// What the panel shows of one measured track.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Analysis {
    pub valid: bool,
    pub lufs: f64,
    pub true_peak_db: f64,
    /// 0..100.
    pub width_percent: f64,
    pub correlation: f64,
    pub spectrum_db: Vec<f64>,
    pub used_bands: usize,
}

/// The EQ the match suggests.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Suggestion {
    pub valid: bool,
    pub target_db: Vec<f64>,
    pub eq_db: Vec<f64>,
}

pub fn signed_db(v: f64) -> String {
    format!("{}{:.1} dB", if v > 0.0 { "+" } else { "" }, v)
}

pub fn lufs_text(a: &Analysis) -> String {
    if a.valid && a.lufs > -70.0 { format!("{:.1} LUFS", a.lufs) } else { "--".to_string() }
}

pub fn peak_text(a: &Analysis) -> String {
    if a.valid && a.true_peak_db > -100.0 { format!("{:.1} dBTP", a.true_peak_db) } else { "--".to_string() }
}

pub fn width_text(a: &Analysis) -> String {
    if a.valid { format!("{} %", a.width_percent.round() as i64) } else { "--".to_string() }
}

pub fn correlation_text(a: &Analysis) -> String {
    if a.valid { format!("{:.2}", a.correlation) } else { "--".to_string() }
}

/// The curve without its mean level over 100 Hz .. 10 kHz: the tone alone, so two tracks of different loudness compare.
/// `band_hz` gives a band's frequency.
pub fn tone_of(a: &Analysis, band_hz: impl Fn(usize) -> f64) -> Vec<f64> {
    let mut out = a.spectrum_db.clone();
    let mut mean = 0.0;
    let mut n = 0;
    for k in 0..a.used_bands.min(out.len()) {
        let hz = band_hz(k);
        if (100.0..=10_000.0).contains(&hz) {
            mean += out[k];
            n += 1;
        }
    }
    mean = if n > 0 { mean / n as f64 } else { 0.0 };
    for v in &mut out {
        *v -= mean;
    }
    out
}

/// The plot's x for a frequency (a log axis from 18 Hz to 22 kHz).
pub fn x_of(hz: f64, plot: Rect) -> f32 {
    let t = (hz / 18.0).ln() / (22000.0 / 18.0f64).ln();
    (plot.x + LEFT_AXIS) as f32 + t as f32 * (plot.w - LEFT_AXIS - 6) as f32
}

/// The panel's two plots and its frequency axis: (spectrum, suggested EQ, axis).
pub fn plot_rects(area: Rect) -> (Rect, Rect, Rect) {
    let mut area = area;
    let axis = Rect::new(area.x, area.y + area.h - 16, area.w, 16);
    area.h = (area.h - 16).max(0);
    let top_h = area.h * 58 / 100;
    let spectrum = Rect::new(area.x, area.y, area.w, top_h);
    let eq = Rect::new(area.x, area.y + top_h + 6, area.w, (area.h - top_h - 6).max(0));
    (spectrum, eq, axis)
}

/// The vertical range of a plot: the spectra's own span in 12 dB steps for the spectrum, ±9 dB for the EQ.
pub fn range_of(song: Option<&Analysis>, reference: Option<&Analysis>, spectrum: bool, band_hz: impl Fn(usize) -> f64) -> (f64, f64, f64) {
    if !spectrum {
        return (-9.0, 9.0, 3.0);
    }
    let (mut lo, mut hi, step) = (-30.0, 18.0, 12.0);
    let mut mn: f64 = 0.0;
    let mut mx: f64 = 0.0;
    let mut any = false;
    for a in [song, reference].into_iter().flatten() {
        if !a.valid {
            continue;
        }
        any = true;
        for v in tone_of(a, &band_hz) {
            mn = mn.min(v);
            mx = mx.max(v);
        }
    }
    if any {
        lo = (-60.0f64).max((mn - 3.0) / step).floor() * step;
        hi = 36.0f64.min((mx + 3.0) / step).ceil() * step;
    }
    (lo, hi, step)
}

/// The y of a dB value inside a plot (8 px in at the top and bottom).
pub fn y_of(db: f64, plot: Rect, lo: f64, hi: f64) -> f32 {
    let inner = Rect::new(plot.x, plot.y + 8, plot.w, (plot.h - 16).max(0));
    inner.y as f32 + ((hi - db) / (hi - lo)) as f32 * inner.h as f32
}

/// The grid's dB values, from the bottom up.
pub fn grid_values(lo: f64, hi: f64, step: f64) -> Vec<f64> {
    let mut out = Vec::new();
    let mut db = lo;
    while db <= hi + 0.01 {
        out.push(db);
        db += step;
    }
    out
}

/// A curve's points, clamped to the plot's range.
pub fn curve_points(db: &[f64], used: usize, plot: Rect, lo: f64, hi: f64, band_hz: impl Fn(usize) -> f64) -> Vec<(f32, f32)> {
    (0..used.min(db.len()))
        .map(|k| (x_of(band_hz(k), plot), y_of(db[k].clamp(lo, hi), plot, lo, hi)))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn band_hz(k: usize) -> f64 {
        20.0 * (20000.0f64 / 20.0).powf(k as f64 / 31.0)
    }

    fn analysis(values: Vec<f64>) -> Analysis {
        Analysis { valid: true, lufs: -14.2, true_peak_db: -1.05, width_percent: 42.6, correlation: 0.37, used_bands: values.len(), spectrum_db: values }
    }

    #[test]
    fn the_texts_show_a_measured_track_or_dashes() {
        let a = analysis(vec![0.0; 32]);
        assert_eq!(lufs_text(&a), "-14.2 LUFS");
        assert_eq!(peak_text(&a), "-1.1 dBTP"); // one decimal, rounded
        assert_eq!(width_text(&a), "43 %");
        assert_eq!(correlation_text(&a), "0.37");
        let empty = Analysis::default();
        assert_eq!((lufs_text(&empty), peak_text(&empty), width_text(&empty), correlation_text(&empty)), ("--".into(), "--".into(), "--".into(), "--".into()));
        let silent = Analysis { valid: true, lufs: -80.0, true_peak_db: -120.0, ..Analysis::default() };
        assert_eq!((lufs_text(&silent), peak_text(&silent)), ("--".into(), "--".into()));
        assert_eq!(signed_db(2.5), "+2.5 dB");
        assert_eq!(signed_db(-2.5), "-2.5 dB");
    }

    #[test]
    fn the_tone_curve_loses_its_mean() {
        // every band at 10 except the 100..10000 ones at 20: their mean is removed
        let mut values = vec![10.0; 32];
        for k in 0..32 {
            if (100.0..=10000.0).contains(&band_hz(k)) {
                values[k] = 20.0;
            }
        }
        let a = analysis(values);
        let tone = tone_of(&a, band_hz);
        let mean: f64 = (0..32).filter(|k| (100.0..=10000.0).contains(&band_hz(*k))).map(|k| tone[k]).sum::<f64>()
            / (0..32).filter(|k| (100.0..=10000.0).contains(&band_hz(*k))).count() as f64;
        assert!(mean.abs() < 1.0e-9);
        // a flat curve stays flat
        assert!(tone_of(&analysis(vec![5.0; 32]), band_hz).iter().all(|v| v.abs() < 1.0e-9));
        // no band in the range: no mean taken
        assert_eq!(tone_of(&analysis(vec![1.0, 2.0]), band_hz), vec![1.0, 2.0]);
    }

    #[test]
    fn the_frequency_axis_is_logarithmic() {
        let plot = Rect::new(0, 0, 500, 100);
        assert!((x_of(18.0, plot) - LEFT_AXIS as f32).abs() < 1.0e-4);
        assert!((x_of(22000.0, plot) - (500 - 6) as f32).abs() < 1.0e-4);
        assert!(x_of(1000.0, plot) > x_of(100.0, plot));
        assert!(x_of(100.0, plot) > x_of(50.0, plot));
    }

    #[test]
    fn the_plots_split_the_area() {
        let (spectrum, eq, axis) = plot_rects(Rect::new(0, 0, 300, 200));
        assert_eq!(axis, Rect::new(0, 184, 300, 16));
        assert_eq!(spectrum.h, 184 * 58 / 100);
        assert_eq!(eq.y, spectrum.h + 6);
        assert_eq!(eq.h, 184 - spectrum.h - 6);
    }

    #[test]
    fn the_ranges() {
        assert_eq!(range_of(None, None, false, band_hz), (-9.0, 9.0, 3.0));
        assert_eq!(range_of(None, None, true, band_hz), (-30.0, 18.0, 12.0));
        let a = analysis((0..32).map(|k| k as f64 * 2.0 - 10.0).collect());
        let (lo, hi, step) = range_of(Some(&a), None, true, band_hz);
        assert_eq!(step, 12.0);
        assert!(lo >= -60.0 && hi <= 36.0 && lo < hi);
        assert_eq!(lo % 12.0, 0.0);
        // an invalid analysis changes nothing
        assert_eq!(range_of(Some(&Analysis::default()), None, true, band_hz), (-30.0, 18.0, 12.0));
    }

    #[test]
    fn y_and_the_grid() {
        let plot = Rect::new(0, 0, 100, 100);
        assert!((y_of(9.0, plot, -9.0, 9.0) - 8.0).abs() < 1.0e-4);
        assert!((y_of(-9.0, plot, -9.0, 9.0) - 92.0).abs() < 1.0e-4);
        assert!((y_of(0.0, plot, -9.0, 9.0) - 50.0).abs() < 1.0e-4);
        assert_eq!(grid_values(-9.0, 9.0, 3.0), vec![-9.0, -6.0, -3.0, 0.0, 3.0, 6.0, 9.0]);
    }

    #[test]
    fn the_curve_is_clamped_and_bounded() {
        let plot = Rect::new(0, 0, 500, 100);
        let points = curve_points(&[100.0, -100.0, 0.0], 3, plot, -9.0, 9.0, band_hz);
        assert_eq!(points.len(), 3);
        assert!((points[0].1 - y_of(9.0, plot, -9.0, 9.0)).abs() < 1.0e-4);
        assert!((points[1].1 - y_of(-9.0, plot, -9.0, 9.0)).abs() < 1.0e-4);
        // the axis is monotonic in frequency
        assert!(points[0].0 < points[1].0 && points[1].0 < points[2].0);
        assert_eq!(curve_points(&[0.0], 6, plot, -9.0, 9.0, band_hz).len(), 1);
    }
}
