//! Port of `mixsuite::Oversampler` from `src/core/MixSuite.{h,cpp}`.
//!
//! A half-band polyphase oversampler (2× / 4× / 8×) over a block, built from three half-band
//! stages: up, run `f` at the high rate, down. The latency is the same for every factor (base-rate
//! samples). The history is left as single steps leave it, so blocks of any size give the same
//! samples, bit for bit (the C++ documents every SSE / AVX lane as the same IEEE operations in the
//! same order, which the scalar sums here reproduce).
//!
//! This is the engine part of `MixSuite`: the strip effects of that file are not ported yet.

use crate::half_band_block::Stage;

const MAX_STAGES: usize = 3;
const STAGE_TAPS: [i32; MAX_STAGES] = [95, 23, 15]; // N = 4k + 3: the centre index c = (N - 1) / 2 is odd
const STAGE_BETA: [f64; MAX_STAGES] = [10.0, 9.0, 8.5];
const BLOCK_BASE: usize = 64; // base-rate samples per block (the highest rate holds blockBase << maxStages)
const PI: f64 = 3.141592653589793;

fn bessel_i0(x: f64) -> f64 {
    let mut sum = 1.0;
    let mut term = 1.0;
    for k in 1..50 {
        let r = x / (2.0 * k as f64);
        term *= r * r;
        sum += term;
        if term < 1e-12 * sum {
            break;
        }
    }
    sum
}

/// latency of a factor's path in units of the highest rate, before the pad
fn raw_units(stages: usize) -> i32 {
    let f = 1i32 << stages;
    let mut u = 0i32;
    for s in 0..stages {
        u += ((STAGE_TAPS[s] - 1) / 2) * f / (1 << s);
    }
    u
}

fn path_latency(stages: usize) -> i32 {
    let f = 1i32 << stages;
    let u = raw_units(stages);
    (u + (f - u % f) % f) / f
}

#[derive(Clone, Debug)]
pub struct Oversampler {
    st: [Stage; MAX_STAGES],
    stages: usize,
    hi_pad: [f32; 8],
    hi_pad_len: usize,
    hi_pad_pos: usize,
    lo_pad: [f32; 64],
    lo_pad_len: usize,
    lo_pad_pos: usize,
}

impl Default for Oversampler {
    fn default() -> Self {
        Self::new()
    }
}

impl Oversampler {
    pub fn new() -> Self {
        let mut st: [Stage; MAX_STAGES] = [Stage::new(1, 0, vec![0.0]), Stage::new(1, 0, vec![0.0]), Stage::new(1, 0, vec![0.0])];
        for s in 0..MAX_STAGES {
            let stage = &mut st[s];
            let n = STAGE_TAPS[s];
            let c = (n - 1) / 2;
            let i0b = bessel_i0(STAGE_BETA[s]);
            let mut sum = 0.0;
            let mut h = [0.0f64; 64];

            let mut j = 0;
            while 2 * (j as i32) < n {
                let t = 2 * j as i32 - c; // odd offset from the centre
                let r = (2 * j as i32 - c) as f64 / c as f64;
                let w = bessel_i0(STAGE_BETA[s] * (1.0f64 - r * r).max(0.0).sqrt()) / i0b;
                h[j] = (0.5 * PI * t as f64).sin() / (0.5 * PI * t as f64) * w; // sinc(t/2), scaled below
                sum += h[j];
                j += 1;
            }

            let taps = ((n + 1) / 2) as usize;
            let coef: Vec<f32> = (0..taps).map(|j| (h[j] * 0.5 / sum) as f32).collect(); // the side taps sum to 0.5
            *stage = Stage::new(taps, ((c - 1) / 2) as usize, coef);
        }
        let mut os = Self { st, stages: 2, hi_pad: [0.0; 8], hi_pad_len: 0, hi_pad_pos: 0, lo_pad: [0.0; 64], lo_pad_len: 0, lo_pad_pos: 0 };
        os.set_factor(4);
        os
    }

    /// base-rate samples (the same for every factor)
    pub fn latency() -> i32 {
        path_latency(MAX_STAGES)
    }

