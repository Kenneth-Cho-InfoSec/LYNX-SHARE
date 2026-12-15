//! The audio editor's spectrogram painting decisions.
//!
//! Port of the pure parts of `drawSpectrum` / `paintSpectrum` in `src/ui/AudioEditor.cpp`: the image size, the file
//! range in view, its cache key, the row → frequency-bin mapping (linear or logarithmic, with the bins between rows
//! summarised), and the column redistribution along the beat-time axis. Making the image and drawing it stay with
//! the host.

use lynx_engine_g::warp_view;

/// The spectrogram image size: half the width (at least one column) and the wave area's height.
pub fn spectrum_geometry(wave_width: i32, wave_height: i32) -> (i32, i32) {
    ((wave_width / 2).max(1), wave_height.max(1))
}

/// The file range in view: from the frame at the left edge to the one past the right edge, held to the file.
pub fn spectrum_frame_range(frames: i64, view_start: f64, fpp: f64, width: i32, frame_of_unit: impl Fn(f64) -> f64) -> (i64, i64) {
    let from = frame_of_unit(view_start) as i64;
    let to = (frame_of_unit(view_start + width as f64 * fpp).ceil() as i64).min(frames);
    (from, to)
}

/// The image's cache key: version, range, size, FFT size and frequency scale.
pub fn spectrum_key(doc_version: u64, from: i64, to: i64, columns: i32, height: i32, fft_size: i32, log_frequency: bool) -> String {
    format!("{doc_version}|{from}|{to}|{columns}x{height}|{fft_size}{}", if log_frequency { "l" } else { "n" })
}

/// The key of the column-redistributed image.
pub fn spectrum_warped_key(key: &str, axis_version: u64, view_start: f64, fpp: f64) -> String {
    format!("{key}|{axis_version}|{view_start}|{fpp}")
}

/// One spectrogram row: the bin it shows and the lower bin it summarises up to (exclusive).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SpectrumRow {
    pub bin: i32,
    pub bin_low: i32,
}

/// The row → bin mapping for `height` rows over `bins`, linear or logarithmic (20 Hz at the bottom to Nyquist at
/// the top). Rows run from the top down; the bin below each row is summarised too.
pub fn spectrum_rows(height: i32, fft_size: i32, sample_rate: f64, bins: i32, log_frequency: bool) -> Vec<SpectrumRow> {
    if height <= 0 || fft_size <= 0 || !(sample_rate > 0.0) || bins <= 0 {
        return Vec::new();
    }
    let nyquist = sample_rate * 0.5;
    let bin_hz = sample_rate / fft_size as f64;
    let hz_at = |t: f64| if log_frequency { 20.0 * (nyquist / 20.0).powf(t) } else { t * nyquist };
    (0..height)
        .map(|y| {
            let t = 1.0 - y as f64 / height.max(1) as f64;
            let next_t = 1.0 - (y + 1) as f64 / height.max(1) as f64;
            SpectrumRow {
                bin: ((hz_at(t) / bin_hz).round() as i32).clamp(0, bins - 1),
                bin_low: ((hz_at(next_t) / bin_hz).round() as i32).clamp(0, bins - 1),
            }
        })
        .collect()
}

/// The value a row shows from its spectrum column: the row's bin, or the loudest bin between it and the next row.
pub fn spectrum_row_value(column_db: &[f32], row: SpectrumRow) -> f32 {
    let mut db = *column_db.get(row.bin.max(0) as usize).unwrap_or(&-200.0);
    for b in row.bin_low..row.bin {
        db = db.max(*column_db.get(b.max(0) as usize).unwrap_or(&-200.0));
    }
    db
}

/// True when the spectrogram is drawn through the beat-time axis: the axis is valid and the view holds audio.
pub fn spectrum_warped(axis: &warp_view::BeatAxis, from: i64, to: i64) -> bool {
    axis.valid() && to > from
}

