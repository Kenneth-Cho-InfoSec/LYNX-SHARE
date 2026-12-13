//! Port of `src/core/VoiceMatch.{h,cpp}` - matched voicings (REA round 123): engines that reproduce,
//! as closely as black-box measurement allows, the plug-ins the vocal projects use when they are
//! missing.
//!
//! Ported so far: the electro-optical leveler (`opto`, the Glow Leveler's "Opto classic" voicing).
//! The console channel (`echannel`), the de-essers (`deesser`, `vocalds`), the program
//! compressor (`progcomp`) and the modern strip (`strip2`) are not in this crate yet.

use crate::biquad::Biquad;

pub const PI: f64 = 3.14159265358979323846;

fn db_to_gain(db: f64) -> f64 {
    10.0f64.powf(db / 20.0)
}

fn gain_to_db(g: f64) -> f64 {
    20.0 * g.max(1e-12).log10()
}

fn coef_ms(ms: f64, sr: f64) -> f64 {
    if ms <= 0.0 { 1.0 } else { 1.0 - (-1000.0 / (ms * sr)).exp() }
}

/// ---- electro-optical leveler (Glow Leveler, voicing "Opto classic") ----
pub mod opto {
    use super::{db_to_gain, gain_to_db, Biquad, PI};

    #[derive(Clone, Copy, Debug)]
    pub struct Settings {
        pub gain: f64,
        pub peak_reduction: f64,
        pub hi_freq: f64,
        pub limit: bool,
        /// the measured Limit law and AUTO MAKEUP
        pub measured: bool,
        pub auto_makeup: bool,
        /// the measured release (and attack)
        pub measured_release: bool,
        /// the peak reduction dial where AUTO MAKEUP was switched on
        pub makeup_ref: f64,
        /// the cell's memory
        pub memory: bool,
        /// the side chain's weighting: 0 = the voicing's own emphasis, 1 = the even weighting
        pub sc_weighting: i32,
        /// the cell law: 0 = the laws above, 1 = the compact opto behaviour model
        pub cell_law: i32,
    }

    impl Default for Settings {
        fn default() -> Self {
            Self {
                gain: 40.0,
                peak_reduction: 46.0,
                hi_freq: 50.0,
                limit: false,
                measured: false,
                auto_makeup: false,
                measured_release: false,
                makeup_ref: 46.0,
                memory: false,
                sc_weighting: 0,
                cell_law: 0,
            }
        }
    }

    // Classic opto leveler laws (round 123), fitted black-box on the official CLA-2A trial.
    const Y0_DB: f64 = -33.33189;
    const YT_DB: f64 = -34.16184;
    const GAMMA: f64 = 2.147392;
    const ATTACK_MS: f64 = 12.43423;
    const ATTACK_BETA: f64 = 0.3359726;
    const RELEASE_A: f64 = 6.083167;
    const RELEASE_N: f64 = 1.560733;
    const SLOW_SHARE: f64 = 0.6198693;
    const ATTACK_SLOW_MS: f64 = 27033.11;
    const RELEASE_A2: f64 = 16.65784;
    const RELEASE_N2: f64 = 3.937137;
    const H2: f64 = 0.01176161;
    const H3: f64 = 0.02052627;
    const TILT_C0: f64 = 0.4374144;
    const TILT_C1: f64 = 0.4175737;
    const TILT_HZ: f64 = 6850.834;
    const SC_HZ: f64 = 8560.034;
    const SC_Q: f64 = 0.3806853;
    const SC_DB: f64 = 8.317298;
    // round 172d: Compress's side chain refitted
    const SC_HZ172: f64 = 8864.214;
    const SC_Q172: f64 = 0.423723;
    const SC_DB172: f64 = 11.914248;
    const SC_LOW_HZ172: f64 = 104.5505;
    const SC_LOW_Q172: f64 = 0.588094;
    const SC_LOW_DB172: f64 = 4.959689;
    const SC_SHIFT172: f64 = 0.3107;
    const MEM_GAIN: f64 = 2.321769;
    const MEM_UP_MS: f64 = 162.5647;
    const MEM_DOWN_MS: f64 = 1.0;
    const LIMIT_GAMMA: f64 = 12.0;
    const LIMIT_SHIFT_DB: f64 = 0.88;
    // round 152: Limit fitted on the trial's up / down 1 kHz stairs
    const LIMIT_GAMMA152: f64 = 10.6297;
    const LIMIT_SHIFT_DB152: f64 = 0.8281;
    const LIMIT_FEED_FORWARD: f64 = 0.015;
    const LIMIT_FLOOR_DB: f64 = 30.44;
    // AUTO MAKEUP: the trial's gain change below the threshold per peak reduction dial
    const AM_KNOB: [f64; 18] = [0.0, 10.0, 20.0, 30.0, 40.0, 46.0, 50.0, 55.0, 60.0, 62.6, 65.0, 70.0, 75.0, 80.0, 85.0, 90.0, 95.0, 100.0];
    const AM_GAIN: [f64; 18] = [
        -1.48, -1.32, -1.17, -1.01, -0.86, 0.0, 2.85, 3.55, 6.07, 6.78, 7.42, 8.73, 10.05, 11.37, 12.69, 14.01, 15.33, 16.65,
    ];
    // the unit's idle response at 48 kHz
    const IDLE_B: [f64; 4] = [0.94821, -1.13885, 0.19868, -0.00757];
    const IDLE_A: [f64; 4] = [1.0, -1.21822, 0.20333, 0.0158];
    const IDLE_MAKEUP_DB: f64 = 16.014902 - 15.98;
    // gain dial -> level below the threshold (dB, 1 kHz)
    const GAIN_KNOB: [f64; 18] = [0.0, 10.0, 20.0, 30.0, 40.0, 45.0, 48.56, 48.96, 49.6, 49.84, 50.0, 50.16, 55.0, 60.0, 70.0, 80.0, 90.0, 100.0];
    const GAIN_LEVEL: [f64; 18] = [
        -51.36, -34.95, -18.05, -2.55, 8.45, 12.65, 15.64, 15.98, 16.51, 16.72, 16.85, 16.98, 20.75, 24.66, 29.67, 33.68, 35.19, 38.70,
    ];
    const HER_LEVEL: f64 = -24.78;
    // peak reduction dial -> 1 kHz input level giving 3 dB of reduction
    const PR_KNOB: [f64; 17] = [35.0, 40.0, 45.0, 45.72, 50.0, 55.0, 60.16, 60.48, 60.6, 61.16, 61.28, 62.6, 63.08, 70.0, 80.0, 90.0, 100.0];
    const PR_LEVEL: [f64; 17] = [12.4, 2.6, -7.19, -8.59, -16.97, -20.05, -23.33, -23.53, -23.62, -23.96, -24.03, -24.78, -25.07, -29.37, -34.05, -37.27, -40.47];
    // Hi Freq dial -> shift of the same level (dB)
    const HF_KNOB: [f64; 5] = [0.0, 25.0, 50.0, 75.0, 100.0];
    const HF_SHIFT: [f64; 5] = [6.15, 3.07, 0.0, -2.77, -5.63];

    fn table(xs: &[f64], ys: &[f64], x: f64) -> f64 {
        let n = xs.len();
        if x <= xs[0] {
            return ys[0] + (ys[1] - ys[0]) * (x - xs[0]) / (xs[1] - xs[0]);
        }
        for i in 0..n - 1 {
            if x <= xs[i + 1] {
                return ys[i] + (ys[i + 1] - ys[i]) * (x - xs[i]) / (xs[i + 1] - xs[i]);
            }
        }
        ys[n - 1]
    }

    pub fn auto_makeup_db(peak_reduction: f64) -> f64 {
        table(&AM_KNOB, &AM_GAIN, peak_reduction.clamp(0.0, 100.0))
    }
    pub fn makeup_db(gain_knob: f64) -> f64 {
        table(&GAIN_KNOB, &GAIN_LEVEL, gain_knob.clamp(0.0, 100.0))
    }
    pub fn gain_for_makeup_db(db: f64) -> f64 {
        table(&GAIN_LEVEL, &GAIN_KNOB, db).clamp(0.0, 100.0)
    }
    pub fn sensitivity_db(peak_reduction: f64, hi_freq: f64) -> f64 {
        let pr = table(&PR_KNOB, &PR_LEVEL, peak_reduction.clamp(0.0, 100.0)) - HER_LEVEL;
        pr + table(&HF_KNOB, &HF_SHIFT, hi_freq.clamp(0.0, 100.0))
    }

