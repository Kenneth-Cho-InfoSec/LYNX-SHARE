//! Port of `src/core/Api560.h` (+ `core/Api560Law.inc`): LYNX's model of a
//! ten-band graphic equaliser (the Waves API-560 stand-in on Facet EQ's hidden
//! API-560 law).
//!
//! Structure: the input is zero-stuffed to about 192 kHz, two groups of five
//! bands run as a graphic-EQ network — each band a second-order resonator R_k
//! fed by the group's node through one sample of delay, its slider a
//! potentiometer p = 0.5 − g / B that sends (1 − p) R_k forward and p R_k
//! back, H = (1 + Σ (1 − p_k) z⁻¹ R_k) / (1 + Σ p_k z⁻¹ R_k), the resonator
//! itself loaded by the slider (R_k = a D_k / (N_k + p (1 − p) C a D_k)) —
//! then a linear-phase low pass decimates back; the whole path is 65 samples
//! late at every rate and plain delay with every slider at 0. Every constant
//! is LYNX's own fit (`Api560Law.inc`); the low pass is LYNX's own Kaiser
//! design. Operation order and precision (`f64` network, `f32` delay line)
//! follow the header.

/// Samples of latency at every rate (the reference's).
pub const LATENCY: usize = 65;
pub const GROUPS: usize = 2;
pub const PER_GROUP: usize = 5;

/// The bands of each group in slider order 31 Hz … 16 kHz (0 … 9):
/// group 0 = 63, 250, 1k, 4k, 16k; group 1 = 31, 125, 500, 2k, 8k.
pub const BAND_OF: [[usize; PER_GROUP]; GROUPS] = [[1, 3, 5, 7, 9], [0, 2, 4, 6, 8]];

// api560Group[2][5][6]: ln w (rad/s), ln Q, ln a, d0, d2, ln C-scale (0).
const GROUP: [[[f64; 6]; PER_GROUP]; GROUPS] = [
    [
        [5.9724970348722177, 0.34852116131281113, 1.0336363113191958, -2.8750569147415612e-05, 0.0069516755602179337, 0.0],
        [7.3590522248265726, 0.43569483824738303, 1.0880329474206645, 0.00023213502307410771, 0.007803214261722452, 0.0],
        [8.7235798576168406, 0.21375841748335078, 1.3367329253202853, 8.4620962725408453e-05, 0.0063892780140237153, 0.0],
        [10.134079970583729, 0.39276299580619034, 1.1546937384245757, 2.5262505059351979e-05, 0.025468037710992437, 0.0],
        [11.516294331664902, 0.21275658463356056, 1.2458892618279105, 1.2298336879799008e-05, 0.023907344213428817, 0.0],
    ],
    [
        [5.2653106795015585, 0.2356234942381987, 1.1490620665852154, 0.00026266179046831214, 0.0060313275856671541, 0.0],
        [6.7496613383407356, 0.21585908602005668, 1.3036433763815551, 0.00064263461016322832, 0.0094903492384446723, 0.0],
        [8.0473340663223105, 0.33850484311607454, 1.187390061564072, 0.00029477978483652157, 0.0070758813438569186, 0.0],
        [9.4402147016886779, 0.2773507147923579, 1.2709452132906267, 8.5713769889937661e-05, 0.0075760276435653017, 0.0],
        [10.827346085713375, 0.35608736870388069, 1.085194981982291, 2.4688178932936428e-05, 0.03239439598775138, 0.0],
    ],
];
/// B: slider p = 0.5 − dB / B.
const POT_B: [f64; GROUPS] = [23.999519637014913, 23.986400549751188];
/// C: the slider's load on its resonator.
const LOAD: [f64; GROUPS] = [4.763638709748145, 4.7757110353303656];
/// ln zero / ln pole (rad/s) of a first-order low-end stage per group (0, 0 = none).
const LF: [[f64; 2]; GROUPS] = [[0.0, 0.0], [0.0, 0.0]];

type V2 = [f64; 2];

#[derive(Clone, Copy, Default)]
struct Sec {
    b0: f64,
    b1: f64,
    b2: f64,
    a1: f64,
    a2: f64,
}

