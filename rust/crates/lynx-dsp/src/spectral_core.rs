//! Port of `src/core/SpectralCore.h`.
//!
//! Round 190ko: the short-time Fourier frame both of LYNX's spectral effects run on.
//! A stereo pair is transformed as one complex signal (left = real, right = imaginary), so one
//! complex FFT per hop gives both channels' spectra. Hann analysis and synthesis windows, a hop of
//! a quarter frame (the windows' squared sum is constant, 1.5, and is divided out), frame sizes
//! 256 … 4096. All memory is taken in prepare(); process() does not allocate.

use crate::complex::C32;

pub type Cpx = C32;
pub const PI: f64 = 3.14159265358979323846;

/// in-place radix-2 FFT of a power-of-two size with its own tables
#[derive(Clone, Debug, Default)]
pub struct Fft {
    n: usize,
    twiddle: Vec<Cpx>,
    rev: Vec<usize>,
}

impl Fft {
    pub fn prepare(&mut self, size: usize) {
        self.n = size;
        self.twiddle = (0..size / 2).map(|i| C32::polar(1.0, (-2.0 * PI * i as f64 / size as f64) as f32)).collect();
        self.rev = vec![0; size];
        let mut bits = 0;
        while (1usize << bits) < size {
            bits += 1;
        }
        for i in 0..size {
            let mut r = 0;
            for b in 0..bits {
                r |= ((i >> b) & 1) << (bits - 1 - b);
            }
            self.rev[i] = r;
        }
    }

    pub fn size(&self) -> usize {
        self.n
    }