/// The source column of each output column when the spectrogram is redistributed along the beats.
pub fn spectrum_column_sources(columns: i32, width: i32, fpp: f64, view_start: f64, from: i64, to: i64, axis: &warp_view::BeatAxis) -> Vec<i32> {
    if !spectrum_warped(axis, from, to) {
        return Vec::new();
    }
    let units_per_column = width as f64 * fpp / columns.max(1) as f64;
    (0..columns)
        .map(|c| {
            let f = axis.frame_of_unit(view_start + (c as f64 + 0.5) * units_per_column);
            (((f - from as f64) / (to - from) as f64 * columns as f64) as i32).clamp(0, columns - 1)
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use lynx_core::song::WarpPoint;

    fn wp(seconds: f64, beats: f64) -> WarpPoint {
        WarpPoint { seconds, beats }
    }

    #[test]
    fn the_image_is_half_the_width_and_the_full_height() {
        assert_eq!(spectrum_geometry(800, 200), (400, 200));
        assert_eq!(spectrum_geometry(1, 0), (1, 1));
        assert_eq!(spectrum_geometry(0, -5), (1, 1));
    }

    #[test]
    fn the_range_is_the_view_held_to_the_file() {
        let id = |v: f64| v;
        assert_eq!(spectrum_frame_range(1000, 10.5, 2.0, 100, id), (10, 211));
        // the right edge is a ceiling, the left a truncation
        assert_eq!(spectrum_frame_range(1000, 95.2, 1.0, 10, id), (95, 106));
        assert_eq!(spectrum_frame_range(1000, 990.0, 2.0, 100, id), (990, 1000), "held to the file");
        // a beat-time axis maps through its markers
        let axis = warp_view::make_axis(&[wp(0.0, 0.0), wp(4.0, 8.0)], 400.0, 100.0);
        assert_eq!(spectrum_frame_range(400, 200.0, 1.0, 100, |u| axis.frame_of_unit(u)), (200, 300));
    }

    #[test]
    fn the_keys_name_the_view() {
        assert_eq!(spectrum_key(7, 10, 20, 400, 200, 2048, false), "7|10|20|400x200|2048n");
        assert_eq!(spectrum_key(7, 10, 20, 400, 200, 2048, true), "7|10|20|400x200|2048l");
        assert_eq!(spectrum_warped_key("k", 3, 1.5, 2.0), "k|3|1.5|2");
    }

    #[test]
    fn rows_run_from_nyquist_at_the_top() {
        let rows = spectrum_rows(8, 1024, 44100.0, 512, false);
        assert_eq!(rows.len(), 8);
        assert_eq!(rows[0].bin, 511, "Nyquist is held to the last bin");
        assert_eq!(rows[7].bin, 64, "the bottom row is 1/height of Nyquist, not 0");
        assert!(rows.windows(2).all(|w| w[0].bin >= w[1].bin), "frequency falls down the rows");
        assert!(rows.iter().all(|r| r.bin_low <= r.bin));
        // one row goes from the top to the bottom
        let one = spectrum_rows(1, 1024, 44100.0, 512, false);
        assert_eq!(one, [SpectrumRow { bin: 511, bin_low: 0 }]);
        // log: the bottom is 20 Hz, not 0
        let log = spectrum_rows(8, 1024, 44100.0, 512, true);
        assert_eq!(log[0].bin, 511);
        assert!(log[7].bin > 0);
        // bad inputs: nothing
        assert!(spectrum_rows(0, 1024, 44100.0, 512, false).is_empty());
        assert!(spectrum_rows(8, 0, 44100.0, 512, false).is_empty());
        assert!(spectrum_rows(8, 1024, 0.0, 512, false).is_empty());
        assert!(spectrum_rows(8, 1024, 44100.0, 0, false).is_empty());
    }

    #[test]
    fn a_row_takes_the_max_of_its_bins() {
        let mut column = vec![-120.0f32; 8];
        column[2] = -6.0;
        column[4] = -3.0;
        assert_eq!(spectrum_row_value(&column, SpectrumRow { bin: 2, bin_low: 1 }), -6.0);
        assert_eq!(spectrum_row_value(&column, SpectrumRow { bin: 5, bin_low: 2 }), -3.0, "the bins between are folded in");
        assert_eq!(spectrum_row_value(&column, SpectrumRow { bin: 1, bin_low: 1 }), -120.0);
    }

    #[test]
    fn warped_columns_are_redistributed_along_the_beats() {
        let axis = warp_view::make_axis(&[wp(0.0, 0.0), wp(4.0, 8.0)], 400.0, 100.0);
        assert!(spectrum_warped(&axis, 0, 400));
        assert!(!spectrum_warped(&axis, 400, 400));
        assert!(!spectrum_warped(&warp_view::BeatAxis::default(), 0, 400));
        // the file spans the window: the first column maps to its own place
        let src = spectrum_column_sources(100, 200, 1.0, 100.0, 0, 400, &axis);
        assert_eq!(src.len(), 100);
        assert_eq!(src[0], 25, "(100 + 1) / 400 * 100");
        assert_eq!(src[99], 74, "(100 + 199) / 400 * 100");
        assert!(src.windows(2).all(|w| w[0] <= w[1]));
        assert!(src.iter().all(|s| (0..100).contains(s)));
        assert!(spectrum_column_sources(100, 200, 1.0, 0.0, 400, 400, &axis).is_empty());
    }
}
