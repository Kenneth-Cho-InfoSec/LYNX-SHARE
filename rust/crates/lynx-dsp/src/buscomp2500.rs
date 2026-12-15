//! Port of `src/core/BusComp2500.h` (`lynx::buscomp`): LYNX's model of a
//! feed-forward / feedback VCA bus compressor with "thrust" (the API-2500
//! role). Every constant is LYNX's own fit (round 190mm dyn, REA §4: a
//! side-chain high-pass, a mean-square detector in the log domain, a soft
//! knee, dB-domain ballistics, the feedback option that detects the
//! compressed output, an automatic make-up from the threshold).
//! Operation order and precision follow the header.

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Fit {
    /// The threshold knob → detector dBFS: `cal + slope · knob`.
    pub cal_db: f64,
    pub cal_slope: f64,
    /// Soft, Med, Hard knee widths (dB).
    pub knee_db: [f64; 3],
    pub attack_scale: f64,
    pub release_scale: f64,
    /// The mean-square detector window (ms).
    pub detect_ms: f64,
    pub thrust_hz: f64,
    /// Norm, Med, Loud: the side chain's high-pass share.
    pub thrust: [f64; 3],
    /// Auto make-up dB = K · (ref − threshold) · (1 − 1 / ratio).
    pub makeup_k: f64,
    pub makeup_ref_db: f64,
    /// Feedback type: the loop gain = this · (ratio − 1).
    pub feedback_loop: f64,
}

