//! FL Studio's sampler interpolation. Port of `src/core/FlResampler.{h,cpp}`: the read-position
//! interpolators FL's native sampler channels and audio clips use — 2-point linear, 6-point
//! fifth-order polynomial ("6-point Hermite") and windowed sinc with 16…512 points (the portable
//! path of the C++ sinc; the x86 SSE reciprocal-estimate path is not reproduced bit for bit).

/// FL's playback default (24-point sinc, quality index 4).
pub const LIVE_QUALITY: i32 = 4;
/// FL's render default (32-point sinc, quality index 5).
pub const RENDER_QUALITY: i32 = 5;

const PI: f64 = 3.141592653589793;
const HALF_WIDTHS: [i32; 10] = [1, 1, 3, 8, 12, 16, 32, 64, 128, 256];

const HERMITE: [[f32; 3]; 6] = [
    [-1.0 / 24.0, 5.0 / 24.0, -5.0 / 12.0],
    [1.0 / 48.0, -1.0 / 16.0, 1.0 / 24.0],
    [5.0 / 48.0, -11.0 / 16.0, 37.0 / 24.0],
    [-5.0 / 96.0, 13.0 / 32.0, -17.0 / 48.0],
    [-3.0 / 128.0, 61.0 / 384.0, -87.0 / 64.0],
    [3.0 / 256.0, -25.0 / 256.0, 75.0 / 128.0],
];

/// The half-width of the kernel for an interpolation index (1 = linear, 2 = Hermite, >= 3 = sinc
/// with 2·N points).
pub fn half_width_for(quality: i32) -> i32 {
    HALF_WIDTHS[quality.clamp(1, 9) as usize]
}

/// FL's integer part of a read position (truncation) — and its fraction (`position - whole`).
pub fn whole_frames(position: f64) -> i64 {
    position as i64
}

/// The read speed FL computes for a pitch in cents and a rate ratio (sample rate / output rate).
pub fn speed_for(cents: f32, ratio: f64) -> f64 {
    if cents == 0.0 && ratio == 1.0 {
        return 1.0;
    }
    let per_cent = (2.0f64.ln() / 12.0) / 100.0;
    (cents as f64 * per_cent).exp() * ratio
}

/// Per-voice kernel set-up for a read speed (frames of the sample per output frame).
#[derive(Clone, Copy, Debug)]
pub struct Kernel {
    pub base_half_width: i32,
    pub half_width: i32,
    pub speed: f64,
    pub cutoff: f64,
    pub two_cos_cutoff: f64,
    pub step: f64,
    pub two_cos_step: f64,
}

impl Default for Kernel {
    fn default() -> Self {
        Self {
            base_half_width: 12,
            half_width: 12,
            speed: -1.0,
            cutoff: PI,
            two_cos_cutoff: -2.0,
            step: 0.2617993877991494,
            two_cos_step: 0.0,
        }
    }
}

impl Kernel {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn set_quality(&mut self, quality: i32) {
        self.base_half_width = half_width_for(quality);
        self.half_width = self.base_half_width;
        if self.half_width > 6 {
            self.step = PI / self.half_width as f64;
            self.two_cos_step = self.step.cos() * 2.0;
        }
        self.speed = -1.0;
    }

    pub fn set_speed(&mut self, s: f64) {
        if s == self.speed {
            return;
        }
        self.speed = s;
        if self.half_width <= 6 {
            return;
        }
        let magnitude = s.abs();
        if magnitude > 1.0 {
            self.cutoff = PI / magnitude;
            self.two_cos_cutoff = self.cutoff.cos() * 2.0;
        } else {
            self.cutoff = PI;
            self.two_cos_cutoff = -2.0;
        }
        let mut width = (magnitude.round_ties_even() as i64 + 3) & !3;
        width = width.clamp(self.base_half_width as i64, 512);
        if width as i32 != self.half_width {
            self.half_width = width as i32;
            self.step = PI / self.half_width as f64;
            self.two_cos_step = self.step.cos() * 2.0;
        }
    }
}

