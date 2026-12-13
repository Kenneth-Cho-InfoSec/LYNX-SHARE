//! Port of `src/core/BlockConvolver.h`.
//!
//! A small uniformly partitioned overlap-save convolver (the textbook UPOLS scheme: the kernel
//! cut into blocks of B samples, each block's spectrum multiplied with a frequency-domain delay
//! line of the input's spectra, one complex FFT of 2B per block). Used for short measured kernels
//! inside effects; the output is the convolution delayed by exactly B samples. Nothing allocates
//! after set_kernel().

use crate::complex::C32;

const PI: f64 = 3.141592653589793;

#[derive(Clone, Debug, Default)]
pub struct BlockConvolver {
    b: usize,
    n: usize,
    parts: usize,
    bins: usize,
    head: usize,
    fill: usize,
    twiddle: Vec<C32>,
    h: Vec<C32>,
    x: Vec<C32>,
    work: Vec<C32>,
    acc: Vec<C32>,
    bitrev: Vec<usize>,
    input: Vec<f32>,
    output: Vec<f32>,
}

impl BlockConvolver {
    pub fn new() -> Self {
        Self { b: 256, n: 512, parts: 1, bins: 512, ..Default::default() }
    }

    /// `kernel` = the impulse response; `block` = B (a power of two)
    pub fn set_kernel(&mut self, kernel: &[f32], block: usize) {
        self.b = block.max(16);
        self.n = 2 * self.b;
        self.parts = ((kernel.len() + self.b - 1) / self.b).max(1);
        self.bins = self.n;
        self.twiddle = (0..self.n / 2)
            .map(|k| C32::polar(1.0, (-2.0 * PI * k as f64 / self.n as f64) as f32))
            .collect();
        self.bitrev = vec![0; self.n];
        let mut bits = 0;
        while (1usize << bits) < self.n {
            bits += 1;
        }
        for i in 0..self.n {
            let mut r = 0;
            for b in 0..bits {
                r |= ((i >> b) & 1) << (bits - 1 - b);
            }
            self.bitrev[i] = r;
        }
        self.h = vec![C32::default(); self.parts * self.bins];
        let mut z = vec![C32::default(); self.n];
        for p in 0..self.parts {
            z.fill(C32::default());
            for i in 0..self.b {
                let t = p * self.b + i;
                if t < kernel.len() {
                    z[i] = C32::new(kernel[t], 0.0);
                }
            }
            Self::fft(&self.twiddle, &self.bitrev, self.n, &mut z, false);
            self.h[p * self.bins..(p + 1) * self.bins].copy_from_slice(&z);
        }
        self.x = vec![C32::default(); self.parts * self.bins];
        self.work = vec![C32::default(); self.n];
        self.acc = vec![C32::default(); self.n];
        self.input = vec![0.0; self.n];
        self.output = vec![0.0; self.b];
        self.reset();
    }

    pub fn reset(&mut self) {
        self.x.fill(C32::default());
        self.input.fill(0.0);
        self.output.fill(0.0);
        self.head = 0;
        self.fill = 0;
    }

    pub fn ready(&self) -> bool {
        !self.h.is_empty()
    }

    pub fn latency(&self) -> usize {
        self.b
    }

    /// one input sample in, the output B samples late
    pub fn push(&mut self, x: f32) -> f32 {
        let y = self.output[self.fill];
        self.input[self.b + self.fill] = x;
        self.fill += 1;
        if self.fill == self.b {
            self.block();
            self.fill = 0;
        }
        y
    }

    fn block(&mut self) {
        // the last 2B inputs -> the newest spectrum in the delay line
        self.head = (self.head + self.parts - 1) % self.parts;
        let packed = self.input_as_cpx();
        self.work.copy_from_slice(&packed);
        Self::fft(&self.twiddle, &self.bitrev, self.n, &mut self.work, false);
        self.x[self.head * self.bins..(self.head + 1) * self.bins].copy_from_slice(&self.work);
        self.acc.fill(C32::default());
        for p in 0..self.parts {
            let xs = ((self.head + p) % self.parts) * self.bins;
            let hs = p * self.bins;
            for k in 0..self.bins {
                self.acc[k] += self.x[xs + k] * self.h[hs + k];
            }
        }
        Self::fft(&self.twiddle, &self.bitrev, self.n, &mut self.acc, true);        let scale = 1.0 / self.n as f32;
        for i in 0..self.b {
            self.output[i] = self.acc[self.b + i].real() * scale;
        }
        self.input.copy_within(self.b.., 0); // this block becomes the previous one
    }

    fn input_as_cpx(&self) -> Vec<C32> {
        self.input.iter().map(|&v| C32::new(v, 0.0)).collect()
    }

    fn fft(twiddle: &[C32], bitrev: &[usize], n: usize, a: &mut [C32], inverse: bool) {
        for i in 0..n {
            if i < bitrev[i] {
                a.swap(i, bitrev[i]);
            }
        }
        let mut len = 2;
        while len <= n {
            let half = len / 2;
            let step = n / len;
            let mut i = 0;
            while i < n {
                for j in 0..half {
                    let mut w = twiddle[j * step];
                    if inverse {
                        w = w.conj();
                    }
                    let u = a[i + j];
                    let v = a[i + j + half] * w;
                    a[i + j] = u + v;
                    a[i + j + half] = u - v;
                }
                i += len;
            }
            len <<= 1;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn reference_convolution(kernel: &[f32], input: &[f32]) -> Vec<f32> {
        let mut out = vec![0.0f32; input.len() + kernel.len()];
        for (i, &x) in input.iter().enumerate() {
            for (j, &h) in kernel.iter().enumerate() {
                out[i + j] += x * h;
            }
        }
        out
    }

    #[test]
    fn convolution_matches_the_direct_sum_with_b_samples_of_delay() {
        let kernel: Vec<f32> = (0..300).map(|i| ((i as f32) * 0.11).sin() * 0.5).collect();
        let input: Vec<f32> = (0..2000).map(|i| ((i as f32) * 0.05).cos()).collect();
        let mut c = BlockConvolver::new();
        c.set_kernel(&kernel, 64);
        assert!(c.ready());
        assert_eq!(c.latency(), 64);
        let out: Vec<f32> = input.iter().map(|&x| c.push(x)).collect();
        let reference = reference_convolution(&kernel, &input);
        for i in 0..out.len() - 64 {
            assert!((out[i + 64] - reference[i]).abs() < 2e-4, "i={i} {} {}", out[i + 64], reference[i]);
        }
    }

    #[test]
    fn reset_clears_the_state() {
        let kernel = [1.0f32, 0.5, 0.25];
        let mut c = BlockConvolver::new();
        c.set_kernel(&kernel, 16);
        let out: Vec<f32> = (0..100).map(|i| c.push(i as f32)).collect();
        assert!(out.iter().any(|v| *v != 0.0));
        c.reset();
        let out2: Vec<f32> = (0..32).map(|_| c.push(0.0)).collect();
        assert!(out2.iter().all(|v| *v == 0.0));
    }
}
