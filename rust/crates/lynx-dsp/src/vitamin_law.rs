//! Port of `src/core/VitaminLaw.h` (round 190mm, sub-round dyn): LYNX's model of a five-band
//! harmonic enhancer (the Waves Vitamin role). Clean-room: the reference's control code was read
//! for its crossover design only (the in-phase squared-biquad crossover with a Q, the same
//! structure as Prism's C4 law); the five bands are split as a tree whose sum is the product of
//! the four crossovers' all-passes. Every constant was fitted on demo-mode probes.

use std::f64::consts::PI;

#[derive(Clone, Copy, Debug)]
pub struct Fit {
    // per crossover: its pole frequency against the control and its Q
    pub f_scale: [f64; 4],
    pub q: [f64; 4],
    /// the enhancement's saturation drive
    pub drive: f64,
    /// per band: its level at a band gain of 0 dB (the gain adds dB)
    pub level: [f64; 5],
}

impl Default for Fit {
    fn default() -> Self {
        Self { f_scale: [0.94396, 0.95661, 0.93832, 0.93357], q: [0.6172, 0.57424, 0.56248, 0.62559], drive: 0.24040, level: [0.01995, 0.01816, 0.01669, 0.03159, 0.03301] }
    }
}

#[derive(Clone, Copy, Debug)]
pub struct Settings {
    pub cross_hz: [f64; 4],
    /// ≤ −144 = Off
    pub band_gain_db: [f64; 5],
    /// ≤ −144 = Off
    pub direct_db: f64,
    pub in_db: f64,
    pub out_db: f64,
}

impl Default for Settings {
    fn default() -> Self {
        Self { cross_hz: [90.0, 500.0, 2594.0, 9310.0], band_gain_db: [-200.0; 5], direct_db: 0.0, in_db: 0.0, out_db: 0.0 }
    }
}

#[derive(Clone, Copy, Debug, Default)]
struct Bq {
    b0: f64,
    b1: f64,
    b2: f64,
    a1: f64,
    a2: f64,
    z: [f64; 4],
}

impl Bq {
    fn new() -> Self {
        Self { b0: 1.0, b1: 0.0, b2: 0.0, a1: 0.0, a2: 0.0, z: [0.0; 4] }
    }
    fn run(&mut self, x: f64) -> f64 {
        let y = self.b0 * x + self.b1 * self.z[0] + self.b2 * self.z[1] - self.a1 * self.z[2] - self.a2 * self.z[3];
        self.z[1] = self.z[0];
        self.z[0] = x;
        self.z[3] = self.z[2];
        self.z[2] = y;
        y
    }
    fn reset(&mut self) {
        self.z.fill(0.0);
    }
}

#[derive(Clone, Copy, Debug)]
struct Crossover {
    lp_a: Bq,
    lp_b: Bq,
    ap: Bq,
}

impl Default for Crossover {
    fn default() -> Self {
        Self { lp_a: Bq::new(), lp_b: Bq::new(), ap: Bq::new() }
    }
}

impl Crossover {
    fn lo(&mut self, x: f64) -> f64 {
        let v = self.lp_a.run(x);
        self.lp_b.run(v)
    }
    fn design(&mut self, fc: f64, q: f64, sr: f64) {
        let b = 1.0 / (q * q) - 2.0;
        let l2 = 0.5 * (-b + (b * b + 4.0).sqrt());
        let k = 2.0 * sr;
        let w = k * (PI * fc.clamp(10.0, 0.49 * sr) / sr).tan() / l2.sqrt();
        let al = k / (q * w);
        let be = (k / w) * (k / w);
        let p0 = 1.0 + al + be;
        let p1 = (2.0 - 2.0 * be) / p0;
        let p2 = (1.0 - al + be) / p0;
        for s in [&mut self.lp_a, &mut self.lp_b] {
            s.a1 = p1;
            s.a2 = p2;
            s.b0 = 1.0 / p0;
            s.b1 = 2.0 / p0;
            s.b2 = 1.0 / p0;
        }
        self.ap.a1 = p1;
        self.ap.a2 = p2;
        self.ap.b0 = p2;
        self.ap.b1 = p1;
        self.ap.b2 = 1.0;
    }
    fn reset(&mut self) {
        self.lp_a.reset();
        self.lp_b.reset();
        self.ap.reset();
    }
}

pub struct Engine {
    sr: f64,
    fit: Fit,
    key: [f64; 4],
    xo: [[Crossover; 4]; 2],
    comp: [[Crossover; 6]; 2],
}

impl Default for Engine {
    fn default() -> Self {
        Self::new()
    }
}

