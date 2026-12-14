//! Port of `src/core/Slicer.cpp`: transient detection for slicing loops (like
//! FL's Slicex / Fruity Slicer).

use crate::sample::SampleData;

/// Slice starts, as fractions of the sample (the first is always 0).
/// `sensitivity` 0..1: higher = more slices. At most `max_slices`.
pub fn detect_slices(sample: &SampleData, sensitivity: f32, max_slices: i32) -> Vec<f32> {
    let frames = sample.frames() as i64;
    let mut slices = vec![0.0f32];
    if frames < 2048 {
        return slices;
    }
    let hop = 64.max((sample.sample_rate * 0.005) as i64);
    let l = sample.left_data();
    let r = sample.right_data();
    let mut energy = Vec::new();
    let mut start = 0i64;
    while start + hop <= frames {
        let mut e = 0.0f64;
        for i in start..start + hop {
            let m = 0.5f32 * (l[i as usize] + r[i as usize]);
            e += m as f64 * m as f64;
        }
        energy.push((e / hop as f64).sqrt() as f32);
        start += hop;
    }
    let peak = energy.iter().copied().fold(0.0f32, f32::max);
    if peak <= 1.0e-6 {
        return slices;
    }
    let sensitivity = sensitivity.clamp(0.0, 1.0);
    let ratio = 1.6 + (1.0 - sensitivity) * 3.0;
    let floor = peak * (0.04 + (1.0 - sensitivity) * 0.1);
    let min_gap = (0.06 * sample.sample_rate / hop as f64).ceil() as i64;
    let mut last = 0i64;
    for i in 4..energy.len() as i64 {
        let average = (energy[(i - 4) as usize] + energy[(i - 3) as usize] + energy[(i - 2) as usize] + energy[(i - 1) as usize]) / 4.0;
        if energy[i as usize] > floor && energy[i as usize] > average * ratio && i - last >= min_gap {
            slices.push((((i * hop) as f64) / (frames as f64)) as f32);
            last = i;
            if slices.len() as i32 >= max_slices {
                break;
            }
        }
    }
    slices
}