fn poly_sine(x: f64) -> f64 {
    // x in [0, 2π): an odd polynomial (to r^23 on [-π/2, π/2]) instead of library sine calls
    let half_pi = 1.5707963267948966;
    let mut r = if x > PI { x - 6.283185307179586 } else { x };
    r = if r > half_pi { PI - r } else if r < -half_pi { -PI - r } else { r };
    let r2 = r * r;
    const C: [f64; 12] = [
        1.0,
        -1.0 / 6.0,
        1.0 / 120.0,
        -1.0 / 5040.0,
        1.0 / 362880.0,
        -1.0 / 39916800.0,
        1.0 / 6227020800.0,
        -1.0 / 1307674368000.0,
        1.0 / 355687428096000.0,
        -1.0 / 121645100408832000.0,
        1.0 / 51090942171709440000.0,
        -1.0 / 25852016738884976640000.0,
    ];
    let mut q = C[11];
    for j in (0..11).rev() {
        q = q * r2 + C[j];
    }
    q * r
}

fn seeds_from(k: &Kernel, s0: f64, s1: f64, s2: f64, s3: f64, seed: &mut [f32; 8], guard: bool) -> bool {
    let mut sure = true;
    let mut put = |i: usize, v: f64, sure: &mut bool| {
        seed[i] = v as f32;
        if guard {
            *sure = *sure && (v - 1.0e-14) as f32 == (v + 1.0e-14) as f32;
        }
    };
    {
        let (a, b, c2) = (s0, s1, k.two_cos_step);
        put(7, a, &mut sure);
        put(3, b, &mut sure);
        let t = a * c2 - b;
        put(6, t, &mut sure);
        put(2, t * c2 - a, &mut sure);
    }
    {
        let (a, b, c2) = (s2, s3, k.two_cos_cutoff);
        put(5, a, &mut sure);
        put(1, b, &mut sure);
        let t = a * c2 - b;
        put(4, t, &mut sure);
        put(0, t * c2 - a, &mut sure);
    }
    sure
}

/// The sinc kernel's eight float seeds from the sines at a0…a3: a guarded polynomial sine whose
/// seeds are the library sines' bit for bit, or (plain) the library sines themselves.
pub fn sinc_seeds(k: &Kernel, a0: f64, a1: f64, a2: f64, a3: f64, seed: &mut [f32; 8], plain: bool) {
    let in_range = |x: f64| (0.0..6.283185307179586).contains(&x);
    if !plain && in_range(a0) && in_range(a1) && in_range(a2) && in_range(a3) && seeds_from(k, poly_sine(a0), poly_sine(a1), poly_sine(a2), poly_sine(a3), seed, true) {
        return;
    }
    seeds_from(k, a0.sin(), a1.sin(), a2.sin(), a3.sin(), seed, false);
}

fn linear(taps: &[f32], n: i32, frac: f64) -> f32 {
    let (a, b) = (taps[(n - 1) as usize] as f64, taps[n as usize] as f64);
    ((b - a) * frac + a) as f32
}

fn six_point(t: &[f32], frac: f64) -> f32 {
    // taps 0…5 = frames i−2 … i+3
    let x = frac - 0.5f32 as f64;
    let outer_sum = (t[5] as f64 + t[0] as f64) as f32;
    let outer_diff = (t[0] as f64 - t[5] as f64) as f32;
    let mid_sum = t[4] as f64 + t[1] as f64;
    let mid_diff = t[1] as f64 - t[4] as f64;
    let in_sum = t[3] as f64 + t[2] as f64;
    let in_diff = t[2] as f64 - t[3] as f64;
    let odd = |k: usize| outer_diff as f64 * HERMITE[k][0] as f64 + mid_diff * HERMITE[k][1] as f64 + in_diff * HERMITE[k][2] as f64;
    let even = |k: usize| outer_sum as f64 * HERMITE[k][0] as f64 + mid_sum * HERMITE[k][1] as f64 + in_sum * HERMITE[k][2] as f64;
    let mut acc = odd(0) * x;
    acc = (acc + even(1)) * x;
    acc = (acc + odd(2)) * x;
    acc = (acc + even(3)) * x;
    acc = (acc + odd(4)) * x;
    (acc + even(5)) as f32
}

