//! Port of `src/core/Corrode.h`.
//!
//! Corrode (round 190kk): LYNX's degrader - a very short delay whose time is moved by a sine or
//! by band-passed noise, so the input picks up phase noise, buzz and grit that grow with
//! frequency. It is the engine an imported Ableton Live "Erosion" opens on. Clean-room: every
//! law below comes from LYNX's own measurements of Live 12.4's output on test tones: the device
//! is pure phase modulation, adds nothing on silence and is exactly transparent at Amount 0.
//!
//!   delay(t) = base + (1 - noise) · sineDepth · sin (2π f t + φ) + noise · noiseDepth · n(t)
//!   - sineDepth = 158 µs · Amount (peak); Stereo turns the right channel's sine towards the
//!     opposite phase (180° at 1);
//!   - n(t): white noise through a band pass at Frequency, Width octaves wide, normalised to unit
//!     rms, so the depth does not follow the band's place;
//!     noiseDepth = 81 µs · Amount · (Width / 0.5)^k rms, k from 0.58 (60 Hz) to 0.31 (12 kHz);
//!     Stereo blends the right channel's noise towards an independent one;
//!   - base: a fixed 1 ms, reported as latency, so the modulation swings both ways round the dry
//!     timing.

pub mod param {
    pub const AMOUNT: usize = 0;
    pub const FREQUENCY: usize = 1;
    pub const WIDTH: usize = 2;
    pub const NOISE: usize = 3;
    pub const STEREO: usize = 4;
    pub const COUNT: usize = 5;
}

// ---- the knob laws (all parameters 0..1) ----
/// 20 Hz … 18 kHz (log)
pub fn frequency_hz(v: f32) -> f64 {
    20.0 * 900.0f64.powf(v.clamp(0.0, 1.0) as f64)
}

pub fn frequency_value(hz: f64) -> f32 {
    ((hz.max(1.0) / 20.0).ln() / 900.0f64.ln()).clamp(0.0, 1.0) as f32
}

/// 0.1 … 2.5 octaves
pub fn width_oct(v: f32) -> f64 {
    0.1 + 2.4 * v.clamp(0.0, 1.0) as f64
}

pub fn width_value(oct: f64) -> f32 {
    ((oct - 0.1) / 2.4).clamp(0.0, 1.0) as f32
}

// ---- the measured laws ----
pub const SINE_PEAK_US: f64 = 158.0; // at Amount 1
pub const NOISE_RMS_US: f64 = 81.0; // at Amount 1, Width 0.5
pub const BASE_MS: f64 = 1.0;

pub fn sine_depth_us(amount: f64) -> f64 {
    SINE_PEAK_US * amount.clamp(0.0, 1.0)
}

/// the depth's growth with Width, (Width / 0.5)^k, flattens towards high frequencies
/// [FITTED: k 0.58 at 60 Hz, 0.48 at 1 kHz, 0.39 … 0.42 at 5 kHz, 0.31 at 12 kHz]
pub fn width_exponent(hz: f64) -> f64 {
    (0.771 - 0.103 * hz.max(20.0).log10()).clamp(0.2, 0.65)
}

pub fn noise_depth_us(amount: f64, width_octaves: f64, hz: f64) -> f64 {
    NOISE_RMS_US * amount.clamp(0.0, 1.0) * (width_octaves.max(0.05) / 0.5).powf(width_exponent(hz))
}

/// The legacy Erosion's Amplitude (0 … 200) as Amount: its sine's peak deviation is 0.81 µs per
/// unit; its noise's rms deviation at Width 0.3 is 0.34 µs per unit, scaled to Corrode's Width law.
pub fn legacy_sine_amount(amplitude: f64) -> f64 {
    (amplitude * 0.81 / SINE_PEAK_US).clamp(0.0, 1.0)
}

pub fn legacy_noise_amount(amplitude: f64, hz: f64) -> f64 {
    let rms = 0.34 * amplitude.clamp(0.0, 200.0);
    // (the depth holds at Width 0.3; both follow the same width law)
    (rms / noise_depth_us(1.0, 0.3, hz)).clamp(0.0, 1.0)
}

fn det3(q: &[[f64; 3]; 3]) -> f64 {
    q[0][0] * (q[1][1] * q[2][2] - q[1][2] * q[2][1]) - q[0][1] * (q[1][0] * q[2][2] - q[1][2] * q[2][0])
        + q[0][2] * (q[1][0] * q[2][1] - q[1][1] * q[2][0])
}