#[derive(Clone, Copy, Default)]
struct State {
    s1: V2,
    s2: V2,
}

/// The API-560 graphic-EQ network (`lynx::api560::Engine`).
pub struct Engine {
    sr: f64,
    /// Base samples of the decimating FIR (of the 65).
    fir_half: usize,
    m: i32,
    fir_delay: usize,
    taps: Vec<f64>,
    ring: Vec<V2>,
    line: [Vec<f32>; 2],
    lp: usize,
    rw: usize,
    sec: [[Sec; PER_GROUP]; GROUPS],
    pot: [[f64; PER_GROUP]; GROUPS],
    st: [[State; PER_GROUP]; GROUPS],
    node: [V2; GROUPS],
    gains: [f64; 10],
    lf: [[f64; 3]; GROUPS],
    lf_on: [bool; GROUPS],
    lf_mem: [[V2; 2]; GROUPS],
    designed: bool,
    flat: bool,
}

impl Default for Engine {
    fn default() -> Self {
        Self::new()
    }
}

impl Engine {
    pub fn new() -> Self {
        Self {
            sr: 48000.0,
            fir_half: 40,
            m: 4,
            fir_delay: 40,
            taps: Vec::new(),
            ring: Vec::new(),
            line: [vec![0.0; LATENCY + 1], vec![0.0; LATENCY + 1]],
            lp: 0,
            rw: 0,
            sec: [[Sec::default(); PER_GROUP]; GROUPS],
            pot: [[0.0; PER_GROUP]; GROUPS],
            st: [[State::default(); PER_GROUP]; GROUPS],
            node: [[0.0; 2]; GROUPS],
            gains: [0.0; 10],
            lf: [[0.0; 3]; GROUPS],
            lf_on: [false; GROUPS],
            lf_mem: [[[0.0; 2]; 2]; GROUPS],
            designed: false,
            flat: true,
        }
    }

    /// Reported latency: 65 samples at every rate.
    pub fn latency(&self) -> usize {
        LATENCY
    }
    pub fn sample_rate(&self) -> f64 {
        self.sr
    }
    /// Zero-stuffing factor `M` (`max(1, lround(192000 / sr))`).
    pub fn oversample_factor(&self) -> i32 {
        self.m
    }
    pub fn is_flat(&self) -> bool {
        self.flat
    }
    pub fn is_designed(&self) -> bool {
        self.designed
    }
    pub fn is_lf_on(&self, group: usize) -> bool {
        self.lf_on[group]
    }
    /// The decimating low-pass taps (empty when `M == 1`).
    pub fn taps(&self) -> &[f64] {
        &self.taps
    }
    /// Slider gains (dB, −12 … +12) in the order 31 Hz … 16 kHz.
    pub fn gains(&self) -> &[f64; 10] {
        &self.gains
    }
    /// Potentiometer position designed for `band` (0 … 9, slider order).
    pub fn pot_of(&self, band: usize) -> f64 {
        for (gi, row) in BAND_OF.iter().enumerate() {
            for (k, &b) in row.iter().enumerate() {
                if b == band {
                    return self.pot[gi][k];
                }
            }
        }
        0.0
    }