    pub fn set_factor(&mut self, factor: i32) {
        let s = if factor >= 8 { 3 } else if factor >= 4 { 2 } else { 1 };
        if s == self.stages && (self.hi_pad_len != 0 || self.lo_pad_len != 0 || s == MAX_STAGES) {
            return;
        }
        self.stages = s;
        let f = 1i32 << s;
        let u = raw_units(s);
        self.hi_pad_len = ((f - u % f) % f) as usize;
        self.lo_pad_len = (Self::latency() - path_latency(s)) as usize;
        self.reset();
    }

    /// 2, 4 or 8
    pub fn factor(&self) -> i32 {
        1 << self.stages
    }

    pub fn reset(&mut self) {
        for s in self.st.iter_mut() {
            s.up_hist.fill(0.0);
            s.even_hist.fill(0.0);
            s.odd_hist.fill(0.0);
            s.up_pos = 0;
            s.down_pos = 0;
        }
        self.hi_pad.fill(0.0);
        self.lo_pad.fill(0.0);
        self.hi_pad_pos = 0;
        self.lo_pad_pos = 0;
    }

    /// Runs `f` (float -> float) at the oversampled rate on each sample of `x` (in place),
    /// stage by stage over blocks of samples.
    pub fn process<F: FnMut(f32) -> f32>(&mut self, x: &mut [f32], n: usize, mut f: F) {
        let cap = BLOCK_BASE << MAX_STAGES;
        let mut buf_a = vec![0.0f32; cap];
        let mut buf_b = vec![0.0f32; cap];
        let mut start = 0;
        while start < n {
            let m = BLOCK_BASE.min(n - start);
            let (mut cur, mut other) = (&mut buf_a, &mut buf_b);
            self.st[0].up_block(&x[start..start + m], m, cur);
            let mut len = 2 * m;
            for level in 1..self.stages {
                self.st[level].up_block(&cur[..len], len, other);
                std::mem::swap(&mut cur, &mut other);
                len *= 2;
            }
            // the pad delay first, then the curve, in two passes (same values, same order)
            for v in cur[..len].iter_mut() {
                *v = self.pad_in(*v);
            }
            for v in cur[..len].iter_mut() {
                *v = f(*v);
            }
            let mut level = self.stages;
            while level > 0 {
                level -= 1;
                self.st[level].down_block(&cur[..len], len / 2, other);
                std::mem::swap(&mut cur, &mut other);
                len /= 2;
            }
            x[start..start + m].copy_from_slice(&cur[..m].iter().map(|v| self.pad_out(*v)).collect::<Vec<_>>());
            start += m;
        }
    }

    /// The upsampling half only (Prism's oversampled paths capture each upsampled sample
    /// through the curve callback and discard the down half): stages up + the input pad,
    /// writing `n * factor()` samples to `dst`.
    pub fn up_only(&mut self, x: &[f32], n: usize, dst: &mut [f32]) {
        let cap = BLOCK_BASE << MAX_STAGES;
        let mut buf_a = vec![0.0f32; cap];
        let mut buf_b = vec![0.0f32; cap];
        let mut start = 0;
        let mut written = 0usize;
        while start < n {
            let m = BLOCK_BASE.min(n - start);
            let (mut cur, mut other) = (&mut buf_a, &mut buf_b);
            self.st[0].up_block(&x[start..start + m], m, cur);
            let mut len = 2 * m;
            for level in 1..self.stages {
                self.st[level].up_block(&cur[..len], len, other);
                std::mem::swap(&mut cur, &mut other);
                len *= 2;
            }
            for v in cur[..len].iter_mut() {
                *v = self.pad_in(*v);
            }
            dst[written..written + len].copy_from_slice(&cur[..len]);
            written += len;
            start += m;
        }
    }