    // round 165w: the measured release
    #[derive(Clone, Copy)]
    struct ReleaseLaw {
        a: f64,
        n: f64,
        share: f64,
        slow_attack_ms: f64,
        a2: f64,
        n2: f64,
        b: f64,
        b2: f64,
        attack_tau_ms: f64,
        attack_pow: f64,
        rate: f64,
        rate_pow: f64,
        ct_max: f64,
        ct_max_slow: f64,
        slow_lp_ms: f64,
        linear_attack: bool,
    }
    const RELEASE123: ReleaseLaw = ReleaseLaw {
        a: RELEASE_A,
        n: RELEASE_N,
        share: SLOW_SHARE,
        slow_attack_ms: ATTACK_SLOW_MS,
        a2: RELEASE_A2,
        n2: RELEASE_N2,
        b: 0.0,
        b2: 0.0,
        attack_tau_ms: ATTACK_MS,
        attack_pow: ATTACK_BETA,
        rate: 0.0,
        rate_pow: 0.0,
        ct_max: 0.0,
        ct_max_slow: 0.0,
        slow_lp_ms: 0.0,
        linear_attack: false,
    };
    const RELEASE165: ReleaseLaw = ReleaseLaw {
        a: 3.77134,
        n: 1.8446,
        share: 0.626219,
        slow_attack_ms: 4622.87,
        a2: 8.63099,
        n2: 3.36638,
        b: 4.51261,
        b2: 0.337878,
        attack_tau_ms: 66.76061,
        attack_pow: 1.484398,
        rate: 0.2006814,
        rate_pow: 0.3369957,
        ct_max: 45.57088,
        ct_max_slow: 250.0,
        slow_lp_ms: 48.29348,
        linear_attack: true,
    };
    // round 190dm: the cell's memory
    #[derive(Clone, Copy)]
    struct ExposureLaw {
        rl: ReleaseLaw,
        exp_charge_ms: f64,
        exp_decay_ms: f64,
        exp_gain: f64,
        exp_pow: f64,
    }
    const EXPOSURE190DM: ExposureLaw = ExposureLaw {
        rl: ReleaseLaw {
            a: 36.271937,
            n: 1.541935,
            share: 0.574018,
            slow_attack_ms: 24369.555222,
            a2: 11.544317,
            n2: 2.599897,
            b: 0.100913,
            b2: 0.054922,
            attack_tau_ms: ATTACK_MS,
            attack_pow: ATTACK_BETA,
            rate: 0.0,
            rate_pow: 0.0,
            ct_max: 0.0,
            ct_max_slow: 0.0,
            slow_lp_ms: 0.0,
            linear_attack: false,
        },
        exp_charge_ms: 393.962736,
        exp_decay_ms: 2439.62311,
        exp_gain: 4.239615,
        exp_pow: 1.232323,
    };
    // round 190fx: the even side-chain weighting
    #[derive(Clone, Copy)]
    struct ScWeighting {
        high_hz: f64,
        high_q: f64,
        high_db: f64,
        low_hz: f64,
        low_q: f64,
        low_db: f64,
    }
    const SC_WEIGHTING190FX: ScWeighting = ScWeighting { high_hz: 4560.0, high_q: 0.38, high_db: 1.5, low_hz: 225.0, low_q: 0.59, low_db: 2.5 };

    // round 190lf: the cell law, LYNX's compact opto behaviour model
    #[derive(Clone, Copy)]
    struct CellLaw {
        gamma: f64,
        gamma_limit: f64,
        feed_forward: f64,
        floor_db: f64,
        tau_a: f64,
        beta: f64,
        a: f64,
        n: f64,
        b: f64,
        share: f64,
        tau_as: f64,
        a2: f64,
        n2: f64,
        b2: f64,
        mg: f64,
        mch_ms: f64,
        mdc_ms: f64,
        low_hz: f64,
        low_q: f64,
        low_db: f64,
        high_hz: f64,
        high_q: f64,
        high_db: f64,
        high_db_slope: f64,
        tilt_hz: f64,
        kappa: f64,
        hmax_db: f64,
        limit_shift: f64,
        env_ms: f64,
        share3: f64,
        att3_ms: f64,
        rel3_ms: f64,
        low_db_slope: f64,
    }
    const CELL190LF: CellLaw = CellLaw {
        gamma: 2.99579,
        gamma_limit: 3.41216,
        feed_forward: 0.0590878,
        floor_db: 29.5474,
        tau_a: 62.4002,
        beta: 0.364894,
        a: 0.978602,
        n: 2.90891,
        b: 6.9967,
        share: 0.240615,
        tau_as: 1578.64,
        a2: 55.4413,
        n2: 4.83264,
        b2: 0.258853,
        mg: 1.82323,
        mch_ms: 343.78,
        mdc_ms: 86.7507,
        low_hz: 86.091,
        low_q: 0.482178,
        low_db: 4.08894,
        high_hz: 8007.81,
        high_q: 0.936114,
        high_db: 8.06835,
        high_db_slope: -0.400425,
        tilt_hz: 20000.0,
        kappa: 1.66958,
        hmax_db: 17.2213,
        limit_shift: 2.18174,
        env_ms: 1.81797,
        share3: 0.0,
        att3_ms: 0.5,
        rel3_ms: 10.0,
        low_db_slope: -1.71018,
    };
    const CELL_PR_KNOB: [f64; 8] = [0.0, 30.0, 46.0, 60.0, 70.0, 80.0, 90.0, 100.0];
    const CELL_PR_SHIFT: [f64; 8] = [-60.0, -5.0, 17.9491, 29.3419, 37.824, 42.789, 45.602, 48.4861];
    const CELL_HF_KNOB: [f64; 4] = [0.0, 20.0, 50.0, 100.0];
    const CELL_HF_SHIFT: [f64; 4] = [-3.2, -4.05829, 0.0, 5.41484];
    const CELL_GAIN_KNOB: [f64; 11] = [0.0, 10.0, 20.0, 30.0, 40.0, 50.0, 60.0, 70.0, 80.0, 90.0, 100.0];
    const CELL_GAIN_DB: [f64; 11] = [-56.219, -34.954, -18.053, -2.544, 8.477, 16.908, 24.746, 29.768, 33.784, 35.289, 38.799];

    #[derive(Clone, Copy, Default)]
    struct Peak2 {
        b0: f64,
        b1: f64,
        b2: f64,
        a1: f64,
        a2: f64,
        x1: [f64; 2],
        x2: [f64; 2],
        y1: [f64; 2],
        y2: [f64; 2],
    }

    fn peak2_run(f: &mut Peak2, x: f64, ch: usize) -> f64 {
        let y = f.b0 * x + f.b1 * f.x1[ch] + f.b2 * f.x2[ch] - f.a1 * f.y1[ch] - f.a2 * f.y2[ch];
        f.x2[ch] = f.x1[ch];
        f.x1[ch] = x;
        f.y2[ch] = f.y1[ch];
        f.y1[ch] = y;
        y
    }

    fn cell_peak(sr: f64, hz: f64, q: f64, db: f64, f: &mut Peak2) {
        let a = 10.0f64.powf(db / 40.0);
        let w = 2.0 * PI * hz.min(0.45 * sr) / sr;
        let al = w.sin() / (2.0 * q);
        let cw = w.cos();
        let a0 = 1.0 + al / a;
        f.b0 = (1.0 + al * a) / a0;
        f.b1 = -2.0 * cw / a0;
        f.b2 = (1.0 - al * a) / a0;
        f.a1 = -2.0 * cw / a0;
        f.a2 = (1.0 - al / a) / a0;
    }

    pub struct Leveler {
        sr: f64,
        cf: f64,
        cs: f64,
        el: f64,
        mem: f64,
        ctl: f64,
        exposure: f64,
        yc: [f64; 2],
        fx1: [f64; 2],
        fy1: [f64; 2],
        tx: [[f64; 4]; 2],
        ty: [[f64; 4]; 2],
        xp: [f64; 2],
        sc: Biquad,
        sc172: Biquad,
        sc_low172: Biquad,
        sc_high190: Biquad,
        sc_low190: Biquad,
        sc_shift190: f64,
        sc_designed_rate: f64,
        // the cell law's state
        cell_low: Peak2,
        cell_high: Peak2,
        cell_hi_freq: f64,
        cell_rate: f64,
        ccf: f64,
        ccs: f64,
        cc3: f64,
        cexp: f64,
        cenv: f64,
        cyp: [f64; 2],
        chx: [f64; 2],
        chy: [f64; 2],
        last: f32,
    }

    impl Default for Leveler {
        fn default() -> Self {
            Self::new()
        }
    }