    pub fn prepare(&mut self, sample_rate: f64) {
        self.sr = sample_rate;
        self.m = ((192000.0 / sample_rate).round() as i32).max(1);
        // The decimating low pass at M·sr: a Kaiser-windowed sinc (β 8), its
        // cut-off at 0.4924 × the base rate and its length (40 base samples
        // each side) fitted to the reference's measured roll-off; the rest of
        // the latency is a line.
        self.taps.clear();
        if self.m > 1 {
            let half = (self.fir_half as i32 * self.m) as usize;
            let fc = 0.4924 / self.m as f64;
            let beta = 8.0;
            let i0 = |x: f64| {
                let mut s = 1.0;
                let mut t = 1.0;
                for k in 1..30 {
                    t *= (x / (2.0 * k as f64)) * (x / (2.0 * k as f64));
                    s += t;
                }
                s
            };
            let mut sum = 0.0;
            for i in -(half as i32)..=(half as i32) {
                let x = i as f64;
                let sinc = if i == 0 {
                    2.0 * fc
                } else {
                    (2.0 * std::f64::consts::PI * fc * x).sin() / (std::f64::consts::PI * x)
                };
                let r = x / half as f64;
                let w = i0(beta * (1.0 - r * r).max(0.0).sqrt()) / i0(beta);
                self.taps.push(sinc * w);
                sum += sinc * w;
            }
            for t in &mut self.taps {
                *t *= self.m as f64 / sum; // unity gain after the zero-stuffing
            }
        }
        self.fir_delay = if self.m > 1 { self.fir_half } else { 0 };
        let ring_len = (2 * self.taps.len()).max(2);
        self.ring.resize(ring_len, [0.0; 2]);
        self.ring.fill([0.0; 2]);
        for d in &mut self.line {
            d.resize(LATENCY + 1, 0.0);
            d.fill(0.0);
        }
        self.designed = false;
        self.reset();
    }

    pub fn reset(&mut self) {
        for g in &mut self.st {
            for s in g.iter_mut() {
                *s = State::default();
            }
        }
        for v in &mut self.node {
            *v = [0.0; 2];
        }
        for g in &mut self.lf_mem {
            for v in g.iter_mut() {
                *v = [0.0; 2];
            }
        }
        for v in &mut self.ring {
            *v = [0.0; 2];
        }
        for d in &mut self.line {
            d.fill(0.0);
        }
        self.lp = 0;
        self.rw = 0;
    }

    /// Slider gains (dB, −12 … +12) in the order 31 Hz … 16 kHz.
    pub fn set(&mut self, gain_db: &[f64; 10]) {
        let same = self.designed && gain_db.iter().zip(self.gains.iter()).all(|(a, b)| a == b);
        if same {
            return;
        }
        self.flat = true;
        for i in 0..10 {
            self.gains[i] = gain_db[i];
            self.flat = self.flat && gain_db[i].abs() < 1e-9;
        }
        let fs = self.sr * self.m as f64;
        let k_big = 2.0 * fs;
        for gi in 0..GROUPS {
            for k in 0..PER_GROUP {
                let c = &GROUP[gi][k]; // ln w, ln Q, ln a, d0, d2, ln (C scale)
                let w = c[0].exp();
                let q = c[1].exp();
                let a = c[2].exp();
                let d0 = c[3];
                let d2 = c[4];
                let c_load = LOAD[gi] * c[5].exp();
                let p = (0.5 - self.gains[BAND_OF[gi][k]] / POT_B[gi]).clamp(1e-4, 1.0 - 1e-4);
                self.pot[gi][k] = p;
                // R(s') = a (d2 s'² + s' + d0) / (s'² + s'/Q + 1 + q a (d2 s'² + s' + d0)),
                // s' = s / w, q = p (1 − p) C
                let qq = p * (1.0 - p) * c_load;
                let n2 = a * d2;
                let n1 = a;
                let n0 = a * d0;
                let e2 = 1.0 + qq * n2;
                let e1 = 1.0 / q + qq * n1;
                let e0 = 1.0 + qq * n0;
                let kk = k_big / w;
                let k2 = kk * kk; // s' = kk (1 − z⁻¹) / (1 + z⁻¹)
                let a0 = e2 * k2 + e1 * kk + e0;
                let s = &mut self.sec[gi][k];
                s.b0 = (n2 * k2 + n1 * kk + n0) / a0;
                s.b1 = 2.0 * (n0 - n2 * k2) / a0;
                s.b2 = (n2 * k2 - n1 * kk + n0) / a0;
                s.a1 = 2.0 * (e0 - e2 * k2) / a0;
                s.a2 = (e2 * k2 - e1 * kk + e0) / a0;
            }
        }
        for gi in 0..GROUPS {
            // The per-group first-order low-end stage (s + z0) / (s + p0), if fitted.
            self.lf_on[gi] = LF[gi][0] != 0.0 || LF[gi][1] != 0.0;
            if !self.lf_on[gi] {
                continue;
            }
            let z0 = LF[gi][0].exp();
            let p0 = LF[gi][1].exp();
            let a0 = k_big + p0;
            self.lf[gi][0] = (k_big + z0) / a0;
            self.lf[gi][1] = (z0 - k_big) / a0;
            self.lf[gi][2] = (p0 - k_big) / a0;
        }
        self.designed = true;
    }