    /// forward (e^-iωt); inverse = conjugate twiddles, unscaled
    pub fn run(&self, a: &mut [Cpx], inverse: bool) {
        let n = self.n;
        for i in 0..n {
            if i < self.rev[i] {
                a.swap(i, self.rev[i]);
            }
        }
        let mut len = 2;
        while len <= n {
            let half = len >> 1;
            let step = n / len;
            let mut i = 0;
            while i < n {
                for j in 0..half {
                    let mut w = self.twiddle[j * step];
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

/// Splits the packed transform Z of (l + i r) into the two real signals' half spectra (bins 0 … n/2)
pub fn unpack(z: &[Cpx], n: usize, left: &mut [Cpx], right: &mut [Cpx]) {
    for k in 0..=n / 2 {
        let a = z[k];
        let b = z[(n - k) & (n - 1)].conj();
        left[k] = (a + b) * 0.5;
        right[k] = C32::new(0.0, -0.5) * (a - b);
    }
}

/// the reverse: two half spectra -> the packed full spectrum of (l + i r)
pub fn pack(left: &[Cpx], right: &[Cpx], n: usize, z: &mut [Cpx]) {
    for k in 0..=n / 2 {
        let zl = left[k];
        let zr = right[k];
        z[k] = zl + C32::new(0.0, 1.0) * zr;
        if k > 0 && k < n / 2 {
            z[n - k] = zl.conj() + C32::new(0.0, 1.0) * zr.conj();
        }
    }
}

/// The stereo STFT: feed samples, a callback edits each frame's two half spectra (bins 0 … size/2)
/// in place. Latency: size samples.
#[derive(Clone, Debug, Default)]
pub struct Stft {
    fft: Fft,
    size: usize,
    hop: usize,
    fill: usize,
    read_pos: usize,
    since_hop: usize,
    window: Vec<f32>,
    in_l: Vec<f32>,
    in_r: Vec<f32>,
    out_l: Vec<f32>,
    out_r: Vec<f32>,
    work: Vec<Cpx>,
    spec_l: Vec<Cpx>,
    spec_r: Vec<Cpx>,
}

impl Stft {
    pub fn prepare(&mut self, frame_size: usize) {
        self.size = frame_size;
        self.hop = frame_size / 4;
        self.fft.prepare(frame_size);
        self.window = (0..frame_size)
            .map(|i| (0.5 - 0.5 * (2.0 * PI * i as f64 / frame_size as f64).cos()) as f32)
            .collect();
        self.in_l = vec![0.0; frame_size];
        self.in_r = vec![0.0; frame_size];
        self.out_l = vec![0.0; frame_size * 2];
        self.out_r = vec![0.0; frame_size * 2];
        self.work = vec![Cpx::default(); frame_size];
        self.spec_l = vec![Cpx::default(); frame_size / 2 + 1];
        self.spec_r = vec![Cpx::default(); frame_size / 2 + 1];
        self.reset();
    }

    pub fn reset(&mut self) {
        self.in_l.fill(0.0);
        self.in_r.fill(0.0);
        self.out_l.fill(0.0);
        self.out_r.fill(0.0);
        self.fill = 0;
        self.read_pos = 0;
    }

    pub fn frame_size(&self) -> usize {
        self.size
    }

    pub fn hop_size(&self) -> usize {
        self.hop
    }

    pub fn bins(&self) -> usize {
        self.size / 2 + 1
    }

    pub fn latency(&self) -> usize {
        self.size
    }

    /// processes n samples in place; on_frame (left, right) edits the half spectra
    pub fn process<F>(&mut self, l: &mut [f32], r: &mut [f32], n: usize, mut on_frame: F)
    where
        F: FnMut(&mut [Cpx], &mut [Cpx]),
    {
        for i in 0..n {
            // the input history: the newest `size` samples, written at `fill` (a ring)
            self.in_l[self.fill] = l[i];
            self.in_r[self.fill] = r[i];
            self.fill = (self.fill + 1) % self.size;
            // the output: read the accumulator, clear behind
            let o = self.read_pos;
            l[i] = self.out_l[o];
            r[i] = self.out_r[o];
            self.out_l[o] = 0.0;
            self.out_r[o] = 0.0;
            self.read_pos = (self.read_pos + 1) % (self.size * 2);
            self.since_hop += 1;
            if self.since_hop >= self.hop {
                self.since_hop = 0;
                self.frame(&mut on_frame);
            }
        }
    }

    fn frame<F>(&mut self, on_frame: &mut F)
    where
        F: FnMut(&mut [Cpx], &mut [Cpx]),
    {
        for j in 0..self.size {
            let s = (self.fill + j) % self.size;
            self.work[j] = Cpx::new(self.in_l[s] * self.window[j], self.in_r[s] * self.window[j]);
        }
        self.fft.run(&mut self.work, false);
        unpack(&self.work, self.size, &mut self.spec_l, &mut self.spec_r);
        on_frame(&mut self.spec_l, &mut self.spec_r);
        pack(&self.spec_l, &self.spec_r, self.size, &mut self.work);
        self.fft.run(&mut self.work, true);
        // overlap-add: the frame's first sample lands `size` samples after the oldest input sample
        // it holds, i.e. the output is the input delayed by exactly `size` samples when nothing is changed
        let scale = 1.0 / (self.size as f32 * 1.5);
        for j in 0..self.size {
            let w = self.window[j] * scale;
            let o = (self.read_pos + j) % (self.size * 2);
            self.out_l[o] += self.work[j].real() * w;
            self.out_r[o] += self.work[j].imag() * w;
        }
    }
}

/// a small deterministic random generator (no allocation, same sequence on every platform)
#[derive(Clone, Copy, Debug)]
pub struct Rand {
    pub s: u32,
}

impl Default for Rand {
    fn default() -> Self {
        Self { s: 0x1234_5678 }
    }
}

impl Rand {
    pub fn next(&mut self) -> u32 {
        self.s ^= self.s << 13;
        self.s ^= self.s >> 17;
        self.s ^= self.s << 5;
        self.s
    }

    pub fn uni(&mut self) -> f32 {
        (self.next() >> 8) as f32 * (1.0 / 16777216.0)
    }

    pub fn bi(&mut self) -> f32 {
        2.0 * self.uni() - 1.0
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fft_round_trips() {
        let mut fft = Fft::default();
        let n = 64;
        fft.prepare(n);
        let orig: Vec<Cpx> = (0..n).map(|i| Cpx::new((i as f32 * 0.1).sin(), (i as f32 * 0.07).cos())).collect();
        let mut a = orig.clone();
        fft.run(&mut a, false);
        fft.run(&mut a, true);
        for (x, y) in a.iter().zip(orig.iter()) {
            assert!((x.re / n as f32 - y.re).abs() < 1e-5);
            assert!((x.im / n as f32 - y.im).abs() < 1e-5);
        }
    }

    #[test]
    fn fft_of_a_cosine_peaks_at_its_bin() {
        let mut fft = Fft::default();
        let n = 64;
        fft.prepare(n);
        let bin = 5;
        let mut a: Vec<Cpx> = (0..n).map(|i| Cpx::new((2.0 * PI * bin as f64 * i as f64 / n as f64).cos() as f32, 0.0)).collect();
        fft.run(&mut a, false);
        let mags: Vec<f32> = a.iter().map(|c| c.norm()).collect();
        let max = mags.iter().cloned().fold(0.0f32, f32::max);
        // a real cosine has equal peaks at bin and n - bin; everything else is far smaller
        assert!((mags[bin] - max).abs() < 1e-3);
        assert!((mags[n - bin] - max).abs() < 1e-3);
        for (k, m) in mags.iter().enumerate() {
            if k != bin && k != n - bin {
                assert!(*m < max * 1e-3, "bin {k} = {m}");
            }
        }
    }

    #[test]
    fn unpack_and_pack_round_trip() {
        let n = 32;
        let l: Vec<Cpx> = (0..1).map(|_| Cpx::new(0.3, -0.2)).collect();
        let _ = l;
        // build a packed spectrum from known left/right half spectra (bin 0 and n/2 are real for
        // real signals, so the round trip is checked on the bins in between)
        let mut left = vec![Cpx::default(); n / 2 + 1];
        let mut right = vec![Cpx::default(); n / 2 + 1];
        left[0] = Cpx::new(0.4, 0.0);
        right[0] = Cpx::new(-0.1, 0.0);
        left[n / 2] = Cpx::new(0.2, 0.0);
        right[n / 2] = Cpx::new(0.3, 0.0);
        for k in 1..n / 2 {
            left[k] = Cpx::new(k as f32 * 0.1, -0.05);
            right[k] = Cpx::new(0.02, k as f32 * 0.03);
        }
        let mut z = vec![Cpx::default(); n];
        pack(&left, &right, n, &mut z);
        let (mut l2, mut r2) = (vec![Cpx::default(); n / 2 + 1], vec![Cpx::default(); n / 2 + 1]);
        unpack(&z, n, &mut l2, &mut r2);
        for k in 0..=n / 2 {
            assert!((l2[k].re - left[k].re).abs() < 1e-6 && (l2[k].im - left[k].im).abs() < 1e-6);
            assert!((r2[k].re - right[k].re).abs() < 1e-6 && (r2[k].im - right[k].im).abs() < 1e-6);
        }
    }

    #[test]
    fn stft_with_an_identity_callback_delays_by_exactly_the_frame_size() {
        let mut stft = Stft::default();
        let size = 256;
        stft.prepare(size);
        let n = 2048;
        let mut l: Vec<f32> = (0..n).map(|i| ((i as f32) * 0.05).sin()).collect();
        let mut r: Vec<f32> = (0..n).map(|i| ((i as f32) * 0.03).cos()).collect();
        let orig_l = l.clone();
        let orig_r = r.clone();
        stft.process(&mut l, &mut r, n, |_, _| {});
        // the output is the input delayed by `size` samples (and identical, the windows dividing out)
        for i in 0..n - size {
            assert!((l[i + size] - orig_l[i]).abs() < 2e-5, "{} {} {}", i, l[i + size], orig_l[i]);
            assert!((r[i + size] - orig_r[i]).abs() < 2e-5);
        }
    }

    #[test]
    fn rand_is_deterministic_and_bounded() {
        let mut a = Rand::default();
        let mut b = Rand::default();
        for _ in 0..100 {
            let x = a.uni();
            assert_eq!(x, b.uni());
            assert!((0.0..=1.0).contains(&x));
        }
        let mut c = Rand::default();
        for _ in 0..100 {
            let x = c.bi();
            assert!((-1.0..=1.0).contains(&x));
        }
    }
}
