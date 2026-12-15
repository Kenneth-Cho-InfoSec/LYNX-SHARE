//! Port of `src/core/VoiceTools.{h,cpp}`: LYNX's voice tools (Quell Denoiser, Gemini Doubler).
//!
//! Quell is a one-knob broadband noise suppressor: a phase-coherent 6-band Linkwitz-Riley split,
//! a downward expander per band whose threshold, depth and slope follow the Amount knob, fast
//! opening and a slower close, linked stereo; Listen plays what is taken away. Gemini is a
//! two-voice (round 135w: four-voice) doubler: each voice is a pitch-shifting delay with gain,
//! pan, delay, feedback, detune, a triangle LFO on the pitch, an octave-down switch and its
//! source; the direct signal can be rotated and aligned; low / high shelves on the voices and a
//! low cut in the feedback paths.
//!
//! The C++ selects the engines through `EffectKind`, which lives in `lynx-core`; this crate is
//! the voice DSP, so it defines [`VoiceKind`] with the same two variants. Parameters are 0..1
//! (`EffectParams`), as in the model. The x87-only stages of the original use `f64` here (stable
//! Rust has no 80-bit float); everything is plain `f64` arithmetic otherwise.

use lynx_core::song::mixer::EffectKind;
use lynx_dsp::biquad::Biquad;
use lynx_dsp::effects::{Effect, EffectInfo, EffectParamInfo, EffectParams};
use lynx_dsp::lr_crossover::LrSplit;

const PI: f64 = 3.141592653589793;
const TWO_PI: f64 = 2.0 * PI;

fn clamp01(v: f32) -> f64 {
    v.clamp(0.0, 1.0) as f64
}
fn db_to_gain(db: f64) -> f64 {
    10f64.powf(db / 20.0)
}
fn on(v: f32) -> bool {
    v >= 0.5
}
fn coef(ms: f64, sr: f64) -> f64 {
    if ms <= 0.0 {
        0.0
    } else {
        (-1000.0 / (ms * sr)).exp()
    }
}
fn fmt2(f: &str, v: f64) -> String {
    match f {
        "%.1f%%" => format!("{:.1}%", v),
        "%+.1f dB" => format!("{:+0.1} dB", v),
        "%.1f dB" => format!("{:.1} dB", v),
        "%+.1f°" => format!("{:+0.1}°", v),
        "%.1f ms" => format!("{:.1} ms", v),
        "%.0f%%" => format!("{:.0}%", v),
        "%+.0f c" => format!("{:+0.0} c", v),
        "%.1f" => format!("{:.1}", v),
        "%.2f" => format!("{:.2}", v),
        _ => format!("{}", v),
    }
}
fn hz_text(f: f64) -> String {
    if f >= 1000.0 {
        format!("{:.2} kHz", f / 1000.0)
    } else {
        format!("{:.0} Hz", f)
    }
}

// =====================================================================================================
// Quell Denoiser
// =====================================================================================================
pub mod quell {
    use super::*;

    pub const BANDS: usize = 6;
    pub const SPLIT: [f64; BANDS - 1] = [105.0, 311.0, 921.0, 2727.0, 8075.0];
    pub const ZERO_FADE: f64 = 0.2;
    pub const SUB_WINDOWS: usize = 8;

    pub enum Param {
        Amount = 0,
        Listen = 1,
        Output = 2,
        Matched = 3,
        Law = 4,
        ZeroLaw = 5,
        Ns1Law = 6,
    }

    pub fn output_db(v: f32) -> f64 {
        -12.0 + 24.0 * clamp01(v)
    }

    /// The expander's settings per band at an Amount (0..1).
    #[derive(Clone, Copy)]
    pub struct Tuning {
        pub thr0: [f64; BANDS],
        pub thr1: [f64; BANDS],
        pub range0: [f64; BANDS],
        pub range1: [f64; BANDS],
        pub slope: f64,
        pub knee: f64,
        pub floor_cut0: [f64; BANDS],
        pub floor_cut1: [f64; BANDS],
        pub det_attack_ms: f64,
        pub det_release_ms: f64,
        pub open_ms: f64,
        pub close_ms: f64,
    }

    impl Default for Tuning {
        fn default() -> Self {
            Self {
                thr0: [0.0; BANDS],
                thr1: [0.0; BANDS],
                range0: [0.0; BANDS],
                range1: [0.0; BANDS],
                slope: 1.0,
                knee: 6.0,
                floor_cut0: [0.0; BANDS],
                floor_cut1: [0.0; BANDS],
                det_attack_ms: 0.0,
                det_release_ms: 0.0,
                open_ms: 0.0,
                close_ms: 0.0,
            }
        }
    }

    pub fn default_tuning() -> Tuning {
        let mut u = Tuning::default();
        u.thr0 = [-34.00, -52.00, -43.50, -47.50, -51.00, -65.00];
        u.thr1 = [-21.00, -42.50, -39.00, -40.00, -42.00, -48.50];
        u.range0 = [8.00, 27.00, 29.00, 26.00, 29.00, 13.50];
        u.range1 = [25.00, 26.00, 27.50, 26.00, 26.00, 17.50];
        u.floor_cut0 = [0.00, 0.00, 0.00, 0.50, 0.50, 2.30];
        u.floor_cut1 = [1.50, -0.75, 0.25, 0.00, 0.50, 3.20];
        u.slope = 1.40;
        u.knee = 19.00;
        u.det_attack_ms = 2.00;
        u.det_release_ms = 5.00;
        u.open_ms = 2.00;
        u.close_ms = 45.00;
        u
    }

    /// steady-state reduction (dB, ≥ 0) of band b for a band power `level_db` at `amount`
    pub fn reduction_db(t: &Tuning, b: i32, level_db: f64, amount: f64) -> f64 {
        let b = b.clamp(0, BANDS as i32 - 1) as usize;
        let amount = amount.clamp(0.0, 1.0);
        let thr = t.thr0[b] + (t.thr1[b] - t.thr0[b]) * amount;
        let range = t.range0[b] + (t.range1[b] - t.range0[b]) * amount;
        let cut = t.floor_cut0[b] + (t.floor_cut1[b] - t.floor_cut0[b]) * amount;
        let under = thr - level_db;
        let half = 0.5 * t.knee;
        let r;
        if under <= -half {
            r = 0.0;
        } else if under >= half || t.knee <= 0.0 {
            r = t.slope * under;
        } else {
            r = t.slope * (under + half) * (under + half) / (2.0 * t.knee);
        }
        r.min(range).max(0.0) + cut
    }

    /// The matched engine's noise-floor tracker.
    #[derive(Clone, Copy)]
    pub struct Track {
        pub smooth_ms: f64,
        pub window_s: f64,
        pub off0: f64,
        pub off1: f64,
        pub off_pow: f64,
        pub slope: f64,
        pub knee: f64,
        pub range0: f64,
        pub range1: f64,
        pub bias: f64,
        pub q: f64,
    }

    impl Default for Track {
        fn default() -> Self {
            Self {
                smooth_ms: 22.5,
                window_s: 1.1,
                off0: -30.0,
                off1: 16.0,
                off_pow: 2.0,
                slope: 0.8875,
                knee: 32.5,
                range0: 0.0,
                range1: 17.0,
                bias: 1.5,
                q: 8.5,
            }
        }
    }

    pub fn measured_track() -> Track {
        Track::default()
    }

    pub fn ns1_layout(amount: f64) -> Ns1Layout {
        const AT: [f64; 5] = [0.0, 0.2, 0.35, 0.5, 1.0];
        const LO: [f64; 5] = [60.0, 60.0, 65.0, 70.0, 110.0];
        const HI: [f64; 5] = [16000.0, 14000.0, 13500.0, 13000.0, 8000.0];
        const CUT: [f64; 5] = [0.0, -10.0, -25.0, -40.0, -70.0];
        const POS: [f64; 5] = [0.0, 0.02, 0.0325, 0.045, 0.8];
        const Q: [f64; 5] = [0.8992, 0.370, 0.392, 0.432, 0.6992];
        let a = amount.clamp(0.0, 1.0);
        let mut k = 0;
        while k < 3 && a > AT[k + 1] {
            k += 1;
        }
        let t = (a - AT[k]) / (AT[k + 1] - AT[k]);
        let lin = |v: &[f64; 5]| v[k] + (v[k + 1] - v[k]) * t;
        let lg = |v: &[f64; 5]| v[k] * (v[k + 1] / v[k]).powf(t);
        Ns1Layout { min_fc: lg(&LO), max_fc: lg(&HI), cut_db: lin(&CUT), position: lin(&POS), q2: lin(&Q) }
    }

    /// the NS1 law's layout at an Amount
    #[derive(Clone, Copy)]
    pub struct Ns1Layout {
        pub min_fc: f64,
        pub max_fc: f64,
        pub cut_db: f64,
        pub position: f64,
        pub q2: f64,
    }

    // ---- the matched engine (round 124) -----------------------------------------------------------
    mod fitted {
        use super::*;

        const MAX_BANDS: usize = 7;

        struct Fit {
            bands: i32,
            f0: f64,
            step: f64,
            q: f64,
            t0: f64,
            t1: f64,
            r0: f64,
            r1: f64,
            low_cut0: f64,
            low_cut1: f64,
            high_cut0: f64,
            high_cut1: f64,
            slope: f64,
            knee: f64,
            spread: f64,
            det_a: f64,
            det_r: f64,
            open: f64,
            close: f64,
            t_off: [f64; 9],
            ls_f: f64,
            ls_g0: f64,
            ls_g1: f64,
            hs_f: f64,
            hs_g0: f64,
            hs_g1: f64,
        }

        fn fit() -> Fit {
            Fit {
                bands: 7,
                f0: 173.0000,
                step: 1.0,
                q: 1.2300,
                t0: -39.9100,
                t1: -30.8000,
                r0: 182.1000,
                r1: -57.0900,
                low_cut0: -1.1780,
                low_cut1: 16.0600,
                high_cut0: 2.3640,
                high_cut1: 4.0990,
                slope: 0.4462,
                knee: 39.1100,
                spread: 10.2100,
                det_a: 0.6090,
                det_r: 2.9100,
                open: 3.0050,
                close: 26.7000,
                t_off: [-0.3251, -0.0701, 0.2107, 0.2187, 0.1810, -0.0680, -0.1600, 0.0210, -0.6890],
                ls_f: 68.550,
                ls_g0: -0.0337,
                ls_g1: 0.0399,
                hs_f: 9000.0,
                hs_g0: -3.0,
                hs_g1: -3.0,
            }
        }

        #[derive(Clone, Copy, Default)]
        pub struct Bq {
            b0: f64,
            b1: f64,
            b2: f64,
            a1: f64,
            a2: f64,
            z1: [f64; 2],
            z2: [f64; 2],
        }

        impl Bq {
            pub fn set(&mut self, b0: f64, b1: f64, b2: f64, a0: f64, a1: f64, a2: f64) {
                self.b0 = b0 / a0;
                self.b1 = b1 / a0;
                self.b2 = b2 / a0;
                self.a1 = a1 / a0;
                self.a2 = a2 / a0;
            }
            pub fn reset(&mut self) {
                self.z1 = [0.0; 2];
                self.z2 = [0.0; 2];
            }
            pub fn run(&mut self, x: f64, c: usize) -> f64 {
                let y = self.b0 * x + self.z1[c];
                self.z1[c] = self.b1 * x - self.a1 * y + self.z2[c];
                self.z2[c] = self.b2 * x - self.a2 * y;
                y
            }
            pub fn ap(&mut self, sr: f64, fc: f64, qq: f64) {
                let w = TWO_PI * fc / sr;
                let a = w.sin() / (2.0 * qq);
                let c = w.cos();
                self.set(1.0 - a, -2.0 * c, 1.0 + a, 1.0 + a, -2.0 * c, 1.0 - a);
            }
            pub fn ap1(&mut self, sr: f64, fc: f64) {
                let k = (0.5 * TWO_PI * fc / sr).tan();
                self.set(k - 1.0, k + 1.0, 0.0, k + 1.0, k - 1.0, 0.0);
            }
            pub fn lp(&mut self, sr: f64, fc: f64, qq: f64) {
                let w = TWO_PI * fc / sr;
                let a = w.sin() / (2.0 * qq);
                let c = w.cos();
                self.set((1.0 - c) / 2.0, 1.0 - c, (1.0 - c) / 2.0, 1.0 + a, -2.0 * c, 1.0 - a);
            }
            pub fn bp(&mut self, sr: f64, fc: f64, qq: f64) {
                let w = TWO_PI * fc / sr;
                let a = w.sin() / (2.0 * qq);
                let c = w.cos();
                self.set(a, 0.0, -a, 1.0 + a, -2.0 * c, 1.0 - a);
            }
            pub fn shelf(&mut self, sr: f64, fc: f64, g: f64, high: bool) {
                let a = 10f64.powf(g / 40.0);
                let w = TWO_PI * fc / sr;
                let cw = w.cos();
                let al = w.sin() / (2.0 * 0.7071);
                let sq = 2.0 * a.sqrt() * al;
                if high {
                    self.set(
                        a * ((a + 1.0) + (a - 1.0) * cw + sq),
                        -2.0 * a * ((a - 1.0) + (a + 1.0) * cw),
                        a * ((a + 1.0) + (a - 1.0) * cw - sq),
                        (a + 1.0) - (a - 1.0) * cw + sq,
                        2.0 * ((a - 1.0) - (a + 1.0) * cw),
                        (a + 1.0) - (a - 1.0) * cw - sq,
                    );
                } else {
                    self.set(
                        a * ((a + 1.0) - (a - 1.0) * cw + sq),
                        2.0 * a * ((a - 1.0) - (a + 1.0) * cw),
                        a * ((a + 1.0) - (a - 1.0) * cw - sq),
                        (a + 1.0) + (a - 1.0) * cw + sq,
                        -2.0 * ((a - 1.0) + (a + 1.0) * cw),
                        (a + 1.0) + (a - 1.0) * cw - sq,
                    );
                }
            }
        }