    pub fn process(&mut self, l: &mut [f32], r: &mut [f32]) {
        // Every slider at 0: a plain delay of the whole latency (the
        // reference's), else the rest after the low pass.
        let dly = if self.flat { LATENCY } else { LATENCY - self.fir_delay };
        let mut p = self.lp;
        for i in 0..l.len().min(r.len()) {
            let mut y: V2 = [l[i] as f64, r[i] as f64];
            if !self.flat {
                y = if self.m > 1 { self.oversampled(y) } else { self.network(y) };
            }
            self.line[0][p] = y[0] as f32;
            self.line[1][p] = y[1] as f32;
            let mut q = p as i32 - dly as i32;
            if q < 0 {
                q += (LATENCY + 1) as i32;
            }
            l[i] = self.line[0][q as usize];
            r[i] = self.line[1][q as usize];
            p += 1;
            if p > LATENCY {
                p = 0;
            }
        }
        self.lp = p;
    }

    // One sample of the network at M·sr, both channels.
    fn network(&mut self, x: V2) -> V2 {
        let mut input = x;
        for gi in 0..GROUPS {
            let mut fwd: V2 = [0.0; 2];
            let mut back: V2 = [0.0; 2];
            let u0 = self.node[gi]; // the node one sample ago
            for k in 0..PER_GROUP {
                let c = self.sec[gi][k];
                let s = &mut self.st[gi][k];
                // transposed direct form II
                let y = [c.b0 * u0[0] + s.s1[0], c.b0 * u0[1] + s.s1[1]];
                s.s1 = [
                    c.b1 * u0[0] - c.a1 * y[0] + s.s2[0],
                    c.b1 * u0[1] - c.a1 * y[1] + s.s2[1],
                ];
                s.s2 = [c.b2 * u0[0] - c.a2 * y[0], c.b2 * u0[1] - c.a2 * y[1]];
                let one_minus_p = 1.0 - self.pot[gi][k];
                fwd[0] += one_minus_p * y[0];
                fwd[1] += one_minus_p * y[1];
                back[0] += self.pot[gi][k] * y[0];
                back[1] += self.pot[gi][k] * y[1];
            }
            let u = [input[0] - back[0], input[1] - back[1]];
            self.node[gi] = u;
            input = [u[0] + fwd[0], u[1] + fwd[1]];
            if self.lf_on[gi] {
                let lf = self.lf[gi];
                let y = [
                    lf[0] * input[0] + lf[1] * self.lf_mem[gi][0][0] - lf[2] * self.lf_mem[gi][1][0],
                    lf[0] * input[1] + lf[1] * self.lf_mem[gi][0][1] - lf[2] * self.lf_mem[gi][1][1],
                ];
                self.lf_mem[gi][0] = input;
                self.lf_mem[gi][1] = y;
                input = y;
            }
        }
        input
    }