    impl Leveler {
        pub fn new() -> Self {
            Self {
                sr: 48000.0,
                cf: 0.0,
                cs: 0.0,
                el: 0.0,
                mem: 0.0,
                ctl: 0.0,
                exposure: 0.0,
                yc: [0.0; 2],
                fx1: [0.0; 2],
                fy1: [0.0; 2],
                tx: [[0.0; 4]; 2],
                ty: [[0.0; 4]; 2],
                xp: [0.0; 2],
                sc: Biquad::default(),
                sc172: Biquad::default(),
                sc_low172: Biquad::default(),
                sc_high190: Biquad::default(),
                sc_low190: Biquad::default(),
                sc_shift190: 0.0,
                sc_designed_rate: 0.0,
                cell_low: Peak2::default(),
                cell_high: Peak2::default(),
                cell_hi_freq: -1.0,
                cell_rate: 0.0,
                ccf: 0.0,
                ccs: 0.0,
                cc3: 0.0,
                cexp: 0.0,
                cenv: 0.0,
                cyp: [0.0; 2],
                chx: [0.0; 2],
                chy: [0.0; 2],
                last: 0.0,
            }
        }

        pub fn prepare(&mut self, sample_rate: f64) {
            self.sr = sample_rate;
            self.reset();
        }

        pub fn reset(&mut self) {
            self.cf = 0.0;
            self.cs = 0.0;
            self.el = 0.0;
            self.mem = 0.0;
            self.ctl = 0.0;
            self.exposure = 0.0;
            for c in 0..2 {
                self.yc[c] = 0.0;
                self.fx1[c] = 0.0;
                self.fy1[c] = 0.0;
                self.xp[c] = 0.0;
                for k in 0..4 {
                    self.tx[c][k] = 0.0;
                    self.ty[c][k] = 0.0;
                }
            }
            self.sc.reset();
            self.sc172.reset();
            self.sc_low172.reset();
            self.sc_high190.reset();
            self.sc_low190.reset();
            self.ccf = 0.0;
            self.ccs = 0.0;
            self.cc3 = 0.0;
            self.cexp = 0.0;
            self.cenv = 0.0;
            for c in 0..2 {
                self.cyp[c] = 0.0;
                self.chx[c] = 0.0;
                self.chy[c] = 0.0;
                self.cell_low.x1[c] = 0.0;
                self.cell_low.x2[c] = 0.0;
                self.cell_low.y1[c] = 0.0;
                self.cell_low.y2[c] = 0.0;
                self.cell_high.x1[c] = 0.0;
                self.cell_high.x2[c] = 0.0;
                self.cell_high.y1[c] = 0.0;
                self.cell_high.y2[c] = 0.0;
            }
        }

        pub fn reduction_db(&self) -> f32 {
            self.last
        }

        pub fn process(&mut self, l: &mut [f32], r: &mut [f32], n: usize, s: &Settings) {
            if s.cell_law == 1 {
                self.process_cell(l, r, n, s);
                return;
            }
            let dt = 1.0 / self.sr;
            if self.sc_designed_rate != self.sr {
                self.sc_designed_rate = self.sr;
                let sr = self.sr;
                peaking(&mut self.sc, SC_HZ, SC_Q, SC_DB, sr);
                peaking(&mut self.sc172, SC_HZ172, SC_Q172, SC_DB172, sr);
                peaking(&mut self.sc_low172, SC_LOW_HZ172, SC_LOW_Q172, SC_LOW_DB172, sr);
                let w = SC_WEIGHTING190FX;
                peaking(&mut self.sc_high190, w.high_hz, w.high_q, w.high_db, sr);
                peaking(&mut self.sc_low190, w.low_hz, w.low_q, w.low_db, sr);
                // the 1 kHz gain of the emphasis it replaces minus its own
                self.sc_shift190 =
                    mag_db(&self.sc, 1000.0, sr) - mag_db(&self.sc_high190, 1000.0, sr) - mag_db(&self.sc_low190, 1000.0, sr);
            }
            let even = s.sc_weighting == 1 && !(s.limit && s.measured);
            let ml = s.limit && s.measured;
            let wide_sc = s.measured_release && !s.limit;
            let shift = sensitivity_db(s.peak_reduction, s.hi_freq)
                + if even {
                    self.sc_shift190
                } else if wide_sc {
                    SC_SHIFT172
                } else {
                    0.0
                }
                + if s.limit { if ml { LIMIT_SHIFT_DB152 } else { LIMIT_SHIFT_DB } } else { 0.0 };
            let y0 = db_to_gain(Y0_DB + shift);
            let yt = db_to_gain(YT_DB + shift);
            let gam = if s.limit { if ml { LIMIT_GAMMA152 } else { LIMIT_GAMMA } } else { GAMMA };
            let ff = if ml { LIMIT_FEED_FORWARD } else { 0.0 };
            let g_floor = if ml { db_to_gain(-LIMIT_FLOOR_DB) } else { 0.0 };
            let mk = db_to_gain(
                makeup_db(s.gain)
                    + IDLE_MAKEUP_DB
                    + if s.measured && s.auto_makeup { auto_makeup_db(s.peak_reduction) - auto_makeup_db(s.makeup_ref) } else { 0.0 },
            );
            let memory = s.memory && !s.limit;
            let rl = if memory {
                EXPOSURE190DM.rl
            } else if s.measured_release {
                RELEASE165
            } else {
                RELEASE123
            };
            let e_up = if memory { 1.0 - (-dt * 1000.0 / EXPOSURE190DM.exp_charge_ms).exp() } else { 0.0 };
            let e_dn = if memory { 1.0 - (-dt * 1000.0 / EXPOSURE190DM.exp_decay_ms).exp() } else { 0.0 };
            let c_a = 1.0 - (-dt * 1000.0 / rl.slow_attack_ms).exp();
            let m_up = 1.0 - (-dt * 1000.0 / MEM_UP_MS).exp();
            let m_dn = 1.0 - (-dt * 1000.0 / MEM_DOWN_MS).exp();
            let slow_lp = if rl.slow_lp_ms > 0.0 && ml { 1.0 - (-dt * 1000.0 / rl.slow_lp_ms).exp() } else { 1.0 };
            let k_rate = 2.0 * self.sr;
            let mut max_gr = 0.0f64;
            for i in 0..n {
                let x0 = (self.yc[0] + ff * self.xp[0]) as f32;
                let e0 = if even {
                    let y = self.sc_high190.process(x0, 0);
                    self.sc_low190.process(y, 0) as f64
                } else if wide_sc {
                    let y = self.sc172.process(x0, 0);
                    self.sc_low172.process(y, 0) as f64
                } else {
                    self.sc.process(x0, 0) as f64
                };
                let x1 = (self.yc[1] + ff * self.xp[1]) as f32;
                let e1 = if even {
                    let y = self.sc_high190.process(x1, 1);
                    self.sc_low190.process(y, 1) as f64
                } else if wide_sc {
                    let y = self.sc172.process(x1, 1);
                    self.sc_low172.process(y, 1) as f64
                } else {
                    self.sc.process(x1, 1) as f64
                };
                self.el = e0.abs().max(e1.abs()); // the light follows the drive within the sample
                let mut ct = if self.el > yt { ((self.el - yt) / y0).powf(gam) } else { 0.0 } * (1.0 + MEM_GAIN * self.mem);
                let ctf = (1.0 - rl.share) * if rl.ct_max > 0.0 { ct.min(rl.ct_max) } else { ct };
                let cts0 = rl.share * if rl.ct_max_slow > 0.0 { ct.min(rl.ct_max_slow) } else { ct };
                if slow_lp < 1.0 {
                    self.ctl += slow_lp * (cts0 - self.ctl);
                } else {
                    self.ctl = cts0;
                }
                let cts = self.ctl;
                let mut slow = 1.0;
                if memory {
                    // the exposure charges while the cell is lit and slows both releases
                    let lit = ct / (1.0 + ct);
                    self.exposure += (if lit > self.exposure { e_up } else { e_dn }) * (lit - self.exposure);
                    slow = 1.0 + EXPOSURE190DM.exp_gain * self.exposure.powf(EXPOSURE190DM.exp_pow);
                }
                if ctf > self.cf && rl.rate > 0.0 {
                    // the measured attack (a log-domain approach, or a linear one; the rise rate-limited)
                    let up;
                    if rl.linear_attack {
                        up = self.cf + (ctf - self.cf) * (1.0 - (-dt * 1000.0 * (1.0 + self.cf).powf(rl.attack_pow) / rl.attack_tau_ms).exp());
                    } else {
                        let mut cd = self.cf.ln_1p();
                        cd += (ctf.ln_1p() - cd) * (1.0 - (-dt * 1000.0 * (1.0 + self.cf).powf(rl.attack_pow) / rl.attack_tau_ms).exp());
                        up = cd.exp_m1();
                    }
                    self.cf = up.min(self.cf + rl.rate * dt * 1000.0 * (1.0 + self.cf).powf(rl.rate_pow));
                } else if ctf > self.cf {
                    let mut cd = self.cf.ln_1p();
                    cd += (ctf.ln_1p() - cd) * (1.0 - (-dt * 1000.0 * (1.0 + self.cf).powf(ATTACK_BETA) / ATTACK_MS).exp());
                    self.cf = cd.exp_m1();
                } else if memory {
                    self.cf = ctf.max(self.cf - dt * (rl.a * self.cf.powf(rl.n) + rl.b * self.cf) / slow);
                } else {
                    self.cf = ctf.max(self.cf - dt * (rl.a * self.cf.powf(rl.n) + rl.b * self.cf));
                }
                if cts > self.cs {
                    self.cs += (cts - self.cs) * c_a;
                } else if memory {
                    self.cs = cts.max(self.cs - dt * (rl.a2 * self.cs.powf(rl.n2) + rl.b2 * self.cs) / slow);
                } else {
                    self.cs = cts.max(self.cs - dt * (rl.a2 * self.cs.powf(rl.n2) + rl.b2 * self.cs));
                }
                let g = g_floor.max(1.0 / (1.0 + self.cf + self.cs));
                self.mem += (if (1.0 - g) > self.mem { m_up } else { m_dn }) * ((1.0 - g) - self.mem);
                let gp = g + (1.0 - g) * (TILT_C0 - TILT_C1 * g);
                let wz = 2.0 * PI * TILT_HZ * (1.0 + g);
                let a0 = 1.0 + k_rate * gp / wz;
                let b0 = g * (1.0 + k_rate / wz) / a0;
                let b1 = g * (1.0 - k_rate / wz) / a0;
                let a1 = (1.0 - k_rate * gp / wz) / a0;
                for c in 0..2 {
                    let x = if c == 0 { l[i] } else { r[i] } as f64;
                    self.xp[c] = x;
                    let y = b0 * x + b1 * self.fx1[c] - a1 * self.fy1[c];
                    self.fx1[c] = x;
                    self.fy1[c] = y;
                    self.yc[c] = y;
                    let mut o = y * mk;
                    o = o + H2 * o * o + H3 * o * o * o;
                    for j in (1..4).rev() {
                        self.tx[c][j] = self.tx[c][j - 1];
                        self.ty[c][j] = self.ty[c][j - 1];
                    }
                    self.tx[c][0] = o;
                    let t = IDLE_B[0] * self.tx[c][0] + IDLE_B[1] * self.tx[c][1] + IDLE_B[2] * self.tx[c][2] + IDLE_B[3] * self.tx[c][3]
                        - IDLE_A[1] * self.ty[c][1]
                        - IDLE_A[2] * self.ty[c][2]
                        - IDLE_A[3] * self.ty[c][3];
                    self.ty[c][0] = t;
                    if c == 0 {
                        l[i] = t as f32;
                    } else {
                        r[i] = t as f32;
                    }
                }
                max_gr = max_gr.max(-gain_to_db(g));
            }
            self.last = max_gr as f32;
        }