        pub struct Engine {
            sr: f64,
            designed_amount: f64,
            ap1: Bq,
            ap2: Bq,
            lp_a: Bq,
            lp_b: Bq,
            ap2_low: Bq,
            lp2_a: Bq,
            lp2_b: Bq,
            lsh: Bq,
            hsh: Bq,
            detector: [Bq; MAX_BANDS],
            peaking: [Bq; MAX_BANDS],
            env: [f64; MAX_BANDS + 2],
            gdb: [f64; MAX_BANDS + 2],
            threshold: [f64; MAX_BANDS + 2],
            range: [f64; MAX_BANDS + 2],
            static_cut: [f64; MAX_BANDS + 2],
            track_designed: bool,
            track_amount: f64,
            smooth_k: f64,
            block_a: f64,
            block_r: f64,
            track_off: f64,
            track_range: f64,
            track_gain: f64,
            knee_ratio: f64,
            sub_length: i32,
            sub_pos: i32,
            sub_head: usize,
            block_pos: i32,
            smooth_pow: [f64; MAX_BANDS + 2],
            cur_min: [f64; MAX_BANDS + 2],
            ring_min: [f64; MAX_BANDS + 2],
            track_env: [f64; MAX_BANDS + 2],
            block_pow: [f64; MAX_BANDS + 2],
            track_red: [f64; MAX_BANDS + 2],
            track_band: [Bq; MAX_BANDS],
            narrow: bool,
            sub_min: [[f64; SUB_WINDOWS]; MAX_BANDS + 2],
        }

        const TRACK_BLOCK: i32 = 16;

        impl Engine {
            pub fn new() -> Self {
                Self {
                    sr: 48000.0,
                    designed_amount: -1.0,
                    ap1: Bq::default(),
                    ap2: Bq::default(),
                    lp_a: Bq::default(),
                    lp_b: Bq::default(),
                    ap2_low: Bq::default(),
                    lp2_a: Bq::default(),
                    lp2_b: Bq::default(),
                    lsh: Bq::default(),
                    hsh: Bq::default(),
                    detector: [Bq::default(); MAX_BANDS],
                    peaking: [Bq::default(); MAX_BANDS],
                    env: [0.0; MAX_BANDS + 2],
                    gdb: [0.0; MAX_BANDS + 2],
                    threshold: [0.0; MAX_BANDS + 2],
                    range: [0.0; MAX_BANDS + 2],
                    static_cut: [0.0; MAX_BANDS + 2],
                    track_designed: false,
                    track_amount: -1.0,
                    smooth_k: 0.0,
                    block_a: 0.0,
                    block_r: 0.0,
                    track_off: 0.0,
                    track_range: 0.0,
                    track_gain: 1.0,
                    knee_ratio: 1.0,
                    sub_length: 1,
                    sub_pos: 0,
                    sub_head: 0,
                    block_pos: 0,
                    smooth_pow: [0.0; MAX_BANDS + 2],
                    cur_min: [0.0; MAX_BANDS + 2],
                    ring_min: [0.0; MAX_BANDS + 2],
                    track_env: [0.0; MAX_BANDS + 2],
                    block_pow: [0.0; MAX_BANDS + 2],
                    track_red: [0.0; MAX_BANDS + 2],
                    track_band: [Bq::default(); MAX_BANDS],
                    narrow: false,
                    sub_min: [[0.0; SUB_WINDOWS]; MAX_BANDS + 2],
                }
            }

            fn centre(&self, b: i32, f: &Fit) -> f64 {
                f.f0 * 2f64.powf(b as f64 * f.step)
            }

            pub fn prepare(&mut self, rate: f64) {
                self.sr = rate;
                let f = fit();
                self.ap1.ap(self.sr, 60.0658, 0.9998);
                self.ap2.ap(self.sr, 16000.0, 0.8992);
                self.lp_a.lp(self.sr, 60.0658, 0.9998);
                self.lp_b = self.lp_a;
                self.ap2_low.ap(self.sr, 16000.0, 0.8992);
                self.lp2_a.lp(self.sr, 16000.0, 0.8992);
                self.lp2_b = self.lp2_a;
                for b in 0..f.bands {
                    let c = self.centre(b, &f);
                    self.detector[b as usize].bp(self.sr, c, f.q);
                }
                self.designed_amount = -1.0;
                self.track_designed = false;
                self.reset();
            }

            pub fn reset(&mut self) {
                for f in [
                    &mut self.ap1,
                    &mut self.ap2,
                    &mut self.lp_a,
                    &mut self.lp_b,
                    &mut self.ap2_low,
                    &mut self.lp2_a,
                    &mut self.lp2_b,
                    &mut self.lsh,
                    &mut self.hsh,
                ] {
                    f.reset();
                }
                for f in &mut self.detector {
                    f.reset();
                }
                for f in &mut self.peaking {
                    f.reset();
                }
                self.env = [0.0; MAX_BANDS + 2];
                self.gdb = [0.0; MAX_BANDS + 2];
                self.smooth_pow = [0.0; MAX_BANDS + 2];
                self.track_env = [0.0; MAX_BANDS + 2];
                for f in &mut self.track_band {
                    f.reset();
                }
                self.cur_min = [1e30; MAX_BANDS + 2];
                self.ring_min = [1e30; MAX_BANDS + 2];
                for ring in &mut self.sub_min {
                    *ring = [1e30; SUB_WINDOWS];
                }
                self.sub_pos = 0;
                self.sub_head = 0;
                self.block_pos = 0;
                self.block_pow = [0.0; MAX_BANDS + 2];
                self.track_red = [0.0; MAX_BANDS + 2];
            }

            #[allow(clippy::too_many_arguments)]
            pub fn process(
                &mut self,
                l: &mut [f32],
                r: &mut [f32],
                n: usize,
                amt: f64,
                listen_only: bool,
                out: f32,
                tr: Option<&Track>,
                zero: bool,
            ) -> f64 {
                let f = fit();
                let wet = if zero && amt < ZERO_FADE { amt.max(0.0) / ZERO_FADE } else { 1.0 };
                if let Some(t) = tr {
                    if !self.track_designed || amt != self.track_amount {
                        self.design_track(t, amt, &f);
                    }
                }
                let nb = f.bands as usize + 2;
                if amt != self.designed_amount {
                    self.designed_amount = amt;
                    for b in 0..nb {
                        self.threshold[b] = f.t0 + (f.t1 - f.t0) * amt + f.t_off[b];
                        self.range[b] = (f.r0 + (f.r1 - f.r0) * amt).clamp(15.0, 60.0);
                        self.static_cut[b] = if b == 0 {
                            f.low_cut0 + (f.low_cut1 - f.low_cut0) * amt
                        } else if b == nb - 1 {
                            f.high_cut0 + (f.high_cut1 - f.high_cut0) * amt
                        } else {
                            0.0
                        };
                    }
                    self.lsh.shelf(self.sr, f.ls_f, f.ls_g0 + (f.ls_g1 - f.ls_g0) * amt, false);
                    self.hsh.shelf(self.sr, f.hs_f, f.hs_g0 + (f.hs_g1 - f.hs_g0) * amt, true);
                }
                let ea = coef(f.det_a, self.sr);
                let er = coef(f.det_r, self.sr);
                let go = coef(f.open, self.sr);
                let gc = coef(f.close, self.sr);
                let mut sum_red = 0.0;
                for i in 0..n {
                    let xs = [l[i], r[i]];
                    let mut a = [0.0f64; 2];
                    let mut low = [0.0f64; 2];
                    let mut high = [0.0f64; 2];
                    let mut band_sig = [[0.0f64; 2]; MAX_BANDS];
                    for c in 0..2 {
                        let t = self.ap1.run(xs[c] as f64, c);
                        a[c] = self.ap2.run(t, c);
                        low[c] = self.ap2_low.run(self.lp_b.run(self.lp_a.run(xs[c] as f64, c), c), c);
                        high[c] = a[c] - self.lp2_b.run(self.lp2_a.run(t, c), c);
                        for b in 0..f.bands as usize {
                            band_sig[b][c] = self.detector[b].run(a[c], c);
                        }
                    }
                    let pw = |u0: f64, u1: f64| 0.5 * (u0 * u0 + u1 * u1);
                    let mut lev = [0.0f64; MAX_BANDS + 2];
                    for b in 0..nb {
                        let p = if b == 0 {
                            pw(low[0], low[1])
                        } else if b == nb - 1 {
                            pw(high[0], high[1])
                        } else {
                            pw(band_sig[b - 1][0], band_sig[b - 1][1])
                        };
                        let e = &mut self.env[b];
                        *e = if p > *e { p + (*e - p) * ea } else { p + (*e - p) * er };
                        lev[b] = 10.0 * (*e + 1e-30).log10() + 3.0103;
                        if tr.is_some() {
                            let mid = b >= 1 && b <= f.bands as usize;
                            if self.narrow && mid {
                                let u = self.track_band[b - 1].run(0.5 * (a[0] + a[1]), 0);
                                self.block_pow[b] += u * u;
                            } else {
                                self.block_pow[b] += p;
                            }
                        }
                    }
                    if tr.is_some() {
                        self.block_pos += 1;
                        if self.block_pos >= TRACK_BLOCK {
                            let t = tr.unwrap();
                            self.track_step(t, nb, &lev, &f);
                        }
                    }
                    for b in 0..nb {
                        let mut level = lev[b];
                        if b >= 1 && b <= f.bands as usize {
                            for j in 1..=f.bands as usize {
                                if j != b {
                                    level = level.max(lev[j] - f.spread * (j as f64 - b as f64).abs());
                                }
                            }
                        }
                        let d = self.threshold[b] - level;
                        let red;
                        if d <= -f.knee / 2.0 {
                            red = 0.0;
                        } else if d >= f.knee / 2.0 {
                            red = f.slope * d;
                        } else {
                            let u = d + f.knee / 2.0;
                            red = f.slope * u * u / (2.0 * f.knee);
                        }
                        let mut reduce = red.min(self.range[b]);
                        if tr.is_some() {
                            reduce = reduce.max(self.track_red[b]);
                        }
                        let target = -(reduce + self.static_cut[b]);
                        let g = &mut self.gdb[b];
                        *g = if target > *g { target + (*g - target) * go } else { target + (*g - target) * gc };
                    }
                    for b in 0..f.bands as usize {
                        let w = TWO_PI * self.centre(b as i32, &f) / self.sr;
                        let al = w.sin() / (2.0 * f.q);
                        let cw = w.cos();
                        let aa = 10f64.powf(self.gdb[b + 1] / 40.0);
                        self.peaking[b].set(1.0 + al * aa, -2.0 * cw, 1.0 - al * aa, 1.0 + al / aa, -2.0 * cw, 1.0 - al / aa);
                    }
                    let gl = 10f64.powf(self.gdb[0] / 20.0);
                    let gh = 10f64.powf(self.gdb[nb - 1] / 20.0);
                    for c in 0..2 {
                        let mut o = a[c] - (1.0 - gl) * low[c] - (1.0 - gh) * high[c];
                        for b in 0..f.bands as usize {
                            o = self.peaking[b].run(o, c);
                        }
                        o = self.hsh.run(self.lsh.run(o, c), c);
                        if wet < 1.0 {
                            o = a[c] + (o - a[c]) * wet;
                        }
                        let y = if listen_only { a[c] - o } else { o };
                        if c == 0 {
                            l[i] = (y * out as f64) as f32;
                        } else {
                            r[i] = (y * out as f64) as f32;
                        }
                    }
                    let mut red = 0.0;
                    for b in 0..nb {
                        red -= self.gdb[b];
                    }
                    sum_red += red / nb as f64;
                }
                if n > 0 {
                    sum_red / n as f64
                } else {
                    0.0
                }
            }

            fn design_track(&mut self, t: &Track, amt: f64, f: &Fit) {
                self.track_designed = true;
                self.track_amount = amt;
                let block_rate = self.sr / TRACK_BLOCK as f64;
                self.smooth_k = coef(t.smooth_ms, block_rate);
                self.block_a = coef(f.det_a, block_rate);
                self.block_r = coef(f.det_r, block_rate);
                self.sub_length = ((t.window_s * self.sr / SUB_WINDOWS as f64).round() as i32).max(1);
                self.track_off = t.off0 + (t.off1 - t.off0) * amt.clamp(0.0, 1.0).powf(t.off_pow);
                self.track_range = (t.range0 + (t.range1 - t.range0) * amt).max(0.0);
                self.track_gain = 10f64.powf(0.1 * (t.bias + self.track_off));
                self.knee_ratio = 10f64.powf(0.1 * 0.5 * t.knee);
                self.narrow = t.q > 0.0;
                if self.narrow {
                    for b in 0..f.bands {
                        let c = self.centre(b, f);
                        self.track_band[b as usize].bp(self.sr, c, t.q);
                    }
                }
            }