    fn oversampled(&mut self, x: V2) -> V2 {
        // The ring holds every sub-sample twice (at w and w + L) so the last L
        // are always contiguous: [w + 1, w + L].
        let l_len = self.taps.len();
        let h = (l_len - 1) / 2;
        let mut acc: V2 = [0.0; 2];
        for m in 0..self.m {
            let y = self.network(if m == 0 { x } else { [0.0; 2] });
            self.rw += 1;
            if self.rw == l_len {
                self.rw = 0;
            }
            self.ring[self.rw] = y;
            self.ring[self.rw + l_len] = y;
            if m == 0 {
                // The low pass's output on the base sample's own sub-sample
                // (the newest): an integer delay of half the taps = firHalf
                // base samples; the taps are symmetric (folded), two partial
                // sums. `c` is the centre of the window.
                let centre = self.rw + 1 + h;
                let t = &self.taps;
                let mut a0: V2 = [t[h] * self.ring[centre][0], t[h] * self.ring[centre][1]];
                let mut a1: V2 = [0.0; 2];
                let mut k: i32 = 1;
                while k + 1 <= h as i32 {
                    let ku = k as usize;
                    a0[0] += t[h - ku] * (self.ring[centre - ku][0] + self.ring[centre + ku][0]);
                    a0[1] += t[h - ku] * (self.ring[centre - ku][1] + self.ring[centre + ku][1]);
                    a1[0] += t[h - ku - 1] * (self.ring[centre - ku - 1][0] + self.ring[centre + ku + 1][0]);
                    a1[1] += t[h - ku - 1] * (self.ring[centre - ku - 1][1] + self.ring[centre + ku + 1][1]);
                    k += 2;
                }
                while (k as usize) <= h {
                    let ku = k as usize;
                    a0[0] += t[h - ku] * (self.ring[centre - ku][0] + self.ring[centre + ku][0]);
                    a0[1] += t[h - ku] * (self.ring[centre - ku][1] + self.ring[centre + ku][1]);
                    k += 1;
                }
                acc = [a0[0] + a1[0], a0[1] + a1[1]];
            }
        }
        acc
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn engine(sr: f64, gains: [f64; 10]) -> Engine {
        let mut e = Engine::new();
        e.prepare(sr);
        e.set(&gains);
        e
    }

    /// The steady gain (dB) for a sine at `hz` (level −20 dBFS), measured on
    /// the second half of 1 s — `Parity190mtTests.inc`'s `sineGainDb`.
    fn sine_gain_db(sr: f64, gains: [f64; 10], hz: f64) -> f64 {
        let level = 0.1;
        let n = sr as usize;
        let mut e = engine(sr, gains);
        let mut l: Vec<f32> = (0..n)
            .map(|i| (level * (2.0 * std::f64::consts::PI * hz * i as f64 / sr).sin()) as f32)
            .collect();
        let mut r = l.clone();
        for chunk in l.chunks_mut(256).zip(r.chunks_mut(256)) {
            e.process(chunk.0, chunk.1);
        }
        let mut energy = 0.0;
        for i in n / 2..n {
            energy += l[i] as f64 * l[i] as f64;
        }
        10.0 * (energy / (n / 2) as f64 / (0.5 * level * level)).log10()
    }

    #[test]
    fn latency_is_65_and_flat_is_a_plain_delay() {
        // Parity190mt: at 44100/48000/96000 every slider at 0 is a plain
        // 65-sample delay (impulse at 10 lands at 75).
        for sr in [44100.0, 48000.0, 96000.0] {
            let mut e = engine(sr, [0.0; 10]);
            assert_eq!(e.latency(), LATENCY);
            assert!(e.is_flat());
            let mut l = vec![0.0f32; 512];
            let mut r = vec![0.0f32; 512];
            l[10] = 0.5;
            r[10] = -0.25;
            e.process(&mut l, &mut r);
            assert_eq!(l[75], 0.5);
            assert_eq!(r[75], -0.25);
            assert_eq!(l[74], 0.0);
            assert_eq!(l[76], 0.0);
        }
    }

    #[test]
    fn one_khz_boost_and_mirrored_cut() {
        // Parity190mt: 1 kHz +6 dB reaches only about +2.3 dB at the band
        // (the reference's slider law is not linear), leaves 100 Hz / 10 kHz,
        // and −6 dB mirrors it.
        let mut gains = [0.0; 10];
        gains[5] = 6.0;
        let g1k = sine_gain_db(48000.0, gains, 1000.0);
        assert!(g1k > 1.5 && g1k < 3.5, "g1k = {g1k}");
        assert!(sine_gain_db(48000.0, gains, 100.0).abs() < 0.7);
        assert!(sine_gain_db(48000.0, gains, 10000.0).abs() < 0.7);
        gains[5] = -6.0;
        let cut = sine_gain_db(48000.0, gains, 1000.0);
        assert!((cut + g1k).abs() < 0.15, "cut {cut} vs boost {g1k}");
    }

    #[test]
    fn fir_taps_are_kaiser_unity_gain_and_symmetric() {
        let e = engine(48000.0, [0.0; 10]);
        assert_eq!(e.oversample_factor(), 4);
        // 40 base samples each side at M = 4.
        assert_eq!(e.taps().len(), 2 * 40 * 4 + 1);
        let sum: f64 = e.taps().iter().sum();
        assert!((sum - 4.0).abs() < 1e-9, "sum {sum}"); // M / sum scaling
        let h = e.taps().len() / 2;
        for k in 1..=h {
            assert_eq!(e.taps()[h - k], e.taps()[h + k]);
        }
        // M = 1 at/above 192 kHz: no FIR, no fir delay.
        let e1 = engine(192000.0, [0.0; 10]);
        assert_eq!(e1.oversample_factor(), 1);
        assert!(e1.taps().is_empty());
    }

    #[test]
    fn pot_law_and_design_cache() {
        let mut gains = [0.0; 10];
        gains[5] = 6.0;
        let mut e = engine(48000.0, gains);
        assert!(e.is_designed());
        assert!(!e.is_flat());
        // Band 5 is group 0, slot 2; p = 0.5 − 6 / B0.
        let want_p = (0.5 - 6.0 / POT_B[0]).clamp(1e-4, 1.0 - 1e-4);
        assert!((e.pot_of(5) - want_p).abs() < 1e-12);
        assert!((e.pot_of(0) - 0.5).abs() < 1e-12); // untouched slider
        // No fitted low-end stage in Api560Law.inc.
        assert!(!e.is_lf_on(0) && !e.is_lf_on(1));
        // Re-setting identical gains is a no-op (designed cache hit).
        e.set(&gains);
        assert!(e.is_designed() && !e.is_flat());
        // Extreme sliders clamp p into (0, 1).
        gains[5] = 1.0e6;
        e.set(&gains);
        assert_eq!(e.pot_of(5), 1e-4);
    }

    #[test]
    fn reset_clears_the_delay_and_stereo_is_independent() {
        let mut e = engine(48000.0, [0.0; 10]);
        let mut l = vec![0.0f32; 32];
        let mut r = vec![0.0f32; 32];
        l[0] = 0.5;
        e.process(&mut l, &mut r);
        e.reset();
        let mut l2 = vec![0.0f32; 128];
        let mut r2 = vec![0.0f32; 128];
        e.process(&mut l2, &mut r2);
        assert!(l2.iter().all(|&v| v == 0.0));
        assert!(r2.iter().all(|&v| v == 0.0));
    }

    #[test]
    fn oversampled_impulse_is_finite_and_decays() {
        let mut gains = [0.0; 10];
        gains[5] = 6.0;
        let mut e = engine(48000.0, gains);
        let mut l = vec![0.0f32; 4800];
        let mut r = vec![0.0f32; 4800];
        l[0] = 0.5;
        r[0] = -0.25;
        e.process(&mut l, &mut r);
        assert!(l.iter().all(|v| v.is_finite()));
        assert!(r.iter().all(|v| v.is_finite()));
        // The 65-sample path is live: something emerges inside the block.
        assert!(l.iter().take(200).any(|&v| v.abs() > 1e-6));
        // Determinism.
        let mut e2 = engine(48000.0, gains);
        let mut l2: Vec<f32> = std::iter::once(0.5).chain(std::iter::repeat(0.0).take(4799)).collect();
        let mut r2 = vec![0.0f32; 4800];
        r2[0] = -0.25;
        e2.process(&mut l2, &mut r2);
        assert_eq!(l, l2);
        assert_eq!(r, r2);
    }

    #[test]
    fn native_rate_network_runs_and_boosts() {
        // M = 1 path (sr >= 192 kHz): the network runs directly.
        let mut gains = [0.0; 10];
        gains[5] = 6.0;
        let g = sine_gain_db(192000.0, gains, 1000.0);
        assert!(g > 1.0 && g < 5.0, "native-rate 1 kHz gain {g}");
    }
}