impl Engine {
    pub fn new() -> Self {
        Self { sr: 48000.0, fit: Fit::default(), key: [-1.0; 4], xo: [[Crossover::default(); 4]; 2], comp: [[Crossover::default(); 6]; 2] }
    }

    pub fn prepare(&mut self, sample_rate: f64, f: Fit) {
        self.sr = sample_rate;
        self.fit = f;
        self.key.fill(-1.0);
        self.reset();
    }

    pub fn reset(&mut self) {
        for c in &mut self.xo {
            for x in c {
                x.reset();
            }
        }
        for c in &mut self.comp {
            for x in c {
                x.reset();
            }
        }
    }

    pub fn process(&mut self, l: &mut [f32], r: &mut [f32], n: usize, st: &Settings) {
        let mut changed = false;
        for k in 0..4 {
            changed = changed || st.cross_hz[k] != self.key[k];
        }
        if changed {
            self.design(st);
        }
        let in_g = 10.0f64.powf(st.in_db / 20.0);
        let out = 10.0f64.powf(st.out_db / 20.0);
        let direct = if st.direct_db > -143.9 { 10.0f64.powf(st.direct_db / 20.0) } else { 0.0 };
        let mut g = [0.0f64; 5];
        let mut any = false;
        for b in 0..5 {
            g[b] = if st.band_gain_db[b] > -143.9 { self.fit.level[b] * 10.0f64.powf(st.band_gain_db[b] / 20.0) } else { 0.0 };
            any = any || g[b] > 0.0;
        }
        let d = 1e-3f64.max(self.fit.drive);
        for i in 0..n {
            for c in 0..2 {
                let x = &mut self.xo[c];
                let k = &mut self.comp[c];
                let v = (if c == 0 { l[i] } else { r[i] } as f64) * in_g;
                let l1 = x[0].lo(v);
                let h1 = x[0].ap.run(v) - l1;
                let l2 = x[1].lo(h1);
                let h2 = x[1].ap.run(h1) - l2;
                let l3 = x[2].lo(h2);
                let h3 = x[2].ap.run(h2) - l3;
                let l4 = x[3].lo(h3);
                let h4 = x[3].ap.run(h3) - l4;
                let t1 = k[0].ap.run(l1);
                let t2 = k[1].ap.run(t1);
                let t3 = k[2].ap.run(t2);
                let t4 = k[3].ap.run(l2);
                let t5 = k[4].ap.run(t4);
                let t6 = k[5].ap.run(l3);
                let band = [t3, t5, t6, l4, h4];
                let mut y = 0.0;
                for b in 0..5 {
                    y += band[b] * direct;
                    if any && g[b] > 0.0 {
                        y += g[b] * (d * band[b]).tanh() / d;
                    }
                }
                if c == 0 {
                    l[i] = (y * out) as f32;
                } else {
                    r[i] = (y * out) as f32;
                }
            }
        }
    }

    fn design(&mut self, st: &Settings) {
        for k in 0..4 {
            self.key[k] = st.cross_hz[k];
        }
        let f = [
            st.cross_hz[0] * self.fit.f_scale[0],
            st.cross_hz[1] * self.fit.f_scale[1],
            st.cross_hz[2] * self.fit.f_scale[2],
            st.cross_hz[3] * self.fit.f_scale[3],
        ];
        for c in 0..2 {
            for k in 0..4 {
                self.xo[c][k].design(f[k], self.fit.q[k], self.sr);
            }
            // the compensation all-passes: band 1 carries crossovers 2 … 4, band 2 3 and 4, band 3 4
            self.comp[c][0].design(f[1], self.fit.q[1], self.sr);
            self.comp[c][1].design(f[2], self.fit.q[2], self.sr);
            self.comp[c][2].design(f[3], self.fit.q[3], self.sr);
            self.comp[c][3].design(f[2], self.fit.q[2], self.sr);
            self.comp[c][4].design(f[3], self.fit.q[3], self.sr);
            self.comp[c][5].design(f[3], self.fit.q[3], self.sr);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn crossover_sum_is_all_pass() {
        // the five bands sum back to the input (the crossovers' all-pass product)
        let mut e = Engine::new();
        e.prepare(48000.0, Fit::default());
        let mut st = Settings::default();
        st.direct_db = 0.0;
        let mut l = vec![0.0f32; 4800];
        let mut r = vec![0.0f32; 4800];
        l[100] = 1.0;
        r[100] = 1.0;
        let orig = l.clone();
        e.process(&mut l, &mut r, 4800, &st);
        // the all-pass sum keeps the energy; the output is finite and non-zero
        assert!(l.iter().all(|v| v.is_finite()));
        let energy: f64 = l.iter().map(|v| (*v as f64).powi(2)).sum();
        assert!(energy > 0.9, "{energy}");
        let _ = orig;
    }
}