            fn track_step(&mut self, t: &Track, nb: usize, lev: &[f64; MAX_BANDS + 2], f: &Fit) {
                self.block_pos = 0;
                for b in 0..nb {
                    let p = self.block_pow[b] * (1.0 / TRACK_BLOCK as f64);
                    self.block_pow[b] = 0.0;
                    let sm = &mut self.smooth_pow[b];
                    *sm = p + (*sm - p) * self.smooth_k;
                    let cm = &mut self.cur_min[b];
                    *cm = cm.min(*sm);
                    let en = &mut self.track_env[b];
                    *en = if p > *en { p + (*en - p) * self.block_a } else { p + (*en - p) * self.block_r };
                    let lowest = (*cm).min(self.ring_min[b]);
                    let thr = (2.0 * lowest + 2e-30).max(1e-12) * self.track_gain;
                    let mid = b >= 1 && b <= f.bands as usize;
                    let here = if self.narrow || !mid { 2.0 * *en + 2e-30 } else { 10f64.powf(0.1 * lev[b]) };
                    let dt = if here >= thr * self.knee_ratio { -t.knee } else { 10.0 * (thr / here).log10() };
                    let rt;
                    if dt <= -t.knee / 2.0 {
                        rt = 0.0;
                    } else if dt >= t.knee / 2.0 || t.knee <= 0.0 {
                        rt = t.slope * dt;
                    } else {
                        let u = dt + t.knee / 2.0;
                        rt = t.slope * u * u / (2.0 * t.knee);
                    }
                    self.track_red[b] = rt.min(self.track_range).max(0.0);
                }
                self.sub_pos += TRACK_BLOCK;
                if self.sub_pos >= self.sub_length {
                    self.sub_pos = 0;
                    for b in 0..nb {
                        let ring = &mut self.sub_min[b];
                        ring[self.sub_head] = self.cur_min[b];
                        self.cur_min[b] = 1e30;
                        let mut lo = 1e30f64;
                        for m in ring.iter() {
                            lo = lo.min(*m);
                        }
                        self.ring_min[b] = lo;
                    }
                    self.sub_head = (self.sub_head + 1) % SUB_WINDOWS;
                }
            }
        }
    }

    // ---- the NS1 law -----------------------------------------------------------------------------
    mod ns1 {
        use super::*;

        const NB: usize = 6;
        const SECTIONS: usize = 3;

        struct Fit {
            q1: f64,
            depth_db: f64,
            band_q: f64,
            det_q: f64,
            det_scale: f64,
            floor_up: f64,
            floor_down: f64,
            gate_db: f64,
            lev_up: f64,
            lev_down: f64,
            above_db: f64,
            cap_db: f64,
            kt_db: f64,
            open_ms: f64,
            close_ms: f64,
            vad_db: f64,
            vad_boost_db: f64,
            vad_hold_ms: f64,
            vad_lo: f64,
            vad_hi: f64,
            floor_init_db: f64,
            abs_att: f64,
            abs_rel: f64,
        }

        const LOW: Fit = Fit {
            q1: 1.0,
            depth_db: 8.5,
            band_q: 0.7,
            det_q: 2.7,
            det_scale: 0.5,
            floor_up: 0.75,
            floor_down: 13.0,
            gate_db: -80.0,
            lev_up: 118600.0,
            lev_down: 32.0,
            above_db: 9.0,
            cap_db: 21.0,
            kt_db: -10.0,
            open_ms: 3.4,
            close_ms: 38.0,
            vad_db: 23.0,
            vad_boost_db: 3.0,
            vad_hold_ms: 60.0,
            vad_lo: 100.0,
            vad_hi: 998.0,
            floor_init_db: -70.0,
            abs_att: 0.0,
            abs_rel: 0.0,
        };
        const HIGH: Fit = Fit {
            q1: 1.0,
            depth_db: 9.9,
            band_q: 0.5,
            det_q: 1.2,
            det_scale: 0.5,
            floor_up: 1.5,
            floor_down: 47.0,
            gate_db: -80.0,
            lev_up: 118600.0,
            lev_down: 38.0,
            above_db: 9.0,
            cap_db: 25.0,
            kt_db: 1.0,
            open_ms: 2.4,
            close_ms: 30.0,
            vad_db: 36.0,
            vad_boost_db: 3.0,
            vad_hold_ms: 60.0,
            vad_lo: 100.0,
            vad_hi: 998.0,
            floor_init_db: -60.0,
            abs_att: 0.1,
            abs_rel: 0.5,
        };

        fn mix(a: f64, b: f64, t: f64) -> f64 {
            a + (b - a) * t
        }

        fn fit_at(amt: f64) -> Fit {
            let t = ((amt - 0.5) / 0.5).clamp(0.0, 1.0);
            if t <= 0.0 {
                return LOW;
            }
            let (a, b) = (&LOW, &HIGH);
            Fit {
                q1: mix(a.q1, b.q1, t),
                depth_db: mix(a.depth_db, b.depth_db, t),
                band_q: mix(a.band_q, b.band_q, t),
                det_q: mix(a.det_q, b.det_q, t),
                det_scale: mix(a.det_scale, b.det_scale, t),
                floor_up: mix(a.floor_up, b.floor_up, t),
                floor_down: mix(a.floor_down, b.floor_down, t),
                gate_db: mix(a.gate_db, b.gate_db, t),
                lev_up: mix(a.lev_up, b.lev_up, t),
                lev_down: mix(a.lev_down, b.lev_down, t),
                above_db: mix(a.above_db, b.above_db, t),
                cap_db: mix(a.cap_db, b.cap_db, t),
                kt_db: mix(a.kt_db, b.kt_db, t),
                open_ms: mix(a.open_ms, b.open_ms, t),
                close_ms: mix(a.close_ms, b.close_ms, t),
                vad_db: mix(a.vad_db, b.vad_db, t),
                vad_boost_db: mix(a.vad_boost_db, b.vad_boost_db, t),
                vad_hold_ms: mix(a.vad_hold_ms, b.vad_hold_ms, t),
                vad_lo: mix(a.vad_lo, b.vad_lo, t),
                vad_hi: mix(a.vad_hi, b.vad_hi, t),
                floor_init_db: mix(a.floor_init_db, b.floor_init_db, t),
                abs_att: mix(a.abs_att, b.abs_att, t),
                abs_rel: mix(a.abs_rel, b.abs_rel, t),
            }
        }

        type Bq = super::fitted::Bq;

        pub struct Engine {
            sr: f64,
            designed_amount: f64,
            up: f64,
            down: f64,
            lu: f64,
            ld: f64,
            go: f64,
            gc: f64,
            g_low: f64,
            g_high: f64,
            position: f64,
            gmin: f64,
            gate: f64,
            above_k: f64,
            cap_k: f64,
            kt: f64,
            vad_k: f64,
            boost: f64,
            flag: f64,
            det_scale: f64,
            env_a: f64,
            env_r: f64,
            use_env: bool,
            hold_n: i32,
            noise_count: i32,
            s1a1: Bq,
            s1a2: Bq,
            s2a1: Bq,
            s2a2: Bq,
            rm: [[Bq; SECTIONS]; NB],
            det: [Bq; NB],
            det2: [Bq; NB],
            floorv: [f64; NB],
            lev: [f64; NB],
            gain: [f64; NB],
            env: [f64; NB],
            vad_band: [bool; NB],
        }

        impl Engine {
            pub fn new() -> Self {
                Self {
                    sr: 48000.0,
                    designed_amount: -1.0,
                    up: 1.0,
                    down: 1.0,
                    lu: 1.0,
                    ld: 1.0,
                    go: 0.0,
                    gc: 0.0,
                    g_low: 1.0,
                    g_high: 1.0,
                    position: 0.0,
                    gmin: 1.0,
                    gate: 0.0,
                    above_k: 1.0,
                    cap_k: 1.0,
                    kt: 1.0,
                    vad_k: 1.0,
                    boost: 1.0,
                    flag: 1.0,
                    det_scale: 0.5,
                    env_a: 0.0,
                    env_r: 0.0,
                    use_env: false,
                    hold_n: 1,
                    noise_count: 0,
                    s1a1: Bq::default(),
                    s1a2: Bq::default(),
                    s2a1: Bq::default(),
                    s2a2: Bq::default(),
                    rm: [[Bq::default(); SECTIONS]; NB],
                    det: [Bq::default(); NB],
                    det2: [Bq::default(); NB],
                    floorv: [0.0; NB],
                    lev: [0.0; NB],
                    gain: [1.0; NB],
                    env: [0.0; NB],
                    vad_band: [false; NB],
                }
            }

            pub fn prepare(&mut self, rate: f64) {
                self.sr = rate;
                self.designed_amount = -1.0;
                self.reset();
            }

            pub fn reset(&mut self) {
                let amt = if self.designed_amount < 0.0 { 0.0 } else { self.designed_amount };
                for f in [&mut self.s1a1, &mut self.s1a2, &mut self.s2a1, &mut self.s2a2] {
                    f.reset();
                }
                for row in &mut self.rm {
                    for f in row {
                        f.reset();
                    }
                }
                for f in &mut self.det {
                    f.reset();
                }
                for f in &mut self.det2 {
                    f.reset();
                }
                let init = 10f64.powf(fit_at(amt).floor_init_db / 20.0);
                self.floorv = [init; NB];
                self.lev = [init; NB];
                self.gain = [1.0; NB];
                self.env = [0.0; NB];
                self.noise_count = 0;
                self.flag = 1.0;
            }

            /// in place; returns the mean reduction (dB) of the block for the meter
            pub fn process(&mut self, l: &mut [f32], r: &mut [f32], n: usize, amt: f64, listen_only: bool, out: f32) -> f64 {
                let fit = fit_at(amt);
                if amt != self.designed_amount {
                    self.design(amt, &fit);
                }
                let mut sum_red = 0.0;
                for i in 0..n {
                    let xs = [l[i] as f64, r[i] as f64];
                    let mut w = [0.0f64; 2];
                    for c in 0..2 {
                        let a1 = self.s1a1.run(xs[c], c);
                        let a2 = self.s1a2.run(xs[c], c);
                        let u = 0.5 * (a2 - a1) + self.g_low * 0.5 * (a2 + a1);
                        let b1 = self.s2a1.run(u, c);
                        let b2 = self.s2a2.run(u, c);
                        w[c] = 0.5 * (b2 + b1) + self.g_high * 0.5 * (b2 - b1);
                    }
                    let mid = 0.5 * (w[0] + w[1]) * self.det_scale;
                    let mut e = [0.0f64; NB];
                    for b in 0..NB {
                        let ad = self.det2[b].run(self.det[b].run(mid, 0), 0).abs();
                        if self.use_env {
                            let v = &mut self.env[b];
                            *v = if ad > *v { ad + (*v - ad) * self.env_a } else { ad + (*v - ad) * self.env_r };
                            e[b] = *v + 1e-9;
                        } else {
                            e[b] = ad + 1e-9;
                        }
                    }
                    let mut voice = false;
                    for b in 0..NB {
                        if self.vad_band[b] && e[b] > self.floorv[b] * self.vad_k {
                            voice = true;
                        }
                    }
                    if voice {
                        self.noise_count = 0;
                        self.flag = 1.0;
                    } else {
                        self.noise_count += 1;
                        if self.noise_count >= self.hold_n {
                            self.noise_count = self.hold_n;
                            self.flag = self.boost;
                        }
                    }
                    let mut red = 0.0;
                    for b in 0..NB {
                        let level = self.lev[b];
                        if e[b] >= self.gate {
                            self.floorv[b] *= if e[b] > self.floorv[b] { self.up } else { self.down };
                            self.lev[b] *= if e[b] > level { self.lu } else { self.ld };
                        }
                        let thr = self.floorv[b] + self.position * (self.lev[b] - self.floorv[b]);
                        let t = (self.above_k * self.floorv[b]).max((self.kt * thr).min(self.cap_k * self.floorv[b])) * self.flag;
                        let t2 = t * t;
                        let q2 = e[b] * e[b];
                        let t4 = t2 * t2;
                        let wt = t4 / (q2 * q2 + t4);
                        let target = 1.0 - (1.0 - self.gmin) * wt * wt;
                        let g = &mut self.gain[b];
                        *g = if target > *g { target + (*g - target) * self.go } else { target + (*g - target) * self.gc };
                        red += *g;
                    }
                    for c in 0..2 {
                        let mut y = w[c];
                        for b in 0..NB {
                            for k in 0..SECTIONS {
                                let a = self.rm[b][k].run(y, c);
                                y = 0.5 * (y + a) + self.gain[b] * 0.5 * (y - a);
                            }
                        }
                        let v = if listen_only { w[c] - y } else { y };
                        if c == 0 {
                            l[i] = (v * out as f64) as f32;
                        } else {
                            r[i] = (v * out as f64) as f32;
                        }
                    }
                    sum_red += red;
                }
                let mean_gain = if n > 0 { sum_red / (n * NB) as f64 } else { 1.0 };
                -20.0 * SECTIONS as f64 * mean_gain.max(1e-6).log10()
            }

