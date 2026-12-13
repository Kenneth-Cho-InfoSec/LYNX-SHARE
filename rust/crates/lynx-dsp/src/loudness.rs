//! Port of `src/core/Loudness.h`.
//!
//! Loudness and true-peak metering after ITU-R BS.1770-4 / EBU R 128.
//!
//! - K-weighting: the two-stage pre-filter of BS.1770 (high shelf ≈ +4 dB above 1.5 kHz, then a
//!   38 Hz high pass), coefficients derived for any sample rate.
//! - Momentary loudness = mean square over the last 400 ms, short-term = the last 3 s, refreshed
//!   every 100 ms; L = -0.691 + 10 log10 (sum channel mean squares) (stereo: both weight 1).
//! - Integrated loudness: 400 ms blocks with 75 % overlap, gated at -70 LUFS (absolute) and
//!   10 LU below the mean of the blocks that pass (relative), in a 0.1 LU histogram.
//! - Loudness range (EBU Tech 3342): the short-term values, gated at -70 LUFS and 20 LU below
//!   their mean; LRA = the 95th minus the 10th percentile.
//! - True peak: 4× oversampling (BS.1770 annex 2; a half-band cascade with a 128-tap first
//!   stage, the samples included), the highest absolute value (dBTP), and the sample peak.

pub const SILENCE: f64 = -120.0; // reported while nothing was measured

#[derive(Clone, Copy, Debug, Default)]
pub struct Biquad {
    pub b0: f64,
    pub b1: f64,
    pub b2: f64,
    pub a1: f64,
    pub a2: f64,
    pub z1: f64,
    pub z2: f64,
}

impl Biquad {
    pub fn new() -> Self {
        Self { b0: 1.0, b1: 0.0, b2: 0.0, a1: 0.0, a2: 0.0, z1: 0.0, z2: 0.0 }
    }

    pub fn run(&mut self, x: f64) -> f64 {
        let y = self.b0 * x + self.z1;
        self.z1 = self.b1 * x - self.a1 * y + self.z2;
        self.z2 = self.b2 * x - self.a2 * y;
        y
    }

    pub fn clear(&mut self) {
        self.z1 = 0.0;
        self.z2 = 0.0;
    }
}

/// the two K-weighting stages at `sr`
pub fn k_weighting(sr: f64, shelf: &mut Biquad, high_pass: &mut Biquad) {
    const PI: f64 = 3.14159265358979323846;
    {
        let f0 = 1681.974450955533;
        let g = 3.999843853973347;
        let q = 0.7071752369554196;
        let k = (PI * f0 / sr).tan();
        let vh = 10.0f64.powf(g / 20.0);
        let vb = vh.powf(0.4996667741545416);
        let a0 = 1.0 + k / q + k * k;
        shelf.b0 = (vh + vb * k / q + k * k) / a0;
        shelf.b1 = 2.0 * (k * k - vh) / a0;
        shelf.b2 = (vh - vb * k / q + k * k) / a0;
        shelf.a1 = 2.0 * (k * k - 1.0) / a0;
        shelf.a2 = (1.0 - k / q + k * k) / a0;
    }
    {
        let f0 = 38.13547087602444;
        let q = 0.5003270373238773;
        let k = (PI * f0 / sr).tan();
        let a0 = 1.0 + k / q + k * k;
        high_pass.b0 = 1.0;
        high_pass.b1 = -2.0;
        high_pass.b2 = 1.0;
        high_pass.a1 = 2.0 * (k * k - 1.0) / a0;
        high_pass.a2 = (1.0 - k / q + k * k) / a0;
    }
}

pub fn lufs_of(mean_square: f64) -> f64 {
    if mean_square > 1e-14 { -0.691 + 10.0 * mean_square.log10() } else { SILENCE }
}

/// gated statistics in 0.1 LU bins from -70 to +10 LUFS
#[derive(Clone)]
pub struct Histogram {
    count: [i32; Self::BINS],
    energy: [f64; Self::BINS],
    total: i64,
}

impl Histogram {
    pub const LO: f64 = -70.0;
    pub const STEP: f64 = 0.1;
    pub const BINS: usize = 800;

    pub fn new() -> Self {
        Self { count: [0; Self::BINS], energy: [0.0; Self::BINS], total: 0 }
    }

    pub fn clear(&mut self) {
        self.count = [0; Self::BINS];
        self.energy = [0.0; Self::BINS];
        self.total = 0;
    }

    pub fn add(&mut self, mean_square: f64) {
        let l = lufs_of(mean_square);
        if l < Self::LO {
            return; // absolute gate
        }
        let b = (((l - Self::LO) / Self::STEP) as i32).clamp(0, Self::BINS as i32 - 1) as usize;
        self.count[b] += 1;
        self.energy[b] += mean_square;
        self.total += 1;
    }

    pub fn size(&self) -> i64 {
        self.total
    }

    /// integrated: the mean of the blocks at or above (mean of all - gate) LU
    pub fn gated_mean(&self, relative_gate_lu: f64) -> f64 {
        if self.total == 0 {
            return SILENCE;
        }
        let (mut e, mut c) = (0.0, 0i64);
        for b in 0..Self::BINS {
            e += self.energy[b];
            c += self.count[b] as i64;
        }
        let gate = lufs_of(e / c as f64) - relative_gate_lu;
        e = 0.0;
        c = 0;
        for b in self.first_bin(gate)..Self::BINS {
            e += self.energy[b];
            c += self.count[b] as i64;
        }
        if c > 0 { lufs_of(e / c as f64) } else { SILENCE }
    }