/// The band pass's output variance for unit white noise in, from its state-space form
/// (Lyapunov, closed form): the noise is scaled by its inverse so n(t) has unit rms at any
/// Frequency / Width.
pub fn biquad_noise_gain(b0: f64, b1: f64, b2: f64, a1: f64, a2: f64) -> f64 {
    // DF2T: s1' = -a1 s1 + s2 + (b1 - a1 b0) u ; s2' = -a2 s1 + (b2 - a2 b0) u ; y = s1 + b0 u
    let a = [[-a1, 1.0], [-a2, 0.0]];
    let b = [b1 - a1 * b0, b2 - a2 * b0];
    // P = A P A^T + B B^T, P symmetric: unknowns p00, p01, p11
    // with A = [[a1v, 1], [a2v, 0]]: p00 = a1v^2 p00 + 2 a1v p01 + p11 + B0^2,
    // p01 = a1v a2v p00 + a2v p01 + B0 B1, p11 = a2v^2 p00 + B1^2
    let a1v = a[0][0];
    let a2v = a[1][0];
    let m = [
        [1.0 - a1v * a1v, -2.0 * a1v, -1.0],
        [-a1v * a2v, 1.0 - a2v, 0.0],
        [-a2v * a2v, 0.0, 1.0],
    ];
    let r = [b[0] * b[0], b[0] * b[1], b[1] * b[1]];
    // Cramer
    let d = det3(&m);
    if d.abs() < 1.0e-300 {
        return 1.0;
    }
    let mut mx = [[0.0f64; 3]; 3];
    for i in 0..3 {
        for j in 0..3 {
            mx[i][j] = if j == 0 { r[i] } else { m[i][j] };
        }
    }
    let p00 = det3(&mx) / d;
    (p00 + b0 * b0).max(1.0e-12) // y = s1 + b0 u: var = p00 + b0²
}

const SIZE: usize = 1 << 12; // (1 ms base at 192 kHz = 192 samples; room for the swing)
const MASK: usize = SIZE - 1;

#[derive(Clone, Copy, Debug, Default)]
struct Band {
    s1: f64,
    s2: f64,
}

#[derive(Clone, Debug)]
pub struct Engine {
    rate: f64,
    base: i32,
    lines: [[f32; SIZE]; 2],
    write: usize,
    phase: f64,
    bands: [Band; 2],
    b0: f64,
    b2: f64,
    a1: f64,
    a2: f64,
    noise_norm: f64,
    last_f: f64,
    last_w: f64,
    smoothed: f64,
    seed: u32,
}

impl Default for Engine {
    fn default() -> Self {
        Self::new()
    }
}

impl Engine {
    pub fn new() -> Self {
        let mut e = Self {
            rate: 48000.0,
            base: 48,
            lines: [[0.0; SIZE]; 2],
            write: 0,
            phase: 0.0,
            bands: [Band::default(); 2],
            b0: 0.0,
            b2: 0.0,
            a1: 0.0,
            a2: 0.0,
            noise_norm: 1.0,
            last_f: -1.0,
            last_w: -1.0,
            smoothed: -1.0,
            seed: 0x9e37_79b9,
        };
        e.prepare(48000.0);
        e
    }

    pub fn prepare(&mut self, sample_rate: f64) {
        self.rate = if sample_rate > 0.0 { sample_rate } else { 48000.0 };
        self.base = 4.max((BASE_MS * 1.0e-3 * self.rate).round() as i32);
        self.reset();
    }

    pub fn latency(&self) -> i32 {
        self.base
    }

    pub fn reset(&mut self) {
        for line in self.lines.iter_mut() {
            line.fill(0.0);
        }
        self.write = 0;
        self.phase = 0.0;
        for b in self.bands.iter_mut() {
            *b = Band::default();
        }
        self.smoothed = -1.0;
        self.seed = 0x9e37_79b9;
        self.last_f = -1.0;
        self.last_w = -1.0;
    }