/// Windowed sinc over 2N taps (the portable path): weight(d) = sin(w·d)/(π·d) · (0.36 + c +
/// 0.64·c²)/2 with c = cos(π·d/N), d = frac − m for tap m (frame i + m, m = −N+1 … N).
fn sinc(k: &Kernel, tl: &[f32], tr: &[f32], frac_in: f64) -> (f32, f32) {
    let n = k.half_width;
    let x = if frac_in < 1e-25 { 1e-25 } else { frac_in };
    let na = -k.step;
    let w = k.cutoff;
    let e0 = x * na + 1.5707963267948966;
    let e2 = x * w;
    let mut seed = [0f32; 8];
    sinc_seeds(k, e0, e0 + na, e2, e2 + w, &mut seed, false);
    let x_pi = x * PI;
    let mut d: [f32; 4] = [(x_pi - PI) as f32, x_pi as f32, ((x_pi - PI) - PI) as f32, (x_pi + PI) as f32];
    let two_pi = 6.2831855f32;
    let (cw, cn) = (k.two_cos_cutoff as f32, k.two_cos_step as f32);
    let centre = n - 1;
    let mut nx: [f32; 4] = seed[0..4].try_into().unwrap();
    let mut cu: [f32; 4] = seed[4..8].try_into().unwrap();
    let tc: [f32; 4] = [cw, cw, cn, cn];
    let step4: [f32; 4] = [-two_pi, two_pi, -two_pi, two_pi];
    let mut acc: [f32; 4] = [0.0; 4];
    for j in 0..n / 2 {
        let fwd = (centre + 1 + 2 * j) as usize;
        let back = (centre - 1 - 2 * j) as usize;
        let mut r: [f32; 4] = [0.0; 4];
        let mut v: [f32; 4] = [0.0; 4];
        let mut nn: [f32; 4] = [0.0; 4];
        for q in 0..4 {
            r[q] = 1.0f32 / d[q];
            v[q] = cu[q];
            nn[q] = nx[q] * tc[q] - v[q];
            d[q] += step4[q];
        }
        let wa = (0.64f32 * v[2] * v[2] + v[2]) + 0.36f32;
        let wb = (0.64f32 * v[3] * v[3] + v[3]) + 0.36f32;
        let a0 = v[0] * r[0] * wa;
        let a1 = v[1] * r[1] * wb;
        acc[0] += a0 * tl[fwd];
        acc[1] += a0 * tr[fwd];
        acc[2] += a1 * tl[back + 1];
        acc[3] += a1 * tr[back + 1];
        let v2: [f32; 4] = nx;
        for q in 0..4 {
            cu[q] = nn[q];
            nx[q] = nn[q] * tc[q] - v2[q];
        }
        let wc = (0.64f32 * v2[2] * v2[2] + v2[2]) + 0.36f32;
        let wd = (0.64f32 * v2[3] * v2[3] + v2[3]) + 0.36f32;
        let b0 = v2[0] * r[2] * wc;
        let b1 = v2[1] * r[3] * wd;
        acc[0] += b0 * tl[fwd + 1];
        acc[1] += b0 * tr[fwd + 1];
        acc[2] += b1 * tl[back];
        acc[3] += b1 * tr[back];
    }
    ((acc[2] + acc[0]) * 0.5, (acc[3] + acc[1]) * 0.5)
}