            fn design(&mut self, amt: f64, fit: &Fit) {
                let first = self.designed_amount < 0.0;
                self.designed_amount = amt;
                let lay = ns1_layout(amt);
                self.s1a1.ap1(self.sr, lay.min_fc);
                self.s1a2.ap(self.sr, lay.min_fc, fit.q1);
                self.s2a1.ap1(self.sr, lay.max_fc.min(0.49 * self.sr));
                self.s2a2.ap(self.sr, lay.max_fc.min(0.49 * self.sr), lay.q2);
                self.g_low = db_to_gain(lay.cut_db);
                self.g_high = self.g_low;
                self.position = lay.position;
                let depth = fit.depth_db * (amt.max(0.0) / ZERO_FADE).min(1.0);
                self.gmin = 10f64.powf(-depth / (20.0 * SECTIONS as f64));
                for b in 0..NB {
                    let fc = (lay.min_fc * (lay.max_fc / lay.min_fc).powf(b as f64 / (NB as f64 - 1.0))).min(0.45 * self.sr);
                    for f in &mut self.rm[b] {
                        f.ap(self.sr, fc, fit.band_q);
                    }
                    self.det[b].bp(self.sr, fc, fit.det_q);
                    self.det2[b].bp(self.sr, fc, fit.det_q);
                    self.vad_band[b] = fc >= fit.vad_lo && fc <= fit.vad_hi;
                }
                let ln10_20 = 10f64.ln() / 20.0;
                self.up = (ln10_20 * fit.floor_up / self.sr).exp();
                self.down = (-ln10_20 * fit.floor_down / self.sr).exp();
                self.lu = (ln10_20 * fit.lev_up / self.sr).exp();
                self.ld = (-ln10_20 * fit.lev_down / self.sr).exp();
                self.go = coef(fit.open_ms, self.sr);
                self.gc = coef(fit.close_ms, self.sr);
                self.hold_n = ((fit.vad_hold_ms * 0.001 * self.sr).round() as i32).max(1);
                self.det_scale = fit.det_scale;
                self.use_env = fit.abs_rel > 0.0;
                self.env_a = coef(fit.abs_att, self.sr);
                self.env_r = coef(fit.abs_rel, self.sr);
                self.gate = 10f64.powf(fit.gate_db / 20.0);
                self.above_k = 10f64.powf(fit.above_db / 20.0);
                self.cap_k = 10f64.powf(fit.cap_db / 20.0);
                self.kt = 10f64.powf(fit.kt_db / 20.0);
                self.vad_k = 10f64.powf(fit.vad_db / 20.0);
                self.boost = 10f64.powf(fit.vad_boost_db / 20.0);
                if first {
                    let init = 10f64.powf(fit.floor_init_db / 20.0);
                    self.floorv = [init; NB];
                    self.lev = [init; NB];
                }
            }
        }
    }

    /// The Quell Denoiser effect.
    pub struct Quell {
        tuning: Tuning,
        track: Track,
        sr: f64,
        det_a: f64,
        det_r: f64,
        open_c: f64,
        close_c: f64,
        splitters: [LrSplit; BANDS - 1],
        comp: [[LrSplit; BANDS - 1]; BANDS - 1],
        power: [f64; BANDS],
        gain_db: [f64; BANDS],
        meter: [f32; BANDS + 1],
        matched_engine: fitted::Engine,
        matched_on: bool,
        ns1_engine: ns1::Engine,
        ns1_on: bool,
    }

    impl Quell {
        pub fn new(tuning: Tuning) -> Self {
            Self::with_track(tuning, measured_track())
        }
        pub fn with_track(tuning: Tuning, track: Track) -> Self {
            Self {
                tuning,
                track,
                sr: 48000.0,
                det_a: 0.0,
                det_r: 0.0,
                open_c: 0.0,
                close_c: 0.0,
                splitters: std::array::from_fn(|_| LrSplit::new()),
                comp: std::array::from_fn(|_| std::array::from_fn(|_| LrSplit::new())),
                power: [0.0; BANDS],
                gain_db: [0.0; BANDS],
                meter: [0.0; BANDS + 1],
                matched_engine: fitted::Engine::new(),
                matched_on: false,
                ns1_engine: ns1::Engine::new(),
                ns1_on: false,
            }
        }
    }

    impl Effect for Quell {
        fn prepare(&mut self, sample_rate: f64) {
            self.sr = if sample_rate > 0.0 { sample_rate } else { 48000.0 };
            for k in 0..BANDS - 1 {
                self.splitters[k].design(self.sr, SPLIT[k], 24);
                for j in 0..BANDS - 1 {
                    self.comp[k][j].design(self.sr, SPLIT[k], 24);
                }
            }
            self.det_a = coef(self.tuning.det_attack_ms, self.sr);
            self.det_r = coef(self.tuning.det_release_ms, self.sr);
            self.open_c = coef(self.tuning.open_ms, self.sr);
            self.close_c = coef(self.tuning.close_ms, self.sr);
            self.reset();
        }

        fn reset(&mut self) {
            for s in &mut self.splitters {
                s.reset();
            }
            for row in &mut self.comp {
                for a in row {
                    a.reset();
                }
            }
            self.power = [0.0; BANDS];
            self.gain_db = [0.0; BANDS];
            self.ns1_on = false;
        }

        fn process(&mut self, l: &mut [f32], r: &mut [f32], n: usize, p: &EffectParams, _bpm: f64) {
            let amt = clamp01(p[Param::Amount as usize]);
            let listen_only = on(p[Param::Listen as usize]);
            let out = db_to_gain(output_db(p[Param::Output as usize])) as f32;
            if on(p[Param::Matched as usize]) {
                if on(p[Param::Ns1Law as usize]) {
                    if !self.ns1_on {
                        self.ns1_engine.prepare(self.sr);
                        self.ns1_on = true;
                    }
                    let red = self.ns1_engine.process(l, r, n, amt, listen_only, out);
                    self.meter[0] = (red / 30.0).clamp(0.0, 1.0) as f32;
                    return;
                }
                self.ns1_on = false;
                if !self.matched_on {
                    self.matched_engine.prepare(self.sr);
                    self.matched_on = true;
                }
                let tr = if on(p[Param::Law as usize]) { Some(&self.track) } else { None };
                let red = self.matched_engine.process(l, r, n, amt, listen_only, out, tr, on(p[Param::ZeroLaw as usize]));
                self.meter[0] = (red / 30.0).clamp(0.0, 1.0) as f32;
                return;
            }
            self.matched_on = false;
            let mut sum_red = [0.0f64; BANDS];
            for i in 0..n {
                let mut band = [[0.0f32; BANDS]; 2];
                for c in 0..2 {
                    let mut rest = if c == 0 { l[i] } else { r[i] };
                    for k in 0..BANDS - 1 {
                        let mut lo = 0.0f32;
                        let mut hi = 0.0f32;
                        self.splitters[k].run(rest, c, &mut lo, &mut hi);
                        for j in k + 1..BANDS - 1 {
                            lo = self.comp[j][k].allpass(lo, c);
                        }
                        band[c][k] = lo;
                        rest = hi;
                    }
                    band[c][BANDS - 1] = rest;
                }
                let mut yl = 0.0f32;
                let mut yr = 0.0f32;
                let mut dl = 0.0f32;
                let mut dr = 0.0f32;
                for b in 0..BANDS {
                    let e = 0.5 * (band[0][b] as f64 * band[0][b] as f64 + band[1][b] as f64 * band[1][b] as f64);
                    let pw = &mut self.power[b];
                    *pw = e + (*pw - e) * if e > *pw { self.det_a } else { self.det_r };
                    let level_db = 10.0 * (2.0 * *pw + 1e-30).log10();
                    let target = -reduction_db(&self.tuning, b as i32, level_db, amt);
                    let g = &mut self.gain_db[b];
                    *g = target + (*g - target) * if target > *g { self.open_c } else { self.close_c };
                    sum_red[b] += -*g;
                    let lin = db_to_gain(*g) as f32;
                    yl += lin * band[0][b];
                    yr += lin * band[1][b];
                    dl += (1.0 - lin) * band[0][b];
                    dr += (1.0 - lin) * band[1][b];
                }
                l[i] = out * (if listen_only { dl } else { yl });
                r[i] = out * (if listen_only { dr } else { yr });
            }
            let mut mean = 0.0;
            for b in 0..BANDS {
                let red = if n > 0 { sum_red[b] / n as f64 } else { 0.0 };
                self.meter[b + 1] = (red / 30.0).clamp(0.0, 1.0) as f32;
                mean += red / BANDS as f64;
            }
            self.meter[0] = (mean / 30.0).clamp(0.0, 1.0) as f32;
        }

        fn control_output(&self, k: usize) -> f32 {
            if k <= BANDS {
                self.meter[k]
            } else {
                0.0
            }
        }

        fn as_any(&self) -> &dyn std::any::Any {
            self
        }
        fn as_any_mut(&mut self) -> &mut dyn std::any::Any {
            self
        }
    }

    pub fn make(t: &Tuning) -> Box<dyn Effect> {
        Box::new(Quell::new(*t))
    }
    pub fn make_tracked(t: &Track) -> Box<dyn Effect> {
        Box::new(Quell::with_track(default_tuning(), *t))
    }
}

// =====================================================================================================
// Gemini Doubler
// =====================================================================================================
pub mod gemini {
    use super::*;

    pub const VOICES: usize = 4;
    pub const VOICE_PARAMS: usize = 10;

    #[derive(Clone, Copy, PartialEq, Eq)]
    pub enum Param {
        Output = 0,
        DirectOn = 1,
        DirectGain = 2,
        DirectPan = 3,
        Align = 4,
        LowOn = 5,
        LowGain = 6,
        LowFreq = 7,
        HighOn = 8,
        HighGain = 9,
        HighFreq = 10,
        FeedbackCut = 11,
        Range = 12,
        Voice1 = 13,
        ModReset = 53, // 13 + 4 voices × 10 parameters
        EqLaw = 54,
        HeadLaw = 55,
        SpliceLaw = 56,
    }

    #[derive(Clone, Copy, PartialEq, Eq)]
    pub enum VoiceParam {
        VOn = 0,
        VGain = 1,
        VPan = 2,
        VDelay = 3,
        VFeedback = 4,
        VDetune = 5,
        VDepth = 6,
        VRate = 7,
        VOctave = 8,
        VSource = 9,
    }

    pub fn voice_param(voice: usize, p: VoiceParam) -> usize {
        Param::Voice1 as usize + voice * VOICE_PARAMS + p as usize
    }

    pub fn output_db(v: f32) -> f64 {
        -24.0 + 24.0 * clamp01(v)
    }
    pub fn gain_db(v: f32) -> f64 {
        -48.0 + 48.0 * clamp01(v)
    }
    pub fn pan_degrees(v: f32) -> f64 {
        -45.0 + 90.0 * clamp01(v)
    }
    pub fn delay_ms(v: f32) -> f64 {
        100.0 * clamp01(v)
    }
    pub fn feedback(v: f32) -> f64 {
        clamp01(v)
    }
    pub fn detune_cents(v: f32) -> f64 {
        -100.0 + 200.0 * clamp01(v)
    }
    pub fn depth_cents(v: f32) -> f64 {
        -200.0 + 400.0 * clamp01(v)
    }
    pub fn rate_value(v: f32) -> f64 {
        0.1 * 4000f64.powf(clamp01(v))
    }
    pub fn shelf_db(v: f32, measured: bool) -> f64 {
        if measured {
            -88.0 + 100.0 * clamp01(v)
        } else {
            -30.0 + 42.0 * clamp01(v)
        }
    }
    pub fn shelf_value(db: f64, measured: bool) -> f32 {
        (if measured { (db + 88.0) / 100.0 } else { (db + 30.0) / 42.0 }).clamp(0.0, 1.0) as f32
    }
    pub fn measured_eq(p: &EffectParams) -> bool {
        on(p[Param::EqLaw as usize])
    }

    const SHELF_CORNER: f64 = 1.557;
    const LOW_SHELF_CORNER: f64 = 1.5605;

    pub fn shelf_response_db(f: f64, f0: f64, db: f64, high: bool, measured: bool) -> f64 {
        let warp = |hz: f64| (PI * hz.min(0.49 * 48000.0) / 48000.0).tan();
        let g = db_to_gain(db);
        let w = warp(f);
        if measured {
            let a = g.sqrt();
            let wp = warp(if high { f0 * SHELF_CORNER } else { f0 / LOW_SHELF_CORNER });
            let wz = if high { wp / a } else { wp * a };
            let x = (1.0 + (w / wz) * (w / wz)) / (1.0 + (w / wp) * (w / wp));
            return 2.0 * (10.0 * x.log10() + if high { 0.0 } else { 20.0 * a.log10() });
        }
        let r = g.max(1.0 / g);
        let (lo, up) = if high { (f0, f0 * r) } else { (f0 / r, f0) };
        let (fz, fp, k) = if high {
            if g >= 1.0 {
                (lo, up, 1.0)
            } else {
                (up, lo, 1.0)
            }
        } else if g >= 1.0 {
            (up, lo, r)
        } else {
            (lo, up, 1.0 / r)
        };
        let wz = warp(fz);
        let wp = warp(fp);
        20.0 * k.log10() + 10.0 * ((1.0 + (w / wz) * (w / wz)) / (1.0 + (w / wp) * (w / wp))).log10()
    }

    pub fn freq_hz(v: f32) -> f64 {
        16.0 * (21357.0f64 / 16.0).powf(clamp01(v))
    }
    pub fn freq_value(hz: f64) -> f32 {
        ((hz.max(1.0) / 16.0).ln() / (21357.0f64 / 16.0).ln()).clamp(0.0, 1.0) as f32
    }
    pub fn source_of(v: f32) -> usize {
        ((clamp01(v) * 3.0).floor() as i32).clamp(0, 2) as usize
    }
    pub fn window_ms(range_v: f32) -> f64 {
        if on(range_v) {
            53.333
        } else {
            13.333
        }
    }