    /// LRA: the spread between two percentiles of the blocks above the relative gate
    pub fn range(&self, relative_gate_lu: f64, low_pct: f64, high_pct: f64) -> f64 {
        if self.total == 0 {
            return 0.0;
        }
        let (mut e, mut c) = (0.0, 0i64);
        for b in 0..Self::BINS {
            e += self.energy[b];
            c += self.count[b] as i64;
        }
        let first = self.first_bin(lufs_of(e / c as f64) - relative_gate_lu);
        let mut n = 0i64;
        for b in first..Self::BINS {
            n += self.count[b] as i64;
        }
        if n < 2 {
            return 0.0;
        }
        let percentile = |pct: f64| {
            let want = (pct * n as f64).ceil() as i64;
            let mut seen = 0i64;
            for b in first..Self::BINS {
                seen += self.count[b] as i64;
                if seen >= want.max(1) {
                    return Self::LO + (b as f64 + 0.5) * Self::STEP;
                }
            }
            Self::LO + (Self::BINS as f64 - 0.5) * Self::STEP
        };
        (percentile(high_pct) - percentile(low_pct)).max(0.0)
    }

    fn first_bin(&self, gate: f64) -> usize {
        // a bin is in when its centre is at or above the gate
        (((gate - Self::LO) / Self::STEP - 0.5).ceil() as i32).clamp(0, Self::BINS as i32) as usize
    }
}

impl Default for Histogram {
    fn default() -> Self {
        Self::new()
    }
}

// ---- true peak (BS.1770-4 annex 2) ----

/// sum a[k] . b[k], n a multiple of 4: four separate sums (lanes), so the compiler may use SIMD
/// without reordering anything, and the result is the same with or without it
pub fn dot4(a: &[f32], b: &[f32], n: usize) -> f32 {
    let mut s = [0.0f32; 4];
    let mut k = 0;
    while k < n {
        for j in 0..4 {
            s[j] += a[k + j] * b[k + j];
        }
        k += 4;
    }
    (s[0] + s[1]) + (s[2] + s[3])
}

/// sum c[k] . (a[k] + b[k]), n a multiple of 4: a symmetric filter folded in half
pub fn dot_folded4(c: &[f32], a: &[f32], b: &[f32], n: usize) -> f32 {
    let mut s = [0.0f32; 4];
    let mut k = 0;
    while k < n {
        for j in 0..4 {
            s[j] += c[k + j] * (a[k + j] + b[k + j]);
        }
        k += 4;
    }
    (s[0] + s[1]) + (s[2] + s[3])
}

/// modified Bessel function I0 (for the Kaiser window)
pub fn bessel_i0(x: f64) -> f64 {
    let mut sum = 1.0;
    let mut term = 1.0;
    for k in 1..60 {
        let r = x / (2.0 * k as f64);
        term *= r * r;
        sum += term;
        if term < 1e-18 * sum {
            break;
        }
    }
    sum
}

/// Kaiser window at `u` (-1 … 1 across the window)
pub fn kaiser(u: f64, beta: f64) -> f64 {
    if u.abs() >= 1.0 {
        if u.abs() > 1.0 { 0.0 } else { 1.0 / bessel_i0(beta) }
    } else {
        bessel_i0(beta * (1.0 - u * u).sqrt()) / bessel_i0(beta)
    }
}

/// the highest point of the parabola through three successive absolute values, fed one at a time
#[derive(Clone, Copy, Debug, Default)]
pub struct PeakFit {
    pub p0: f32,
    pub p1: f32,
}

impl PeakFit {
    pub fn clear(&mut self) {
        self.p0 = 0.0;
        self.p1 = 0.0;
    }

    /// `m` rises to |v| and, when the value before it was a local maximum above `skip`, to that
    /// maximum's interpolated height (at most 1.125 × the maximum)
    pub fn feed(&mut self, v: f32, m: &mut f32, skip: f32) {
        let a = v.abs();
        if self.p1 > skip && self.p1 >= self.p0 && self.p1 >= a {
            let den = 2.0 * self.p1 - self.p0 - a; // >= |p0 - a|, so the correction is at most |p0 - a| / 8
            if den > 0.0 {
                *m = (*m).max(self.p1 + 0.125 * (self.p0 - a) * (self.p0 - a) / den);
            }
        }
        *m = (*m).max(a);
        self.p0 = self.p1;
        self.p1 = a;
    }
}

/// true-peak estimator for one channel
pub struct TruePeak {
    h1: Vec<f32>,  // taps * 2
    h1r: Vec<f32>, // taps * 2
    h2: Vec<f32>,  // taps2 * 2
    fit: PeakFit,
    pos: usize,
    pos2: usize,
    pos_r: usize,
    quiet_run: usize,
    gate: f32,
}

impl TruePeak {
    pub const PHASES: usize = 4; // the points per sample period (the sample + three between)
    pub const TAPS: usize = 128;
    pub const TAPS2: usize = 12; // the 1× -> 2× and the 2× -> 4× half-band interpolators
    /// push (x[n]) returns the peak of the sample period centred on x[n - delay] (half a period each side)
    pub const DELAY: usize = Self::TAPS / 2 + Self::TAPS2 / 4 + 1;
    pub const FIT_REACH: f64 = 1.125; // the parabola never adds more than an eighth

    pub fn new() -> Self {
        let _ = Self::table(); // (the coefficients are built here, never on the audio thread)
        Self {
            h1: vec![0.0; Self::TAPS * 2],
            h1r: vec![0.0; Self::TAPS * 2],
            h2: vec![0.0; Self::TAPS2 * 2],
            fit: PeakFit::default(),
            pos: 0,
            pos2: 0,
            pos_r: 0,
            quiet_run: Self::TAPS,
            gate: 1.0e-9,
        }
    }