        fn process_cell(&mut self, l: &mut [f32], r: &mut [f32], n: usize, s: &Settings) {
            let c = CELL190LF;
            let dt = 1.0 / self.sr;
            let hf = s.hi_freq.clamp(0.0, 100.0);
            let high_db = c.high_db + c.high_db_slope * (hf - 50.0) / 50.0;
            let low_db = c.low_db + c.low_db_slope * (hf - 50.0) / 50.0;
            if self.cell_rate != self.sr || self.cell_hi_freq != hf {
                // the filters follow the Hi Freq dial
                self.cell_rate = self.sr;
                self.cell_hi_freq = hf;
                cell_peak(self.sr, c.low_hz, c.low_q, low_db, &mut self.cell_low);
                cell_peak(self.sr, c.high_hz, c.high_q, high_db, &mut self.cell_high);
            }
            let shift = table(&CELL_PR_KNOB, &CELL_PR_SHIFT, s.peak_reduction.clamp(0.0, 100.0))
                + table(&CELL_HF_KNOB, &CELL_HF_SHIFT, hf)
                + if s.limit { c.limit_shift } else { 0.0 };
            let k = db_to_gain(shift);
            let gam = if s.limit { c.gamma_limit } else { c.gamma };
            let ff = if s.limit { c.feed_forward } else { 0.0 };
            let g_floor = if s.limit { db_to_gain(-c.floor_db) } else { 0.0 };
            let e_up = 1.0 - (-dt * 1000.0 / c.mch_ms).exp();
            let e_dn = 1.0 - (-dt * 1000.0 / c.mdc_ms).exp();
            let env_r = (-dt * 1000.0 / c.env_ms).exp();
            let a3 = 1.0 - (-dt * 1000.0 / c.att3_ms).exp();
            let r3 = 1.0 - (-dt * 1000.0 / c.rel3_ms).exp();
            let c_as = 1.0 - (-dt * 1000.0 / c.tau_as).exp();
            let hpc = (-2.0 * PI * c.tilt_hz / self.sr).exp();
            let hmax = db_to_gain(c.hmax_db);
            // the measured level at 1 kHz
            let mk = db_to_gain(
                table(&CELL_GAIN_KNOB, &CELL_GAIN_DB, s.gain.clamp(0.0, 100.0))
                    + IDLE_MAKEUP_DB
                    + if s.auto_makeup { auto_makeup_db(s.peak_reduction) - auto_makeup_db(s.makeup_ref) } else { 0.0 },
            );
            let mut max_gr = 0.0f64;
            for i in 0..n {
                let ch = [l[i] as f64, r[i] as f64];
                let mut u = 0.0f64;
                for kk in 0..2 {
                    let inner = peak2_run(&mut self.cell_low, self.cyp[kk] + ff * ch[kk], kk);
                    u = u.max(peak2_run(&mut self.cell_high, inner, kk).abs());
                }
                self.cenv = (u * k).max(self.cenv * env_r);
                let u = self.cenv;
                let ct = if u > 1.0 { (u - 1.0).powf(gam) } else { 0.0 };
                let t3 = c.share3 * ct;
                let tf = (1.0 - c.share) * (1.0 - c.share3) * ct;
                let ts = c.share * (1.0 - c.share3) * ct;
                self.cc3 += (if t3 > self.cc3 { a3 } else { r3 }) * (t3 - self.cc3);
                let lit = ct / (1.0 + ct);
                self.cexp += (if lit > self.cexp { e_up } else { e_dn }) * (lit - self.cexp);
                let slow = 1.0 + c.mg * self.cexp;
                if tf > self.ccf {
                    let mut cd = self.ccf.ln_1p();
                    cd += (tf.ln_1p() - cd) * (1.0 - (-dt * 1000.0 * (1.0 + self.ccf).powf(c.beta) / c.tau_a).exp());
                    self.ccf = cd.exp_m1();
                } else {
                    self.ccf = tf.max(self.ccf - dt * (c.a * self.ccf.powf(c.n) + c.b * self.ccf) / slow);
                }
                if ts > self.ccs {
                    self.ccs += (ts - self.ccs) * c_as;
                } else {
                    self.ccs = ts.max(self.ccs - dt * (c.a2 * self.ccs.powf(c.n2) + c.b2 * self.ccs) / slow);
                }
                let g = g_floor.max(1.0 / (1.0 + self.ccf + self.ccs + self.cc3));
                let h = hmax.min(g.powf(-c.kappa));
                for kk in 0..2 {
                    let y = g * ch[kk];
                    self.cyp[kk] = y;
                    let hp = hpc * (self.chy[kk] + y - self.chx[kk]);
                    self.chx[kk] = y;
                    self.chy[kk] = hp;
                    let mut o = (y + (h - 1.0) * hp) * mk;
                    o = o + H2 * o * o + H3 * o * o * o;
                    for j in (1..4).rev() {
                        self.tx[kk][j] = self.tx[kk][j - 1];
                        self.ty[kk][j] = self.ty[kk][j - 1];
                    }
                    self.tx[kk][0] = o;
                    let t = IDLE_B[0] * self.tx[kk][0] + IDLE_B[1] * self.tx[kk][1] + IDLE_B[2] * self.tx[kk][2] + IDLE_B[3] * self.tx[kk][3]
                        - IDLE_A[1] * self.ty[kk][1]
                        - IDLE_A[2] * self.ty[kk][2]
                        - IDLE_A[3] * self.ty[kk][3];
                    self.ty[kk][0] = t;
                    if kk == 0 {
                        l[i] = t as f32;
                    } else {
                        r[i] = t as f32;
                    }
                }
                max_gr = max_gr.max(-gain_to_db(g));
            }
            self.last = max_gr as f32;
        }
    }