/// Writes the interpolated left/right frame for the fractional part `frac` (0 ≤ frac < 1).
/// `taps_*` hold frames i−N+1 … i+N (2N taps), already clamped/wrapped by the caller.
pub fn interpolate(k: &Kernel, taps_l: &[f32], taps_r: &[f32], frac: f64) -> (f32, f32) {
    if k.half_width < 3 {
        (linear(taps_l, k.half_width, frac), linear(taps_r, k.half_width, frac))
    } else if k.half_width == 3 {
        (six_point(taps_l, frac), six_point(taps_r, frac))
    } else {
        sinc(k, taps_l, taps_r, frac)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn half_widths_and_speeds() {
        assert_eq!(half_width_for(1), 1);
        assert_eq!(half_width_for(2), 3);
        assert_eq!(half_width_for(4), 12);
        assert_eq!(half_width_for(9), 256);
        assert_eq!(half_width_for(0), 1);
        assert_eq!(half_width_for(99), 256);
        assert_eq!(speed_for(0.0, 1.0), 1.0);
        assert!((speed_for(1200.0, 1.0) - 2.0).abs() < 1e-12);
        assert!((speed_for(0.0, 2.0) - 2.0).abs() < 1e-12);
        assert_eq!(whole_frames(3.9), 3);
        assert_eq!(whole_frames(-1.2), -1);
    }

    #[test]
    fn linear_and_hermite_pass_through_the_taps() {
        // linear (N=1): taps are frames i, i+1
        let mut k = Kernel::default();
        k.set_quality(1);
        let (l, r) = interpolate(&k, &[0.0, 1.0], &[2.0, 4.0], 0.25);
        assert!((l - 0.25).abs() < 1e-6 && (r - 2.5).abs() < 1e-6);
        let (l, _) = interpolate(&k, &[0.0, 1.0], &[0.0, 0.0], 0.0);
        assert_eq!(l, 0.0);

        // Hermite (N=3): a constant signal interpolates to itself, a ramp is near-exact at nodes
        k.set_quality(2);
        let (l, _) = interpolate(&k, &[1.0; 6], &[0.0; 6], 0.37);
        assert!((l - 1.0).abs() < 1e-5, "constant {l}");
        let ramp: Vec<f32> = (0..6).map(|i| i as f32).collect();
        let (l, _) = interpolate(&k, &ramp, &[0.0; 6], 0.0);
        assert!((l - 2.0).abs() < 1e-4, "node {l}"); // frac 0 -> frame i (tap 2)
    }

    #[test]
    fn sinc_reproduces_dc_and_speed_widens() {
        let mut k = Kernel::default();
        k.set_quality(LIVE_QUALITY);
        assert_eq!(k.half_width, 12);
        k.set_speed(1.0);
        let (l, r) = interpolate(&k, &[0.5f32; 24], &[0.25f32; 24], 0.3);
        assert!((l - 0.5).abs() < 1e-3, "dc left {l}");
        assert!((r - 0.25).abs() < 1e-3, "dc right {r}");

        // a fast read widens the kernel (rounded up to a multiple of 4, capped at 512)
        let mut k2 = Kernel::default();
        k2.set_quality(LIVE_QUALITY);
        k2.set_speed(100.0);
        assert_eq!(k2.half_width, 100);
        assert!((k2.cutoff - PI / 100.0).abs() < 1e-15);
        k2.set_speed(1e9);
        assert_eq!(k2.half_width, 512);
        k2.set_speed(0.5);
        assert_eq!(k2.cutoff, PI);
        assert_eq!(k2.half_width, 12, "the base width is the floor");
    }

    #[test]
    fn poly_sine_matches_the_library_sine() {
        for i in 0..200 {
            let x = i as f64 * 0.0314159;
            assert!((poly_sine(x % 6.283185307179586) - x.sin()).abs() < 1e-12, "{x}");
        }
        let mut k = Kernel::default();
        k.set_quality(LIVE_QUALITY);
        let mut guarded = [0f32; 8];
        let mut plain = [0f32; 8];
        sinc_seeds(&k, 0.7, 0.44, 1.1, 4.24, &mut guarded, false);
        sinc_seeds(&k, 0.7, 0.44, 1.1, 4.24, &mut plain, true);
        for i in 0..8 {
            assert!((guarded[i] - plain[i]).abs() <= 1e-6, "seed {i}: {} vs {}", guarded[i], plain[i]);
        }
    }
}