    pub fn process(&mut self, l: &mut [f32], r: &mut [f32], n: usize, p: &[f32]) {
        let amt = p[param::AMOUNT].clamp(0.0, 1.0) as f64;
        let hz = frequency_hz(p[param::FREQUENCY]).min(0.45 * self.rate);
        let w = width_oct(p[param::WIDTH]);
        let blend = p[param::NOISE].clamp(0.0, 1.0) as f64;
        let st = p[param::STEREO].clamp(0.0, 1.0) as f64;
        if hz != self.last_f || w != self.last_w {
            self.design(hz, w);
        }
        let to_samples = self.rate * 1.0e-6;
        let sine_d = (1.0 - blend) * sine_depth_us(amt) * to_samples;
        let noise_d = blend * noise_depth_us(amt, w, hz) * to_samples * self.noise_norm;
        let c = (1.5707963267948966 * st).cos();
        let s = (1.0f64 - c * c).max(0.0).sqrt();
        let right_phase = 3.141592653589793 * st;
        let dphi = 6.283185307179586 * hz / self.rate;
        let limit = self.base as f64 - 2.0;
        if self.smoothed < 0.0 {
            self.smoothed = amt;
        }
        let glide = 1.0 - (-1.0 / (0.005 * self.rate)).exp(); // (Amount moves within ~5 ms)
        for i in 0..n {
            self.smoothed += (amt - self.smoothed) * glide;
            let scale = if amt > 1.0e-9 { self.smoothed / amt } else { 0.0 };
            // the noise: one white source per channel through the band pass; the right one blends to its own
            let w0 = self.white();
            let n0 = self.band(0, w0);
            let w1 = self.white();
            let n1 = self.band(1, w1);
            let noise_l = n0;
            let noise_r = c * n0 + s * n1;
            let sl = self.phase.sin();
            let sr = (self.phase + right_phase).sin();
            self.phase += dphi;
            if self.phase > 6.283185307179586 {
                self.phase -= 6.283185307179586;
            }
            let dev = [scale * (sine_d * sl + noise_d * noise_l), scale * (sine_d * sr + noise_d * noise_r)];
            for ch in 0..2 {
                let io = if ch == 0 { &mut *l } else { &mut *r };
                let line = &mut self.lines[ch];
                line[self.write] = io[i];
                let delay = self.base as f64 + dev[ch].clamp(-limit, limit);
                io[i] = Self::read(line, self.write, delay);
            }
            self.write = (self.write + 1) & MASK;
        }
    }

    fn design(&mut self, hz: f64, w: f64) {
        self.last_f = hz;
        self.last_w = w;
        // RBJ band pass, 0 dB peak, bandwidth in octaves
        let w0 = 6.283185307179586 * hz / self.rate;
        let sn = w0.sin();
        let cs = w0.cos();
        let alpha = sn * (0.34657359027997264 * w * w0 / sn.max(1.0e-9)).sinh(); // ln2/2 · BW · w0 / sin w0
        let a0 = 1.0 + alpha;
        self.b0 = alpha / a0;
        self.b2 = -alpha / a0;
        self.a1 = -2.0 * cs / a0;
        self.a2 = (1.0 - alpha) / a0;
        self.noise_norm = 1.0 / biquad_noise_gain(self.b0, 0.0, self.b2, self.a1, self.a2).sqrt();
    }

    fn band(&mut self, k: usize, x: f64) -> f64 {
        let b = &mut self.bands[k];
        let y = self.b0 * x + b.s1;
        b.s1 = -self.a1 * y + b.s2; // b1 = 0
        b.s2 = self.b2 * x - self.a2 * y;
        y
    }

    /// unit-variance noise (sum of four uniforms, scaled: close enough to Gaussian for a delay's jitter)
    fn white(&mut self) -> f64 {
        let mut acc = 0.0;
        for _ in 0..4 {
            self.seed ^= self.seed << 13;
            self.seed ^= self.seed >> 17;
            self.seed ^= self.seed << 5;
            acc += self.seed as f64 * (1.0 / 4294967296.0) - 0.5;
        }
        acc * 1.7320508075688772 // sqrt (12 / 4)
    }