    fn peaking(f: &mut Biquad, hz: f64, q: f64, db: f64, sr: f64) {
        let a = 10.0f64.powf(db / 40.0);
        let w = 2.0 * PI * hz.min(0.45 * sr) / sr;
        let al = w.sin() / (2.0 * q);
        let cw = w.cos();
        f.set(1.0 + al * a, -2.0 * cw, 1.0 - al * a, 1.0 + al / a, -2.0 * cw, 1.0 - al / a);
    }

    fn mag_db(f: &Biquad, hz: f64, sr: f64) -> f64 {
        let w1 = 2.0 * PI * hz / sr;
        let (c1, c2, s1, s2) = (w1.cos(), (2.0 * w1).cos(), w1.sin(), (2.0 * w1).sin());
        let nr = f.b0 + f.b1 * c1 + f.b2 * c2;
        let ni = -(f.b1 * s1 + f.b2 * s2);
        let dr = 1.0 + f.a1 * c1 + f.a2 * c2;
        let di = -(f.a1 * s1 + f.a2 * s2);
        10.0 * ((nr * nr + ni * ni) / (dr * dr + di * di)).log10()
    }
}

/// ---- split-band de-esser (Hush De-esser, voicing "Classic split") ----
pub mod deesser {
    use super::{Biquad, PI};

    #[derive(Clone, Copy, Debug)]
    pub struct Settings {
        pub hz: f64,
        pub threshold_db: f64,
        pub band_pass: bool,
        pub wideband: bool,
        pub listen: bool,
        pub output_db: f64,
    }

    impl Default for Settings {
        fn default() -> Self {
            Self { hz: 5506.0, threshold_db: -24.2, band_pass: false, wideband: false, listen: false, output_db: 0.0 }
        }
    }

    const THR_OFFSET: f64 = -0.6009;
    const THR_SLOPE: f64 = -0.0097;
    const RATIO: f64 = 7.1171;
    const KNEE: f64 = 1.2597;
    const ATTACK_MS: f64 = 0.3027;
    const RELEASE_MS: f64 = 12.1503;
    const SPLIT_K: f64 = 0.3306;
    const SPLIT_EXP: f64 = 0.0491;
    const SC_K: f64 = 1.0120;
    const SC_EXP: f64 = -0.0353;
    const MAX_REDUCTION_DB: f64 = 25.6;
    const BP_LP_K: f64 = 1.8435;
    const BP_LP_EXP: f64 = -0.139;
    const BP_LP_Q: f64 = 0.68;

    fn rbj(b: &mut Biquad, type_: i32, f: f64, q: f64, sr: f64) {
        let w = 2.0 * PI * f.min(sr * 0.49) / sr;
        let cw = w.cos();
        let al = w.sin() / (2.0 * q);
        if type_ == 0 {
            b.set((1.0 + cw) / 2.0, -(1.0 + cw), (1.0 + cw) / 2.0, 1.0 + al, -2.0 * cw, 1.0 - al); // high-pass
        } else if type_ == 2 {
            b.set((1.0 - cw) / 2.0, 1.0 - cw, (1.0 - cw) / 2.0, 1.0 + al, -2.0 * cw, 1.0 - al); // low-pass
        } else {
            b.set(al, 0.0, -al, 1.0 + al, -2.0 * cw, 1.0 - al); // band-pass (0 dB peak)
        }
    }

    #[derive(Clone, Copy, Debug)]
    pub struct DeEsser {
        sr: f64,
        designed_hz: f64,
        designed_bp: bool,
        sc1: Biquad,
        sc2: Biquad,
        bp1: Biquad,
        bp2: Biquad,
        lp_b: f64,
        lp_a: f64,
        lp_x: [f64; 2],
        lp_y: [f64; 2],
        env: f64,
        gr: f64,
        last: f32,
        last_det: f32,
    }

    impl Default for DeEsser {
        fn default() -> Self {
            Self::new()
        }
    }

    impl DeEsser {
        pub fn new() -> Self {
            Self {
                sr: 48000.0,
                designed_hz: -1.0,
                designed_bp: false,
                sc1: Biquad::default(),
                sc2: Biquad::default(),
                bp1: Biquad::default(),
                bp2: Biquad::default(),
                lp_b: 0.0,
                lp_a: 0.0,
                lp_x: [0.0; 2],
                lp_y: [0.0; 2],
                env: 0.0,
                gr: 0.0,
                last: 0.0,
                last_det: -120.0,
            }
        }

        pub fn prepare(&mut self, sample_rate: f64) {
            self.sr = sample_rate;
            self.designed_hz = -1.0;
            self.reset();
        }

        pub fn reset(&mut self) {
            self.sc1.reset();
            self.sc2.reset();
            self.bp1.reset();
            self.bp2.reset();
            self.lp_x = [0.0; 2];
            self.lp_y = [0.0; 2];
            self.env = 0.0;
            self.gr = 0.0;
        }

        fn design(&mut self, s: &Settings) {
            let f = s.hz.clamp(2000.0, 16000.0);
            if f == self.designed_hz && s.band_pass == self.designed_bp {
                return;
            }
            self.designed_hz = f;
            self.designed_bp = s.band_pass;
            let rel = f / 5506.0;
            let fsc = f * SC_K * rel.powf(SC_EXP);
            rbj(&mut self.sc1, 0, fsc, 0.70710678, self.sr);
            self.sc2.b0 = self.sc1.b0;
            self.sc2.b1 = self.sc1.b1;
            self.sc2.b2 = self.sc1.b2;
            self.sc2.a1 = self.sc1.a1;
            self.sc2.a2 = self.sc1.a2;
            rbj(&mut self.bp1, 2, f * BP_LP_K * rel.powf(BP_LP_EXP), BP_LP_Q, self.sr);
            self.bp2.b0 = self.bp1.b0;
            self.bp2.b1 = self.bp1.b1;
            self.bp2.b2 = self.bp1.b2;
            self.bp2.a1 = self.bp1.a1;
            self.bp2.a2 = self.bp1.a2;
            let k = (PI * (f * SPLIT_K * rel.powf(SPLIT_EXP)).min(0.45 * self.sr) / self.sr).tan();
            self.lp_b = k / (1.0 + k);
            self.lp_a = (k - 1.0) / (k + 1.0);
        }

        pub fn process(&mut self, l: &mut [f32], r: &mut [f32], n: usize, s: &Settings) {
            self.design(s);
            let t = s.threshold_db.clamp(-80.0, 0.0);
            let thr = t + THR_OFFSET + THR_SLOPE * (t + 24.2);
            let aa = super::coef_ms(ATTACK_MS, self.sr);
            let ar = super::coef_ms(RELEASE_MS, self.sr);
            let out = super::db_to_gain(s.output_db);
            let mut max_gr = 0.0f64;
            let mut max_o = -200.0f64;
            for i in 0..n {
                let a0 = self.sc1.process(l[i], 0);
                let mut a = self.sc2.process(a0, 0) as f64;
                let b0 = self.sc1.process(r[i], 1);
                let mut b = self.sc2.process(b0, 1) as f64;
                if s.band_pass {
                    a = self.bp2.process(self.bp1.process(a as f32, 0), 0) as f64;
                    b = self.bp2.process(self.bp1.process(b as f32, 1), 1) as f64;
                }
                let p = 0.5 * (a * a + b * b);
                self.env += (if p > self.env { aa } else { ar }) * (p - self.env);
                let o = 10.0 * self.env.max(1e-24).log10() - thr;
                max_o = max_o.max(o);
                self.gr = MAX_REDUCTION_DB.min((1.0 - 1.0 / RATIO) * if o > 30.0 * KNEE { o } else { KNEE * (o / KNEE).exp().ln_1p() });
                let g = super::db_to_gain(-self.gr);
                max_gr = max_gr.max(self.gr);
                if s.listen {
                    l[i] = (a * out) as f32;
                    r[i] = (b * out) as f32;
                    continue;
                }
                let mut x = [l[i] as f64, r[i] as f64];
                for c in 0..2 {
                    if s.wideband {
                        x[c] *= g;
                    } else {
                        let lo = self.lp_b * (x[c] + self.lp_x[c]) - self.lp_a * self.lp_y[c];
                        self.lp_x[c] = x[c];
                        self.lp_y[c] = lo;
                        x[c] = lo + (x[c] - lo) * g;
                    }
                }
                l[i] = (x[0] * out) as f32;
                r[i] = (x[1] * out) as f32;
            }
            self.last = max_gr as f32;
            self.last_det = (max_o + t) as f32; // where the energy sits against the threshold dial
        }

