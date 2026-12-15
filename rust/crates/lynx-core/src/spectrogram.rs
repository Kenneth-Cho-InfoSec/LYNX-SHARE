//! A sample's spectrogram, as FL Studio 2026's Sampler draws it with "Spectrum view" on (round
//! 190gw): time to the right, frequency up (linear), the level as a heat colour. Port of
//! `core/Spectrogram.{h,cpp}`.

#[derive(Clone, Debug, Default)]
pub struct Cells {
    pub columns: i32,
    pub bins: i32,
    // columns × bins, column-major (column c, bin b at c * bins + b): 0 = the floor … 1 = the loudest
    pub level: Vec<f32>,
}

type Complex = (f64, f64);

fn mul(a: Complex, b: Complex) -> Complex {
    (a.0 * b.0 - a.1 * b.1, a.0 * b.1 + a.1 * b.0)
}

fn add(a: Complex, b: Complex) -> Complex {
    (a.0 + b.0, a.1 + b.1)
}

fn sub(a: Complex, b: Complex) -> Complex {
    (a.0 - b.0, a.1 - b.1)
}

fn fft(a: &mut [Complex]) {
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
        let angle = -2.0 * std::f64::consts::PI / len as f64;
        let step = (angle.cos(), angle.sin());
        let mut i = 0;
        while i < n {
            let mut w: Complex = (1.0, 0.0);
            for k in 0..len / 2 {
                let u = a[i + k];
                let v = mul(a[i + k + len / 2], w);
                a[i + k] = add(u, v);
                a[i + k + len / 2] = sub(u, v);
                w = mul(w, step);
            }
            i += len;
        }
        len <<= 1;
    }
}

// `columns` analysis frames over frames [from, to) of the mono mix of `left` / `right` (right may
// be None), each a Hann-windowed FFT of `fft_size` points centred on the column; `fft_size / 2`
// bins. The level is the magnitude in dB relative to the loudest cell, `range_db` below it giving 0.
pub fn compute(
    left: &[f32],
    right: Option<&[f32]>,
    frames: i64,
    from: f64,
    to: f64,
    columns: i32,
    fft_size: i32,
    range_db: f32,
) -> Cells {
    let mut out = Cells::default();
    if frames <= 0 || columns <= 0 || to <= from {
        return out;
    }
    let mut n: usize = 64;
    while n < fft_size.max(0) as usize && n < 8192 {
        n <<= 1;
    }
    out.columns = columns;
    out.bins = (n / 2) as i32;
    out.level = vec![0.0f32; columns as usize * out.bins as usize];

    let mut window = vec![0.0f64; n];
    for (i, w) in window.iter_mut().enumerate() {
        *w = 0.5 - 0.5 * (2.0 * std::f64::consts::PI * i as f64 / (n - 1) as f64).cos();
    }
    let mut buffer = vec![(0.0f64, 0.0f64); n];
    let mut db = vec![-400.0f32; out.level.len()];
    let mut loudest = -400.0f32;
    for c in 0..columns {
        let centre = from + (to - from) * (c as f64 + 0.5) / columns as f64;
        let first = centre.round() as i64 - n as i64 / 2;
        for i in 0..n {
            let at = first + i as i64;
            let mut x = 0.0f64;
            if at >= 0 && at < frames {
                let at = at as usize;
                x = match right {
                    Some(r) => 0.5 * (left[at] as f64 + r[at] as f64),
                    None => left[at] as f64,
                };
            }
            buffer[i] = (x * window[i], 0.0);
        }
        fft(&mut buffer);
        for b in 0..out.bins as usize {
            let magnitude = (buffer[b].0 * buffer[b].0 + buffer[b].1 * buffer[b].1).sqrt() * 4.0 / n as f64;
            // (Hann's coherent gain ½, one side)
            let v = if magnitude > 1.0e-20 { (20.0 * magnitude.log10()) as f32 } else { -400.0 };
            db[c as usize * out.bins as usize + b] = v;
            loudest = loudest.max(v);
        }
    }
    if loudest <= -400.0 {
        return out; // (silence: every cell at the floor)
    }
    for (o, &d) in out.level.iter_mut().zip(db.iter()) {
        *o = ((d - (loudest - range_db)) / range_db).clamp(0.0, 1.0);
    }
    out
}

// The heat colour (0xAARRGGBB) of a level 0…1.
pub fn colour_of(level: f32) -> u32 {
    // FL's heat scale: black, a dark blue-purple floor, crimson, orange, yellow
    const STOPS: [(f32, i32, i32, i32); 6] =
        [(0.00, 0, 0, 0), (0.30, 34, 30, 62), (0.50, 96, 32, 84), (0.68, 178, 34, 66), (0.84, 236, 96, 38), (1.00, 252, 236, 74)];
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

#[cfg(test)]
mod tests {
    use super::*;

    // flfacts190gw_sampler_views_and_spectrogram (the spectrogram lines; the wave-menu lines are another slice)
    #[test]
    fn sampler_spectrogram() {
        // a 1 kHz sine at 44.1 kHz is loudest in bin round(1000 / 44100 * 1024) = 23 of every column
        let sine: Vec<f32> = (0..44100).map(|i| (0.5 * (2.0 * std::f64::consts::PI * 1000.0 * i as f64 / 44100.0).sin()) as f32).collect();
        let cells = compute(&sine, None, sine.len() as i64, 0.0, sine.len() as f64, 8, 1024, 90.0);
        assert!(cells.columns == 8 && cells.bins == 512 && cells.level.len() == 8 * 512);
        for c in 1..7 {
            let col = &cells.level[c * 512..(c + 1) * 512];
            let peak = col.iter().enumerate().max_by(|a, b| a.1.partial_cmp(b.1).unwrap()).unwrap().0;
            assert_eq!(peak, 23);
            assert!(col[peak] > 0.99 && col[200] < 0.2);
        }
        // silence: every cell at the floor; the heat colours run black -> yellow
        let quiet = vec![0.0f32; 4096];
        let none = compute(&quiet, Some(&quiet), 4096, 0.0, 4096.0, 4, 1024, 90.0);
        assert!(none.level.iter().all(|&v| v == 0.0));
        assert_eq!(colour_of(0.0), 0xFF00_0000);
        assert_eq!(colour_of(1.0), 0xFFFC_EC4A);
        let mid = colour_of(0.68); // crimson
        assert!(((mid >> 16) & 0xFF) > 150 && ((mid >> 8) & 0xFF) < 60);
    }
}