    /// 4-point Lagrange read `delay` samples behind the newest sample
    fn read(line: &[f32; SIZE], write: usize, delay: f64) -> f32 {
        let pos = write as f64 - delay;
        let ip = pos.floor() as i32;
        let f = pos - ip as f64;
        let at = |k: i32| line[((ip + k) & MASK as i32) as usize] as f64;
        let xm1 = at(-1);
        let x0 = at(0);
        let x1 = at(1);
        let x2 = at(2);
        let c0 = -f * (f - 1.0) * (f - 2.0) / 6.0;
        let c1 = (f + 1.0) * (f - 1.0) * (f - 2.0) / 2.0;
        let c2 = -(f + 1.0) * f * (f - 2.0) / 2.0;
        let c3 = (f + 1.0) * f * (f - 1.0) / 6.0;
        (c0 * xm1 + c1 * x0 + c2 * x1 + c3 * x2) as f32
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn knob_laws_round_trip() {
        assert_eq!(frequency_hz(0.0), 20.0);
        assert!((frequency_hz(1.0) - 18000.0).abs() < 1e-9);
        for hz in [20.0, 100.0, 1000.0, 18000.0] {
            assert!((frequency_hz(frequency_value(hz)) - hz).abs() < 0.2, "{hz}");
        }
        assert_eq!(width_oct(0.0), 0.1);
        assert!((width_oct(1.0) - 2.5).abs() < 1e-12);
        for w in [0.1, 0.5, 2.5] {
            assert!((width_oct(width_value(w)) - w).abs() < 1e-6);
        }
    }

    #[test]
    fn measured_depth_laws() {
        assert_eq!(sine_depth_us(1.0), 158.0);
        assert_eq!(sine_depth_us(0.5), 79.0);
        assert_eq!(noise_depth_us(1.0, 0.5, 1000.0), 81.0);
        assert!(noise_depth_us(1.0, 1.5, 1000.0) > noise_depth_us(1.0, 0.5, 1000.0));
        // the exponent flattens towards high frequencies
        assert!(width_exponent(60.0) > width_exponent(12000.0));
        assert!((width_exponent(10.0) - 0.63699391044661).abs() < 1e-12); // clamped input, log10 20
        assert_eq!(legacy_sine_amount(200.0), 1.0);
        assert!((legacy_sine_amount(50.0) - 40.5 / 158.0).abs() < 1e-9);
        assert!(legacy_noise_amount(100.0, 1000.0) > 0.0);
        assert_eq!(legacy_noise_amount(0.0, 1000.0), 0.0);
    }

    #[test]
    fn biquad_noise_gain_is_positive_and_stable() {
        // a band pass at 1 kHz
        let w0 = 2.0 * std::f64::consts::PI * 1000.0 / 48000.0;
        let alpha = w0.sin() * 0.5;
        let a0 = 1.0 + alpha;
        let g = biquad_noise_gain(alpha / a0, 0.0, -alpha / a0, -2.0 * w0.cos() / a0, (1.0 - alpha) / a0);
        assert!(g.is_finite() && g > 0.0);
        // an unstable section falls back to 1.0 (det ~ 0 can't happen here, but the guard exists)
        assert!(biquad_noise_gain(1.0, 0.0, 0.0, -2.0, 1.0).is_finite());
    }

    #[test]
    fn zero_amount_is_transparent_with_the_base_delay() {
        let mut e = Engine::new();
        e.prepare(48000.0);
        assert_eq!(e.latency(), 48);
        let n = 1000;
        let input: Vec<f32> = (0..n).map(|i| 0.3 * ((i as f32) * 0.07).sin()).collect();
        let mut l = input.clone();
        let mut r = input.clone();
        let p = [0.0f32, 0.5, 0.5, 0.5, 0.0];
        e.process(&mut l, &mut r, n, &p);
        let base = e.latency() as usize;
        for i in 0..n - base {
            assert!((l[i + base] - input[i]).abs() < 1e-6, "i={i} {} {}", l[i + base], input[i]);
            assert!((r[i + base] - input[i]).abs() < 1e-6);
        }
    }

    #[test]
    fn amount_moves_the_delay_and_stays_finite() {
        let mut e = Engine::new();
        e.prepare(48000.0);
        let n = 4000;
        let input: Vec<f32> = (0..n).map(|i| 0.5 * ((i as f32) * 0.05).sin()).collect();
        let mut l = input.clone();
        let mut r = input.clone();
        let p = [1.0f32, 0.3, 0.5, 0.0, 0.0];
        e.process(&mut l, &mut r, n, &p);
        assert!(l.iter().all(|v| v.is_finite()));
        let base = e.latency() as usize;
        assert!(l[base + 100..].iter().zip(input[100..].iter()).any(|(a, b)| (a - b).abs() > 1e-3));
    }

    #[test]
    fn stereo_decorrelates_the_right_channel() {
        let run = |stereo: f32| {
            let mut e = Engine::new();
            e.prepare(48000.0);
            let n = 2000;
            let input: Vec<f32> = (0..n).map(|i| 0.5 * ((i as f32) * 0.13).sin()).collect();
            let mut l = input.clone();
            let mut r = input.clone();
            let p = [1.0f32, 0.5, 0.5, 1.0, stereo];
            e.process(&mut l, &mut r, n, &p);
            let diff: f32 = l[500..].iter().zip(r[500..].iter()).map(|(a, b)| (a - b).abs()).sum();
            diff
        };
        let mono = run(0.0);
        let stereo = run(1.0);
        assert!(stereo > mono * 2.0, "mono {mono} stereo {stereo}");
    }

    #[test]
    fn is_deterministic() {
        let run = || {
            let mut e = Engine::new();
            e.prepare(44100.0);
            let n = 500;
            let mut l: Vec<f32> = (0..n).map(|i| i as f32 / n as f32).collect();
            let mut r = l.clone();
            let p = [0.7f32, 0.2, 0.8, 0.6, 0.4];
            e.process(&mut l, &mut r, n, &p);
            (l, r)
        };
        assert_eq!(run(), run());
    }
}