    /// mono delay line with linear / Hermite reads
    struct Line {
        buf: Vec<f32>,
        pos: i32,
    }

    impl Line {
        fn new() -> Self {
            Self { buf: Vec::new(), pos: 0 }
        }
        fn allocate(&mut self, n: i32) {
            self.buf = vec![0.0; n.max(4) as usize];
            self.pos = 0;
        }
        fn clear(&mut self) {
            self.buf.fill(0.0);
            self.pos = 0;
        }
        fn push(&mut self, x: f32) {
            self.buf[self.pos as usize] = x;
            self.pos += 1;
            if self.pos == self.buf.len() as i32 {
                self.pos = 0;
            }
        }
        fn linear(&self, d: f64) -> f32 {
            let size = self.buf.len() as i32;
            let d = d.clamp(1.0, size as f64 - 4.0);
            let di = d as i32;
            let f = (d - di as f64) as f32;
            let mut i0 = self.pos - di;
            if i0 < 0 {
                i0 += size;
            }
            let mut i1 = i0 - 1;
            if i1 < 0 {
                i1 += size;
            }
            self.buf[i0 as usize] + f * (self.buf[i1 as usize] - self.buf[i0 as usize])
        }
        fn at(&self, d: f64) -> f32 {
            let size = self.buf.len() as i32;
            let d = d.clamp(1.0, size as f64 - 4.0);
            let di = d as i32;
            let f = (d - di as f64) as f32;
            let mut i0 = self.pos - di;
            if i0 < 0 {
                i0 += size;
            }
            let at = |i: i32| self.buf[i.rem_euclid(size) as usize];
            let xm1 = at(i0 + 1);
            let x0 = at(i0);
            let x1 = at(i0 - 1);
            let x2 = at(i0 - 2);
            let c1 = 0.5 * (x1 - xm1);
            let c2 = xm1 - 2.5 * x0 + 2.0 * x1 - 0.5 * x2;
            let c3 = 0.5 * (x2 - xm1) + 1.5 * (x0 - x1);
            ((c3 * f + c2) * f + c1) * f + x0
        }
    }

    struct Voice {
        line: Line,
        offset: f64,
        second: f64,
        head: f64,
        phase: f64,
        lfo: f64,
        last: f32,
        fb_hp: Biquad,
    }

    const SPLICE_LAGS: usize = 20;
    const SPLICE_HIST: usize = 4096;

    struct Splice {
        pos: f64,
        other: f64,
        fade: f64,
        energy: f64,
        corr: [f32; SPLICE_LAGS],
        hist: Vec<f32>,
        at: usize,
    }

    pub struct Gemini {
        sr: f64,
        voice: [Voice; VOICES],
        direct: [Line; 2],
        low_shelf: Biquad,
        high_shelf: Biquad,
        designed: bool,
        last_key: [f32; 6],
        meter_in: f32,
        meter_out: f32,
        last_reset: bool,
        spl: [Splice; VOICES],
        lag_list: [i32; SPLICE_LAGS],
        splice_ready: bool,
        splice_used: bool,
        splice_w: f64,
        splice_c: f64,
        splice_fade_inc: f64,
        splice_c4: f32,
    }

    impl Default for Gemini {
        fn default() -> Self {
            Self::new()
        }
    }

    impl Gemini {
        pub fn new() -> Self {
            Self {
                sr: 48000.0,
                voice: std::array::from_fn(|_| Voice {
                    line: Line::new(),
                    offset: 495.0,
                    second: -1.0,
                    head: 0.0,
                    phase: 0.0,
                    lfo: 0.0,
                    last: 0.0,
                    fb_hp: Biquad::new(),
                }),
                direct: [Line::new(), Line::new()],
                low_shelf: Biquad::new(),
                high_shelf: Biquad::new(),
                designed: false,
                last_key: [0.0; 6],
                meter_in: 0.0,
                meter_out: 0.0,
                last_reset: false,
                spl: std::array::from_fn(|_| Splice {
                    pos: 0.0,
                    other: 0.0,
                    fade: 1.0,
                    energy: 0.0,
                    corr: [0.0; SPLICE_LAGS],
                    hist: Vec::new(),
                    at: 0,
                }),
                lag_list: [0; SPLICE_LAGS],
                splice_ready: false,
                splice_used: false,
                splice_w: 256.0,
                splice_c: 0.0,
                splice_fade_inc: 1.0,
                splice_c4: 0.0,
            }
        }

        fn design(&mut self, p: &EffectParams) {
            let key = [
                p[Param::LowGain as usize],
                p[Param::LowFreq as usize],
                p[Param::HighGain as usize],
                p[Param::HighFreq as usize],
                p[Param::FeedbackCut as usize],
                p[Param::EqLaw as usize],
            ];
            if self.designed && key == self.last_key {
                return;
            }
            self.last_key = key;
            self.designed = true;
            if measured_eq(p) {
                self.measured_shelf(true, freq_hz(p[Param::LowFreq as usize]), shelf_db(p[Param::LowGain as usize], true), false);
                self.measured_shelf(true, freq_hz(p[Param::HighFreq as usize]), shelf_db(p[Param::HighGain as usize], true), true);
            } else {
                self.first_order_shelf(true, freq_hz(p[Param::LowFreq as usize]), shelf_db(p[Param::LowGain as usize], false), false);
                self.first_order_shelf(true, freq_hz(p[Param::HighFreq as usize]), shelf_db(p[Param::HighGain as usize], false), true);
            }
            let k = (PI * freq_hz(p[Param::FeedbackCut as usize]).min(0.45 * self.sr) / self.sr).tan();
            for v in &mut self.voice {
                v.fb_hp.b0 = 1.0 / (1.0 + k);
                v.fb_hp.b1 = -v.fb_hp.b0;
                v.fb_hp.b2 = 0.0;
                v.fb_hp.a1 = (k - 1.0) / (k + 1.0);
                v.fb_hp.a2 = 0.0;
            }
        }

        fn measured_shelf(&mut self, low: bool, f0: f64, db: f64, high: bool) {
            let b = if low { &mut self.low_shelf } else { &mut self.high_shelf };
            let a = db_to_gain(db).sqrt();
            let fp = if high { f0 * SHELF_CORNER } else { f0 / LOW_SHELF_CORNER };
            let wp = (PI * fp.min(0.49 * self.sr) / self.sr).tan();
            let wz = if high { wp / a } else { wp * a };
            let k = if high { 1.0 } else { a };
            let n0 = k * (wz + 1.0) / wz;
            let n1 = k * (wz - 1.0) / wz;
            let d0 = (wp + 1.0) / wp;
            let d1 = (wp - 1.0) / wp;
            let c0 = n0 / d0;
            let c1 = n1 / d0;
            let p1 = d1 / d0;
            b.b0 = c0 * c0;
            b.b1 = 2.0 * c0 * c1;
            b.b2 = c1 * c1;
            b.a1 = 2.0 * p1;
            b.a2 = p1 * p1;
        }

        fn first_order_shelf(&mut self, low: bool, f0: f64, db: f64, high: bool) {
            let b = if low { &mut self.low_shelf } else { &mut self.high_shelf };
            let g = db_to_gain(db);
            let r = g.max(1.0 / g);
            let (lo, up) = if high { (f0, f0 * r) } else { (f0 / r, f0) };
            let (fz, fp, k) = if high {
                if g >= 1.0 {
                    (lo, up, 1.0)
                } else {
                    (up, lo, 1.0)
                }
            } else if g >= 1.0 {
                (up, lo, r)
            } else {
                (lo, up, 1.0 / r)
            };
            let warp = |f: f64| (PI * f.min(0.49 * self.sr) / self.sr).tan();
            let wz = warp(fz);
            let wp = warp(fp);
            let n0 = k * (wz + 1.0) / wz;
            let n1 = k * (wz - 1.0) / wz;
            let d0 = (wp + 1.0) / wp;
            let d1 = (wp - 1.0) / wp;
            b.b0 = n0 / d0;
            b.b1 = n1 / d0;
            b.b2 = 0.0;
            b.a1 = d1 / d0;
            b.a2 = 0.0;
        }

        fn prepare_splice(&mut self) {
            self.splice_ready = true;
            self.splice_used = true;
            self.splice_c = (-1.0 / (0.020 * self.sr)).exp();
            self.splice_c4 = (1.0 - self.splice_c.powf(4.0)) as f32;
        }

        fn set_splice_range(&mut self, wide: bool) {
            let w = if wide { 4.0 } else { 1.0 };
            if self.splice_w == 256.0 * w && self.lag_list[0] != 0 {
                return;
            }
            self.splice_w = 256.0 * w;
            self.splice_fade_inc = 1.0 / self.splice_w;
            for k in 0..SPLICE_LAGS {
                self.lag_list[k] = (2f64.powf(0.05 * k as f64) * w * 256.0 + 0.5).floor() as i32;
            }
        }

        #[allow(clippy::too_many_arguments)]
        fn splice_voice(&mut self, k: usize, delay: f64, ratio: f64, src: f32) -> f32 {
            let v = &mut self.voice[k];
            let z = &mut self.spl[k];
            let size = v.line.buf.len() as i32;
            let ago = |v: &Line, d: i32| {
                let mut i = v.pos - d;
                if i < 0 {
                    i += size;
                }
                v.buf[i as usize]
            };
            z.at = (z.at + 1) & (SPLICE_HIST - 1);
            z.hist[z.at] = src;
            z.hist[z.at + SPLICE_HIST] = src;
            let base = z.at + SPLICE_HIST;
            let hist = std::mem::take(&mut z.hist);
            let a = 1.0 - self.splice_c;
            let x = src as f64;
            z.energy += a * (x * x - z.energy);
            if (z.at & 3) == 0 {
                let af = self.splice_c4;
                let xf = src;
                for j in 0..SPLICE_LAGS {
                    let r = &mut z.corr[j];
                    *r += af * (xf * hist[base - self.lag_list[j] as usize] - *r);
                }
            }
            z.hist = hist;
            let centre = delay.max(self.splice_w + 64.0);
            if z.pos <= 0.0 {
                z.pos = centre;
            }
            z.pos += 1.0 - ratio;
            let lo = centre - self.splice_w;
            let hi = centre + self.splice_w;
            if z.pos <= lo || z.pos >= hi {
                let mut best = 0.0f32;
                let mut best_lag = self.lag_list[0];
                for j in 0..SPLICE_LAGS {
                    if best <= z.corr[j] {
                        best = z.corr[j];
                        best_lag = self.lag_list[j];
                    }
                }
                let up = z.pos <= lo;
                let at = (z.pos.round() as i32).clamp(1, size - 4);
                let forced = if up { z.pos <= lo - 32.0 } else { z.pos >= hi + 32.0 };
                if forced || z.energy < 0.001 || (ago(&v.line, at).abs() < 0.01 && 0.1 * z.energy < best as f64) {
                    let step = if up { best_lag as f64 } else { -(best_lag as f64) };
                    z.pos += step;
                    z.other = -step;
                    z.fade = 0.0;
                }
            }
            let read = |v: &Line, d: f64| v.linear((1.0 + d).clamp(1.0, size as f64 - 5.0));
            let mut y = read(&v.line, z.pos);
            if z.fade < 1.0 {
                z.fade = (z.fade + self.splice_fade_inc).min(1.0);
                let old = read(&v.line, z.pos + z.other);
                y = (old as f64 + (y - old) as f64 * z.fade) as f32;
            }
            y
        }
    }

    impl Effect for Gemini {
        fn prepare(&mut self, sample_rate: f64) {
            self.sr = if sample_rate > 0.0 { sample_rate } else { 48000.0 };
            self.splice_ready = false;
            for z in &mut self.spl {
                z.hist = vec![0.0; 2 * SPLICE_HIST];
            }
            self.splice_used = false;
            let n = (0.25 * self.sr).ceil() as i32 + 8;
            for v in &mut self.voice {
                v.line.allocate(n);
            }
            for d in &mut self.direct {
                d.allocate((0.03 * self.sr).ceil() as i32 + 8);
            }
            self.reset();
        }

        fn reset(&mut self) {
            for v in &mut self.voice {
                v.line.clear();
                v.offset = 495.0;
                v.head = 0.0;
                v.second = -1.0;
                v.phase = 0.0;
                v.lfo = 0.0;
                v.last = 0.0;
                v.fb_hp.reset();
            }
            for d in &mut self.direct {
                d.clear();
            }
            for z in &mut self.spl {
                z.pos = 0.0;
                z.other = 0.0;
                z.energy = 0.0;
                z.fade = 1.0;
                z.corr = [0.0; SPLICE_LAGS];
                z.at = 0;
                if self.splice_used {
                    z.hist.fill(0.0);
                }
            }
            self.low_shelf.reset();
            self.high_shelf.reset();
            self.designed = false;
        }

