//! A sample's spectrogram, as FL Studio's Sampler draws it with "Spectrum view" on.
//!
//! Port of `src/core/Spectrogram.h` / `.cpp`. Time runs to the right, frequency up (linear), and the level is a heat
//! colour from black through dark purple and crimson to yellow. JUCE-free: the display
//! ([`crate::waveform_view`]) turns the cells into pixels.

use std::f64::consts::PI;

/// `columns` × `bins` analysis cells, column-major: column `c`, bin `b` at `c * bins + b`, 0 = the floor … 1 = the
/// loudest.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Cells {
    pub columns: i32,
    pub bins: i32,
    pub level: Vec<f32>,
}

impl Cells {
    pub fn at(&self, column: i32, bin: i32) -> f32 {
        if column < 0 || column >= self.columns || bin < 0 || bin >= self.bins {
            return 0.0;
        }
        self.level[(column * self.bins + bin) as usize]
    }
}

fn fft(a: &mut [num_complex::Complex64]) {
    let n = a.len();
    let mut j = 0usize;
    for i in 1..n {
        let mut bit = n >> 1;
        while j & bit != 0 {
            j ^= bit;
            bit >>= 1;
        }
        j ^= bit;
        if i < j {
            a.swap(i, j);
        }
    }
    let mut len = 2;
    while len <= n {
        let angle = -2.0 * PI / len as f64;
        let step = num_complex::Complex64::new(angle.cos(), angle.sin());
        let mut i = 0;
        while i < n {
            let mut w = num_complex::Complex64::new(1.0, 0.0);
            for k in 0..len / 2 {
                let u = a[i + k];
                let v = a[i + k + len / 2] * w;
                a[i + k] = u + v;
                a[i + k + len / 2] = u - v;
                w *= step;
            }
            i += len;
        }
        len <<= 1;
    }
}

/// `columns` analysis frames over frames `[from, to)` of the mono mix of `left` / `right` (right may be empty), each a
/// Hann-windowed FFT of `fft_size` points (a power of two, 64…8192) centred on the column; `fft_size / 2` bins. The
/// level is the magnitude in dB relative to the loudest cell, `range_db` below it giving 0.
pub fn compute(
    left: &[f32],
    right: &[f32],
    frames: i64,
    from: f64,
    to: f64,
    columns: i32,
    fft_size: i32,
    range_db: f32,
) -> Cells {
    let mut out = Cells::default();
    if frames <= 0 || columns <= 0 || to <= from || left.is_empty() {
        return out;
    }
    let mut n = 64usize;
    while n < fft_size.max(0) as usize && n < 8192 {
        n <<= 1;
    }
    out.columns = columns;
    out.bins = (n / 2) as i32;
    out.level = vec![0.0f32; columns as usize * out.bins as usize];

    let window: Vec<f64> = (0..n)
        .map(|i| 0.5 - 0.5 * (2.0 * PI * i as f64 / (n - 1) as f64).cos())
        .collect();
    let mut buffer = vec![num_complex::Complex64::new(0.0, 0.0); n];
    let mut db = vec![-400.0f32; out.level.len()];
    let mut loudest = -400.0f32;
    let stereo = !right.is_empty();
    for c in 0..columns {
        let centre = from + (to - from) * (c as f64 + 0.5) / columns as f64;
        let first = centre.round() as i64 - (n / 2) as i64;
        for i in 0..n {
            let at = first + i as i64;
            let mut x = 0.0f64;
            if at >= 0 && at < frames {
                let l = *left.get(at as usize).unwrap_or(&0.0) as f64;
                x = if stereo {
                    0.5 * (l + *right.get(at as usize).unwrap_or(&0.0) as f64)
                } else {
                    l
                };
            }
            buffer[i] = num_complex::Complex64::new(x * window[i], 0.0);
        }
        fft(&mut buffer);
        for b in 0..out.bins as usize {
            // Hann's coherent gain ½, one side
            let magnitude = buffer[b].norm() * 4.0 / n as f64;
            let v = if magnitude > 1.0e-20 {
                (20.0 * magnitude.log10()) as f32
            } else {
                -400.0
            };
            db[c as usize * out.bins as usize + b] = v;
            loudest = loudest.max(v);
        }
    }
    if loudest <= -400.0 {
        return out; // silence: every cell at the floor
    }
    for (i, v) in db.iter().enumerate() {
        out.level[i] = ((v - (loudest - range_db)) / range_db).clamp(0.0, 1.0);
    }
    out
}

/// The heat colour (`0xAARRGGBB`) of a level 0…1.
pub fn colour_of(level: f32) -> u32 {
    // FL's heat scale: black, a dark blue-purple floor, crimson, orange, yellow
    const STOPS: [(f32, i32, i32, i32); 6] = [
        (0.00, 0, 0, 0),
        (0.30, 34, 30, 62),
        (0.50, 96, 32, 84),
        (0.68, 178, 34, 66),
        (0.84, 236, 96, 38),
        (1.00, 252, 236, 74),
    ];
    let level = level.clamp(0.0, 1.0);
    for i in 1..STOPS.len() {
        if level <= STOPS[i].0 {
            let a = STOPS[i - 1];
            let b = STOPS[i];
            let t = (level - a.0) / (b.0 - a.0);
            let mix = |x: i32, y: i32| (x as f32 + (y as f32 - x as f32) * t).round() as u32;
            return 0xFF00_0000 | (mix(a.1, b.1) << 16) | (mix(a.2, b.2) << 8) | mix(a.3, b.3);
        }
    }
    0xFFFC_EC4A
}