    pub fn clear(&mut self) {
        self.h1 = vec![0.0; Self::TAPS * 2];
        self.h1r = vec![0.0; Self::TAPS * 2];
        self.h2 = vec![0.0; Self::TAPS2 * 2];
        self.pos = 0;
        self.pos2 = 0;
        self.pos_r = 0;
        self.fit.clear();
        self.quiet_run = Self::TAPS;
    }

    /// Inputs at or under `level` for a whole filter length are not interpolated: push() then
    /// returns an upper bound of what the filters could give (level × gateBound()).
    pub fn set_gate(&mut self, level: f64) {
        let g = level as f32;
        if g != self.gate {
            self.gate = g;
            self.quiet_run = 0;
        }
    }

    pub fn gate_bound() -> f64 {
        Self::table().bound
    }

    pub fn quiet(&self) -> bool {
        self.quiet_run >= Self::TAPS
    }

    /// the input, newest first: [k] = x[n - k], k < taps
    pub fn newest_first(&self) -> &[f32] {
        &self.h1[self.pos..]
    }

    /// The highest |value| of the 4× oversampled signal in one sample period (see DELAY).
    /// `above`: the caller only needs peaks over this level.
    pub fn push(&mut self, input: f64, above: f64) -> f64 {
        // The filters read the history as it was before this sample goes in (their vector loads
        // would otherwise wait for the store just made), hence the 1 in `delay`.
        let result;
        if self.quiet_run >= Self::TAPS {
            result = self.gate as f64 * Self::table().bound;
        } else {
            let t = Self::table();
            let skip = (above / Self::FIT_REACH) as f32;
            // [k] = x[n - 1 - k] (read before this sample is stored; copied so the borrow ends)
            let mut newest = [0.0f32; Self::TAPS];
            newest.copy_from_slice(&self.h1[self.pos..self.pos + Self::TAPS]);
            let mut oldest = [0.0f32; Self::TAPS];
            oldest[..Self::TAPS / 2].copy_from_slice(&self.h1r[self.pos_r + 1..self.pos_r + 1 + Self::TAPS / 2]);
            let mut m = 0.0f32;
            self.feed2(newest[Self::TAPS / 2], t, &mut m, skip); // x[n - 65]
            // the point half a sample after it: the first stage is symmetric, its two halves read side by side
            let folded = dot_folded4(&t.c1, &newest, &oldest, Self::TAPS / 2);
            self.feed2(folded, t, &mut m, skip);
            result = m as f64;
        }
        // the history is kept twice, newest first, so the taps read one run of memory with no wrap
        // test, and once more oldest first for the folded half
        let x = input as f32;
        self.pos = if self.pos == 0 { Self::TAPS - 1 } else { self.pos - 1 };
        self.h1[self.pos] = x;
        self.h1[self.pos + Self::TAPS] = x;
        self.pos_r = if self.pos_r == Self::TAPS - 1 { 0 } else { self.pos_r + 1 };
        self.h1r[self.pos_r] = x;
        self.h1r[self.pos_r + Self::TAPS] = x;
        if x.abs() > self.gate {
            self.quiet_run = 0;
        } else if self.quiet_run < Self::TAPS {
            self.quiet_run += 1;
            if self.quiet_run == Self::TAPS {
                // falls asleep: nothing stale is kept
                self.h2 = vec![0.0; Self::TAPS2 * 2];
                self.fit.clear();
            }
        }
        result
    }

    fn table() -> &'static Table {
        use std::sync::OnceLock;
        static TABLE: OnceLock<Table> = OnceLock::new();
        TABLE.get_or_init(|| {
            const PI: f64 = 3.14159265358979323846;
            let build = |c: &mut Vec<f32>, n: usize, keep: usize, beta: f64| {
                let mut sum = 0.0;
                let mut l1 = 0.0;
                let mut h = vec![0.0f64; Self::TAPS];
                for j in 0..n {
                    let t = j as f64 - (n - 1) as f64 / 2.0; // half-integers: the point lies midway between two inputs
                    h[j] = (PI * t).sin() / (PI * t) * kaiser(t / ((n - 1) as f64 / 2.0), beta);
                    sum += h[j];
                }
                for j in 0..n {
                    if j < keep {
                        c[j] = (h[j] / sum) as f32;
                    }
                    l1 += (h[j] / sum).abs();
                }
                l1
            };
            let mut c1 = vec![0.0f32; Self::TAPS / 2];
            let mut c2 = vec![0.0f32; Self::TAPS2];
            let l1 = build(&mut c1, Self::TAPS, Self::TAPS / 2, 10.0);
            let l2 = build(&mut c2, Self::TAPS2, Self::TAPS2, 8.0);
            let bound = l1.max(1.0) * l2.max(1.0) * Self::FIT_REACH * 1.001;
            Table { c1, c2, bound }
        })
    }

    /// one value of the 2× sequence in: the two 4× values that become known (a 2× value, then the
    /// point after it), read before `v` goes into the history
    fn feed2(&mut self, v: f32, t: &Table, m: &mut f32, skip: f32) {
        let s = &self.h2[self.pos2..];
        self.fit.feed(s[Self::TAPS2 / 2], m, skip);
        let d = dot4(&t.c2, s, Self::TAPS2);
        self.fit.feed(d, m, skip);
        self.pos2 = if self.pos2 == 0 { Self::TAPS2 - 1 } else { self.pos2 - 1 };
        self.h2[self.pos2] = v;
        self.h2[self.pos2 + Self::TAPS2] = v;
    }
}