    /// The decimating half only (Prism feeds the high-rate samples back through the curve
    /// callback): `src` holds `n * factor()` samples; the input pad is fed the discarded
    /// upsampled zeros in the C++, so only output pad delay applies here.
    pub fn down_only(&mut self, out: &mut [f32], n: usize, src: &[f32]) {
        let cap = BLOCK_BASE << MAX_STAGES;
        let mut buf_a = vec![0.0f32; cap];
        let mut buf_b = vec![0.0f32; cap];
        let mut start = 0usize;
        let factor = self.factor() as usize;
        while start < n {
            let m = BLOCK_BASE.min(n - start);
            let hi = m * factor;
            buf_a[..hi].copy_from_slice(&src[start * factor..start * factor + hi]);
            let (mut cur, mut other): (&mut [f32], &mut [f32]) = (&mut buf_a, &mut buf_b);
            let mut len = hi;
            let mut level = self.stages;
            while level > 0 {
                level -= 1;
                self.st[level].down_block(&cur[..len], len / 2, other);
                std::mem::swap(&mut cur, &mut other);
                len /= 2;
            }
            for (i, v) in cur[..m].iter().enumerate() {
                out[start + i] = self.pad_out(*v);
            }
            start += m;
        }
    }

    fn pad_in(&mut self, x: f32) -> f32 {
        if self.hi_pad_len == 0 {
            return x;
        }
        let y = self.hi_pad[self.hi_pad_pos];
        self.hi_pad[self.hi_pad_pos] = x;
        self.hi_pad_pos = (self.hi_pad_pos + 1) % self.hi_pad_len;
        y
    }

    fn pad_out(&mut self, x: f32) -> f32 {
        if self.lo_pad_len == 0 {
            return x;
        }
        let y = self.lo_pad[self.lo_pad_pos];
        self.lo_pad[self.lo_pad_pos] = x;
        self.lo_pad_pos = (self.lo_pad_pos + 1) % self.lo_pad_len;
        y
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn latency_is_constant_across_factors() {
        assert_eq!(Oversampler::latency(), 55);
        let mut os = Oversampler::new();
        for f in [2, 4, 8] {
            os.set_factor(f);
            assert_eq!(os.factor(), f);
        }
    }

    #[test]
    fn pads_are_whole_base_rate_samples() {
        // factor 4: raw units 210 of 4 -> 2 samples of high-rate pad; the low pad fills the rest
        let mut os = Oversampler::new();
        os.set_factor(4);
        assert_eq!(os.hi_pad_len, 2);
        assert_eq!(os.lo_pad_len, 2);
        os.set_factor(2);
        assert_eq!(os.hi_pad_len, 0);
        assert_eq!(os.lo_pad_len, 8);
        os.set_factor(8);
        assert_eq!(os.hi_pad_len, 6);
        assert_eq!(os.lo_pad_len, 0);
    }

    #[test]
    fn identity_curve_delays_by_the_latency() {
        let mut os = Oversampler::new();
        os.set_factor(4);
        let n = 1024;
        let input: Vec<f32> = (0..n).map(|i| ((i as f32) * 0.02).sin()).collect();
        let mut x = input.clone();
        os.process(&mut x, n, |v| v);
        let lat = Oversampler::latency() as usize;
        for i in lat + 10..n - 10 {
            assert!((x[i] - input[i - lat]).abs() < 2e-4, "i={i} {} {}", x[i], input[i - lat]);
        }
    }

    #[test]
    fn block_size_does_not_change_the_output() {
        let n = 500;
        let input: Vec<f32> = (0..n).map(|i| ((i as f32) * 0.13).cos() * 0.5).collect();
        let mut whole = input.clone();
        let mut os = Oversampler::new();
        os.process(&mut whole, n, |v| v * 0.5);

        let mut parts = input.clone();
        let mut os2 = Oversampler::new();
        // the public call is already block based; feeding two halves keeps the history
        os2.process(&mut parts[..137], 137, |v| v * 0.5);
        os2.process(&mut parts[137..], n - 137, |v| v * 0.5);
        assert_eq!(whole, parts);
    }

    #[test]
    fn a_tone_survives_the_round_trip() {
        let mut os = Oversampler::new();
        for f in [2, 4, 8] {
            os.set_factor(f);
            os.reset();
            let n = 2048;
            let input: Vec<f32> = (0..n).map(|i| 0.5 * ((i as f32) * 0.01).sin()).collect();
            let mut x = input.clone();
            os.process(&mut x, n, |v| v);
            let lat = Oversampler::latency() as usize;
            let e_in: f32 = input[100..n - lat].iter().map(|v| v * v).sum();
            let e_out: f32 = x[100 + lat..n].iter().map(|v| v * v).sum();
            assert!((e_in - e_out).abs() / e_in < 0.01, "factor {f}: {e_in} {e_out}");
        }
    }
}