impl Default for Fit {
    fn default() -> Self {
        Self {
            cal_db: -23.191,
            cal_slope: 1.06387,
            knee_db: [23.42, 13.00, 9.5844],
            attack_scale: 2.681,
            release_scale: 0.386,
            detect_ms: 9.935,
            thrust_hz: 80.59,
            thrust: [0.0, 0.6436, 0.6956],
            makeup_k: 0.335853,
            makeup_ref_db: 10.7813,
            feedback_loop: 0.520711,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Settings {
    /// +10 … −20 (the knob).
    pub threshold_db: f64,
    /// 1.5 … ∞ (1e6).
    pub ratio: f64,
    pub attack_ms: f64,
    pub release_s: f64,
    /// 0 Soft, 1 Med, 2 Hard.
    pub knee: i32,
    /// 0 Norm, 1 Med, 2 Loud.
    pub thrust: i32,
    /// The "Old" type.
    pub feedback: bool,
    pub auto_makeup: bool,
    pub makeup_db: f64,
    pub mix: f64,
    pub trim_db: f64,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            threshold_db: 10.0,
            ratio: 4.0,
            attack_ms: 1.0,
            release_s: 0.5,
            knee: 2,
            thrust: 0,
            feedback: false,
            auto_makeup: true,
            makeup_db: 0.0,
            mix: 1.0,
            trim_db: 0.0,
        }
    }
}

/// The bus compressor engine (`lynx::buscomp::Engine`).
pub struct Engine {
    sr: f64,
    fit: Fit,
    ms: f64,
    env: f64,
    lp: [f64; 2],
    prev: [f64; 2],
    last: f32,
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
            fit: Fit::default(),
            ms: 0.0,
            env: 0.0,
            lp: [0.0; 2],
            prev: [0.0; 2],
            last: 0.0,
        }
    }

    pub fn prepare(&mut self, sample_rate: f64) {
        self.prepare_with_fit(sample_rate, Fit::default());
    }

    pub fn prepare_with_fit(&mut self, sample_rate: f64, fit: Fit) {
        self.sr = sample_rate;
        self.fit = fit;
        self.reset();
    }

    pub fn reset(&mut self) {
        self.ms = 0.0;
        self.env = 0.0;
        self.lp = [0.0; 2];
        self.prev = [0.0; 2];
        self.last = 0.0;
    }

    pub fn reduction_db(&self) -> f32 {
        self.last
    }

    pub fn process(&mut self, l: &mut [f32], r: &mut [f32], st: &Settings) {
        let sr = self.sr;
        let fit = self.fit;
        let c_det = (-1000.0 / (fit.detect_ms.max(0.01) * sr)).exp();
        let c_a = (-1000.0 / ((st.attack_ms * fit.attack_scale).max(0.001) * sr)).exp();
        let c_r = (-1.0 / ((st.release_s * fit.release_scale).max(0.001) * sr)).exp();
        let c_lp = (-2.0 * std::f64::consts::PI * fit.thrust_hz / sr).exp();
        let share = fit.thrust[st.thrust.clamp(0, 2) as usize];
        let w = fit.knee_db[st.knee.clamp(0, 2) as usize];
        let slope = if st.ratio >= 1e5 {
            1.0
        } else {
            1.0 - 1.0 / st.ratio.max(1.0)
        };
        // A feedback detector hears the compressed output: its loop gain
        // (ratio − 1) gives the nominal static ratio.
        let loop_gain = if st.feedback {
            fit.feedback_loop
                * if st.ratio >= 1e5 {
                    30.0
                } else {
                    (st.ratio - 1.0).max(0.0)
                }
        } else {
            slope
        };
        let thr = fit.cal_slope * st.threshold_db + fit.cal_db;
        let mk_db = (if st.auto_makeup {
            fit.makeup_k * (fit.makeup_ref_db - st.threshold_db) * slope
        } else {
            0.0
        }) + st.makeup_db;
        let makeup = 10f64.powf(mk_db / 20.0);
        let trim = 10f64.powf(st.trim_db / 20.0);
        let mix = st.mix.clamp(0.0, 1.0);
        let n = l.len().min(r.len());
        let mut most = 0.0f64;
        for i in 0..n {
            let x = [l[i] as f64, r[i] as f64];
            let mut p = 0.0;
            for c in 0..2 {
                let s = if st.feedback { self.prev[c] } else { x[c] };
                self.lp[c] = s + (self.lp[c] - s) * c_lp;
                let h = s - share * self.lp[c];
                p += 0.5 * h * h;
            }
            self.ms = p + (self.ms - p) * c_det;
            let over = 10.0 * (self.ms + 1e-30).log10() - thr;
            let mut red = 0.0;
            if w > 0.0 && over.abs() <= 0.5 * w {
                red = loop_gain * (over + 0.5 * w) * (over + 0.5 * w) / (2.0 * w);
            } else if over > 0.0 {
                red = loop_gain * over;
            }
            self.env = red + (self.env - red) * if red > self.env { c_a } else { c_r };
            let g = 10f64.powf(-self.env / 20.0);
            most = most.max(self.env);
            for c in 0..2 {
                self.prev[c] = x[c] * g;
                let out = trim * x[c] * (mix * g * makeup + (1.0 - mix));
                if c == 0 {
                    l[i] = out as f32;
                } else {
                    r[i] = out as f32;
                }
            }
        }
        self.last = most as f32;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sine(sr: f64, hz: f64, dbfs: f64, seconds: f64) -> (Vec<f32>, Vec<f32>) {
        let level = 10f64.powf(dbfs / 20.0);
        let n = (sr * seconds) as usize;
        let v: Vec<f32> = (0..n)
            .map(|i| (level * (2.0 * std::f64::consts::PI * hz * i as f64 / sr).sin()) as f32)
            .collect();
        (v.clone(), v)
    }

    fn steady_gain_db(sr: f64, st: &Settings, hz: f64, dbfs: f64) -> f64 {
        let (mut l, mut r) = sine(sr, hz, dbfs, 1.5);
        let mut e = Engine::new();
        e.prepare(sr);
        for chunk in l.chunks_mut(256).zip(r.chunks_mut(256)) {
            e.process(chunk.0, chunk.1, st);
        }
        let tail = &l[l.len() / 2..];
        let energy: f64 = tail.iter().map(|&v| v as f64 * v as f64).sum::<f64>() / tail.len() as f64;
        10.0 * (energy / (0.5 * 10f64.powf(dbfs / 10.0))).log10()
    }

    /// The API-2500 settings of `tests/Parity190mmDynTests.inc`
    /// (−10, 4:1, 10 ms, 0.2 s, Med knee, Med thrust).
    fn api2500() -> Settings {
        Settings {
            threshold_db: -10.0,
            ratio: 4.0,
            attack_ms: 10.0,
            release_s: 0.2,
            knee: 1,
            thrust: 1,
            ..Settings::default()
        }
    }

    #[test]
    fn ratio_one_is_pure_makeup_and_trim() {
        // slope = 1 − 1/ratio = 0 at ratio 1: no reduction, auto make-up 0.
        let st = Settings {
            ratio: 1.0,
            makeup_db: 6.0,
            trim_db: -6.0,
            auto_makeup: true,
            ..Settings::default()
        };
        let (mut l, mut r) = sine(48000.0, 1000.0, -6.0, 0.25);
        let orig = l.clone();
        let mut e = Engine::new();
        e.prepare(48000.0);
        e.process(&mut l, &mut r, &st);
        assert_eq!(e.reduction_db(), 0.0);
        for (a, b) in l.iter().zip(orig.iter()) {
            assert!((a - b).abs() < 1e-7, "{a} vs {b}");
        }
    }

    #[test]
    fn mix_zero_passes_the_dry_path_exactly() {
        let st = Settings {
            threshold_db: -20.0,
            mix: 0.0,
            trim_db: 0.0,
            ..api2500()
        };
        let (mut l, mut r) = sine(48000.0, 1000.0, -6.0, 0.5);
        let orig = l.clone();
        let mut e = Engine::new();
        e.prepare(48000.0);
        e.process(&mut l, &mut r, &st);
        assert_eq!(l, orig);
        assert_eq!(r, orig);
        // …while the detector still ran.
        assert!(e.reduction_db() > 0.0);
    }

    #[test]
    fn api2500_makeup_below_and_compression_above() {
        // Parity190mmDyn: quiet tone gets the auto make-up (+5.9 dB ref),
        // loud tone is compressed well below it (−13.7 dB ref).
        let st = api2500();
        let lo = steady_gain_db(48000.0, &st, 1000.0, -40.0);
        let hi = steady_gain_db(48000.0, &st, 1000.0, -6.0);
        assert!(lo > 3.0 && lo < 9.0, "quiet gain {lo}");
        assert!(hi < lo - 8.0, "loud {hi} vs quiet {lo}");
        assert!(hi < -5.0, "loud gain {hi}");
    }

    #[test]
    fn feedback_type_differs_and_is_finite() {
        let mut st = api2500();
        let ff = steady_gain_db(48000.0, &st, 1000.0, -6.0);
        st.feedback = true;
        let fb = steady_gain_db(48000.0, &st, 1000.0, -6.0);
        assert!(ff.is_finite() && fb.is_finite());
        assert!((fb - ff).abs() > 0.05, "ff {ff} fb {fb}");
        // Feedback detects the compressed output, so it holds back.
        assert!(fb > ff);
    }

    #[test]
    fn silence_and_reset() {
        let mut e = Engine::new();
        e.prepare(48000.0);
        let mut l = vec![0.0f32; 4800];
        let mut r = vec![0.0f32; 4800];
        e.process(&mut l, &mut r, &api2500());
        assert_eq!(e.reduction_db(), 0.0);
        assert!(l.iter().all(|&v| v == 0.0));
        let (mut l2, mut r2) = sine(48000.0, 1000.0, -6.0, 0.1);
        e.process(&mut l2, &mut r2, &api2500());
        assert!(e.reduction_db() > 0.0);
        e.reset();
        assert_eq!(e.reduction_db(), 0.0);
    }

    #[test]
    fn knee_and_thrust_indices_clamp() {
        let mut st = api2500();
        st.knee = 99;
        st.thrust = -3;
        let g = steady_gain_db(48000.0, &st, 1000.0, -6.0);
        let mut st2 = api2500();
        st2.knee = 2;
        st2.thrust = 0;
        assert_eq!(g, steady_gain_db(48000.0, &st2, 1000.0, -6.0));
    }

    #[test]
    fn defaults_match_the_header() {
        let f = Fit::default();
        assert_eq!(f.cal_db, -23.191);
        assert_eq!(f.knee_db, [23.42, 13.00, 9.5844]);
        assert_eq!(f.thrust, [0.0, 0.6436, 0.6956]);
        let s = Settings::default();
        assert_eq!((s.threshold_db, s.ratio, s.attack_ms, s.release_s), (10.0, 4.0, 1.0, 0.5));
        assert_eq!((s.knee, s.thrust, s.feedback, s.auto_makeup, s.mix), (2, 0, false, true, 1.0));
    }
}