        fn process(&mut self, l: &mut [f32], r: &mut [f32], n: usize, p: &EffectParams, _bpm: f64) {
            if self.voice[0].line.buf.is_empty() {
                return;
            }
            self.design(p);
            let reset = p[Param::ModReset as usize] >= 0.5;
            if reset != self.last_reset {
                self.last_reset = reset;
                for v in &mut self.voice {
                    v.lfo = 0.0;
                }
            }
            let mut peak_in = 0.0f32;
            for i in 0..n {
                peak_in = peak_in.max(l[i].abs()).max(r[i].abs());
            }
            let master = db_to_gain(output_db(p[Param::Output as usize])) as f32;
            let dir_on = on(p[Param::DirectOn as usize]);
            let dir_gain = if dir_on { db_to_gain(gain_db(p[Param::DirectGain as usize])) as f32 } else { 0.0 };
            let rot = -pan_degrees(p[Param::DirectPan as usize]) * PI / 180.0;
            let rc = rot.cos() as f32;
            let rs = rot.sin() as f32;
            let window = window_ms(p[Param::Range as usize]) * 0.001 * self.sr;
            let aligned = on(p[Param::Align as usize]);
            let align_samples = if aligned { 320.0 } else { 0.0 };
            let voice_extra = if aligned { 0.0103 * self.sr } else { 0.0 } - 0.5 * window;
            let low_on = on(p[Param::LowOn as usize]);
            let high_on = on(p[Param::HighOn as usize]);
            let head_law = p[Param::HeadLaw as usize] >= 0.5;
            let splice = p[Param::SpliceLaw as usize] >= 0.5;
            if splice {
                if !self.splice_ready {
                    self.prepare_splice();
                }
                self.set_splice_range(on(p[Param::Range as usize]));
            }
            let head_range = 252.0 * self.sr / 48000.0;

            struct Setup {
                active: bool,
                gl: f32,
                gr: f32,
                fb: f32,
                delay: f64,
                cents: f64,
                depth: f64,
                lfo_inc: f64,
                octave: bool,
                source: usize,
            }
            let mut vs: [Setup; VOICES] = std::array::from_fn(|_| Setup {
                active: false,
                gl: 0.0,
                gr: 0.0,
                fb: 0.0,
                delay: 0.0,
                cents: 0.0,
                depth: 0.0,
                lfo_inc: 0.0,
                octave: false,
                source: 0,
            });
            for k in 0..VOICES {
                let s = &mut vs[k];
                s.active = on(p[voice_param(k, VoiceParam::VOn)]);
                let g = db_to_gain(gain_db(p[voice_param(k, VoiceParam::VGain)]));
                let a = (pan_degrees(p[voice_param(k, VoiceParam::VPan)]) + 45.0) * PI / 180.0;
                s.gl = (g * a.cos()) as f32;
                s.gr = (g * a.sin()) as f32;
                s.fb = feedback(p[voice_param(k, VoiceParam::VFeedback)]) as f32;
                s.delay = delay_ms(p[voice_param(k, VoiceParam::VDelay)]) * 0.001 * self.sr;
                s.cents = detune_cents(p[voice_param(k, VoiceParam::VDetune)]);
                s.depth = depth_cents(p[voice_param(k, VoiceParam::VDepth)]);
                s.lfo_inc = 0.5 * rate_value(p[voice_param(k, VoiceParam::VRate)]) / self.sr;
                s.octave = on(p[voice_param(k, VoiceParam::VOctave)]);
                s.source = source_of(p[voice_param(k, VoiceParam::VSource)]);
            }

            let mut peak_out = 0.0f32;
            for i in 0..n {
                let in_l = l[i];
                let in_r = r[i];
                let mut wet_l = 0.0f32;
                let mut wet_r = 0.0f32;
                for k in 0..VOICES {
                    let s = &vs[k];
                    let own = if k % 2 == 0 { in_l } else { in_r };
                    let other = if k % 2 == 0 { in_r } else { in_l };
                    let src = if s.source == 0 {
                        own
                    } else if s.source == 1 {
                        0.5 * (own + other)
                    } else {
                        0.5 * (own - other)
                    };
                    let last = self.voice[k].last;
                    let fb = s.fb * self.voice[k].fb_hp.process(last, 0);
                    self.voice[k].line.push(src + fb);
                    if !s.active {
                        self.voice[k].last = 0.0;
                        continue;
                    }
                    let v = &mut self.voice[k];
                    v.lfo += s.lfo_inc;
                    v.lfo -= v.lfo.floor();
                    let tri = if v.lfo < 0.5 { 4.0 * v.lfo - 1.0 } else { 3.0 - 4.0 * v.lfo };
                    let mut ratio = 2f64.powf((s.cents + s.depth * tri) / 1200.0);
                    if s.octave {
                        ratio *= 0.5;
                    }
                    if !s.octave && aligned {
                        let drift = 1.0 - ratio;
                        let mut y = 0.0f32;
                        if drift >= 0.0 {
                            v.offset += drift;
                            if v.offset >= down_max() {
                                v.offset -= down_max() - down_min();
                            }
                            let g = 1.0f64.min((down_max() - v.offset) / FADE).min((v.offset - down_min()) / FADE);
                            y = g.max(0.0) as f32 * v.line.linear(1.0 + s.delay + v.offset);
                            v.second = -1.0;
                        } else {
                            v.offset += drift;
                            if v.second < 0.0 && v.offset <= up_min() + up_overlap() {
                                v.second = v.offset + (up_max() - up_min() - up_overlap());
                            }
                            if v.second >= 0.0 {
                                v.second += drift;
                            }
                            if v.offset <= up_min() {
                                v.offset = if v.second >= 0.0 { v.second } else { v.offset + (up_max() - up_min()) };
                                v.second = -1.0;
                            }
                            let g_in = ((up_max() - v.offset) / up_fade_in()).clamp(0.0, 1.0);
                            y = g_in as f32 * v.line.linear(1.0 + s.delay + v.offset);
                            if v.second >= 0.0 {
                                y += ((up_max() - v.second) / up_fade_in()).clamp(0.0, 1.0) as f32
                                    * v.line.linear(1.0 + s.delay + v.second);
                            }
                        }
                        v.last = y;
                        wet_l += s.gl * y;
                        wet_r += s.gr * y;
                        continue;
                    }
                    if splice && !s.octave {
                        let y = self.splice_voice(k, s.delay, ratio, src);
                        self.voice[k].last = y;
                        wet_l += s.gl * y;
                        wet_r += s.gr * y;
                        continue;
                    }
                    if !s.octave && head_law {
                        v.head += 1.0 - ratio;
                        if v.head >= head_range {
                            v.head -= head_range;
                        } else if v.head <= -head_range {
                            v.head += head_range;
                        }
                        let edge = head_range - v.head.abs();
                        let g1 = (edge / HEAD_FADE).clamp(0.0, 1.0);
                        let read = |v: &Line, o: f64| v.linear((1.0 + s.delay + o).max(1.0));
                        let mut y = g1 as f32 * read(&v.line, v.head);
                        if g1 < 1.0 {
                            y += (1.0 - g1) as f32 * read(&v.line, v.head - if v.head > 0.0 { head_range } else { -head_range });
                        }
                        v.last = y;
                        wet_l += s.gl * y;
                        wet_r += s.gr * y;
                        continue;
                    }
                    v.phase += (1.0 - ratio) / window;
                    v.phase -= v.phase.floor();
                    let mut y = 0.0f32;
                    for t in 0..2 {
                        let mut ph = v.phase + 0.5 * t as f64;
                        ph -= ph.floor();
                        let w = (PI * ph).sin() as f32;
                        y += w * v.line.at(1.0 + s.delay + voice_extra + ph * window);
                    }
                    v.last = y;
                    wet_l += s.gl * y;
                    wet_r += s.gr * y;
                }
                if low_on {
                    wet_l = self.low_shelf.process(wet_l, 0);
                    wet_r = self.low_shelf.process(wet_r, 1);
                }
                if high_on {
                    wet_l = self.high_shelf.process(wet_l, 0);
                    wet_r = self.high_shelf.process(wet_r, 1);
                }
                self.direct[0].push(in_l);
                self.direct[1].push(in_r);
                let d_l = if align_samples > 0.0 { self.direct[0].at(1.0 + align_samples) } else { in_l };
                let d_r = if align_samples > 0.0 { self.direct[1].at(1.0 + align_samples) } else { in_r };
                let o_l = dir_gain * (rc * d_l + rs * d_r);
                let o_r = dir_gain * (rc * d_r - rs * d_l);
                l[i] = master * (o_l + wet_l);
                r[i] = master * (o_r + wet_r);
                peak_out = peak_out.max(l[i].abs()).max(r[i].abs());
            }
            self.meter_in = peak_in.min(1.0);
            self.meter_out = peak_out.min(1.0);
        }

        fn control_output(&self, k: usize) -> f32 {
            if k == 2 {
                self.meter_in
            } else if k == 3 {
                self.meter_out
            } else {
                0.0
            }
        }

        fn as_any(&self) -> &dyn std::any::Any {
            self
        }
        fn as_any_mut(&mut self) -> &mut dyn std::any::Any {
            self
        }
    }

    const HEAD_FADE: f64 = 2.0;
    const fn down_min() -> f64 {
        79.4
    }
    const fn down_max() -> f64 {
        575.7
    }
    const FADE: f64 = 1.3;
    const fn up_min() -> f64 {
        62.0
    }
    const fn up_max() -> f64 {
        558.4
    }
    const fn up_overlap() -> f64 {
        4.2
    }
    const fn up_fade_in() -> f64 {
        0.7
    }
}

// =====================================================================================================
// registry
// =====================================================================================================
pub fn quell_info() -> EffectInfo {
    EffectInfo {
        name: "Quell Denoiser",
        params: vec![
            EffectParamInfo { name: "Amount", default_value: 0.3 },
            EffectParamInfo { name: "Listen", default_value: 0.0 },
            EffectParamInfo { name: "Output", default_value: 0.5 },
            EffectParamInfo { name: "Matched", default_value: 0.0 },
            EffectParamInfo { name: "Law", default_value: 1.0 },
        ],
    }
}

pub fn gemini_info() -> EffectInfo {
    use gemini::*;
    let mut params = vec![
        EffectParamInfo { name: "Output", default_value: 1.0 },
        EffectParamInfo { name: "Direct", default_value: 1.0 },
        EffectParamInfo { name: "Direct gain", default_value: 1.0 },
        EffectParamInfo { name: "Direct pan", default_value: 0.5 },
        EffectParamInfo { name: "Align", default_value: 0.0 },
        EffectParamInfo { name: "Low shelf", default_value: 1.0 },
        EffectParamInfo { name: "Low gain", default_value: 0.88 },
        EffectParamInfo { name: "Low freq", default_value: freq_value(101.0) },
        EffectParamInfo { name: "High shelf", default_value: 1.0 },
        EffectParamInfo { name: "High gain", default_value: 0.921 },
        EffectParamInfo { name: "High freq", default_value: freq_value(1306.0) },
        EffectParamInfo { name: "Feedback cut", default_value: 0.0 },
        EffectParamInfo { name: "Range", default_value: 0.0 },
    ];
    let voices = [
        [1.0, 0.875, 0.0, 0.094, 0.0, 0.53, 0.5, 0.2776, 0.0, 0.1667],
        [1.0, 0.875, 1.0, 0.237, 0.0, 0.47, 0.5, 0.2776, 0.0, 0.1667],
        [0.0, 0.875, 0.0, 0.14, 0.0, 0.56, 0.5, 0.2776, 0.0, 0.1667],
        [0.0, 0.875, 1.0, 0.30, 0.0, 0.44, 0.5, 0.2776, 0.0, 0.1667],
    ];
    const VOICE_NAMES: [[&str; 10]; 4] = [
        ["V1 on", "V1 gain", "V1 pan", "V1 delay", "V1 feedback", "V1 detune", "V1 depth", "V1 rate", "V1 octave", "V1 source"],
        ["V2 on", "V2 gain", "V2 pan", "V2 delay", "V2 feedback", "V2 detune", "V2 depth", "V2 rate", "V2 octave", "V2 source"],
        ["V3 on", "V3 gain", "V3 pan", "V3 delay", "V3 feedback", "V3 detune", "V3 depth", "V3 rate", "V3 octave", "V3 source"],
        ["V4 on", "V4 gain", "V4 pan", "V4 delay", "V4 feedback", "V4 detune", "V4 depth", "V4 rate", "V4 octave", "V4 source"],
    ];
    for (k, v) in voices.iter().enumerate() {
        for (j, d) in v.iter().enumerate() {
            params.push(EffectParamInfo { name: VOICE_NAMES[k][j], default_value: *d });
        }
    }
    params.push(EffectParamInfo { name: "Mod reset", default_value: 0.0 });
    params.push(EffectParamInfo { name: "EQ law", default_value: 1.0 });
    params.push(EffectParamInfo { name: "Head law", default_value: 1.0 });
    EffectInfo { name: "Gemini Doubler", params }
}

pub fn is_voice_kind(kind: EffectKind) -> bool {
    matches!(kind, EffectKind::QuellDenoiser | EffectKind::GeminiDoubler)
}

pub fn make(kind: EffectKind) -> Option<Box<dyn Effect>> {
    match kind {
        EffectKind::QuellDenoiser => Some(quell::make(&quell::default_tuning())),
        EffectKind::GeminiDoubler => Some(Box::new(gemini::Gemini::new())),
        _ => None,
    }
}