        pub fn reduction_db(&self) -> f32 {
            self.last
        }
        pub fn detector_db(&self) -> f32 {
            self.last_det
        }
    }
}

/// ---- round 148: single-vocal de-esser (Hush De-esser, "Vocal voicing") ----
pub mod vocalds {
    use super::Biquad;

    pub const RING: usize = 4096;

    #[derive(Clone, Copy, Debug)]
    pub struct Settings {
        pub threshold_db: f64,
        pub range_db: f64,
        pub hp_hz: f64,
        pub lp_hz: f64,
        pub lookahead_ms: f64,
        pub lookahead: bool,
        pub wideband: bool,
        pub listen: bool,
        /// round 165x: the reference's Stereo Link and its 100 … 200 % half
        pub pro_link: bool,
        pub link_side: bool,
        pub link: f64,
        pub link_only: f64,
        /// round tp172b: false = the reference's Allround mode
        pub gate: bool,
        /// round 190iq: the Allround law's measured timing revision
        pub timing: i32,
        /// round 190js: Single Vocal's "stands out" revision
        pub vocal_revision: i32,
    }

    impl Default for Settings {
        fn default() -> Self {
            Self {
                threshold_db: -20.0,
                range_db: 6.0,
                hp_hz: 7000.0,
                lp_hz: 14000.0,
                lookahead_ms: 12.0,
                lookahead: true,
                wideband: true,
                listen: false,
                pro_link: false,
                link_side: false,
                link: 1.0,
                link_only: 0.0,
                gate: true,
                timing: 0,
                vocal_revision: 0,
            }
        }
    }

    // round 148's timing, kept by the reference's Allround mode
    const DET_ATTACK_MS: f64 = 0.01;
    const DET_RELEASE_MS: f64 = 1.71;
    const GAIN_ATTACK_MS: f64 = 2.95;
    const GAIN_RELEASE_MS: f64 = 1.765;
    const EXTRA_AHEAD_MS: f64 = 0.08;
    const S_DET_RELEASE_MS: f64 = 1.71;
    const S_GAIN_ATTACK_MS: f64 = 2.95;
    const S_GAIN_RELEASE_MS: f64 = 1.765;
    const RATIO_MS: f64 = 0.2683;
    const OPEN_RATIO_DB: f64 = -7.054;
    const CLOSE_RATIO_DB: f64 = -2.263;
    const OPEN_DB: f64 = 3.9;
    const CLOSE_DB: f64 = -4.1;
    const LAW_OFFSET_DB: f64 = 4.1;
    const SPAN_DB: f64 = 0.0;
    const SPAN_SCALE: f64 = 1.0;
    const ALLROUND_OFFSET_DB: f64 = 5.3;
    const ALLROUND_BW: f64 = 0.72;

    fn pole(ms: f64, sr: f64) -> f64 {
        if ms <= 0.0 { 0.0 } else { (-1.0 / (ms * 0.001 * sr)).exp() }
    }

    #[derive(Clone, Copy)]
    struct Timing190iq {
        det_attack_ms: f64,
        det_release_ms: f64,
        gain_attack_ms: f64,
        gain_release_ms: f64,
        ahead_scale: f64,
        ahead_offset_ms: f64,
    }
    const TIMING_ALL190IQ: Timing190iq =
        Timing190iq { det_attack_ms: 0.0084, det_release_ms: 1.4611, gain_attack_ms: 2.9413, gain_release_ms: 5.8197, ahead_scale: 1.0945, ahead_offset_ms: -4.8461 };

    #[derive(Clone, Copy)]
    struct Vocal190js {
        ratio_ms: f64,
        open_ratio_db: f64,
        close_ratio_db: f64,
        gate_delay_ms: f64,
        gain_attack_ms: f64,
        gain_release_ms: f64,
        law_offset_db: f64,
        span_scale: f64,
        det_release_ms: f64,
        split_ratio: f64,
        body_low_hz: f64,
    }
    const VOCAL190JS: Vocal190js = Vocal190js {
        ratio_ms: 4.85,
        open_ratio_db: 8.19,
        close_ratio_db: 7.57,
        gate_delay_ms: 1.57,
        gain_attack_ms: 6.21,
        gain_release_ms: 20.4,
        law_offset_db: 9.0,
        span_scale: 1.11,
        det_release_ms: 0.50,
        split_ratio: 0.567,
        body_low_hz: 200.0,
    };

    pub struct DeEsser {
        sr: f64,
        designed_hp: f64,
        designed_lp: f64,
        latency: i32,
        hp1: Biquad,
        hp2: Biquad,
        lp1: Biquad,
        lp2: Biquad,
        low1: Biquad,
        low2: Biquad,
        split1: Biquad,
        split2: Biquad,
        eh: f64,
        qh: f64,
        ql: f64,
        sm: f64,
        open: bool,
        bhp1: Biquad,
        bhp2: Biquad,
        blp1: Biquad,
        blp2: Biquad,
        blow1: Biquad,
        blow2: Biquad,
        beh: f64,
        bqh: f64,
        bql: f64,
        bsm: f64,
        shi1: Biquad,
        shi2: Biquad,
        slo1: Biquad,
        slo2: Biquad,
        bshi1: Biquad,
        bshi2: Biquad,
        bslo1: Biquad,
        bslo2: Biquad,
        sbody: Biquad,
        bsbody: Biquad,
        designed_split: f64,
        bopen: bool,
        blevel: [f32; RING],
        bratio: [f32; RING],
        dl: [f32; RING],
        dr: [f32; RING],
        level: [f32; RING],
        ratio: [f32; RING],
        pos: i64,
        last: f32,
        last_det: f32,
    }

    impl Default for DeEsser {
        fn default() -> Self {
            Self::new()
        }
    }

    impl DeEsser {
        pub fn new() -> Self {
            Self {
                sr: 48000.0,
                designed_hp: -1.0,
                designed_lp: -1.0,
                latency: 720,
                hp1: Biquad::default(),
                hp2: Biquad::default(),
                lp1: Biquad::default(),
                lp2: Biquad::default(),
                low1: Biquad::default(),
                low2: Biquad::default(),
                split1: Biquad::default(),
                split2: Biquad::default(),
                eh: 0.0,
                qh: 0.0,
                ql: 0.0,
                sm: 0.0,
                open: false,
                bhp1: Biquad::default(),
                bhp2: Biquad::default(),
                blp1: Biquad::default(),
                blp2: Biquad::default(),
                blow1: Biquad::default(),
                blow2: Biquad::default(),
                beh: 0.0,
                bqh: 0.0,
                bql: 0.0,
                bsm: 0.0,
                shi1: Biquad::default(),
                shi2: Biquad::default(),
                slo1: Biquad::default(),
                slo2: Biquad::default(),
                bshi1: Biquad::default(),
                bshi2: Biquad::default(),
                bslo1: Biquad::default(),
                bslo2: Biquad::default(),
                sbody: Biquad::default(),
                bsbody: Biquad::default(),
                designed_split: -1.0,
                bopen: false,
                blevel: [-300.0; RING],
                bratio: [-300.0; RING],
                dl: [0.0; RING],
                dr: [0.0; RING],
                level: [-300.0; RING],
                ratio: [-300.0; RING],
                pos: 0,
                last: 0.0,
                last_det: -120.0,
            }
        }

        pub fn prepare(&mut self, sample_rate: f64) {
            self.sr = if sample_rate > 0.0 { sample_rate } else { 48000.0 };
            self.latency = ((0.015 * self.sr).round() as i32).clamp(1, (RING / 2) as i32);
            self.designed_hp = -1.0;
            self.designed_lp = -1.0;
            self.designed_split = -1.0;
            self.reset();
        }

        pub fn reset(&mut self) {
            for b in [
                &mut self.hp1, &mut self.hp2, &mut self.lp1, &mut self.lp2, &mut self.low1, &mut self.low2, &mut self.split1,
                &mut self.split2, &mut self.bhp1, &mut self.bhp2, &mut self.blp1, &mut self.blp2, &mut self.blow1, &mut self.blow2,
                &mut self.shi1, &mut self.shi2, &mut self.slo1, &mut self.slo2, &mut self.bshi1, &mut self.bshi2, &mut self.bslo1,
                &mut self.bslo2,
            ] {
                b.reset();
            }
            self.eh = 0.0;
            self.qh = 0.0;
            self.ql = 0.0;
            self.sm = 0.0;
            self.beh = 0.0;
            self.bqh = 0.0;
            self.bql = 0.0;
            self.bsm = 0.0;
            self.open = false;
            self.bopen = false;
            self.blevel.fill(-300.0);
            self.bratio.fill(-300.0);
            self.dl.fill(0.0);
            self.dr.fill(0.0);
            self.level.fill(-300.0);
            self.ratio.fill(-300.0);
            self.pos = 0;
            self.last = 0.0;
        }

