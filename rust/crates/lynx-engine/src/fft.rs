//! A small radix-2 complex FFT, the Rust port's own stand-in for the vendored
//! `signalsmith-linear/fft.h` used by `WarpEngines.cpp`.
//!
//! `RealFft` keeps the same interface the C++ code uses: a forward transform of `size` real frames into
//! `size / 2` complex bins (bin 0's imaginary part is the Nyquist bin), and an unscaled inverse.

#[derive(Clone, Copy, Default)]
pub struct C {
    pub re: f32,
    pub im: f32,
}

impl C {
    pub fn new(re: f32, im: f32) -> Self {
        Self { re, im }
    }
    pub fn abs(self) -> f32 {
        (self.re * self.re + self.im * self.im).sqrt()
    }
}

pub struct Fft {
    n: usize,
    bitrev: Vec<usize>,
    cos: Vec<f32>,
    sin: Vec<f32>,
}

impl Fft {
    pub fn new(n: usize) -> Self {
        debug_assert!(n.is_power_of_two());
        let bits = n.trailing_zeros();
        let mut bitrev = vec![0usize; n];
        for i in 0..n {
            bitrev[i] = if bits == 0 { 0 } else { i.reverse_bits() >> (usize::BITS - bits) };
        }
        let mut cos = vec![0.0f32; n / 2];
        let mut sin = vec![0.0f32; n / 2];
        for k in 0..n / 2 {
            let a = 2.0 * std::f64::consts::PI * k as f64 / n as f64;
            cos[k] = a.cos() as f32;
            sin[k] = a.sin() as f32;
        }
        Self {
            n,
            bitrev,
            cos,
            sin,
        }
    }

    fn transform(&self, re: &mut [f32], im: &mut [f32], inverse: bool) {
        let n = self.n;
        for i in 0..n {
            let j = self.bitrev[i];
            if i < j {
                re.swap(i, j);
                im.swap(i, j);
            }
        }
        let mut len = 2;
        while len <= n {
            let half = len / 2;
            let step = n / len;
            for start in (0..n).step_by(len) {
                for k in 0..half {
                    let wr = self.cos[k * step];
                    let wi = if inverse { self.sin[k * step] } else { -self.sin[k * step] };
                    let a = start + k;
                    let b = a + half;
                    let tr = re[b] * wr - im[b] * wi;
                    let ti = re[b] * wi + im[b] * wr;
                    re[b] = re[a] - tr;
                    im[b] = im[a] - ti;
                    re[a] += tr;
                    im[a] += ti;
                }
            }
            len *= 2;
        }
    }

    pub fn forward(&self, re: &mut [f32], im: &mut [f32]) {
        self.transform(re, im, false);
    }
    pub fn inverse(&self, re: &mut [f32], im: &mut [f32]) {
        self.transform(re, im, true);
    }
}

/// Real FFT with the C++ `RealFFT<float>` interface.
pub struct RealFft {
    fft: Fft,
    n: usize,
}

impl RealFft {
    pub fn new(n: usize) -> Self {
        Self {
            fft: Fft::new(n),
            n,
        }
    }

    /// `frame` (n real frames) -> `spectra` (n/2 bins; bin 0 = (DC, Nyquist)).
    pub fn fft(&self, frame: &[f32], spectra: &mut [C]) {
        let n = self.n;
        let mut re = frame[..n].to_vec();
        let mut im = vec![0.0f32; n];
        self.fft.forward(&mut re, &mut im);
        spectra[0] = C::new(re[0], re[n / 2]);
        for k in 1..n / 2 {
            spectra[k] = C::new(re[k], im[k]);
        }
    }

    /// `spectra` (n/2 bins) -> `frame` (n real frames), unscaled.
    pub fn ifft(&self, spectra: &[C], frame: &mut [f32]) {
        let n = self.n;
        let mut re = vec![0.0f32; n];
        let mut im = vec![0.0f32; n];
        re[0] = spectra[0].re;
        re[n / 2] = spectra[0].im;
        for k in 1..n / 2 {
            re[k] = spectra[k].re;
            im[k] = spectra[k].im;
            re[n - k] = spectra[k].re;
            im[n - k] = -spectra[k].im;
        }
        self.fft.inverse(&mut re, &mut im);
        frame[..n].copy_from_slice(&re);
    }
}