pub fn param_text(kind: EffectKind, param: usize, v: f32) -> String {
    let v = v.clamp(0.0, 1.0);
    if kind == EffectKind::QuellDenoiser {
        match param {
            0 => fmt2("%.1f%%", 100.0 * v as f64),
            1 => if on(v) { "removed noise".into() } else { "off".into() },
            2 => fmt2("%+.1f dB", quell::output_db(v)),
            4 => if on(v) { "Measured".into() } else { "Classic".into() },
            _ => fmt2("%.2f", v as f64),
        }
    } else {
        use gemini::*;
        if param == Param::ModReset as usize {
            return "reset".into();
        }
        if param >= Param::Voice1 as usize && param < Param::ModReset as usize {
            let base = (param - Param::Voice1 as usize) % VOICE_PARAMS;
            return match base {
                0 | 8 => if on(v) { "on".into() } else { "off".into() },
                1 => fmt2("%.1f dB", gain_db(v)),
                2 => fmt2("%+.1f°", pan_degrees(v)),
                3 => fmt2("%.1f ms", delay_ms(v)),
                4 => fmt2("%.0f%%", 100.0 * feedback(v)),
                5 => fmt2("%+.0f c", detune_cents(v)),
                6 => fmt2("%+.0f c", depth_cents(v)),
                7 => fmt2("%.1f", rate_value(v)),
                9 => ["own side", "L + R", "L − R"][source_of(v)].into(),
                _ => fmt2("%.2f", v as f64),
            };
        }
        match param {
            x if x == Param::Output as usize => fmt2("%.1f dB", output_db(v)),
            x if x == Param::DirectGain as usize => fmt2("%.1f dB", gain_db(v)),
            x if x == Param::DirectPan as usize => fmt2("%+.1f°", pan_degrees(v)),
            x if x == Param::LowGain as usize || x == Param::HighGain as usize => fmt2("%+.1f dB", shelf_db(v, true)),
            x if x == Param::EqLaw as usize => if on(v) { "measured".into() } else { "round 124".into() },
            x if x == Param::HeadLaw as usize => if on(v) { "Measured".into() } else { "Classic".into() },
            x if x == Param::LowFreq as usize || x == Param::HighFreq as usize || x == Param::FeedbackCut as usize => {
                hz_text(freq_hz(v))
            }
            x if x == Param::Range as usize => if on(v) { "20 Hz".into() } else { "80 Hz".into() },
            _ => if on(v) { "on".into() } else { "off".into() },
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn params_of(info: EffectInfo) -> EffectParams {
        let mut p = [0.0; lynx_dsp::effects::MAX_EFFECT_PARAMS];
        for (k, q) in info.params.iter().enumerate() {
            p[k] = q.default_value;
        }
        p
    }

    fn run_fx(fx: &mut dyn Effect, p: &EffectParams, l: &mut [f32], r: &mut [f32]) {
        fx.prepare(48000.0);
        fx.reset();
        for off in (0..l.len()).step_by(256) {
            let m = 256.min(l.len() - off);
            fx.process(&mut l[off..off + m], &mut r[off..off + m], m, p, 120.0);
        }
    }

    fn rms_db(v: &[f32], from: usize, to: usize) -> f64 {
        let mut e = 0.0;
        for &x in &v[from..to.min(v.len())] {
            e += x as f64 * x as f64;
        }
        10.0 * (e / (to - from).max(1) as f64 + 1e-30).log10()
    }

    fn peak_at(v: &[f32], from: usize) -> usize {
        let mut best = from;
        for i in from..v.len() {
            if v[i].abs() > v[best].abs() {
                best = i;
            }
        }
        best
    }

    fn tone(hz: f64, db: f64, secs: f64) -> Vec<f32> {
        let n = (secs * 48000.0) as usize;
        let a = 10f64.powf(db / 20.0);
        (0..n).map(|i| (a * (2.0 * PI * hz * i as f64 / 48000.0).sin()) as f32).collect()
    }

    // the strongest frequency (1 Hz grid and finer) over [from, to): a DFT scan
    fn dominant_hz(v: &[f32], from: usize, to: usize) -> f64 {
        let scan = |lo: f64, hi: f64, step: f64| {
            let mut best = 0.0;
            let mut best_hz = lo;
            let mut hz = lo;
            while hz <= hi {
                let w = 2.0 * PI * hz / 48000.0;
                let (mut re, mut im) = (0.0, 0.0);
                let mut i = from;
                while i < to {
                    let ph = w * i as f64;
                    re += v[i] as f64 * ph.cos();
                    im += v[i] as f64 * ph.sin();
                    i += 2;
                }
                if re * re + im * im > best {
                    best = re * re + im * im;
                    best_hz = hz;
                }
                hz += step;
            }
            best_hz
        };
        let coarse = scan(200.0, 1600.0, 4.0);
        scan((coarse - 4.0).max(1.0), coarse + 4.0, 0.25)
    }

    #[test]
    fn quell_reduction_matches_the_model() {
        let t = quell::default_tuning();
        let expected = t.floor_cut0[3] + (t.floor_cut1[3] - t.floor_cut0[3]) * 0.23;
        assert!((quell::reduction_db(&t, 3, 0.0, 0.23) - expected).abs() < 1e-12);
        assert!(quell::reduction_db(&t, 3, -120.0, 0.23) > 15.0);
        assert!(quell::reduction_db(&t, 3, -60.0, 0.7) >= quell::reduction_db(&t, 3, -60.0, 0.23));
    }

    #[test]
    fn ns1_layout_is_monotone() {
        let a = quell::ns1_layout(0.0);
        let b = quell::ns1_layout(1.0);
        assert!(a.min_fc <= b.min_fc);
        assert!(a.max_fc >= b.max_fc);
        assert!(a.cut_db >= b.cut_db);
        assert!(b.position > a.position);
    }

    #[test]
    fn gemini_laws() {
        use gemini::*;
        assert!((delay_ms(0.094) - 9.4).abs() < 1e-6);
        assert!((delay_ms(0.237) - 23.7).abs() < 1e-6);
        assert_eq!(source_of(0.0), 0);
        assert_eq!(source_of(0.5), 1);
        assert_eq!(source_of(1.0), 2);
        assert!((window_ms(0.0) - 13.333).abs() < 1e-9);
        assert!((window_ms(1.0) - 53.333).abs() < 1e-9);
        assert!((output_db(1.0)).abs() < 1e-9);
        assert!(shelf_value(shelf_db(0.4, true), true) - 0.4 < 1e-6);
    }

    #[test]
    fn quell_processes_and_is_deterministic() {
        let n = 2048;
        let mut params = [0.0f32; lynx_dsp::effects::MAX_EFFECT_PARAMS];
        params[0] = 0.5;
        params[2] = 0.5;
        params[3] = 1.0; // matched engine
        let mut run = || {
            let mut fx = quell::make(&quell::default_tuning());
            fx.prepare(48000.0);
            fx.reset();
            let mut l: Vec<f32> = (0..n).map(|i| 0.2 * (i as f32 * 0.02).sin()).collect();
            let mut r = l.clone();
            for off in (0..n).step_by(256) {
                let m = 256.min(n - off);
                fx.process(&mut l[off..off + m], &mut r[off..off + m], m, &params, 120.0);
            }
            (l, r)
        };
        let (a, b) = run();
        let (c, d) = run();
        assert_eq!(a, c);
        assert_eq!(b, d);
        assert!(a.iter().all(|v| v.is_finite()));
    }

    #[test]
    fn gemini_processes_and_is_deterministic() {
        let n = 1024;
        let mut params = [0.0f32; lynx_dsp::effects::MAX_EFFECT_PARAMS];
        let info = gemini_info();
        for (k, p) in info.params.iter().enumerate() {
            params[k] = p.default_value;
        }
        let mut run = || {
            let mut fx = gemini::Gemini::new();
            fx.prepare(48000.0);
            fx.reset();
            let mut l: Vec<f32> = (0..n).map(|i| 0.2 * (i as f32 * 0.03).sin()).collect();
            let mut r: Vec<f32> = (0..n).map(|i| 0.2 * (i as f32 * 0.05).cos()).collect();
            for off in (0..n).step_by(128) {
                let m = 128.min(n - off);
                fx.process(&mut l[off..off + m], &mut r[off..off + m], m, &params, 120.0);
            }
            (l, r)
        };
        let (a, b) = run();
        let (c, d) = run();
        assert_eq!(a, c);
        assert_eq!(b, d);
        assert!(a.iter().all(|v| v.is_finite()));
    }

    /// `tests/VoiceToolsTests119.inc` (`quell_denoiser_cuts_quiet_noise_and_keeps_the_voice`):
    /// a loud tone passes within 1 dB, the same tone 60 dB lower is pulled down by more than 12 dB,
    /// and with nothing to reduce (the static law at 0 dB) the band split sums back to the input.
    #[test]
    fn quell_cuts_quiet_noise_and_flat_tuning_is_all_pass() {
        let mut p = params_of(quell_info());
        p[quell::Param::Amount as usize] = 0.23;
        for hz in [250.0, 1000.0, 4000.0] {
            let x = tone(hz, -12.0, 1.0);
            let mut l = x.clone();
            let mut r = x.clone();
            run_fx(&mut *quell::make(&quell::default_tuning()), &p, &mut l, &mut r);
            assert!(
                (rms_db(&l, 24000, 48000) - rms_db(&x, 24000, 48000)).abs() < 1.0,
                "loud {hz} Hz moved by {} dB",
                rms_db(&l, 24000, 48000) - rms_db(&x, 24000, 48000)
            );
            let q = tone(hz, -78.0, 1.0);
            let mut l = q.clone();
            let mut r = q.clone();
            run_fx(&mut *quell::make(&quell::default_tuning()), &p, &mut l, &mut r);
            assert!(
                rms_db(&l, 24000, 48000) - rms_db(&q, 24000, 48000) < -12.0,
                "quiet {hz} Hz only moved by {} dB",
                rms_db(&l, 24000, 48000) - rms_db(&q, 24000, 48000)
            );
        }

        let mut flat = quell::default_tuning();
        for b in 0..quell::BANDS {
            flat.range0[b] = 0.0;
            flat.range1[b] = 0.0;
            flat.floor_cut0[b] = 0.0;
            flat.floor_cut1[b] = 0.0;
        }
        let x = tone(3000.0, -20.0, 0.5);
        let mut l = x.clone();
        let mut r = x.clone();
        run_fx(&mut *quell::make(&flat), &p, &mut l, &mut r);
        assert!(
            (rms_db(&l, 12000, 24000) - rms_db(&x, 12000, 24000)).abs() < 0.05,
            "flat tuning moved the tone by {} dB",
            rms_db(&l, 12000, 24000) - rms_db(&x, 12000, 24000)
        );

        // the reduction law: none far above the threshold, the full depth far below it, more
        // Amount = more reduction; the band index and the Amount clamp
        let t = quell::default_tuning();
        assert_eq!(
            quell::reduction_db(&t, 3, 0.0, 0.23),
            t.floor_cut0[3] + (t.floor_cut1[3] - t.floor_cut0[3]) * 0.23
        );
        assert!(quell::reduction_db(&t, 3, -120.0, 0.23) > 15.0);
        assert!(quell::reduction_db(&t, 3, -60.0, 0.7) >= quell::reduction_db(&t, 3, -60.0, 0.23));
        assert_eq!(quell::reduction_db(&t, -1, -60.0, 0.5), quell::reduction_db(&t, 0, -60.0, 0.5));
        assert_eq!(quell::reduction_db(&t, 99, -60.0, 0.5), quell::reduction_db(&t, 5, -60.0, 0.5));
        assert_eq!(quell::reduction_db(&t, 3, -60.0, -1.0), quell::reduction_db(&t, 3, -60.0, 0.0));
        assert_eq!(quell::reduction_db(&t, 3, -60.0, 2.0), quell::reduction_db(&t, 3, -60.0, 1.0));
    }

    /// `tests/VoiceToolsTests119.inc` (`gemini_doubler_voices_follow_the_measured_laws`): the
    /// impulse laws of one voice (delay, equal-power pan, gain), the feedback decay, the detune and
    /// octave ratios, and the direct signal's pan rotation and Align delay.
    #[test]
    fn gemini_voices_follow_the_measured_laws() {
        use gemini::{voice_param, Param, VoiceParam};
        let base = params_of(gemini_info());
        let vp = |k: usize, q: VoiceParam| voice_param(k, q);

        let mut p = base;
        p[Param::LowOn as usize] = 0.0;
        p[Param::HighOn as usize] = 0.0;
        p[Param::DirectOn as usize] = 0.0;
        p[Param::Align as usize] = 0.0;
        p[vp(1, VoiceParam::VOn)] = 0.0;
        p[vp(0, VoiceParam::VOn)] = 1.0;
        p[vp(0, VoiceParam::VGain)] = 1.0;
        p[vp(0, VoiceParam::VPan)] = 0.5;
        p[vp(0, VoiceParam::VDelay)] = 0.1;
        p[vp(0, VoiceParam::VDetune)] = 0.5;
        p[vp(0, VoiceParam::VSource)] = 0.5;

        let mut l = vec![0.0f32; 9600];
        let mut r = vec![0.0f32; 9600];
        l[100] = 0.5;
        r[100] = 0.5;
        run_fx(&mut gemini::Gemini::new(), &p, &mut l, &mut r);
        let at = peak_at(&l, 101);
        assert!(((at as f64) - (100.0 + 0.010 * 48000.0)).abs() <= 2.0, "peak at {at}");
        assert!(
            (20.0 * (l[at].abs() as f64 / 0.5).log10() + 3.01).abs() < 0.3,
            "level {} dB",
            20.0 * (l[at].abs() as f64 / 0.5).log10()
        );
        assert!((l[at] - r[at]).abs() < 1e-5);

        // hard left (−45°): nothing on the right
        p[vp(0, VoiceParam::VPan)] = 0.0;
        let mut l = vec![0.0f32; 9600];
        let mut r = vec![0.0f32; 9600];
        l[100] = 0.5;
        r[100] = 0.5;
        run_fx(&mut gemini::Gemini::new(), &p, &mut l, &mut r);
        assert!(rms_db(&r, 0, r.len()) < -150.0);

        // feedback 39 %: each repeat 8.18 dB down, 50 ms apart
        p[vp(0, VoiceParam::VPan)] = 0.5;
        p[vp(0, VoiceParam::VFeedback)] = 0.39;
        p[vp(0, VoiceParam::VDelay)] = 0.5;
        let mut l = vec![0.0f32; 9600];
        let mut r = vec![0.0f32; 9600];
        l[100] = 0.5;
        r[100] = 0.5;
        run_fx(&mut gemini::Gemini::new(), &p, &mut l, &mut r);
        let e1 = peak_at(&l, 101);
        let e2 = peak_at(&l, e1 + 1000);
        assert!(((e2 - e1) as f64 - 0.050 * 48000.0).abs() <= 2.0, "repeats {} apart", e2 - e1);
        assert!(
            (20.0 * (l[e2] as f64 / l[e1] as f64).log10() + 8.18).abs() < 0.3,
            "repeat {} dB",
            20.0 * (l[e2] as f64 / l[e1] as f64).log10()
        );

        // detune: +50 cents on a 1 kHz tone
        p[vp(0, VoiceParam::VFeedback)] = 0.0;
        p[vp(0, VoiceParam::VDetune)] = 0.75;
        let mut l = tone(1000.0, -20.0, 0.5);
        let mut r = l.clone();
        run_fx(&mut gemini::Gemini::new(), &p, &mut l, &mut r);
        let cents = 1200.0 * (dominant_hz(&l, 9600, 24000) / 1000.0).log2();
        assert!((cents - 50.0).abs() < 3.5, "detune {cents} cents");

        // the octave switch: one octave down
        p[vp(0, VoiceParam::VDetune)] = 0.5;
        p[vp(0, VoiceParam::VOctave)] = 1.0;
        let mut l = tone(1000.0, -20.0, 0.5);
        let mut r = l.clone();
        run_fx(&mut gemini::Gemini::new(), &p, &mut l, &mut r);
        let hz = dominant_hz(&l, 9600, 24000);
        assert!((hz - 500.0).abs() <= 30.0, "octave down to {hz} Hz");

        // the direct signal: pan rotates the field and Align delays it by 320 samples
        p = base;
        p[vp(0, VoiceParam::VOn)] = 0.0;
        p[vp(1, VoiceParam::VOn)] = 0.0;
        p[Param::Align as usize] = 0.0;
        p[Param::DirectPan as usize] = 0.0;
        let mut l = vec![0.0f32; 2000];
        let mut r = vec![0.0f32; 2000];
        l[10] = 1.0;
        run_fx(&mut gemini::Gemini::new(), &p, &mut l, &mut r);
        assert!((l[10] - 0.70710678).abs() < 1e-4 && (r[10] + 0.70710678).abs() < 1e-4);
        p[Param::DirectPan as usize] = 0.5;
        p[Param::Align as usize] = 1.0;
        let mut l = vec![0.0f32; 2000];
        let mut r = vec![0.0f32; 2000];
        l[10] = 1.0;
        run_fx(&mut gemini::Gemini::new(), &p, &mut l, &mut r);
        assert_eq!(peak_at(&l, 0), 10 + 320);
        assert!((l[330] - 1.0).abs() < 1e-4);
    }

    // ---- tests/Parity190lfNs1Tests.inc + tests/Parity190mgNs1Tests.inc, Quell slices: the zero
    // law's bare all-pass pair and fade-in (190lf) and the NS1 engine's open pair and noise
    // reduction (190mg/190mm). (C++ draws its noise from mt19937; any deterministic noise pins
    // the same behaviour.)
    fn run_at(sr: f64, p: &EffectParams, l: &mut [f32], r: &mut [f32]) {
        let mut fx = quell::make(&quell::default_tuning());
        fx.prepare(sr);
        fx.reset();
        for off in (0..l.len()).step_by(256) {
            let m = 256.min(l.len() - off);
            fx.process(&mut l[off..off + m], &mut r[off..off + m], m, p, 120.0);
        }
    }

    fn quell_params(amount: f32, zero_law: bool, ns1_law: bool) -> EffectParams {
        let mut p = params_of(quell_info());
        p[quell::Param::Amount as usize] = amount;
        p[quell::Param::Matched as usize] = 1.0;
        p[quell::Param::ZeroLaw as usize] = if zero_law { 1.0 } else { 0.0 };
        p[quell::Param::Ns1Law as usize] = if ns1_law { 1.0 } else { 0.0 };
        p
    }

    fn det_noise(seed: &mut u64) -> f64 {
        // xorshift64*, summed uniforms as a rough normal
        let mut uni = || {
            *seed ^= *seed >> 12;
            *seed ^= *seed << 25;
            *seed ^= *seed >> 27;
            ((*seed).wrapping_mul(0x2545F4914F6CDD1D) >> 40) as f64 / (1u64 << 24) as f64
        };
        (uni() + uni() + uni() + uni() - 2.0) * 0.5
    }

    fn all_pass_pair(x: &[f32], sr: f64) -> Vec<f64> {
        let mut y: Vec<f64> = x.iter().map(|&v| v as f64).collect();
        for (f0, q) in [(60.0658, 0.9998), (16000.0, 0.8992)] {
            let w = 2.0 * PI * f0 / sr;
            let a = w.sin() / (2.0 * q);
            let c = w.cos();
            let (b0, b1, b2, a1, a2) = ((1.0 - a) / (1.0 + a), -2.0 * c / (1.0 + a), 1.0, -2.0 * c / (1.0 + a), (1.0 - a) / (1.0 + a));
            let (mut z1, mut z2) = (0.0f64, 0.0f64);
            for v in &mut y {
                let inp = *v;
                let out = b0 * inp + z1;
                z1 = b1 * inp - a1 * out + z2;
                z2 = b2 * inp - a2 * out;
                *v = out;
            }
        }
        y
    }

    fn distance_db(y: &[f32], reference: &[f64]) -> f64 {
        let (mut e, mut s) = (0.0f64, 0.0f64);
        for i in 0..y.len() {
            let d = y[i] as f64 - reference[i];
            e += d * d;
            s += reference[i] * reference[i];
        }
        10.0 * (e / s + 1e-30).log10()
    }

    fn distance_db_f(y: &[f32], reference: &[f32]) -> f64 {
        let (mut e, mut s) = (0.0f64, 0.0f64);
        for i in 0..y.len() {
            let d = y[i] as f64 - reference[i] as f64;
            e += d * d;
            s += reference[i] as f64 * reference[i] as f64;
        }
        10.0 * (e / s + 1e-30).log10()
    }

    #[test]
    fn ns1_zero_amount_is_the_bare_all_pass_pair_round190lf() {
        for sr in [44100.0, 48000.0, 96000.0] {
            let n = sr as usize;
            let mut seed = 190u64;
            let mut x = vec![0.0f32; n];
            let mut r = vec![0.0f32; n];
            for i in 0..n {
                let t = i as f64 / sr;
                let tone = 0.3 * (2.0 * PI * 220.0 * t).sin() + 0.05 * (2.0 * PI * 12000.0 * t).sin();
                let lvl = if (i / 9600) % 2 == 1 { 0.003 } else { 0.03 };
                x[i] = (tone + lvl * det_noise(&mut seed)) as f32;
                r[i] = (0.8 * tone + lvl * det_noise(&mut seed)) as f32;
            }
            let reference = all_pass_pair(&x, sr);
            let (mut l0, mut r0) = (x.clone(), r.clone());
            run_at(sr, &quell_params(0.0, true, false), &mut l0, &mut r0);
            assert!(distance_db(&l0, &reference) < -120.0, "sr {} zero law at 0 %%: {} dB", sr, distance_db(&l0, &reference));
            // round 124's engine at 0 % is not the bare pair
            let (mut l1, mut r1) = (x.clone(), r.clone());
            run_at(sr, &quell_params(0.0, false, false), &mut l1, &mut r1);
            assert!(distance_db(&l1, &reference) > -40.0, "sr {} no zero law at 0 %%: {} dB", sr, distance_db(&l1, &reference));
        }
    }

    #[test]
    fn ns1_zero_law_fades_in_and_leaves_20_percent_alone_round190lf() {
        let sr = 48000.0;
        let n = 48000usize;
        let mut seed = 190u64;
        let mut x = vec![0.0f32; n];
        let mut r = vec![0.0f32; n];
        for i in 0..n {
            let t = i as f64 / sr;
            let tone = 0.3 * (2.0 * PI * 220.0 * t).sin() + 0.05 * (2.0 * PI * 12000.0 * t).sin();
            let lvl = if (i / 9600) % 2 == 1 { 0.003 } else { 0.03 };
            x[i] = (tone + lvl * det_noise(&mut seed)) as f32;
            r[i] = (0.8 * tone + lvl * det_noise(&mut seed)) as f32;
        }
        let reference = all_pass_pair(&x, sr);
        let mut prev = -1000.0f64;
        for a in [0.05f32, 0.1, 0.15, 0.2] {
            let (mut l, mut rr) = (x.clone(), r.clone());
            run_at(sr, &quell_params(a, true, false), &mut l, &mut rr);
            let d = distance_db(&l, &reference);
            assert!(d > prev, "amount {}: {} dB not further than {}", a, d, prev);
            prev = d;
        }
        for a in [0.2f32, 0.35, 0.5, 1.0] {
            let (mut l1, mut r1) = (x.clone(), r.clone());
            let (mut l2, mut r2) = (x.clone(), r.clone());
            run_at(sr, &quell_params(a, true, false), &mut l1, &mut r1);
            run_at(sr, &quell_params(a, false, false), &mut l2, &mut r2);
            assert!(l1 == l2 && r1 == r2, "amount {}: zero law still audible", a);
        }
    }

    #[test]
    fn ns1_engine_open_pair_and_noise_reduction_round190mg() {
        for sr in [44100.0, 48000.0, 96000.0] {
            let n = sr as usize;
            let mut seed = 1904u64;
            let mut x = vec![0.0f32; n];
            let mut r = vec![0.0f32; n];
            for i in 0..n {
                let t = i as f64 / sr;
                let tone = if t >= 0.2 { 0.5 * (2.0 * PI * 1000.0 * t).sin() } else { 0.0 };
                x[i] = (tone + 0.01 * det_noise(&mut seed)) as f32;
                r[i] = (tone + 0.01 * det_noise(&mut seed)) as f32;
            }
            let (mut la, mut ra) = (x.clone(), r.clone());
            let (mut lb, mut rb) = (x.clone(), r.clone());
            let (mut lc, mut rc) = (x.clone(), r.clone());
            run_at(sr, &quell_params(0.0, true, false), &mut la, &mut ra);
            run_at(sr, &quell_params(0.0, true, true), &mut lb, &mut rb);
            run_at(sr, &quell_params(1e-6, true, true), &mut lc, &mut rc);
            assert!(la != lb || ra != rb, "sr {}: the two open pairs coincide", sr);
            assert!(distance_db_f(&lb, &lc) < -60.0, "sr {}: 0 %% to 1e-6 distance {} dB", sr, distance_db_f(&lb, &lc));
            assert!(distance_db_f(&lb, &la) < -45.0, "sr {}: pairs distance {} dB", sr, distance_db_f(&lb, &la));
        }
        // steady noise down, tone through (48000 only, the 8 s probe)
        let sr = 48000.0;
        let n = (8.0 * sr) as usize;
        let mut seed = 1904u64;
        let mut x = vec![0.0f32; n];
        let mut r = vec![0.0f32; n];
        for i in 0..n {
            let t = i as f64 / sr;
            let tone = if t >= 5.0 { 0.3 * (2.0 * PI * 1000.0 * t).sin() } else { 0.0 };
            x[i] = (tone + 0.003 * det_noise(&mut seed)) as f32;
            r[i] = (tone + 0.003 * det_noise(&mut seed)) as f32;
        }
        let s = sr as usize;
        let (mut l1, mut r1) = (x.clone(), r.clone());
        run_at(sr, &quell_params(1.0, true, true), &mut l1, &mut r1);
        assert!(rms_db(&l1, 4 * s, 5 * s) < rms_db(&x, 4 * s, 5 * s) - 10.0, "noise {} -> {}", rms_db(&x, 4 * s, 5 * s), rms_db(&l1, 4 * s, 5 * s));
        assert!(rms_db(&l1, 7 * s, 8 * s) > rms_db(&x, 7 * s, 8 * s) - 4.0, "tone {} -> {}", rms_db(&x, 7 * s, 8 * s), rms_db(&l1, 7 * s, 8 * s));
        let mut pl = quell_params(1.0, true, true);
        pl[quell::Param::Listen as usize] = 1.0;
        let (mut l2, mut r2) = (x.clone(), r.clone());
        run_at(sr, &pl, &mut l2, &mut r2);
        assert!(rms_db(&l2, 4 * s, 5 * s) > rms_db(&l1, 4 * s, 5 * s), "listen plays what is taken away");
    }
}