        pub fn latency_samples(&self) -> i32 {
            self.latency
        }
        pub fn reduction_db(&self) -> f32 {
            self.last
        }
        pub fn detector_db(&self) -> f32 {
            self.last_det
        }

        fn design(&mut self, s: &Settings) {
            let h = s.hp_hz.clamp(1000.0, self.sr * 0.45);
            let lo = s.lp_hz.clamp(h, self.sr * 0.45);
            if h == self.designed_hp && lo == self.designed_lp {
                return;
            }
            self.designed_hp = h;
            self.designed_lp = lo;
            // 4th-order Butterworth sections (Q 0.5412 / 1.3066)
            self.hp1.filter(self.sr, 1, h, 0.54119610);
            self.hp2.filter(self.sr, 1, h, 1.30656296);
            self.lp1.filter(self.sr, 0, lo, 0.54119610);
            self.lp2.filter(self.sr, 0, lo, 1.30656296);
            self.low1.filter(self.sr, 0, h, 0.54119610);
            self.low2.filter(self.sr, 0, h, 1.30656296);
            self.split1.filter(self.sr, 0, h, 0.70710678);
            self.split2 = self.split1;
            self.bhp1 = self.hp1;
            self.bhp2 = self.hp2;
            self.blp1 = self.lp1;
            self.blp2 = self.lp2;
            self.blow1 = self.low1;
            self.blow2 = self.low2;
            for b in [
                &mut self.bhp1, &mut self.bhp2, &mut self.blp1, &mut self.blp2, &mut self.blow1, &mut self.blow2,
            ] {
                b.reset();
            }
        }

