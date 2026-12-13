//! Port of FL's host waveshaper (`hostShaper` of `src/core/FlangusFastDist.cpp`).
//!
//! FL's host curve tables (set 0 / 1, curves 1…10, entries 0…8192) rebuilt from their formula, and the two
//! kernels a plugin gets: the live one (index rounded to nearest, no interpolation) and the file-render one
//! (truncated index, linear interpolation). The C++ runs these on the x87 with 80-bit intermediates; this
//! port uses `f64`, the documented approximation.

use std::sync::OnceLock;

const N: usize = 8191;
const ENTRIES: usize = N + 2; // 8193

fn curves() -> &'static [i16] {
    static T: OnceLock<Box<[i16]>> = OnceLock::new();
    T.get_or_init(|| {
        let mut t = vec![0i16; 2 * 10 * ENTRIES];
        let x10 = 10.0f64.ln() * 0.05;
        let c20 = 20.0 / 10.0f64.ln();
        for c in 1..=10i32 {
            let x8 = (11 - c) as f64 * 0.1;
            let x9 = (c - 1) as f64 * 1.6;
            let pw = (10 - c) as f64 * 0.02 + 0.8;
            for k in 0..8192usize {
                let x = k as f64 / 8191.0;
                let mut d = if x != 0.0 { x.ln() * c20 } else { -10000.0 };
                if d >= -25.0 {
                    d = (d + 25.0) * x8 - 25.0;
                }
                if !(-x9 < d) {
                    d += x9;
                }
                t[((c - 1) as usize) * ENTRIES + k] = ((d * x10).exp() * 32767.0).round_ties_even() as i16;
                let e = if x != 0.0 { x.ln() * c20 } else { -1000.0 };
                let p = if -e > 0.0 { (pw * (-e).ln()).exp() } else { 0.0 };
                t[(10 + (c - 1) as usize) * ENTRIES + k] = ((-p * x10).exp() * 32767.0).round_ties_even() as i16;
            }
            for set in 0..2 {
                let base = (set * 10 + (c - 1) as usize) * ENTRIES;
                t[base + 8192] = t[base + 8191];
            }
        }
        t.into_boxed_slice()
    })
}

/// FL's host curve: set 0 (type A) / 1 (type B), curve 1…10; entries 0…8192 (8192 repeats 8191).
pub fn curve(set: i32, curve_index: i32) -> &'static [i16] {
    let set = set.clamp(0, 1) as usize;
    let c = (curve_index.clamp(1, 10) - 1) as usize;
    let base = (set * 10 + c) * ENTRIES;
    &curves()[base..base + ENTRIES]
}

/// FL's host waveshaper (host slot 24) as any plugin calls it, in place: `set` 0/1, curve 1…10,
/// dry/wet/drive gains; `render` = FL's file-render routine (interpolated), else the live one.
pub fn host_shaper(x: &mut [f32], set: i32, curve_index: i32, dry: f32, wet: f32, drive: f32, render: bool) {
    let t = curve(set, curve_index);
    if render {
        kernel_render(x, t, dry, wet, drive);
    } else {
        kernel_live(x, t, dry, wet, drive);
    }
}

// FL's live kernel: index = x·drive·8191 rounded to nearest, odd symmetry, no interpolation
fn kernel_live(x: &mut [f32], t: &[i16], dry: f32, wet: f32, drive: f32) {
    let k = drive as f64 * N as f64;
    let w = wet as f64 * 3.0517578125e-05;
    let a = dry as f64;
    for v in x.iter_mut() {
        let xx = *v as f64;
        let vv = xx * k;
        let j: i64 = if vv.abs() >= 2147483648.0 { -2147483648 } else { vv.round_ties_even() as i64 };
        let aj = (if j < 0 { -j } else { j }).min(N as i64) as usize;
        let tt = if j < 0 { -(t[aj] as f64) } else { t[aj] as f64 };
        *v = (xx * a + tt * w) as f32;
    }
}

// FL's render kernel: truncated index, linear interpolation
fn kernel_render(x: &mut [f32], t: &[i16], dry: f32, wet: f32, drive: f32) {
    let k = drive as f64 * N as f64;
    let w = wet as f64 * 3.0517578125e-05;
    let a = dry as f64;
    for v in x.iter_mut() {
        let xx = *v as f64;
        let vv = xx * k;
        let mut tt = 0.0f64; // an index out of the 32-bit range gives 0
        if vv.abs() < 2147483648.0 {
            let j = vv.trunc() as i64;
            let fr = vv - j as f64;
            let aj = (if j < 0 { -j } else { j }).min(N as i64) as usize;
            let t0 = t[aj] as f64;
            let t1 = t[aj + 1] as f64;
            tt = if j >= 0 { t0 + (t1 - t0) * fr } else { -(t0 - (t1 - t0) * fr) };
        }
        *v = (xx * a + tt * w) as f32;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn curves_have_fl_shape() {
        let a = curve(0, 10);
        let b = curve(1, 1);
        assert_eq!(a.len(), ENTRIES);
        // entry 0 is the bottom of the range, 8191 the top
        assert!(a[0] < 100);
        assert!(a[8191] > 1000);
        assert!(a[0] < a[8191]);
        assert_eq!(a[8192], a[8191]);
        assert_ne!(a[500], b[500]);
        // out-of-range requests are clamped
        assert_eq!(curve(9, 99)[100], curve(1, 10)[100]);
    }

    #[test]
    fn the_shaper_is_odd_and_bounded() {
        let input: Vec<f32> = vec![0.25, -0.25, 0.75, -0.75, 0.0];
        let mut live = input.clone();
        host_shaper(&mut live, 0, 10, 0.0, 1.0, 0.1, false);
        let mut render = input.clone();
        host_shaper(&mut render, 0, 10, 0.0, 1.0, 0.1, true);
        assert!((live[0] + live[1]).abs() < 1e-6);
        assert!((render[0] + render[1]).abs() < 1e-6);
        assert_eq!(live[4], 0.0);
        assert!(live.iter().all(|v| v.is_finite() && v.abs() < 1.0));
        // dry = 1 leaves the signal alone
        let mut dry = input.clone();
        host_shaper(&mut dry, 0, 10, 1.0, 0.0, 0.1, false);
        assert_eq!(dry, input);
    }
}
