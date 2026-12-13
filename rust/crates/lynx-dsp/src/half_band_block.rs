//! Port of `src/core/HalfBandBlock.h`.
//!
//! One stage of a half-band polyphase FIR oversampler over a block of samples: the same sums
//! as one sample at a time, each output still adding its taps in the same order from 0.
//! The stage's history is left as that many single steps leave it, so blocks of any size give
//! the same samples, bit for bit.
//!
//! `Stage` holds: taps (non-zero side taps, the centre excluded), centre_delay ((c - 1) / 2 in
//! input samples), up_pos / down_pos, coef[taps] (h[2j]) and the rings up_hist / even_hist /
//! odd_hist (size 2 * taps: mirrored at + taps, the newest sample at the position).
//!
//! The C++ runs `sums` in SSE lanes; every lane accumulates j = 0 … L - 1 in the same order, so
//! the scalar loop here is the same bits.

pub const MAX_TAPS: usize = 64;
pub const MAX_BLOCK: usize = 256;

/// acc[k] = sum coef[j] . lin[L - 1 + k - j] over j = 0 … L - 1, summed in that order from 0
pub fn sums(coef: &[f32], l: usize, lin: &[f32], count: usize, acc: &mut [f32]) {
    let p = l - 1;
    for k in 0..count {
        let mut a = 0.0f32;
        for j in 0..l {
            a += coef[j] * lin[p + k - j];
        }
        acc[k] = a;
    }
}

#[derive(Clone, Debug)]
pub struct Stage {
    pub taps: usize,
    pub centre_delay: usize,
    pub up_pos: usize,
    pub down_pos: usize,
    pub coef: Vec<f32>,
    pub up_hist: Vec<f32>,
    pub even_hist: Vec<f32>,
    pub odd_hist: Vec<f32>,
}

impl Stage {
    pub fn new(taps: usize, centre_delay: usize, coef: Vec<f32>) -> Self {
        assert_eq!(coef.len(), taps);
        Self {
            taps,
            centre_delay,
            up_pos: 0,
            down_pos: 0,
            coef,
            up_hist: vec![0.0; 2 * taps],
            even_hist: vec![0.0; 2 * taps],
            odd_hist: vec![0.0; 2 * taps],
        }
    }

    /// up: m samples in (m <= MAX_BLOCK), 2m out: y[2k] = 2 . the half-band of the input,
    /// y[2k + 1] = the input centre_delay samples back (as m calls of a per-sample up)
    pub fn up_block(&mut self, input: &[f32], m: usize, out: &mut [f32]) {
        let l = self.taps;
        let p = l - 1;
        let mut lin = vec![0.0f32; p + m];
        for j in 0..p {
            lin[p - 1 - j] = self.up_hist[self.up_pos + j];
        }
        lin[p..p + m].copy_from_slice(&input[..m]);
        let mut acc = vec![0.0f32; m];
        sums(&self.coef, l, &lin, m, &mut acc);
        for k in 0..m {
            out[2 * k] = 2.0 * acc[k];
            out[2 * k + 1] = lin[p + k - self.centre_delay];
        }
        self.up_pos = ((self.up_pos as isize - m as isize) % l as isize + l as isize) as usize % l;
        for j in 0..l {
            let v = lin[p + m - 1 - j];
            let q = (self.up_pos + j) % l;
            self.up_hist[q] = v;
            self.up_hist[q + l] = v;
        }
    }

    /// down: m (even, odd) pairs in, m out: the half-band of the even samples + half the odd one
    /// centre_delay + 1 back
    pub fn down_block(&mut self, input: &[f32], m: usize, out: &mut [f32]) {
        let l = self.taps;
        let p = l - 1;
        let mut even_lin = vec![0.0f32; p + m];
        let mut odd_lin = vec![0.0f32; p + m];
        for j in 0..p {
            even_lin[p - 1 - j] = self.even_hist[self.down_pos + j];
            odd_lin[p - 1 - j] = self.odd_hist[self.down_pos + j];
        }
        for k in 0..m {
            even_lin[p + k] = input[2 * k];
            odd_lin[p + k] = input[2 * k + 1];
        }
        let mut acc = vec![0.0f32; m];
        sums(&self.coef, l, &even_lin, m, &mut acc);
        for k in 0..m {
            out[k] = acc[k] + 0.5 * odd_lin[p + k - self.centre_delay - 1];
        }
        self.down_pos = ((self.down_pos as isize - m as isize) % l as isize + l as isize) as usize % l;
        for j in 0..l {
            let q = (self.down_pos + j) % l;
            self.even_hist[q] = even_lin[p + m - 1 - j];
            self.even_hist[q + l] = even_lin[p + m - 1 - j];
            self.odd_hist[q] = odd_lin[p + m - 1 - j];
            self.odd_hist[q + l] = odd_lin[p + m - 1 - j];
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn stage() -> Stage {
        // a small half-band stage: three side taps, centre delay 1
        let coef = vec![0.3128, -0.0934, 0.0402];
        Stage::new(3, 1, coef)
    }

    #[test]
    fn up_is_block_size_independent() {
        let input: Vec<f32> = (0..64).map(|i| ((i as f32) * 0.21).sin()).collect();
        let mut whole = stage();
        let mut a = vec![0.0f32; 128];
        whole.up_block(&input, 64, &mut a);

        let mut parts = stage();
        let mut b = vec![0.0f32; 128];
        for (s, chunk) in input.chunks(7).enumerate() {
            let m = chunk.len();
            parts.up_block(chunk, m, &mut b[2 * s * 7..]);
        }
        assert_eq!(a, b);
        assert_eq!(whole.up_pos, parts.up_pos);
        assert_eq!(whole.up_hist, parts.up_hist);
    }

    #[test]
    fn down_is_block_size_independent() {
        let input: Vec<f32> = (0..128).map(|i| ((i as f32) * 0.13).cos()).collect();
        let mut whole = stage();
        let mut a = vec![0.0f32; 64];
        whole.down_block(&input, 64, &mut a);

        let mut parts = stage();
        let mut b = vec![0.0f32; 64];
        for (s, chunk) in input.chunks(14).enumerate() {
            let m = chunk.len() / 2;
            parts.down_block(chunk, m, &mut b[s * 7..]);
        }
        assert_eq!(a, b);
        assert_eq!(whole.down_pos, parts.down_pos);
    }

    #[test]
    fn sums_matches_a_direct_convolution() {
        let coef = [0.5f32, 0.25, -0.125];
        let lin: Vec<f32> = (0..20).map(|i| i as f32 * 0.1).collect();
        let mut acc = vec![0.0f32; 8];
        sums(&coef, 3, &lin, 8, &mut acc);
        for k in 0..8 {
            let mut a = 0.0f32;
            for j in 0..3 {
                a += coef[j] * lin[2 + k - j];
            }
            assert_eq!(acc[k], a);
        }
    }

    #[test]
    fn up_then_down_returns_a_band_limited_signal() {
        let mut s = stage();
        let input: Vec<f32> = (0..512).map(|i| ((i as f32) * 0.01).sin()).collect();
        let mut up = vec![0.0f32; 1024];
        s.up_block(&input, 512, &mut up);
        let mut down = vec![0.0f32; 512];
        s.down_block(&up, 512, &mut down);
        // the chain is linear and stable: a bounded input gives bounded output
        assert!(down.iter().all(|v| v.is_finite() && v.abs() < 4.0));
        assert!(down[256..].iter().any(|v| v.abs() > 1e-3));
    }
}