        pub fn process(&mut self, l: &mut [f32], r: &mut [f32], n: usize, s: &Settings) {
            self.design(s);
            if s.vocal_revision >= 1 && s.gate {
                // round 190js: the stand-out test's split (4th-order Butterworth both ways)
                let f = (self.designed_hp * VOCAL190JS.split_ratio).clamp(200.0, self.sr * 0.45);
                if f != self.designed_split {
                    self.designed_split = f;
                    self.shi1.filter(self.sr, 1, f, 0.54119610);
                    self.shi2.filter(self.sr, 1, f, 1.30656296);
                    self.slo1.filter(self.sr, 0, f, 0.54119610);
                    self.slo2.filter(self.sr, 0, f, 1.30656296);
                    self.sbody.filter(self.sr, 1, VOCAL190JS.body_low_hz.clamp(10.0, f), 0.70710678);
                    self.bshi1 = self.shi1;
                    self.bshi2 = self.shi2;
                    self.bslo1 = self.slo1;
                    self.bslo2 = self.slo2;
                    self.bsbody = self.sbody;
                    for b in [
                        &mut self.shi1, &mut self.shi2, &mut self.slo1, &mut self.slo2, &mut self.bshi1, &mut self.bshi2,
                        &mut self.bslo1, &mut self.bslo2, &mut self.sbody, &mut self.bsbody,
                    ] {
                        b.reset();
                    }
                }
            }
            let t1 = s.timing >= 1 && !s.gate;
            let v1 = s.vocal_revision >= 1 && s.gate;
            let t = TIMING_ALL190IQ;
            let v = VOCAL190JS;
            let ca = pole(if t1 { t.det_attack_ms } else { DET_ATTACK_MS }, self.sr);
            let cr = pole(if t1 { t.det_release_ms } else if v1 { v.det_release_ms } else if s.gate { S_DET_RELEASE_MS } else { DET_RELEASE_MS }, self.sr);
            let ga = pole(if t1 { t.gain_attack_ms } else if v1 { v.gain_attack_ms } else if s.gate { S_GAIN_ATTACK_MS } else { GAIN_ATTACK_MS }, self.sr);
            let gr = pole(if t1 { t.gain_release_ms } else if v1 { v.gain_release_ms } else if s.gate { S_GAIN_RELEASE_MS } else { GAIN_RELEASE_MS }, self.sr);
            let cq = pole(if v1 { v.ratio_ms } else { RATIO_MS }, self.sr);
            let open_ratio = if v1 { v.open_ratio_db } else { OPEN_RATIO_DB };
            let close_ratio = if v1 { v.close_ratio_db } else { CLOSE_RATIO_DB };
            let thr = s.threshold_db.clamp(-60.0, 0.0);
            let range = s.range_db.clamp(0.0, 24.0);
            let span = if s.gate { (SPAN_DB + if v1 { v.span_scale } else { SPAN_SCALE } * (0.1 - thr)).max(1.0) } else { 0.1 - thr };
            let la_adj = if s.gate {
                if v1 { v.law_offset_db } else { LAW_OFFSET_DB }
            } else {
                ALLROUND_OFFSET_DB + ALLROUND_BW * 10.0 * (7000.0 / (self.designed_lp - self.designed_hp).max(100.0)).log10()
            };
            let ahead_ms = if t1 {
                t.ahead_scale * (if s.lookahead { s.lookahead_ms.clamp(0.0, 15.0) } else { 0.0 }) + t.ahead_offset_ms
            } else {
                if s.lookahead { s.lookahead_ms.clamp(0.0, 15.0) + EXTRA_AHEAD_MS } else { 0.0 }
            };
            let ahead = ((ahead_ms * 0.001 * self.sr).round() as i32).clamp(0, self.latency);
            // round 190js: Single Vocal's revision decides on the stand-out test after the sample played now
            let gate_shift: i64 = if v1 {
                (ahead as i64 - (v.gate_delay_ms * 0.001 * self.sr).round() as i64).clamp(-(RING as i64 - self.latency as i64 - 64), self.latency as i64)
            } else {
                0
            };
            const M: i64 = RING as i64 - 1;
            let mut max_gr = 0.0f32;
            let mut max_det = -300.0f32;
            // round 165x: the reference's link (two lanes when the channels hear different signals)
            let lk = s.link.clamp(0.0, 1.0);
            let lm = if lk >= 1.0 { s.link_only.clamp(0.0, 1.0) } else { 0.0 };
            let pro = s.pro_link && (lk < 1.0 || lm > 0.0);
            let per_channel = pro && lm <= 0.0;
            let side_lane = pro && lm > 0.0 && s.link_side;
            let two = per_channel || side_lane;
            for i in 0..n {
                let a = l[i];
                let b = r[i];
                let mut x = 0.5 * (a as f64 + b as f64); // the mid signal
                let mut xb = x;
                if per_channel {
                    x = (1.0 - 0.5 * lk) * a as f64 + 0.5 * lk * b as f64;
                    xb = 0.5 * lk * a as f64 + (1.0 - 0.5 * lk) * b as f64;
                } else if side_lane {
                    let sd = 0.5 * (a as f64 - b as f64);
                    xb = (1.0 - lm) * x + lm * sd;
                    x = (1.0 - lm) * x - lm * sd;
                }
                let h0 = self.hp1.process(x as f32, 0);
                let h1 = self.hp2.process(h0, 0);
                let h2 = self.lp1.process(h1, 0);
                let h = self.lp2.process(h2, 0) as f64;
                let lw0 = self.low1.process(x as f32, 0);
                let lw = self.low2.process(lw0, 0) as f64;
                let ph = h * h;
                let pl = lw * lw;
                self.eh = if ph > self.eh { ca * self.eh + (1.0 - ca) * ph } else { cr * self.eh + (1.0 - cr) * ph };
                if v1 {
                    // round 190js: above the split against below it
                    let s1 = self.shi1.process(x as f32, 0);
                    let a1 = self.shi2.process(s1, 0) as f64;
                    let s2 = self.slo1.process(x as f32, 0);
                    let mut b1 = self.slo2.process(s2, 0) as f64;
                    if VOCAL190JS.body_low_hz > 0.0 {
                        b1 = self.sbody.process(b1 as f32, 0) as f64;
                    }
                    self.qh = cq * self.qh + (1.0 - cq) * a1 * a1;
                    self.ql = cq * self.ql + (1.0 - cq) * b1 * b1;
                } else {
                    self.qh = cq * self.qh + (1.0 - cq) * ph;
                    self.ql = cq * self.ql + (1.0 - cq) * pl;
                }
                let w = (self.pos & M) as usize;
                self.level[w] = (10.0 * (2.0 * self.eh + 1e-30).log10()) as f32;
                self.ratio[w] = (10.0 * ((self.qh + 1e-30) / (self.ql + 1e-30)).log10()) as f32;
                if two {
                    let bh0 = self.bhp1.process(xb as f32, 0);
                    let bh1 = self.bhp2.process(bh0, 0);
                    let bh2 = self.blp1.process(bh1, 0);
                    let hb = self.blp2.process(bh2, 0) as f64;
                    let bl0 = self.blow1.process(xb as f32, 0);
                    let lb = self.blow2.process(bl0, 0) as f64;
                    let pbh = hb * hb;
                    let pbl = lb * lb;
                    self.beh = if pbh > self.beh { ca * self.beh + (1.0 - ca) * pbh } else { cr * self.beh + (1.0 - cr) * pbh };
                    if v1 {
                        let s1 = self.bshi1.process(xb as f32, 0);
                        let a1 = self.bshi2.process(s1, 0) as f64;
                        let s2 = self.bslo1.process(xb as f32, 0);
                        let mut b1 = self.bslo2.process(s2, 0) as f64;
                        if VOCAL190JS.body_low_hz > 0.0 {
                            b1 = self.bsbody.process(b1 as f32, 0) as f64;
                        }
                        self.bqh = cq * self.bqh + (1.0 - cq) * a1 * a1;
                        self.bql = cq * self.bql + (1.0 - cq) * b1 * b1;
                    } else {
                        self.bqh = cq * self.bqh + (1.0 - cq) * pbh;
                        self.bql = cq * self.bql + (1.0 - cq) * pbl;
                    }
                    self.blevel[w] = (10.0 * (2.0 * self.beh + 1e-30).log10()) as f32;
                    self.bratio[w] = (10.0 * ((self.bqh + 1e-30) / (self.bql + 1e-30)).log10()) as f32;
                }
                self.dl[w] = a;
                self.dr[w] = b;
                // the sample played now entered `latency` samples ago; its gain looks `ahead` samples past it
                let now = self.pos - self.latency as i64;
                let mut gain_db = 0.0f64;
                if now >= 0 {
                    let la = self.level[((now + ahead as i64) & M) as usize] as f64;
                    let rr = self.ratio[((now + gate_shift) & M) as usize] as f64;
                    if !s.gate {
                        self.open = true;
                    } else if !self.open && la >= thr + OPEN_DB && rr >= open_ratio {
                        self.open = true;
                    } else if self.open && (la < thr + CLOSE_DB || rr < close_ratio) {
                        self.open = false;
                    }
                    let t = if self.open { (range * (la + la_adj - thr) / span).clamp(0.0, range) } else { 0.0 };
                    self.sm = if t > self.sm { ga * self.sm + (1.0 - ga) * t } else { gr * self.sm + (1.0 - gr) * t };
                    gain_db = -self.sm;
                    max_det = max_det.max(la as f32);
                    if two {
                        let lb = self.blevel[((now + ahead as i64) & M) as usize] as f64;
                        let rb = self.bratio[((now + gate_shift) & M) as usize] as f64;
                        if !s.gate {
                            self.bopen = true;
                        } else if !self.bopen && lb >= thr + OPEN_DB && rb >= open_ratio {
                            self.bopen = true;
                        } else if self.bopen && (lb < thr + CLOSE_DB || rb < close_ratio) {
                            self.bopen = false;
                        }
                        let tb = if self.bopen { (range * (lb + la_adj - thr) / span).clamp(0.0, range) } else { 0.0 };
                        self.bsm = if tb > self.bsm { ga * self.bsm + (1.0 - ga) * tb } else { gr * self.bsm + (1.0 - gr) * tb };
                        max_det = max_det.max(lb as f32);
                    }
                }
                let rd = (now.max(0) & M) as usize;
                let da = if now >= 0 { self.dl[rd] } else { 0.0 };
                let db = if now >= 0 { self.dr[rd] } else { 0.0 };
                let g = 10.0f64.powf(gain_db / 20.0) as f32;
                if pro && !s.listen {
                    // round 165x: the change of the band per the reference's link
                    let g0 = g as f64;
                    let g1 = if two { 10.0f64.powf(-self.bsm / 20.0) } else { g0 };
                    let mut ba = da as f64;
                    let mut bb = db as f64;
                    let pa = da as f64;
                    let pb = db as f64;
                    if !s.wideband {
                        let la2 = self.split1.process(da, 0) as f64;
                        let lb2 = self.split2.process(db, 1) as f64;
                        ba = da as f64 - la2;
                        bb = db as f64 - lb2;
                    }
                    let (oa, ob);
                    if per_channel {
                        oa = (g0 - 1.0) * ba;
                        ob = (g1 - 1.0) * bb;
                    } else if !s.link_side {
                        let mid = 0.5 * (ba + bb);
                        oa = (g0 - 1.0) * ((1.0 - lm) * ba + lm * mid);
                        ob = (g0 - 1.0) * ((1.0 - lm) * bb + lm * mid);
                    } else {
                        let sd = 0.5 * (ba - bb);
                        oa = (g0 - 1.0) * ((1.0 - lm) * ba + lm * sd);
                        ob = (g1 - 1.0) * ((1.0 - lm) * bb - lm * sd);
                    }
                    l[i] = (pa + oa) as f32;
                    r[i] = (pb + ob) as f32;
                    max_gr = max_gr.max(self.sm.max(self.bsm) as f32);
                    self.pos += 1;
                    continue;
                }
                if s.listen {
                    let a0 = self.hp1.process(da, 1);
                    let a1 = self.hp2.process(a0, 1);
                    let a2 = self.lp1.process(a1, 1);
                    l[i] = self.lp2.process(a2, 1);
                    r[i] = l[i];
                } else if s.wideband {
                    l[i] = da * g;
                    r[i] = db * g;
                } else {
                    // split [model]: only the part above the high-pass is turned down
                    let la2 = self.split1.process(da, 0);
                    let lb2 = self.split2.process(db, 1);
                    l[i] = la2 + (da - la2) * g;
                    r[i] = lb2 + (db - lb2) * g;
                }
                max_gr = max_gr.max(self.sm as f32);
                self.pos += 1;
            }
            self.last = max_gr;
            self.last_det = max_det;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::opto::*;

    #[test]
    fn opto_laws() {
        // AUTO MAKEUP is 0 at the reference dial and rises both ways
        assert!(auto_makeup_db(46.0).abs() < 1e-12);
        assert!(auto_makeup_db(80.0) > 10.0);
        assert!(auto_makeup_db(20.0) < 0.0);
        // gain dial <-> level round trips on the table's points
        for g in [0.0, 20.0, 48.96, 62.6, 100.0] {
            let db = makeup_db(g);
            assert!((gain_for_makeup_db(db) - g).abs() < 1e-6, "{g}");
        }
        // the sensitivity is the 3 dB-reduction level relative to her state, plus the Hi Freq shift
        assert!((sensitivity_db(62.6, 50.0)).abs() < 1e-9);
        assert!(sensitivity_db(80.0, 50.0) < sensitivity_db(46.0, 50.0));
        assert!(sensitivity_db(62.6, 0.0) > sensitivity_db(62.6, 100.0));
    }

    #[test]
    fn leveler_reduces_and_recovers() {
        let mut e = Leveler::new();
        e.prepare(48000.0);
        let s = Settings { gain: 50.0, peak_reduction: 62.6, hi_freq: 50.0, measured_release: true, ..Settings::default() };
        let n = 48000;
        let mut l: Vec<f32> = (0..n).map(|i| 0.5 * (2.0 * std::f64::consts::PI * 1000.0 * i as f64 / 48000.0).sin() as f32).collect();
        let mut r = l.clone();
        for at in (0..n).step_by(512) {
            let m = 512.min(n - at);
            e.process(&mut l[at..at + m], &mut r[at..at + m], m, &s);
        }
        assert!(e.reduction_db() > 0.0, "no reduction");
        let hot = e.reduction_db();
        // silence: the cell releases (its measured law is slow, many seconds)
        let mut l2 = vec![0.0f32; 48000];
        let mut r2 = vec![0.0f32; 48000];
        for at in (0..48000).step_by(512) {
            let m = 512.min(48000 - at);
            e.process(&mut l2[at..at + m], &mut r2[at..at + m], m, &s);
        }
        assert!(e.reduction_db() < hot, "{} vs {hot}", e.reduction_db());
    }
}