struct Table {
    c1: Vec<f32>, // (the first half; the second mirrors it)
    c2: Vec<f32>,
    bound: f64,
}

impl Default for TruePeak {
    fn default() -> Self {
        Self::new()
    }
}

/// the whole meter (stereo)
pub struct Meter {
    sr: f64,
    hop: i32,
    shelf: [Biquad; 2],
    high_pass: [Biquad; 2],
    tp: [TruePeak; 2],
    sub: [f64; Meter::SUBS],
    sub_count: i32,
    sub_pos: i32,
    acc_n: i32,
    acc: f64,
    integrated: Histogram,
    short_term: Histogram,
    momentary_lufs: f64,
    short_term_lufs: f64,
    true_peak_max: f64,
    sample_peak_max: f64,
    block_true_peak: f64,
    block_sample_peak: f64,
}

impl Meter {
    const SUBS: usize = 30; // 100 ms sub-blocks: 3 s

    pub fn new() -> Self {
        Self {
            sr: 48000.0,
            hop: 4800,
            shelf: [Biquad::new(); 2],
            high_pass: [Biquad::new(); 2],
            tp: [TruePeak::new(), TruePeak::new()],
            sub: [0.0; Self::SUBS],
            sub_count: 0,
            sub_pos: 0,
            acc_n: 0,
            acc: 0.0,
            integrated: Histogram::new(),
            short_term: Histogram::new(),
            momentary_lufs: SILENCE,
            short_term_lufs: SILENCE,
            true_peak_max: 0.0,
            sample_peak_max: 0.0,
            block_true_peak: 0.0,
            block_sample_peak: 0.0,
        }
    }

    pub fn prepare(&mut self, sample_rate: f64) {
        self.sr = sample_rate;
        for c in 0..2 {
            k_weighting(self.sr, &mut self.shelf[c], &mut self.high_pass[c]);
        }
        self.hop = ((self.sr * 0.1).round() as i32).max(1);
        self.reset();
    }

    pub fn reset(&mut self) {
        for c in 0..2 {
            self.shelf[c].clear();
            self.high_pass[c].clear();
            self.tp[c].clear();
        }
        self.sub = [0.0; Self::SUBS];
        self.sub_count = 0;
        self.sub_pos = 0;
        self.acc = 0.0;
        self.acc_n = 0;
        self.integrated.clear();
        self.short_term.clear();
        self.momentary_lufs = SILENCE;
        self.short_term_lufs = SILENCE;
        self.true_peak_max = 0.0;
        self.sample_peak_max = 0.0;
        self.block_true_peak = 0.0;
        self.block_sample_peak = 0.0;
    }

    pub fn process(&mut self, l: &[f32], r: &[f32], n: usize) {
        for i in 0..n {
            let xl = l[i] as f64;
            let xr = r[i] as f64;
            let kl = self.high_pass[0].run(self.shelf[0].run(xl));
            let kr = self.high_pass[1].run(self.shelf[1].run(xr));
            self.acc += kl * kl + kr * kr;
            let t = self.tp[0].push(xl, self.block_true_peak).max(self.tp[1].push(xr, self.block_true_peak));
            self.block_true_peak = self.block_true_peak.max(t);
            self.block_sample_peak = self.block_sample_peak.max(xl.abs()).max(xr.abs());
            self.acc_n += 1;
            if self.acc_n >= self.hop {
                self.end_hop();
            }
        }
        self.true_peak_max = self.true_peak_max.max(self.block_true_peak);
        self.sample_peak_max = self.sample_peak_max.max(self.block_sample_peak);
    }

    pub fn momentary(&self) -> f64 {
        self.momentary_lufs
    }

    pub fn short_term_loudness(&self) -> f64 {
        self.short_term_lufs
    }

    pub fn integrated_loudness(&self) -> f64 {
        self.integrated.gated_mean(10.0)
    }

    pub fn loudness_range(&self) -> f64 {
        self.short_term.range(20.0, 0.10, 0.95)
    }

    /// (a true peak is never under the sample peak; the estimator answers DELAY samples late,
    /// the sample peak at once)
    pub fn true_peak_db(&self) -> f64 {
        let v = self.true_peak_max.max(self.sample_peak_max);
        if v > 1e-6 { 20.0 * v.log10() } else { SILENCE }
    }

    pub fn sample_peak_db(&self) -> f64 {
        if self.sample_peak_max > 1e-6 { 20.0 * self.sample_peak_max.log10() } else { SILENCE }
    }

    /// the peaks since the last call (for a block meter), then cleared
    /// (call take_block_true_peak first: it reads the block's sample peak too)
    pub fn take_block_true_peak(&mut self) -> f64 {
        let v = self.block_true_peak.max(self.block_sample_peak);
        self.block_true_peak = 0.0;
        v
    }

    pub fn take_block_sample_peak(&mut self) -> f64 {
        let v = self.block_sample_peak;
        self.block_sample_peak = 0.0;
        v
    }

    /// The end of a file: the true-peak estimator still holds the last DELAY samples; this runs
    /// them out (as if silence followed) without touching the loudness.
    pub fn flush_true_peak(&mut self) {
        for _ in 0..=TruePeak::DELAY {
            let a = self.tp[0].push(0.0, 0.0);
            let b = self.tp[1].push(0.0, 0.0);
            self.block_true_peak = self.block_true_peak.max(a.max(b));
        }
        self.true_peak_max = self.true_peak_max.max(self.block_true_peak);
    }