// The C++ uses std::complex<double>; a two-field complex keeps this crate dependency-free.
mod num_complex {
    use std::ops::{Add, Mul, MulAssign, Sub};

    #[derive(Clone, Copy, Debug, Default, PartialEq)]
    pub struct Complex64 {
        pub re: f64,
        pub im: f64,
    }

    impl Complex64 {
        pub fn new(re: f64, im: f64) -> Self {
            Self { re, im }
        }
        pub fn norm(self) -> f64 {
            self.re.hypot(self.im)
        }
    }

    impl Add for Complex64 {
        type Output = Self;
        fn add(self, o: Self) -> Self {
            Self::new(self.re + o.re, self.im + o.im)
        }
    }
    impl Mul for Complex64 {
        type Output = Self;
        fn mul(self, o: Self) -> Self {
            Self::new(self.re * o.re - self.im * o.im, self.re * o.im + self.im * o.re)
        }
    }
    impl Sub for Complex64 {
        type Output = Self;
        fn sub(self, o: Self) -> Self {
            Self::new(self.re - o.re, self.im - o.im)
        }
    }
    impl MulAssign for Complex64 {
        fn mul_assign(&mut self, o: Self) {
            *self = *self * o;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sine(hz: f64, amplitude: f32, frames: usize, rate: f64) -> Vec<f32> {
        (0..frames)
            .map(|i| amplitude * (2.0 * PI * hz * i as f64 / rate).sin() as f32)
            .collect()
    }

    #[test]
    fn empty_inputs_give_no_cells() {
        assert_eq!(compute(&[], &[], 0, 0.0, 1.0, 10, 1024, 90.0), Cells::default());
        let s = sine(1000.0, 0.5, 1000, 48000.0);
        assert_eq!(compute(&s, &[], 1000, 1.0, 1.0, 10, 1024, 90.0), Cells::default());
        assert_eq!(compute(&s, &[], 1000, 0.0, 1.0, 0, 1024, 90.0), Cells::default());
    }

    #[test]
    fn the_sine_peaks_in_its_bin_and_the_loudest_cell_is_one() {
        let rate = 48000.0;
        let s = sine(1000.0, 0.5, 8192, rate);
        let cells = compute(&s, &[], 8192, 0.0, 8192.0, 1, 1024, 90.0);
        assert_eq!(cells.columns, 1);
        assert_eq!(cells.bins, 512);
        let peak = (0..cells.bins)
            .max_by(|a, b| cells.at(0, *a).total_cmp(&cells.at(0, *b)))
            .unwrap();
        // 1000 Hz at 48 kHz in a 1024-point FFT is bin ≈ 21.3
        assert!((peak - 21).abs() <= 1, "peak bin {peak}");
        assert_eq!(cells.at(0, peak), 1.0);
        // far from the peak the level is at the floor
        assert!(cells.at(0, 0) < 0.2);
    }

    #[test]
    fn range_db_sets_the_floor() {
        let s = sine(1000.0, 0.5, 4096, 48000.0);
        let wide = compute(&s, &[], 4096, 0.0, 4096.0, 1, 512, 120.0);
        let narrow = compute(&s, &[], 4096, 0.0, 4096.0, 1, 512, 30.0);
        let sum = |c: &Cells| c.level.iter().filter(|x| **x > 0.0).count();
        assert!(sum(&wide) >= sum(&narrow)); // a wider range leaves fewer cells at 0
    }

    #[test]
    fn a_stereo_source_is_the_mono_mix() {
        let l = sine(1000.0, 0.5, 4096, 48000.0);
        let r: Vec<f32> = l.iter().map(|x| -x).collect();
        let mono = compute(&l, &[], 4096, 0.0, 4096.0, 4, 512, 90.0);
        let mixed = compute(&l, &r, 4096, 0.0, 4096.0, 4, 512, 90.0);
        assert!(mono.level.iter().any(|x| *x > 0.5));
        assert!(mixed.level.iter().all(|x| *x == 0.0)); // L + (−L) = silence
    }

    #[test]
    fn the_colour_runs_black_to_yellow() {
        assert_eq!(colour_of(0.0), 0xFF00_0000);
        assert_eq!(colour_of(1.0), 0xFFFC_EC4A);
        assert_eq!(colour_of(-1.0), colour_of(0.0));
        assert_eq!(colour_of(2.0), colour_of(1.0));
        // the middle of the scale is crimson-ish: red over green and blue
        let c = colour_of(0.68);
        assert_eq!(c >> 24, 0xFF);
        assert_eq!((c >> 16) & 0xFF, 178);
        assert_eq!((c >> 8) & 0xFF, 34);
        assert_eq!(c & 0xFF, 66);
    }
}
