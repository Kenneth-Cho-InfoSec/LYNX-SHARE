//! Port of `src/core/BassHarmonics.h`: LYNX's model of the psycho-acoustic bass family (the Renaissance
//! Bass and MaxxBass roles, round 190mm). Clean-room: the structure was read from the references' DSP —
//! a third-order Butterworth crossover built from a first- and a second-order all-pass (low = their mean,
//! high = their half difference, so low + high is the second-order all-pass), the original low band scaled
//! (or removed), and harmonics of the low band made from a level-normalised copy of it (the band times one
//! plus its own clamped high band, fed back), kept in a high band, normalised again and added back.
//! Every constant fitted on demo-mode probes. Computed in `f64` like the C++ header.

use std::f64::consts::PI;

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Fit {
    pub pre: f64,
    pub feedback: f64,
    pub limit: f64,
    pub level: f64,
    pub floor1: f64,
    pub pow1: f64,
    pub floor2: f64,
    pub pow2: f64,
    pub attack_ms: f64,
    pub release_ms: f64,
    pub band_ratio: f64,
}

impl Default for Fit {
    fn default() -> Self {
        Self {
            pre: 1.45758,
            feedback: 0.0564507,
            limit: 0.326024,
            level: 0.756352,
            floor1: 0.00398,
            pow1: 0.509693,
            floor2: 0.00398,
            pow2: 0.21285,
            attack_ms: 5.0,
            release_ms: 47.8184,
            band_ratio: 4.88893,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Settings {
    pub freq_hz: f64,
    pub input_db: f64,
    pub orig_gain: f64,
    pub harm_db: f64,
    pub out_db: f64,
}

impl Default for Settings {
    fn default() -> Self {
        Self { freq_hz: 80.0, input_db: 0.0, orig_gain: 1.0, harm_db: -200.0, out_db: 0.0 }
    }
}

/// First-order all-pass (the real pole of the Butterworth pair), bilinear, warped at the design frequency.
#[derive(Clone, Copy, Debug, Default)]
struct Ap1 {
    c: f64,
    x1: f64,
    y1: f64,
}

impl Ap1 {
    fn set(&mut self, f: f64, sr: f64) {
        let t = (PI * f.clamp(5.0, 0.45 * sr) / sr).tan();
        self.c = (t - 1.0) / (t + 1.0);
    }
    fn run(&mut self, x: f64) -> f64 {
        let y = self.c * x + self.x1 - self.c * self.y1;
        self.x1 = x;
        self.y1 = y;
        y
    }
    fn clear(&mut self) {
        self.x1 = 0.0;
        self.y1 = 0.0;
    }
}

/// Second-order all-pass (Q = 1).
#[derive(Clone, Copy, Debug, Default)]
struct Ap2 {
    b1: f64,
    b2: f64,
    u1: f64,
    u2: f64,
    v1: f64,
    v2: f64,
}

impl Ap2 {
    fn set(&mut self, f: f64, sr: f64) {
        let k = 1.0 / (PI * f.clamp(5.0, 0.45 * sr) / sr).tan();
        let p0 = 1.0 + k + k * k;
        self.b1 = (2.0 - 2.0 * k * k) / p0;
        self.b2 = (1.0 - k + k * k) / p0;
    }
    fn run(&mut self, x: f64) -> f64 {
        let y = self.b2 * x + self.b1 * self.u1 + self.u2 - self.b1 * self.v1 - self.b2 * self.v2;
        self.u2 = self.u1;
        self.u1 = x;
        self.v2 = self.v1;
        self.v1 = y;
        y
    }
    fn clear(&mut self) {
        self.u1 = 0.0;
        self.u2 = 0.0;
        self.v1 = 0.0;
        self.v2 = 0.0;
    }
}

#[derive(Clone, Copy, Debug, Default)]
struct Ch {
    ap1: Ap1,
    ap2: Ap2,
}

pub struct Engine {
    sr: f64,
    designed: f64,
    fit: Fit,
    ch: [Ch; 2],
    ha: Ap1,
    qa: Ap1,
    hb: Ap2,
    qb: Ap2,
    e1: f64,
    g2: f64,
    fb: f64,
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
            designed: -1.0,
            fit: Fit::default(),
            ch: [Ch::default(), Ch::default()],
            ha: Ap1::default(),
            qa: Ap1::default(),
            hb: Ap2::default(),
            qb: Ap2::default(),
            e1: 1.0,
            g2: 1.0,
            fb: 0.0,
        }
    }

    pub fn prepare(&mut self, sample_rate: f64) {
        self.prepare_with_fit(sample_rate, Fit::default());
    }

    pub fn prepare_with_fit(&mut self, sample_rate: f64, fit: Fit) {
        self.sr = sample_rate;
        self.fit = fit;
        self.designed = -1.0;
        self.reset();
    }

    pub fn reset(&mut self) {
        for c in &mut self.ch {
            c.ap1.clear();
            c.ap2.clear();
        }
        self.ha.clear();
        self.qa.clear();
        self.hb.clear();
        self.qb.clear();
        self.e1 = 1.0;
        self.g2 = 1.0;
        self.fb = 0.0;
    }

    fn design(&mut self, f: f64) {
        self.designed = f;
        for c in &mut self.ch {
            c.ap1.set(f, self.sr);
            c.ap2.set(f, self.sr);
        }
        self.ha.set(f / self.fit.band_ratio, self.sr);
        self.hb.set(f / self.fit.band_ratio, self.sr);
        self.qa.set(f, self.sr);
        self.qb.set(f, self.sr);
    }

    /// In place, interleaved-deinterleaved stereo like the C++ `process(float* l, float* r, int n, ...)`.
    pub fn process(&mut self, l: &mut [f32], r: &mut [f32], n: usize, st: &Settings) {
        let n = n.min(l.len()).min(r.len());
        if st.freq_hz != self.designed {
            self.design(st.freq_hz);
        }
        let in_gain = 10f64.powf(st.input_db / 20.0);
        let out_gain = 10f64.powf(st.out_db / 20.0);
        let harm = st.harm_db > -143.9;
        let hg = if harm { self.fit.level * 10f64.powf(st.harm_db / 20.0) } else { 0.0 };
        let ca = (-1000.0 / (self.fit.attack_ms.max(0.01) * self.sr)).exp();
        let cr = (-1000.0 / (self.fit.release_ms.max(0.01) * self.sr)).exp();
        for i in 0..n {
            let mut lo = [0.0f64; 2];
            let mut hi = [0.0f64; 2];
            {
                let xs = [l[i] as f64 * in_gain, r[i] as f64 * in_gain];
                for c in 0..2 {
                    let a1 = self.ch[c].ap1.run(xs[c]);
                    let a2 = self.ch[c].ap2.run(xs[c]);
                    lo[c] = 0.5 * (a1 + a2);
                    hi[c] = 0.5 * (a2 - a1);
                }
            }
            let mut h = 0.0f64;
            if harm {
                let b = 0.5 * (lo[0] + lo[1]) * self.fit.pre;
                let t1 = (b.abs() * (1.0 - self.fit.floor1) + self.fit.floor1).powf(-self.fit.pow1);
                self.e1 = t1 + (self.e1 - t1) * (if t1 < self.e1 { ca } else { cr });
                let x = 0.5 * b * self.e1 * (1.0 + self.fb);
                let hx = 0.5 * (self.hb.run(x) - self.ha.run(x));
                let hy = self.qb.run(hx) - self.qa.run(hx);
                let t2 = ((0.5 * hy).abs() * (1.0 - self.fit.floor2) + self.fit.floor2).powf(-self.fit.pow2);
                self.g2 = t2 + (self.g2 - t2) * (if t2 < self.g2 { ca } else { cr });
                self.fb = hx.clamp(-9.0, 9.0) * self.fit.feedback * self.g2;
                h = -0.5 * hy * self.g2;
                if h.abs() > self.fit.limit {
                    h *= self.fit.limit / h.abs();
                }
                h *= hg;
            }
            let v0 = (out_gain * (hi[0] + st.orig_gain * lo[0] + h)) as f32;
            let v1 = (out_gain * (hi[1] + st.orig_gain * lo[1] + h)) as f32;
            l[i] = v0;
            r[i] = v1;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sine(hz: f64, db: f64, seconds: f64, sr: f64) -> Vec<f32> {
        let n = (seconds * sr) as usize;
        let amp = 10f64.powf(db / 20.0);
        (0..n).map(|i| (amp * (2.0 * PI * hz * i as f64 / sr).sin()) as f32).collect()
    }

    fn gain_db(st: &Settings, hz: f64, db: f64, seconds: f64) -> f64 {
        let sr = 48000.0;
        let x = sine(hz, db, seconds, sr);
        let mut y = x.clone();
        let mut e = Engine::new();
        e.prepare(sr);
        let mut r = y.clone();
        for off in (0..y.len()).step_by(256) {
            let m = 256.min(y.len() - off);
            e.process(&mut y[off..off + m], &mut r[off..off + m], m, st);
        }
        let tail = 9600;
        let mut ey = 0.0;
        let mut ex = 0.0;
        for i in x.len() - tail..x.len() {
            ey += y[i] as f64 * y[i] as f64;
            ex += x[i] as f64 * x[i] as f64;
        }
        10.0 * (ey / ex).log10()
    }

    #[test]
    fn crossover_sum_is_all_pass_with_harmonics_off() {
        // `Parity190mmDynTests.inc`: MaxxBass default (80 Hz, harmonics off): low + high is an
        // all-pass, steady gain 0.0 dB at 40 / 80 / 1000 Hz.
        let st = Settings::default();
        for hz in [40.0, 80.0, 1000.0] {
            assert!((gain_db(&st, hz, -12.0, 0.8)).abs() < 0.02, "hz={hz}");
        }
    }

    #[test]
    fn reduced_original_band_matches_the_reference_sweep() {
        // `Parity190mmDynTests.inc` X2: 100 Hz crossover, original bass -6 dB, harmonics off:
        // -6.0 dB at 25 Hz, -2.0 dB at 100 Hz, -0.3 dB at 150 Hz.
        let st = Settings { freq_hz: 100.0, orig_gain: 10f64.powf(-6.0 / 20.0), ..Settings::default() };
        assert!((gain_db(&st, 25.0, -12.0, 1.5) + 6.0).abs() < 0.1);
        assert!((gain_db(&st, 100.0, -12.0, 1.5) + 2.0).abs() < 0.15);
        assert!((gain_db(&st, 150.0, -12.0, 1.5) + 0.3).abs() < 0.15);
    }

    #[test]
    fn harmonics_of_a_low_tone_appear_above_the_crossover() {
        // Renaissance Bass in `Parity190mmDynTests.inc`: a 40 Hz tone at 80 Hz crossover with
        // harmonics on keeps the fundamental and adds energy at 80 / 120 Hz.
        let sr = 48000.0;
        let x = sine(40.0, -12.0, 2.0, sr);
        let mut y = x.clone();
        let mut r = x.clone();
        let mut e = Engine::new();
        e.prepare(sr);
        let st = Settings { harm_db: 0.0, ..Settings::default() };
        for off in (0..y.len()).step_by(256) {
            let m = 256.min(y.len() - off);
            e.process(&mut y[off..off + m], &mut r[off..off + m], m, &st);
        }
        fn tone_db(y: &[f32], hz: f64, sr: f64) -> f64 {
            let n = 48000;
            let a = y.len() - n;
            let mut re = 0.0;
            let mut im = 0.0;
            let mut tot = 0.0;
            for i in 0..n {
                let v = y[a + i] as f64;
                re += v * (2.0 * PI * hz * i as f64 / sr).cos();
                im += v * (2.0 * PI * hz * i as f64 / sr).sin();
                tot += v * v;
            }
            10.0 * ((re * re + im * im) * 2.0 / n as f64 / tot + 1e-30).log10()
        }
        assert!(tone_db(&y, 40.0, sr) > -6.0);
        assert!(tone_db(&y, 80.0, sr) > -30.0 || tone_db(&y, 120.0, sr) > -30.0);
    }
}