    fn end_hop(&mut self) {
        let subs = Self::SUBS as i32;
        self.sub[self.sub_pos as usize] = self.acc / self.acc_n as f64;
        self.sub_pos = (self.sub_pos + 1) % subs;
        self.sub_count = (self.sub_count + 1).min(subs);
        self.acc = 0.0;
        self.acc_n = 0;
        let mean_of = |this: &Self, k: i32| {
            let mut s = 0.0;
            for j in 0..k {
                s += this.sub[((this.sub_pos - 1 - j + subs * 2) % subs) as usize];
            }
            s / k as f64
        };
        if self.sub_count >= 4 {
            let m = mean_of(self, 4);
            self.momentary_lufs = lufs_of(m);
            self.integrated.add(m);
        }
        if self.sub_count >= 30 {
            let s = mean_of(self, 30);
            self.short_term_lufs = lufs_of(s);
            self.short_term.add(s);
        }
    }
}

impl Default for Meter {
    fn default() -> Self {
        Self::new()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lufs_of_reference() {
        assert_eq!(lufs_of(1.0), -0.691);
        assert_eq!(lufs_of(1e-20), SILENCE);
    }

    #[test]
    fn k_weighting_at_48k_matches_the_standard_table() {
        let (mut shelf, mut hp) = (Biquad::new(), Biquad::new());
        k_weighting(48000.0, &mut shelf, &mut hp);
        assert!((shelf.b0 - 1.53512485958697).abs() < 1e-9);
        assert!((shelf.b1 - -2.69169618940638).abs() < 1e-9);
        assert!((shelf.b2 - 1.19839281085285).abs() < 1e-9);
        assert!((shelf.a1 - -1.69065929318241).abs() < 1e-9);
        assert!((shelf.a2 - 0.73248077421585).abs() < 1e-9);
        assert!((hp.a1 - -1.99004745483398).abs() < 1e-9);
        assert!((hp.a2 - 0.99007225036621).abs() < 1e-9);
    }

    #[test]
    fn k_weighting_is_stable_at_other_rates() {
        for sr in [44100.0, 96000.0, 192000.0] {
            let (mut shelf, mut hp) = (Biquad::new(), Biquad::new());
            k_weighting(sr, &mut shelf, &mut hp);
            let mut max = 0.0f64;
            for _ in 0..48000 {
                let y = hp.run(shelf.run(0.1));
                max = max.max(y.abs());
            }
            assert!(max.is_finite() && max < 10.0, "sr={sr} max={max}");
        }
    }

    #[test]
    fn histogram_gating() {
        let mut h = Histogram::new();
        for _ in 0..10 {
            h.add(0.1); // -10.691 LUFS
        }
        for _ in 0..2 {
            h.add(1e-6); // much quieter: gated away relatively
        }
        let g = h.gated_mean(10.0);
        let all = lufs_of((10.0 * 0.1 + 2.0 * 1e-6) / 12.0);
        assert!(g > all, "g={g} all={all}");
        assert!((g - lufs_of(0.1)).abs() < 0.11, "g={g}");
    }

    #[test]
    fn histogram_range() {
        let mut h = Histogram::new();
        for i in 0..100 {
            h.add(0.001 * (i as f64 + 1.0));
        }
        let r = h.range(20.0, 0.10, 0.95);
        assert!(r > 5.0 && r < 21.0, "r={r}");
        let empty = Histogram::new();
        assert_eq!(empty.range(20.0, 0.1, 0.95), 0.0);
    }

    #[test]
    fn dot_helpers() {
        let a = [1.0f32, 2.0, 3.0, 4.0, 5.0, 6.0, 7.0, 8.0];
        let b = [0.5f32, 0.5, 0.5, 0.5, 1.0, 1.0, 1.0, 1.0];
        assert_eq!(dot4(&a, &b, 8), 31.0);
        let c = [1.0f32, 1.0, 1.0, 1.0];
        assert_eq!(dot_folded4(&c, &a, &a, 4), (2.0 + 4.0) + (6.0 + 8.0));
    }

    #[test]
    fn peak_fit_finds_the_parabola_top() {
        let mut f = PeakFit::default();
        let mut m = 0.0f32;
        for v in [0.8f32, 1.0, 0.4] {
            f.feed(v, &mut m, 0.0);
        }
        assert!((m - 1.025).abs() < 1e-6, "m={m}");
        let mut f2 = PeakFit::default();
        let mut m2 = 0.0f32;
        for v in [0.0f32, 1.0, 0.0] {
            f2.feed(v, &mut m2, 0.0);
        }
        assert_eq!(m2, 1.0);
    }

    #[test]
    fn true_peak_of_a_sine_is_its_amplitude() {
        let mut tp = TruePeak::new();
        let mut peak = 0.0f64;
        for i in 0..4800 {
            let x = 0.5 * (2.0 * std::f64::consts::PI * 997.0 * i as f64 / 48000.0).sin();
            peak = peak.max(tp.push(x, 0.0));
        }
        // true peak is at least the sample peak and close to the amplitude
        assert!(peak >= 0.499, "peak={peak}");
        assert!(peak < 0.51, "peak={peak}");
        assert_eq!(TruePeak::DELAY, 68);
    }

    #[test]
    fn true_peak_gate_bound_covers_the_filters() {
        assert!(TruePeak::gate_bound() > 1.0);
        let mut tp = TruePeak::new();
        tp.set_gate(0.25);
        // a whole filter length of silence puts it to sleep: it then answers with the bound
        for _ in 0..TruePeak::TAPS {
            tp.push(0.0, 0.0);
        }
        assert!(tp.quiet());
        let bound = tp.push(0.0, 0.0);
        assert!((bound - 0.25 * TruePeak::gate_bound()).abs() < 1e-12);
    }

    #[test]
    fn meter_of_a_sine_reads_a_sane_loudness() {
        let mut m = Meter::new();
        m.prepare(48000.0);
        let n = 48000 * 4;
        let l: Vec<f32> = (0..n).map(|i| 0.1 * (2.0 * std::f64::consts::PI * 1000.0 * i as f64 / 48000.0).sin() as f32).collect();
        let r = l.clone();
        for s in (0..n).step_by(512) {
            let e = (s + 512).min(n);
            m.process(&l[s..e], &r[s..e], e - s);
        }
        let integrated = m.integrated_loudness();
        // a 1 kHz sine at 0.1 peak: about -23 LUFS
        assert!(integrated > -30.0 && integrated < -15.0, "integrated={integrated}");
        assert!(m.momentary() > -30.0 && m.momentary() < -15.0);
        assert!(m.short_term_loudness() > -30.0 && m.short_term_loudness() < -15.0);
        assert!(m.true_peak_db() > -21.0 && m.true_peak_db() < -19.0);
        let btp = m.take_block_true_peak();
        let bsp = m.take_block_sample_peak();
        assert!(btp >= bsp);
        assert_eq!(m.take_block_true_peak(), 0.0);
    }

    // Golden values from a g++ -O2 build of src/core/Loudness.h (the C++ oracle).
    const TP_GOLD: [u64; 400] = [
        0x3e3a638ba93d5f8d, 0x0000000000000000, 0x3e03506a00000000, 0x3e44817760000000, 0x3e7b7a3720000000, 0x3e87fb7f80000000, 0x3e90cb82a0000000, 0x3e9b9ffbe0000000,
        0x3ea1881240000000, 0x3eaba30d20000000, 0x3eb1c84a40000000, 0x3eb978c660000000, 0x3ec0871a00000000, 0x3ec6085920000000, 0x3ecc077d80000000, 0x3ed20fdcc0000000,
        0x3ed65fe820000000, 0x3edc483f00000000, 0x3ee11a0720000000, 0x3ee54a7e60000000, 0x3ee946e000000000, 0x3eef023560000000, 0x3ef22b00c0000000, 0x3ef5f4db00000000,
        0x3ef97f7880000000, 0x3efe5d7100000000, 0x3f01843180000000, 0x3f0493a940000000, 0x3f079cc7a0000000, 0x3f0b67e900000000, 0x3f0f4a4580000000, 0x3f11f986e0000000,
        0x3f146ad640000000, 0x3f174315c0000000, 0x3f1a491820000000, 0x3f1dbe7800000000, 0x3f20b7f8a0000000, 0x3f22cfefa0000000, 0x3f250bce80000000, 0x3f2791eb80000000,
        0x3f2a418360000000, 0x3f2d493ce0000000, 0x3f3040df20000000, 0x3f32112a40000000, 0x3f33ffa460000000, 0x3f362b0900000000, 0x3f387deb00000000, 0x3f3b181140000000,
        0x3f3de80300000000, 0x3f408661a0000000, 0x3f423e3e40000000, 0x3f442a9720000000, 0x3f464c1500000000, 0x3f48b29100000000, 0x3f4b6648e0000000, 0x3f4e7ba860000000,
        0x3f510324a0000000, 0x3f53139c20000000, 0x3f558389c0000000, 0x3f58732b00000000, 0x3f5c0f7660000000, 0x3f60517340000000, 0x3f635209c0000000, 0x3f67763660000000,
        0x3f6d906b80000000, 0x3f73c04720000000, 0x3f7f515cc0000000, 0x3f95c22b40000000, 0x3fbd2f0c40000000, 0x3fbe53ff80000000, 0x3fbd27c320000000, 0x3fbd34b260000000,
        0x3fb86d2520000000, 0x3fb6540520000000, 0x3fb0d66ee0000000, 0x3fac0ba0e0000000, 0x3fa456de00000000, 0x3fa36e6b80000000, 0x3fa8953a40000000, 0x3fb0af2240000000,
        0x3fb8099ac0000000, 0x3fc0439400000000, 0x3fc573d0c0000000, 0x3fcaa7ad40000000, 0x3fd0030260000000, 0x3fd25a5ee0000000, 0x3fd465fb20000000, 0x3fd5d185a0000000,
        0x3fd6b40500000000, 0x3fd6e44ae0000000, 0x3fd6cdbae0000000, 0x3fd6460680000000, 0x3fd524fec0000000, 0x3fd3b84ec0000000, 0x3fd2062bc0000000, 0x3fd0605d20000000,
        0x3fcdaea240000000, 0x3fcb60b460000000, 0x3fc9e6c100000000, 0x3fca06d640000000, 0x3fcb9ebb40000000, 0x3fce19e2c0000000, 0x3fd0a63840000000, 0x3fd268cac0000000,
        0x3fd42d9bc0000000, 0x3fd5bde7e0000000, 0x3fd6f33840000000, 0x3fd7a43500000000, 0x3fd7c5ff80000000, 0x3fd7a78840000000, 0x3fd6ed4280000000, 0x3fd593aac0000000,
        0x3fd3afa080000000, 0x3fd16190c0000000, 0x3fcdaf2380000000, 0x3fc8776240000000, 0x3fc38d5740000000, 0x3fbe643ba0000000, 0x3fb798cfa0000000, 0x3fb2cb0480000000,
        0x3fb0879480000000, 0x3fb19fc300000000, 0x3fb47b4580000000, 0x3fb8a812e0000000, 0x3fbcc23180000000, 0x3fc06cada0000000, 0x3fc1a2da00000000, 0x3fc2448440000000,
        0x3fc2476080000000, 0x3fc1103e40000000, 0x3fbe74a580000000, 0x3fb708e2c0000000, 0x3fae195c80000000, 0x3f8fbb80c0000000, 0x3fb07ee120000000, 0x3fbaef36c0000000,
        0x3fc328fec0000000, 0x3fc6e1b560000000, 0x3fcac79d00000000, 0x3fcc0e2bc0000000, 0x3fcd9e6ac0000000, 0x3fcdd18dc0000000, 0x3fcbecb5c0000000, 0x3fcbed9c20000000,
        0x3fc7da7900000000, 0x3fc7991d00000000, 0x3fc35fa040000000, 0x3fc36986a0000000, 0x3fc1fcd780000000, 0x3fc28bc3c0000000, 0x3fc4f52800000000, 0x3fc6697e20000000,
        0x3fcc1d18c0000000, 0x3fce5f9220000000, 0x3fd2d1d880000000, 0x3fd40afe40000000, 0x3fd7609540000000, 0x3fd8755380000000, 0x3fda628b00000000, 0x3fdb3d3560000000,
        0x3fdb122020000000, 0x3fdbcf1f40000000, 0x3fd99951c0000000, 0x3fda7b0ee0000000, 0x3fd74a4d60000000, 0x3fd8ed0360000000, 0x3fd820ddc0000000, 0x3fdda90280000000,
        0x3feccd20c0000000, 0x3fe0483540000000, 0x3fda9fde60000000, 0x3fd0c56440000000, 0x3fd2740620000000, 0x3fd107d960000000, 0x3fd263ad40000000, 0x3fd2fb3a80000000,
        0x3fd410caa0000000, 0x3fd486a340000000, 0x3fd53bc920000000, 0x3fd4433180000000, 0x3fd4929320000000, 0x3fd1970bc0000000, 0x3fd1a00e20000000, 0x3fc9aa9f40000000,
        0x3fc9b26100000000, 0x3fbe66d2a0000000, 0x3fba89ace0000000, 0x3fa2412360000000, 0x3f978371a0000000, 0x3f9f55cc20000000, 0x3fab380080000000, 0x3fad75fbe0000000,
        0x3faaaed1a0000000, 0x3faad9ac20000000, 0x3f9bb5ca00000000, 0x3f9ae9d8e0000000, 0x3f74193ca0000000, 0x3f9579e180000000, 0x3f9867f780000000, 0x3f92e18c80000000,
        0x3f930dd0c0000000, 0x3f946ecd60000000, 0x3fac4114c0000000, 0x3fb723c740000000, 0x3fc155c340000000, 0x3fc69dc0c0000000, 0x3fcc3f1120000000, 0x3fd0663400000000,
        0x3fd2712ae0000000, 0x3fd3bb6d60000000, 0x3fd48d1780000000, 0x3fd4adb460000000, 0x3fd4828880000000, 0x3fd3f5bde0000000, 0x3fd2d09c20000000, 0x3fd17b1dc0000000,
        0x3fcfd95080000000, 0x3fcd058600000000, 0x3fca89c600000000, 0x3fc8f1d1a0000000, 0x3fc88829e0000000, 0x3fc9d20940000000, 0x3fcc2e57c0000000, 0x3fcf5b8c80000000,
        0x3fd18ec040000000, 0x3fd3892100000000, 0x3fd5708280000000, 0x3fd7131380000000, 0x3fd848e400000000, 0x3fd8f01220000000, 0x3fd907c420000000, 0x3fd8dc72a0000000,
        0x3fd8106940000000, 0x3fd6aa31c0000000, 0x3fd4c40de0000000, 0x3fd2839180000000, 0x3fd015daa0000000, 0x3fcb56a5c0000000, 0x3fc6e63260000000, 0x3fc32d1520000000,
        0x3fc06ab400000000, 0x3fbd8a4aa0000000, 0x3fbd37b4c0000000, 0x3fbfb9d080000000, 0x3fc1cbfd00000000, 0x3fc4153a80000000, 0x3fc65adb60000000, 0x3fc83e39c0000000,
        0x3fc968f0e0000000, 0x3fc9a649e0000000, 0x3fc972a000000000, 0x3fc822ab20000000, 0x3fc5932d60000000, 0x3fc1d6ba80000000, 0x3fba380d20000000, 0x3faea63c40000000,
        0x3f945f5d60000000, 0x3fb03bcf80000000, 0x3fba186d80000000, 0x3fc10c0ac0000000, 0x3fc3e91f00000000, 0x3fc58a9580000000, 0x3fc5f83200000000, 0x3fc5e2d5a0000000,
        0x3fc4fbb820000000, 0x3fc34d9e40000000, 0x3fc12bfc00000000, 0x3fbde8cbc0000000, 0x3fba0b1280000000, 0x3fb76c1a80000000, 0x3fb7620580000000, 0x3fba7378a0000000,
        0x3fbfcb0000000000, 0x3fc3941a20000000, 0x3fc80b0d00000000, 0x3fccfb0e80000000, 0x3fd103c320000000, 0x3fd367a680000000, 0x3fd57af180000000, 0x3fd7161600000000,
        0x3fd81bf940000000, 0x3fd87cb0c0000000, 0x3fd87d2b20000000, 0x3fd80cf3a0000000, 0x3fd70bf600000000, 0x3fd595c000000000, 0x3fd3d26da0000000, 0x3fd1f05420000000,
        0x3fd01f96c0000000, 0x3fcd1b1b80000000, 0x3fcac0e5e0000000, 0x3fc9677a60000000, 0x3fc9b92ba0000000, 0x3fcb5aa680000000, 0x3fcdd0d140000000, 0x3fd0693bc0000000,
        0x3fd20376c0000000, 0x3fd3874720000000, 0x3fd4c5f260000000, 0x3fd5965140000000, 0x3fd5d8c220000000, 0x3fd5d93860000000, 0x3fd548a0c0000000, 0x3fd41c0da0000000,
        0x3fd258e4c0000000, 0x3fd01a8980000000, 0x3fcb0e9b80000000, 0x3fc599ab40000000, 0x3fc03791c0000000, 0x3fb68ceac0000000, 0x3fac61c440000000, 0x3f9f5ecd40000000,
        0x3f8e566000000000, 0x3f82464e60000000, 0x3f90b3e680000000, 0x3f9dd69a80000000, 0x3fa6f39b00000000, 0x3faefb3cc0000000, 0x3fb2c49f40000000, 0x3fb4a3dd60000000,
        0x3fb4e044c0000000, 0x3fb4351b20000000, 0x3fb13f5e00000000, 0x3fa7bda460000000, 0x3f90f109e0000000, 0x3faaa391e0000000, 0x3fb8b23580000000, 0x3fc2119060000000,
        0x3fc7712d40000000, 0x3fcc1e7180000000, 0x3fcfcfe040000000, 0x3fd12974e0000000, 0x3fd1c85180000000, 0x3fd1db3d40000000, 0x3fd1b0d200000000, 0x3fd1041380000000,
        0x3fcfe3e880000000, 0x3fcd497d40000000, 0x3fca9718c0000000, 0x3fc82b7dc0000000, 0x3fc65ce1a0000000, 0x3fc570c900000000, 0x3fc66e5c00000000, 0x3fc8880720000000,
        0x3fcb9c4900000000, 0x3fcf6f9d80000000, 0x3fd1d90fc0000000, 0x3fd4038fc0000000, 0x3fd606f840000000, 0x3fd7b58d20000000, 0x3fd8e88740000000, 0x3fd983c4e0000000,
        0x3fd993ad20000000, 0x3fd95b5de0000000, 0x3fd8818640000000, 0x3fd7159340000000, 0x3fd5368500000000, 0x3fd30d3580000000, 0x3fd0c876a0000000, 0x3fcd314180000000,
        0x3fc955f380000000, 0x3fc64ad4c0000000, 0x3fc445cd00000000, 0x3fc3741000000000, 0x3fc471d000000000, 0x3fc644e200000000, 0x3fc8a35760000000, 0x3fcb3443c0000000,
        0x3fcd9848c0000000, 0x3fcf72c480000000, 0x3fd0395e00000000, 0x3fd046bec0000000, 0x3fd01219c0000000, 0x3fce7ea840000000, 0x3fcb98b1e0000000, 0x3fc7901f40000000,
        0x3fc29d8000000000, 0x3fba1db0a0000000, 0x3fad0137a0000000, 0x3f92f87ee0000000, 0x3fabd90cc0000000, 0x3fb51922c0000000, 0x3fb9efe440000000, 0x3fbc55ed80000000,
        0x3fbca6f240000000, 0x3fbc1e6e40000000, 0x3fb9d31440000000, 0x3fb640ee00000000, 0x3fb218b500000000, 0x3fac30e7e0000000, 0x3fa5f26680000000, 0x3fa2e52000000000,
        0x3fa70ebf00000000, 0x3fafea3ac0000000, 0x3fb69e7500000000, 0x3fbf2d2cc0000000, 0x3fc48d16c0000000, 0x3fc9dd1a40000000, 0x3fcf26fc60000000, 0x3fd2050f80000000,
    ];
    const METER_GOLD: [u64; 8] = [
        0xc033fe489e9bb629, 0xc05e000000000000, 0xc033fe49c661abb9, 0x0000000000000000, 0xc033ffb85ce5e600, 0xc033fffffdd41a63, 0x3fb99a6cc0000000, 0x3fb99999a0000000,
    ];

    #[test]
    fn true_peak_matches_the_cxx_header_bit_for_bit() {
        let mut tp = TruePeak::new();
        for i in 0..400 {
            let mut x = 0.3 * (0.05 * i as f64).sin() + 0.1 * (0.31 * i as f64).cos();
            if i == 100 {
                x = 0.9;
            }
            assert_eq!(tp.push(x, 0.0).to_bits(), TP_GOLD[i], "sample {i}");
        }
    }

    #[test]
    fn meter_matches_the_cxx_header_bit_for_bit() {
        let mut m = Meter::new();
        m.prepare(48000.0);
        let n = 48000 * 2;
        let l: Vec<f32> = (0..n).map(|i| 0.1 * (2.0 * std::f64::consts::PI * 1000.0 * i as f64 / 48000.0).sin() as f32).collect();
        let r = l.clone();
        let mut s = 0;
        while s < n {
            let e = (s + 512).min(n);
            m.process(&l[s..e], &r[s..e], e - s);
            s += 512;
        }
        assert_eq!(m.momentary().to_bits(), METER_GOLD[0]);
        assert_eq!(m.short_term_loudness().to_bits(), METER_GOLD[1]);
        assert_eq!(m.integrated_loudness().to_bits(), METER_GOLD[2]);
        assert_eq!(m.loudness_range().to_bits(), METER_GOLD[3]);
        assert_eq!(m.true_peak_db().to_bits(), METER_GOLD[4]);
        assert_eq!(m.sample_peak_db().to_bits(), METER_GOLD[5]);
        assert_eq!(m.take_block_true_peak().to_bits(), METER_GOLD[6]);
        assert_eq!(m.take_block_sample_peak().to_bits(), METER_GOLD[7]);
    }
}
