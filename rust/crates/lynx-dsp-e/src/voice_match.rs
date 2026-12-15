//! Port of `src/core/VoiceMatch.{h,cpp}` (matched voicings, REA round 123).
//!
//! Slices: the shared helpers, the E-type console channel's settings and its EQ / filter laws
//! (E, the 4K console and the G law; `bandAnalog`, `qFromDial` / `dialFromQ`, `rateScale`), the
//! channel dynamics (`Channel`, both consoles' comp/gate laws), the programme compressor and the
//! Renaissance law (`progcomp`), and the strip-2 console (`strip2`). The split-band de-esser, the
//! vocal de-esser and the opto leveler are re-exported from `lynx-dsp` (`voicematch`), where they
//! were ported first. `Vocodex` stays blocked (see PORTING.md).

use lynx_dsp::biquad::Biquad;

use crate::voice_match_tables as t;

const PI: f64 = 3.141592653589793;
const REF_RATE: f64 = 48000.0;

#[allow(dead_code)]
fn db_to_gain(db: f64) -> f64 {
    10f64.powf(db / 20.0)
}
#[allow(dead_code)]
fn gain_to_db(g: f64) -> f64 {
    20.0 * g.max(1e-12).log10()
}
#[allow(dead_code)]
fn coef_ms(ms: f64, sr: f64) -> f64 {
    if ms <= 0.0 {
        1.0
    } else {
        1.0 - (-1000.0 / (ms * sr)).exp()
    }
}
fn round_to(v: f64, step: f64) -> f64 {
    (v / step).round() * step
}

/// piecewise-linear lookup in a sorted table
pub fn interp(xs: &[f32], ys: &[f32], x: f64) -> f64 {
    let n = xs.len();
    if x <= xs[0] as f64 {
        return ys[0] as f64;
    }
    if x >= xs[n - 1] as f64 {
        return ys[n - 1] as f64;
    }
    let xf = x as f32;
    let mut i = 0;
    while i + 1 < n && xf >= xs[i + 1] {
        i += 1;
    }
    let tt = (x - xs[i] as f64) / (xs[i + 1] as f64 - xs[i] as f64);
    ys[i] as f64 + tt * (ys[i + 1] as f64 - ys[i] as f64)
}

/// bilinear transform of an analog biquad `(n2 s² + n1 s + n0) / (s² + d1 s + d0)`
pub fn bilinear(n: &[f64; 3], d: &[f64; 2], k: f64, b: &mut Biquad) {
    let k2 = k * k;
    let b0 = n[0] * k2 + n[1] * k + n[2];
    let b1 = 2.0 * (n[2] - n[0] * k2);
    let b2 = n[0] * k2 - n[1] * k + n[2];
    let a0 = k2 + d[0] * k + d[1];
    let a1 = 2.0 * (d[1] - k2);
    let a2 = k2 - d[0] * k + d[1];
    b.set(b0, b1, b2, a0, a1, a2);
}

#[allow(dead_code)]
pub fn biquad_magnitude(b: &Biquad, w: f64) -> f64 {
    let (c1, s1, c2, s2) = (w.cos(), w.sin(), (2.0 * w).cos(), (2.0 * w).sin());
    let nr = b.b0 + b.b1 * c1 + b.b2 * c2;
    let ni = -(b.b1 * s1 + b.b2 * s2);
    let dr = 1.0 + b.a1 * c1 + b.a2 * c2;
    let di = -(b.a1 * s1 + b.a2 * s2);
    ((nr * nr + ni * ni) / (dr * dr + di * di).max(1e-300)).sqrt()
}

// ---------------------------------------------------------------------------------------------
// E-type console channel strip

pub mod echannel {
    use super::*;

    /// Controls in the units the console's own dials show.
    #[derive(Clone, Copy, Debug)]
    pub struct Settings {
        pub input_db: f64,
        pub output_db: f64,
        pub phase: bool,
        pub hp_hz: f64,
        pub lp_khz: f64,
        pub lf_gain: f64,
        pub lf_hz: f64,
        pub lf_bell: bool,
        pub lmf_gain: f64,
        pub lmf_khz: f64,
        pub lmf_q: f64,
        pub hmf_gain: f64,
        pub hmf_khz: f64,
        pub hmf_q: f64,
        pub hf_gain: f64,
        pub hf_khz: f64,
        pub hf_bell: bool,
        pub eq_on: bool,
        pub comp_threshold: f64,
        pub comp_ratio: f64,
        pub comp_release: f64,
        pub comp_fast: bool,
        pub exp_threshold: f64,
        pub exp_range: f64,
        pub exp_release: f64,
        pub exp_fast: bool,
        pub gate: bool,
        pub dyn_on: bool,
        pub filters_before_dynamics: bool,
        pub dynamics_after_eq: bool,
        pub model: i32,
        pub colour: i32,
        pub pre: bool,
        pub mic_db: f64,
        pub vca: bool,
        pub auto_makeup: bool,
        pub makeup_offset_db: f64,
        pub comp_mix: f64,
        pub eq_to_sidechain: bool,
        pub pink: bool,
        pub lmf_div3: bool,
        pub hmf_mult3: bool,
        pub k4g: bool,
        pub e18_high_pass: bool,
        pub g_law: i32,
    }

    impl Default for Settings {
        fn default() -> Self {
            Self {
                input_db: 0.0,
                output_db: 0.0,
                phase: false,
                hp_hz: 0.0,
                lp_khz: 0.0,
                lf_gain: 0.0,
                lf_hz: 60.0,
                lf_bell: false,
                lmf_gain: 0.0,
                lmf_khz: 0.5,
                lmf_q: 2.5,
                hmf_gain: 0.0,
                hmf_khz: 3.5,
                hmf_q: 1.5,
                hf_gain: 0.0,
                hf_khz: 8.0,
                hf_bell: false,
                eq_on: true,
                comp_threshold: 0.0,
                comp_ratio: 1.0,
                comp_release: 0.4,
                comp_fast: false,
                exp_threshold: -30.0,
                exp_range: 0.0,
                exp_release: 0.2,
                exp_fast: false,
                gate: false,
                dyn_on: true,
                filters_before_dynamics: true,
                dynamics_after_eq: false,
                model: 0,
                colour: 0,
                pre: false,
                mic_db: 0.0,
                vca: false,
                auto_makeup: true,
                makeup_offset_db: 0.0,
                comp_mix: 1.0,
                eq_to_sidechain: false,
                pink: false,
                lmf_div3: false,
                hmf_mult3: false,
                k4g: false,
                e18_high_pass: false,
                g_law: 0,
            }
        }
    }

    /// Q of the mid bands as the console's dial shows it (3.5 at 0 .. 0.1 at 1).
    pub fn q_from_dial(v: f64) -> f64 {
        let v = v.clamp(0.0, 1.0) * 20.0;
        let i = (v as usize).min(19);
        t::QTEXT[i] as f64 + (v - i as f64) * (t::QTEXT[i + 1] as f64 - t::QTEXT[i] as f64)
    }

    pub fn dial_from_q(q: f64) -> f64 {
        let q = q.clamp(t::QTEXT[20] as f64, t::QTEXT[0] as f64);
        for i in 0..20 {
            if q <= t::QTEXT[i] as f64 && q >= t::QTEXT[i + 1] as f64 {
                return (i as f64 + (t::QTEXT[i] as f64 - q) / (t::QTEXT[i] as f64 - t::QTEXT[i + 1] as f64))
                    / 20.0;
            }
        }
        1.0
    }

    const GAIN_NODES: [f64; 21] = [
        -15.0, -13.5, -12.0, -10.5, -9.0, -7.5, -6.0, -4.5, -3.0, -1.5, 0.0, 1.5, 3.0, 4.5, 6.0, 7.5,
        9.0, 10.5, 12.0, 13.5, 15.0,
    ];

    /// Catmull-Rom over the gain nodes of one segment, `at(i)` = the feature vector of node i.
    fn gain_interp<F: FnMut(usize, &mut [f64; 5])>(g: f64, mut at: F, out: &mut [f64; 5]) {
        let g = g.clamp(-15.0, 15.0);
        let seg = if g < -7.5 { 0 } else if g < 0.0 { 1 } else if g < 7.5 { 2 } else { 3 };
        let lo = seg * 5;
        let hi = lo + 5;
        let i = (((g + 15.0) / 1.5).floor() as i32).clamp(lo as i32, hi as i32 - 1) as usize;
        let tt = (g - GAIN_NODES[i]) / 1.5;
        let mut p0 = [0.0; 5];
        let mut p1 = [0.0; 5];
        let mut p2 = [0.0; 5];
        let mut p3 = [0.0; 5];
        at(i, &mut p1);
        at(i + 1, &mut p2);
        if i > lo {
            at(i - 1, &mut p0);
        } else {
            for k in 0..5 {
                p0[k] = 2.0 * p1[k] - p2[k];
            }
        }
        if i + 2 <= hi {
            at(i + 2, &mut p3);
        } else {
            for k in 0..5 {
                p3[k] = 2.0 * p2[k] - p1[k];
            }
        }
        let (t2, t3) = (tt * tt, tt * tt * tt);
        for k in 0..5 {
            let m1 = 0.5 * (p2[k] - p0[k]);
            let m2 = 0.5 * (p3[k] - p1[k]);
            out[k] = (2.0 * t3 - 3.0 * t2 + 1.0) * p1[k]
                + (t3 - 2.0 * t2 + tt) * m1
                + (-2.0 * t3 + 3.0 * t2) * p2[k]
                + (t3 - t2) * m2;
        }
    }

    struct Axis {
        i: usize,
        t: f64,
    }

    fn axis(nodes: &[f32], x: f64) -> Axis {
        let n = nodes.len();
        let mut i = 0;
        while i < n - 2 && x > nodes[i + 1] as f64 {
            i += 1;
        }
        let tt = ((x - nodes[i] as f64) / (nodes[i + 1] as f64 - nodes[i] as f64)).clamp(0.0, 1.0);
        Axis { i, t: tt }
    }

    /// The analog-domain biquad (normalised features × reference frequency) of one band, and its
    /// reference frequency. `None` = flat (skip the band).
    pub fn band_analog(band: i32, s: &Settings, n: &mut [f64; 3], d: &mut [f64; 2]) -> Option<f64> {
        let (mut g, mut f, mut q) = (0.0, 0.0, 0.0);
        let mut bell = false;
        match band {
            0 => {
                g = s.lf_gain;
                f = round_to(s.lf_hz.clamp(30.0, 450.0), 1.0);
                bell = s.lf_bell;
            }
            1 => {
                g = s.lmf_gain;
                f = round_to(s.lmf_khz.clamp(0.2, 2.5), 0.01) * 1000.0;
                q = s.lmf_q;
            }
            2 => {
                g = s.hmf_gain;
                f = round_to(s.hmf_khz.clamp(0.6, 7.0), 0.01) * 1000.0;
                q = s.hmf_q;
            }
            _ => {
                g = s.hf_gain;
                f = round_to(s.hf_khz.clamp(1.5, 16.0), 0.01) * 1000.0;
                bell = s.hf_bell;
            }
        }
        g = round_to(g, 0.1);
        if g.abs() < 0.05 {
            return None;
        }
        let mut u = [0.0; 5];
        let wref;
        if band == 0 || band == 3 {
            let lo = band == 0;
            let feat: &[f32] = if lo { &t::LFFEAT } else { &t::HFFEAT };
            let lw = if lo {
                interp(&t::LFLAWTEXT, &t::LFLAWLOGW, f)
            } else {
                interp(&t::HFLAWTEXT, &t::HFLAWLOGW, f)
            };
            wref = lw.exp();
            let ax = if lo { axis(&t::LFNODELOGW, lw) } else { axis(&t::HFNODELOGW, lw) };
            let nf = if lo { t::LFNODELOGW.len() } else { t::HFNODELOGW.len() };
            let ty = if bell { 1 } else { 0 };
            gain_interp(
                g,
                |gi, o| {
                    let base = ((ty * 21 + gi) * nf + ax.i) * 5;
                    for k in 0..5 {
                        o[k] = (1.0 - ax.t) * feat[base + k] as f64 + ax.t * feat[base + 5 + k] as f64;
                    }
                },
                &mut u,
            );
        } else {
            let lo = band == 1;
            let feat: &[f32] = if lo { &t::LMFFEAT } else { &t::HMFFEAT };
            let lw = if lo {
                interp(&t::LMFLAWTEXT, &t::LMFLAWLOGW, f)
            } else {
                interp(&t::HMFLAWTEXT, &t::HMFLAWLOGW, f)
            };
            wref = lw.exp();
            let ax = if lo { axis(&t::LMFNODELOGW, lw) } else { axis(&t::HMFNODELOGW, lw) };
            let aq = if lo {
                axis(&t::LMFQV, dial_from_q(round_to(q, 0.01)))
            } else {
                axis(&t::HMFQV, dial_from_q(round_to(q, 0.01)))
            };
            let nf = if lo { t::LMFNODELOGW.len() } else { t::HMFNODELOGW.len() };
            let nq = t::LMFQV.len();
            gain_interp(
                g,
                |gi, o| {
                    o.fill(0.0);
                    for df in 0..2 {
                        for dq in 0..2 {
                            let w = (if df != 0 { ax.t } else { 1.0 - ax.t })
                                * (if dq != 0 { aq.t } else { 1.0 - aq.t });
                            let base = ((gi * nf + ax.i + df) * nq + aq.i + dq) * 5;
                            for k in 0..5 {
                                o[k] += w * feat[base + k] as f64;
                            }
                        }
                    }
                },
                &mut u,
            );
        }
        n[0] = u[0];
        n[1] = u[1] * wref;
        n[2] = u[2] * wref * wref;
        d[0] = u[3] * wref;
        d[1] = u[4] * wref * wref;
        Some(wref)
    }

    /// At other sample rates the 48 kHz analog-domain response is kept at the band's own frequency.
    pub fn rate_scale(wref: f64, sr: f64) -> f64 {
        if (sr - REF_RATE).abs() < 1.0 {
            return 1.0;
        }
        let f0 = REF_RATE / PI * (wref / (2.0 * REF_RATE)).atan();
        let fs = f0.min(0.45 * sr);
        (2.0 * sr * (PI * fs / sr).tan()) / (2.0 * REF_RATE * (PI * fs / REF_RATE).tan()) * (fs / f0)
    }

    // ---- round 148: the "4K" console's EQ and filters -------------------------------------------
    mod k4 {
        use super::*;
        use crate::voice_match_tables as t;
        use lynx_dsp::vox_strip as voxstrip;

        const Q_NODE: [f32; 5] = [0.5, 1.0, 1.5, 2.0, 3.0];

        fn lerp(a: f64, b: f64, t: f64) -> f64 {
            a + (b - a) * t
        }

        /// position of x among sorted nodes (log axis when `log_axis`): lower index and fraction
        fn node_at(nodes: &[f32], x: f64, log_axis: bool) -> (usize, f64) {
            let n = nodes.len();
            let mut i = 0;
            while i < n - 2 && x > nodes[i + 1] as f64 {
                i += 1;
            }
            let a = if log_axis { (nodes[i] as f64).ln() } else { nodes[i] as f64 };
            let b = if log_axis { (nodes[i + 1] as f64).ln() } else { nodes[i + 1] as f64 };
            let v = if log_axis { x.max(1e-9).ln() } else { x };
            (i, ((v - a) / (b - a)).clamp(0.0, 1.0))
        }

        fn from_gain_row(row: &[[f32; 3]], g: f64, out: &mut [f64; 3]) {
            let g = g.clamp(-15.0, 15.0);
            if g.abs() < 2.0 {
                let nd = row[if g < 0.0 { 3 } else { 4 }];
                out[0] = nd[0] as f64;
                out[1] = nd[1] as f64 * g.abs() / 2.0;
                out[2] = nd[2] as f64;
                return;
            }
            let ax = node_at(&t::GAINNODE, g, false);
            for k in 0..3 {
                out[k] = lerp(row[ax.0][k] as f64, row[ax.0 + 1][k] as f64, ax.1);
            }
        }

        fn bilinear_at(n: &[f64; 3], d: &[f64; 3], f0: f64, sr: f64, b: &mut Biquad) {
            let mut fd = REF_RATE / PI * (PI * f0 / REF_RATE).atan();
            fd = fd.min(0.495 * sr);
            let w0 = 2.0 * sr * (PI * fd / sr).tan();
            let c = 2.0 * sr / w0;
            let c2 = c * c;
            b.set(
                n[0] * c2 + n[1] * c + n[2],
                2.0 * (n[2] - n[0] * c2),
                n[0] * c2 - n[1] * c + n[2],
                d[0] * c2 + d[1] * c + d[2],
                2.0 * (d[2] - d[0] * c2),
                d[0] * c2 - d[1] * c + d[2],
            );
        }

        fn shelf(low: bool, f0: f64, db: f64, q: f64, sr: f64, b: &mut Biquad) {
            let a = 10f64.powf(db / 40.0);
            let sa = a.sqrt() / q;
            if low {
                let n = [a, a * sa, a * a];
                let d = [a, sa, 1.0];
                bilinear_at(&n, &d, f0, sr, b);
            } else {
                let n = [a * a, a * sa, a];
                let d = [1.0, sa, a];
                bilinear_at(&n, &d, f0, sr, b);
            }
        }

        fn pink_gain_row(row: &[[f32; 3]], gain_nodes: &[f32], a: f64, out: &mut [f64; 3]) {
            if a <= gain_nodes[0] as f64 {
                out[0] = row[0][0] as f64;
                out[1] = row[0][1] as f64 * a / gain_nodes[0] as f64;
                out[2] = row[0][2] as f64;
                return;
            }
            let ax = node_at(gain_nodes, a, false);
            out[0] = lerp((row[ax.0][0] as f64).ln(), (row[ax.0 + 1][0] as f64).ln(), ax.1).exp();
            out[1] = lerp(row[ax.0][1] as f64, row[ax.0 + 1][1] as f64, ax.1);
            out[2] = lerp(row[ax.0][2] as f64, row[ax.0 + 1][2] as f64, ax.1);
        }

        fn pink_band(which: i32, s: &Settings, sr: f64, out: &mut Biquad) -> bool {
            let (g, f, q, max_db) = match which {
                0 => (s.lf_gain, s.lf_hz.clamp(30.0, 450.0), 1.5, 18.0),
                1 => (s.lmf_gain, s.lmf_khz.clamp(0.2, 2.5) * 1000.0, s.lmf_q, 22.0),
                2 => (s.hmf_gain, s.hmf_khz.clamp(0.6, 7.0) * 1000.0, s.hmf_q, 22.0),
                _ => (s.hf_gain, s.hf_khz.clamp(1.5, 16.0) * 1000.0, 1.5, 20.0),
            };
            let a = g.abs().min(max_db);
            let sign = if g < 0.0 { -1.0 } else { 1.0 };
            if a < 0.05 {
                return false;
            }
            let mut v = [0.0; 3];
            let mut lo = [0.0; 3];
            let mut hi = [0.0; 3];
            if which == 1 || which == 2 {
                let lmf = which == 1;
                let tab = if lmf { &t::PINKLMF } else { &t::PINKHMF };
                let aq = node_at(&t::PINKQNODE, q.clamp(0.5, 3.0), true);
                pink_gain_row(&tab[aq.0], &t::PINKMIDGAIN, a, &mut lo);
                pink_gain_row(&tab[aq.0 + 1], &t::PINKMIDGAIN, a, &mut hi);
                v[0] = lerp(lo[0].ln(), hi[0].ln(), aq.1).exp();
                v[1] = lerp(lo[1], hi[1], aq.1);
                v[2] = lerp(lo[2].ln(), hi[2].ln(), aq.1).exp();
                let mut hz = if lmf {
                    table_at(&t::PINKLMFDIAL, &t::PINKLMFHZ, f)
                } else {
                    table_at(&t::PINKHMFDIAL, &t::PINKHMFHZ, f)
                };
                if lmf && s.lmf_div3 {
                    hz *= t::PINKDIV3;
                }
                if !lmf && s.hmf_mult3 {
                    hz *= t::PINKMULT3;
                }
                voxstrip::matched_peak(out, sr, hz * v[0], v[2], sign * v[1]);
                return true;
            }
            let low = which == 0;
            let tab = if low { &t::PINKLF } else { &t::PINKHF };
            let gn: &[f32] = if low { &t::PINKLFGAIN } else { &t::PINKHFGAIN };
            let af = node_at(if low { &t::PINKLFDIAL } else { &t::PINKHFDIAL }, f, true);
            pink_gain_row(&tab[af.0], gn, a, &mut lo);
            pink_gain_row(&tab[af.0 + 1], gn, a, &mut hi);
            v[0] = lerp(lo[0].ln(), hi[0].ln(), af.1).exp();
            v[1] = lerp(lo[1], hi[1], af.1);
            v[2] = lerp(lo[2], hi[2], af.1);
            shelf(low, v[0], sign * v[1], v[2], sr, out);
            true
        }

        pub fn band(which: i32, s: &Settings, sr: f64, out: &mut Biquad) -> bool {
            if s.pink {
                return pink_band(which, s, sr, out);
            }
            let c = s.colour.clamp(0, 2) as usize;
            let (g, f, q, bell) = match which {
                0 => (s.lf_gain, s.lf_hz.clamp(30.0, 450.0), 1.5, s.lf_bell),
                1 => (s.lmf_gain, s.lmf_khz.clamp(0.2, 2.5) * 1000.0, s.lmf_q, false),
                2 => (s.hmf_gain, s.hmf_khz.clamp(0.6, 7.0) * 1000.0, s.hmf_q, false),
                _ => (s.hf_gain, s.hf_khz.clamp(1.5, 16.0) * 1000.0, 1.5, s.hf_bell),
            };
            let g = g.clamp(-15.0, 15.0);
            if g.abs() < 0.05 {
                return false;
            }
            let mut v = [0.0; 3];
            if which == 1 || which == 2 {
                let lo = which == 1;
                let tab = if lo { &t::LMFBELL[c] } else { &t::HMFBELL[c] };
                let aq = node_at(&Q_NODE, q.clamp(0.5, 3.0), true);
                let mut a = [0.0; 3];
                let mut b = [0.0; 3];
                from_gain_row(&tab[aq.0], g, &mut a);
                from_gain_row(&tab[aq.0 + 1], g, &mut b);
                for k in 0..3 {
                    v[k] = lerp(a[k], b[k], aq.1);
                }
                let fnodes: &[f32] = if lo { &t::LMFFREQNODE } else { &t::HMFFREQNODE };
                let fr: &[f32] = if lo { &t::LMFFREQRATIO[c] } else { &t::HMFFREQRATIO[c] };
                let af = node_at(fnodes, f, true);
                v[0] *= lerp((fr[af.0] as f64).ln(), (fr[af.0 + 1] as f64).ln(), af.1).exp();
                voxstrip::matched_peak(out, sr, f * v[0], v[2], v[1]);
                return true;
            }
            let lo = which == 0;
            if bell {
                let bt = if lo { &t::LFBELL[c] } else { &t::HFBELL[c] };
                let mut m = [0.0; 3];
                let mut m10 = [0.0; 3];
                from_gain_row(&t::LMFBELL[c][2], g, &mut m);
                from_gain_row(&t::LMFBELL[c][2], 10.0, &mut m10);
                voxstrip::matched_peak(out, sr, f * bt[0] as f64, bt[2] as f64, m[1] * bt[1] as f64 / m10[1]);
                return true;
            }
            let fnodes: &[f32] = if lo { &t::LFFREQNODE } else { &t::HFFREQNODE };
            let nf = fnodes.len();
            let af = node_at(&fnodes[..nf], f, true);
            let mut a = [0.0; 3];
            let mut b = [0.0; 3];
            // C++ `k4::band`: lfShelf for the LF, hfShelf for the HF (the port read the LF
            // table for both, halving the HF shelf's response)
            if lo {
                from_gain_row(&t::LFSHELF[c][af.0], g, &mut a);
                from_gain_row(&t::LFSHELF[c][af.0 + 1], g, &mut b);
            } else {
                from_gain_row(&t::HFSHELF[c][af.0], g, &mut a);
                from_gain_row(&t::HFSHELF[c][af.0 + 1], g, &mut b);
            }
            v[0] = lerp(a[0].ln(), b[0].ln(), af.1).exp();
            v[1] = lerp(a[1], b[1], af.1);
            v[2] = lerp(a[2], b[2], af.1);
            shelf(lo, f * v[0], v[1], v[2], sr, out);
            true
        }

        fn table_at(xs: &[f32], ys: &[f32], x: f64) -> f64 {
            let a = node_at(xs, x, true);
            lerp((ys[a.0] as f64).ln(), (ys[a.0 + 1] as f64).ln(), a.1).exp()
        }

        const G4_HP_DIAL: [f32; 7] = [14.8, 36.7, 86.7, 146.7, 233.3, 312.5, 350.0];
        const G4_HP: [[f32; 3]; 7] = [
            [19.3, 18.4, 1.004],
            [42.0, 41.3, 0.991],
            [77.0, 77.0, 0.986],
            [130.1, 131.7, 0.984],
            [181.0, 195.0, 0.968],
            [214.0, 274.7, 0.937],
            [278.1, 433.9, 0.922],
        ];
        const E4_BL_HP: [[f32; 3]; 7] = [
            [20.4, 18.3, 1.045],
            [40.3, 41.1, 0.972],
            [64.6, 79.0, 0.924],
            [97.8, 139.1, 0.904],
            [140.8, 204.1, 0.904],
            [186.2, 278.7, 0.903],
            [279.3, 422.6, 0.906],
        ];
        const E4_OR_HP: [[f32; 3]; 7] = [
            [22.6, 15.7, 1.197],
            [46.0, 33.6, 1.119],
            [78.9, 63.0, 1.058],
            [119.5, 110.1, 0.994],
            [172.1, 161.7, 0.992],
            [232.0, 219.7, 0.994],
            [340.7, 335.2, 0.990],
        ];
        const G4_LP_DIAL: [f32; 7] = [3.0, 3.38, 3.83, 4.67, 7.0, 10.67, 23.84];
        const G4_LP: [[f32; 2]; 7] = [
            [3179.7, 0.708],
            [3587.8, 0.707],
            [4316.5, 0.706],
            [5529.3, 0.704],
            [7492.4, 0.702],
            [12298.1, 0.699],
            [23686.1, 0.651],
        ];

        fn warped(f0: f64, sr: f64) -> f64 {
            let fd = (REF_RATE / PI * (PI * f0 / REF_RATE).atan()).min(0.495 * sr);
            2.0 * sr * (PI * fd / sr).tan()
        }

        fn g4_high_pass(s: &Settings, sr: f64, first: &mut Biquad, second: &mut Biquad) -> bool {
            let tab = if s.k4g {
                &G4_HP
            } else if s.colour == 2 {
                &E4_OR_HP
            } else {
                &E4_BL_HP
            };
            let ax = node_at(&G4_HP_DIAL, s.hp_hz.clamp(14.8, 350.0), true);
            let at = |k: usize| lerp((tab[ax.0][k] as f64).ln(), (tab[ax.0 + 1][k] as f64).ln(), ax.1).exp();
            let w = warped(at(0), sr);
            let c = 2.0 * sr;
            first.set(c / (c + w), -c / (c + w), 0.0, 1.0, (w - c) / (c + w), 0.0);
            let n = [1.0, 0.0, 0.0];
            let d = [1.0, 1.0 / at(2), 1.0];
            bilinear_at(&n, &d, at(1), sr, second);
            true
        }

        fn matched_low_pass(b: &mut Biquad, sr: f64, hz: f64, q: f64) {
            let w0 = 2.0 * PI * hz.min(0.49 * sr) / sr;
            let zeta = 1.0 / (2.0 * q);
            let a1 = if zeta <= 1.0 {
                -2.0 * (-zeta * w0).exp() * ((1.0 - zeta * zeta).sqrt() * w0).cos()
            } else {
                -2.0 * (-zeta * w0).exp() * ((zeta * zeta - 1.0).sqrt() * w0).cosh()
            };
            let a2 = (-2.0 * zeta * w0).exp();
            let a0 = (1.0 + a1 + a2) * (1.0 + a1 + a2);
            let a1sq = (1.0 - a1 + a2) * (1.0 - a1 + a2);
            let a2v = -4.0 * a2;
            let p1 = (w0 / 2.0).sin() * (w0 / 2.0).sin();
            let p0 = 1.0 - p1;
            let p2 = 4.0 * p0 * p1;
            let r1 = (a0 * p0 + a1sq * p1 + a2v * p2) * q * q;
            let b0sq = a0;
            let b1sq = ((r1 - b0sq * p0) / p1).max(0.0);
            let b0 = 0.5 * (b0sq.sqrt() + b1sq.sqrt());
            let b1 = b0sq.sqrt() - b0;
            b.set(b0, b1, 0.0, 1.0, a1, a2);
        }

        pub fn high_pass(s: &Settings, sr: f64, first: &mut Biquad, second: &mut Biquad) -> bool {
            if s.k4g || (s.e18_high_pass && s.colour >= 1) {
                return s.hp_hz > 0.0 && g4_high_pass(s, sr, first, second);
            }
            if s.hp_hz < 16.5 {
                return false;
            }
            let f = s.hp_hz.clamp(20.0, 350.0);
            let f0 = table_at(&t::HPDIAL, &t::HPF0, f);
            let q = lerp(t::HPQ[0] as f64, t::HPQ[4] as f64, (f - 20.0) / 330.0);
            first.set(1.0, 0.0, 0.0, 1.0, 0.0, 0.0);
            let n = [1.0, 0.0, 0.0];
            let d = [1.0, 1.0 / q, 1.0];
            bilinear_at(&n, &d, f0, sr, second);
            true
        }

        pub fn low_pass(s: &Settings, sr: f64, out: &mut Biquad) -> bool {
            if s.k4g && s.lp_khz > 0.0 {
                let ax = node_at(&G4_LP_DIAL, s.lp_khz.clamp(3.0, 23.84), true);
                let f0 = lerp((G4_LP[ax.0][0] as f64).ln(), (G4_LP[ax.0 + 1][0] as f64).ln(), ax.1).exp();
                matched_low_pass(out, sr, f0, lerp(G4_LP[ax.0][1] as f64, G4_LP[ax.0 + 1][1] as f64, ax.1));
                return true;
            }
            if s.lp_khz <= 0.0 || s.lp_khz >= 15.9 {
                return false;
            }
            let f = s.lp_khz.clamp(3.0, 15.95);
            let f0 = table_at(&t::LPDIAL, &t::LPF0, f);
            let n = [0.0, 0.0, 1.0];
            let d = [1.0, 1.0 / 0.716, 1.0];
            bilinear_at(&n, &d, f0, sr, out);
            true
        }
    }

    // ---- round 190mt: the G-Channel EQ law (Settings::gLaw) --------------------------------------
    mod gch {
        use super::super::*;
        use super::{rate_scale, Settings};
        use crate::voice_match_tables as t;

        fn axis_of(xs: &[f64], x: f64, logx: bool) -> (usize, f64) {
            let n = xs.len();
            let x = x.clamp(xs[0], xs[n - 1]);
            let mut i = 0;
            while i < n - 2 && x > xs[i + 1] {
                i += 1;
            }
            let tt = if logx {
                (x / xs[i]).ln() / (xs[i + 1] / xs[i]).ln()
            } else {
                (x - xs[i]) / (xs[i + 1] - xs[i])
            };
            (i, tt.clamp(0.0, 1.0))
        }

        fn lookup(tab: &[f32], ng: usize, nq: usize, af: (usize, f64), ag: (usize, f64), aq: (usize, f64), u: &mut [f64; 5]) {
            u.fill(0.0);
            for df in 0..2 {
                for dg in 0..2 {
                    for dq in 0..(if nq > 1 { 2 } else { 1 }) {
                        let w = (if df != 0 { af.1 } else { 1.0 - af.1 })
                            * (if dg != 0 { ag.1 } else { 1.0 - ag.1 })
                            * (if nq > 1 { if dq != 0 { aq.1 } else { 1.0 - aq.1 } } else { 1.0 });
                        let base = (((af.0 + df) * ng + ag.0 + dg) * nq + if nq > 1 { aq.0 + dq } else { 0 }) * 5;
                        for k in 0..5 {
                            u[k] += w * tab[base + k] as f64;
                        }
                    }
                }
            }
            for k in 0..5 {
                u[k] = u[k].exp();
            }
        }

        pub fn band(b: i32, s: &Settings, sample_rate: f64, out: &mut Biquad) -> bool {
            let n_shelf_db = t::GSHELFDB.len();
            let n_bell_db = t::GBELLDB.len();
            let n_bell_q = t::GBELLQ.len();
            let n_sub_db = t::GSUBDB.len();
            let n_sub_q = t::GSUBQ.len();
            let mut u = [0.0; 5];
            let none = (0usize, 0.0f64);
            if b == 0 || b == 3 {
                let g = (if b == 0 { s.lf_gain } else { s.hf_gain }).clamp(-17.0, 17.0);
                if g.abs() < 1e-6 {
                    return false;
                }
                let af = if b == 0 {
                    axis_of(&t::GLFHZ, s.lf_hz, true)
                } else {
                    axis_of(&t::GHFKHZ, s.hf_khz, true)
                };
                lookup(
                    if b == 0 { &t::GLF } else { &t::GHF },
                    n_shelf_db,
                    1,
                    af,
                    axis_of(&t::GSHELFDB, g, false),
                    none,
                    &mut u,
                );
            } else {
                let lo = b == 1;
                let sub = if lo { s.lmf_div3 } else { s.hmf_mult3 };
                let g = (if lo { s.lmf_gain } else { s.hmf_gain }).clamp(-20.0, 20.0);
                let q = if lo { s.lmf_q } else { s.hmf_q };
                if g.abs() < 1e-6 {
                    return false;
                }
                let af = if lo {
                    axis_of(&t::GLMFKHZ, s.lmf_khz, true)
                } else {
                    axis_of(&t::GHMFKHZ, s.hmf_khz, true)
                };
                if sub {
                    lookup(
                        if lo { &t::GLMFDIV3 } else { &t::GHMFX3 },
                        n_sub_db,
                        n_sub_q,
                        af,
                        axis_of(&t::GSUBDB, g, false),
                        axis_of(&t::GSUBQ, q, false),
                        &mut u,
                    );
                } else {
                    lookup(
                        if lo { &t::GLMF } else { &t::GHMF },
                        n_bell_db,
                        n_bell_q,
                        af,
                        axis_of(&t::GBELLDB, g, false),
                        axis_of(&t::GBELLQ, q, false),
                        &mut u,
                    );
                }
            }
            const U: f64 = 2.0 * PI * 1000.0;
            let mut n = [u[0], u[1] * U, u[2] * U * U];
            let mut d = [u[3] * U, u[4] * U * U];
            let a = rate_scale(d[1].sqrt(), sample_rate);
            n[1] *= a;
            n[2] *= a * a;
            d[0] *= a;
            d[1] *= a * a;
            bilinear(&n, &d, 2.0 * sample_rate, out);
            true
        }
    }

    pub fn band_biquad(band: i32, s: &Settings, sample_rate: f64, out: &mut Biquad) -> bool {
        if s.model == 1 {
            return k4::band(band, s, sample_rate, out);
        }
        if s.g_law == 1 {
            return gch::band(band, s, sample_rate, out);
        }
        let mut n = [0.0; 3];
        let mut d = [0.0; 2];
        let Some(wref) = band_analog(band, s, &mut n, &mut d) else {
            return false;
        };
        let a = rate_scale(wref, sample_rate);
        n[1] *= a;
        n[2] *= a * a;
        d[0] *= a;
        d[1] *= a * a;
        bilinear(&n, &d, 2.0 * sample_rate, out);
        true
    }

    pub fn high_pass(s: &Settings, sample_rate: f64, first: &mut Biquad, second: &mut Biquad) -> bool {
        if s.model == 1 {
            return k4::high_pass(s, sample_rate, first, second);
        }
        if s.hp_hz < 16.5 {
            return false;
        }
        let mut w = interp(&t::HPTEXT, &t::HPW, round_to(s.hp_hz.clamp(17.0, 350.0), 1.0));
        w *= rate_scale(w, sample_rate);
        let k = 2.0 * sample_rate;
        first.set(k, -k, 0.0, k + w, w - k, 0.0);
        let n = [1.0, 0.0, 0.0];
        let d = [w, w * w];
        bilinear(&n, &d, k, second);
        true
    }

    pub fn low_pass(s: &Settings, sample_rate: f64, out: &mut Biquad) -> bool {
        if s.model == 1 {
            return k4::low_pass(s, sample_rate, out);
        }
        if s.lp_khz <= 0.0 {
            return false;
        }
        let f = round_to(s.lp_khz.clamp(3.0, 19.5), 0.1) * 1000.0;
        let count = t::LPTEXT.len();
        let mut i = 0;
        while i < count - 2 && f > t::LPTEXT[i + 1] as f64 {
            i += 1;
        }
        let tt = ((f - t::LPTEXT[i] as f64) / (t::LPTEXT[i + 1] as f64 - t::LPTEXT[i] as f64)).clamp(0.0, 1.0);
        let mut c = [0.0; 5];
        for k in 0..5 {
            c[k] = (1.0 - tt) * t::LPCOEF[i * 5 + k] + tt * t::LPCOEF[(i + 1) * 5 + k];
        }
        let mut n = [c[0], c[1], c[2]];
        let mut d = [c[3], c[4]];
        let a = rate_scale(d[1].max(1.0).sqrt(), sample_rate);
        n[1] *= a;
        n[2] *= a * a;
        d[0] *= a;
        d[1] *= a * a;
        bilinear(&n, &d, 2.0 * sample_rate, out);
        true
    }

    pub fn response_db(s: &Settings, sample_rate: f64, hz: f64) -> f64 {
        let w = 2.0 * PI * hz / sample_rate;
        let mut m = 1.0;
        let mut a = Biquad::new();
        let mut b = Biquad::new();
        if high_pass(s, sample_rate, &mut a, &mut b) {
            m *= biquad_magnitude(&a, w) * biquad_magnitude(&b, w);
        }
        if low_pass(s, sample_rate, &mut a) {
            m *= biquad_magnitude(&a, w);
        }
        if s.eq_on {
            for band in 0..4 {
                if band_biquad(band, s, sample_rate, &mut a) {
                    m *= biquad_magnitude(&a, w);
                }
            }
        }
        gain_to_db(m)
    }

    // ---- dynamics (VoiceMatchDynamics.inc / Console4KDynamics.inc) --------------------------------
    use crate::voice_match_tables2 as t2;

    fn softplus(o: f64, k: f64) -> f64 {
        if o > 30.0 * k { o } else { k * (o / k).exp().ln_1p() }
    }

    #[derive(Clone, Copy, Default)]
    struct CompLaw {
        threshold_offset: f64,
        knee: f64,
        slope: f64,
        attack_fast_ms: f64,
        attack_slow_ms: f64,
        release_ms: f64,
        release1_ms: f64,
        release1_fraction: f64,
        detector_attack_ms: f64,
        detector_release_ms: f64,
        makeup: f64,
    }

    #[derive(Clone, Copy, Default)]
    struct GateLaw {
        range: f64,
        threshold: f64,
        attack_ms: f64,
        release_ms: f64,
        detector_release_ms: f64,
        slope: f64,
        knee: f64,
        hysteresis: f64,
        gate: bool,
    }

    fn knob_interp(xs: &[f64], ys: &[f64], x: f64) -> f64 {
        if x <= xs[0] {
            return ys[0];
        }
        for i in 0..xs.len() - 1 {
            if x <= xs[i + 1] {
                return ys[i] + (ys[i + 1] - ys[i]) * (x - xs[i]) / (xs[i + 1] - xs[i]);
            }
        }
        ys[ys.len() - 1]
    }

    fn comp_law(s: &Settings) -> CompLaw {
        let mut c = CompLaw::default();
        let r = s.comp_ratio.max(1.0);
        let u = if r > 1e6 { 1.0 } else { 1.0 - 1.0 / r };
        let thr = round_to(s.comp_threshold, 0.1).clamp(-20.0, 10.0);
        let nt = t2::COMPTHR.len();
        let nu = t2::COMPU.len();
        let mut ti = 0;
        while ti < nt - 2 && thr < t2::COMPTHR[ti + 1] {
            ti += 1;
        }
        let tt = ((t2::COMPTHR[ti] - thr) / (t2::COMPTHR[ti] - t2::COMPTHR[ti + 1])).clamp(0.0, 1.0);
        let uu = u.max(t2::COMPU[0]);
        let mut ui = 0;
        while ui < nu - 2 && uu > t2::COMPU[ui + 1] {
            ui += 1;
        }
        let tu = ((uu - t2::COMPU[ui]) / (t2::COMPU[ui + 1] - t2::COMPU[ui])).clamp(0.0, 1.0);
        let mut v = [0.0; 6];
        for k in 0..6 {
            let at = |a: usize, b: usize| t2::COMPGRID[(a * nu + b) * 6 + k];
            v[k] = (1.0 - tt) * ((1.0 - tu) * at(ti, ui) + tu * at(ti, ui + 1))
                + tt * ((1.0 - tu) * at(ti + 1, ui) + tu * at(ti + 1, ui + 1));
        }
        let fade = if u < t2::COMPU[0] { u / t2::COMPU[0] } else { 1.0 };
        c.threshold_offset = v[0];
        c.knee = v[1].max(0.2);
        c.slope = v[2] * fade;
        c.makeup = v[5] * fade;
        c.attack_fast_ms = v[3];
        let rel = s.comp_release.clamp(0.1, 4.0);
        let rel_scale = v[4] / t2::REFRELEASEFACTOR;
        if s.comp_fast {
            c.release_ms = knob_interp(&t2::RELKNOB, &t2::RELSLOWFAST, rel) * rel_scale;
            c.release1_ms = knob_interp(&t2::RELKNOB, &t2::RELTAU1FAST, rel) * rel_scale;
            c.release1_fraction = knob_interp(&t2::RELKNOB, &t2::RELFRACFAST, rel);
        } else {
            c.release_ms = knob_interp(&t2::RELKNOB, &t2::RELSLOWSLOW, rel) * rel_scale;
            c.release1_ms = knob_interp(&t2::RELKNOB, &t2::RELTAU1SLOW, rel) * rel_scale;
            c.release1_fraction = knob_interp(&t2::RELKNOB, &t2::RELFRACSLOW, rel);
        }
        c.attack_slow_ms = knob_interp(&t2::RELKNOB, &t2::ATTSLOWMS, rel) * v[3] / t2::REFATTACKFAST;
        c.detector_attack_ms = 0.021;
        c.detector_release_ms = 0.064;
        c
    }

    fn row_interp(xs: &[f64], rows: &[f64], stride: usize, k: usize, x: f64) -> f64 {
        let n = xs.len();
        if x <= xs[0] {
            return rows[k];
        }
        for i in 0..n - 1 {
            if x <= xs[i + 1] {
                let tt = (x - xs[i]) / (xs[i + 1] - xs[i]);
                return rows[i * stride + k] + tt * (rows[(i + 1) * stride + k] - rows[i * stride + k]);
            }
        }
        rows[(n - 1) * stride + k]
    }

    fn k4_comp_law(s: &Settings) -> CompLaw {
        let mut c = CompLaw::default();
        let r = s.comp_ratio.max(1.0);
        let u = if r > 1e6 { 1.0 } else { 1.0 - 1.0 / r };
        let thr = s.comp_threshold.clamp(-20.0, 10.0);
        let nt = t2::K4THR.len();
        let nu = t2::K4U.len();
        let mut ti = 0;
        while ti < nt - 2 && thr < t2::K4THR[ti + 1] {
            ti += 1;
        }
        let tt = ((t2::K4THR[ti] - thr) / (t2::K4THR[ti] - t2::K4THR[ti + 1])).clamp(0.0, 1.0);
        let uu = u.max(t2::K4U[0]);
        let mut ui = 0;
        while ui < nu - 2 && uu > t2::K4U[ui + 1] {
            ui += 1;
        }
        let tu = ((uu - t2::K4U[ui]) / (t2::K4U[ui + 1] - t2::K4U[ui])).clamp(0.0, 1.0);
        let bil = |g: &[f64], stride: usize, k: usize| {
            let at = |a: usize, b: usize| g[(a * nu + b) * stride + k];
            (1.0 - tt) * ((1.0 - tu) * at(ti, ui) + tu * at(ti, ui + 1))
                + tt * ((1.0 - tu) * at(ti + 1, ui) + tu * at(ti + 1, ui + 1))
        };
        let fade = if u < t2::K4U[0] { u / t2::K4U[0] } else { 1.0 };
        c.threshold_offset = bil(&t2::K4STATIC, 3, 0);
        c.knee = bil(&t2::K4STATIC, 3, 1).max(0.2);
        {
            let w = |a: usize, b: usize| (t2::K4STATIC[(a * nu + b) * 3 + 2]).max(1e-6).ln();
            c.slope = ((1.0 - tt) * ((1.0 - tu) * w(ti, ui) + tu * w(ti, ui + 1))
                + tt * ((1.0 - tu) * w(ti + 1, ui) + tu * w(ti + 1, ui + 1)))
                .exp()
                * fade;
        }
        let mut mk = bil(&t2::K4MAKEUP, 1, 0) * fade;
        let per = if u <= 0.655 {
            0.192 * u / 0.655
        } else if u <= 0.8 {
            0.192 + (u - 0.655) / 0.145 * 0.036
        } else {
            0.228 + (u - 0.8) / 0.2 * 0.085
        };
        mk = (mk + per * s.makeup_offset_db.clamp(-12.0, 12.0)).max(0.0);
        c.makeup = if s.auto_makeup { mk } else { 0.0 };
        c.attack_fast_ms = 0.05;
        c.attack_slow_ms = (t2::K4ATTACKLAW[0] + t2::K4ATTACKLAW[1] * u + t2::K4ATTACKLAW[2] * thr).exp();
        let rel = s.comp_release.clamp(0.1, 4.0);
        let (knobs, rows): (&[f64], &[f64]) = if s.comp_fast {
            (&t2::K4RELKNOBFAST, &t2::K4RELFAST)
        } else {
            (&t2::K4RELKNOBSLOW, &t2::K4RELSLOW)
        };
        c.release1_fraction = row_interp(knobs, rows, 3, 0, rel);
        c.release1_ms = row_interp(knobs, rows, 3, 1, rel);
        c.release_ms = row_interp(knobs, rows, 3, 2, rel);
        c.detector_attack_ms = 0.021;
        c.detector_release_ms = 0.064;
        c
    }

    fn gate_law(s: &Settings) -> GateLaw {
        GateLaw {
            range: s.exp_range.clamp(0.0, 40.0),
            threshold: s.exp_threshold.clamp(-30.0, 10.0) - 21.763,
            attack_ms: if s.exp_fast { 0.252 } else { 1.061 },
            release_ms: s.exp_release.clamp(0.1, 4.0) * 1000.0 * 0.428,
            detector_release_ms: 50.92,
            slope: 1.508,
            knee: 0.297,
            hysteresis: 3.859,
            gate: s.gate,
        }
    }

    fn k4_gate_law(s: &Settings) -> GateLaw {
        const DIAL: [f64; 5] = [0.0, 5.0, 10.0, 20.0, 40.0];
        const DEPTH: [f64; 5] = [0.0, 7.8, 17.1, 26.7, 47.3];
        let rel = s.exp_release.clamp(0.1, 4.0) / 0.1;
        GateLaw {
            range: knob_interp(&DIAL, &DEPTH, s.exp_range.clamp(0.0, 40.0)),
            threshold: s.exp_threshold.clamp(-30.0, 10.0) - 23.3,
            attack_ms: if s.exp_fast { 0.05 } else { 0.3 },
            release_ms: if s.gate { 117.0 * rel.powf(0.58) } else { 21.0 * rel.powf(0.6) },
            detector_release_ms: 50.92,
            slope: 1.13,
            knee: 0.297,
            hysteresis: 3.859,
            gate: s.gate,
        }
    }

    fn law_of(s: &Settings) -> CompLaw {
        if s.model == 1 { k4_comp_law(s) } else { comp_law(s) }
    }
    fn gate_of(s: &Settings) -> GateLaw {
        if s.model == 1 { k4_gate_law(s) } else { gate_law(s) }
    }

    fn mic_pre(x: f64, drive: f64, inv: f64) -> f64 {
        const C: f64 = 3.901;
        const P: f64 = 23.49;
        const B: f64 = 0.0264;
        const A: f64 = 0.0230;
        let curve = |u: f64| {
            let v = u + A * u * u * u;
            v / (1.0 + (v / C).abs().powf(P)).powf(1.0 / P)
        };
        let off = curve(B);
        0.96939 * (curve(x * drive + B) - off) * inv
    }

    fn vca_colour(x: f64) -> f64 {
        let e = 1.0 / (1.0 + 2.5 * x * x);
        x + (0.0089 * x * x + 0.018 * x * x * x) * e
    }

    pub fn comp_static_gain_db(s: &Settings, sine_dbfs: f64) -> f64 {
        let law = law_of(s);
        let mut gr = 0.0;
        for _ in 0..200 {
            let o = sine_dbfs - gr - (s.comp_threshold + law.threshold_offset);
            let target = law.slope * softplus(o, law.knee);
            gr += 0.3 * (target - gr);
        }
        law.makeup - gr
    }

    pub fn comp_makeup_db(s: &Settings) -> f64 {
        if s.comp_ratio > 1.0 { law_of(s).makeup } else { 0.0 }
    }

    #[derive(Clone, Copy)]
    struct ScChain {
        hp1: Biquad,
        hp2: Biquad,
        lp: Biquad,
        bands: [Biquad; 4],
    }
    impl Default for ScChain {
        fn default() -> Self {
            Self { hp1: Biquad::new(), hp2: Biquad::new(), lp: Biquad::new(), bands: [Biquad::new(); 4] }
        }
    }

    pub struct Channel {
        sr: f64,
        designed: Settings,
        designed_once: bool,
        hp1: Biquad,
        hp2: Biquad,
        lp: Biquad,
        bands: [Biquad; 4],
        vca_hp: Biquad,
        sc: [ScChain; 2],
        hp_on: bool,
        lp_on: bool,
        band_on: [bool; 4],
        env: f64,
        gr: f64,
        gr1: f64,
        yl: f64,
        yr: f64,
        genv: f64,
        ggr: f64,
        gate_open: bool,
        last_comp: f32,
        last_gate: f32,
        noise: [u32; 2],
    }

    impl Default for Channel {
        fn default() -> Self {
            Self::new()
        }
    }

    impl Channel {
        pub fn new() -> Self {
            Self {
                sr: 48000.0,
                designed: Settings::default(),
                designed_once: false,
                hp1: Biquad::new(),
                hp2: Biquad::new(),
                lp: Biquad::new(),
                bands: [Biquad::new(); 4],
                vca_hp: Biquad::new(),
                sc: [ScChain::default(), ScChain::default()],
                hp_on: false,
                lp_on: false,
                band_on: [false; 4],
                env: 0.0,
                gr: 0.0,
                gr1: 0.0,
                yl: 0.0,
                yr: 0.0,
                genv: 0.0,
                ggr: 0.0,
                gate_open: false,
                last_comp: 0.0,
                last_gate: 0.0,
                noise: [0x9e3779b9, 0x85ebca6b],
            }
        }

        pub fn prepare(&mut self, sample_rate: f64) {
            self.sr = sample_rate;
            self.vca_hp.filter(sample_rate, 1, 3.0, 0.7071);
            self.designed_once = false;
            self.reset();
        }

        pub fn reset(&mut self) {
            self.hp1.reset();
            self.hp2.reset();
            self.lp.reset();
            self.vca_hp.reset();
            for b in &mut self.bands {
                b.reset();
            }
            for c in &mut self.sc {
                c.hp1.reset();
                c.hp2.reset();
                c.lp.reset();
                for b in &mut c.bands {
                    b.reset();
                }
            }
            self.env = 0.0;
            self.gr = 0.0;
            self.gr1 = 0.0;
            self.yl = 0.0;
            self.yr = 0.0;
            self.genv = 0.0;
            self.ggr = 0.0;
            self.gate_open = false;
        }

        fn design(&mut self, s: &Settings) {
            let eq = |a: &Settings, b: &Settings| {
                a.hp_hz == b.hp_hz && a.lp_khz == b.lp_khz && a.lf_gain == b.lf_gain && a.lf_hz == b.lf_hz
                    && a.lf_bell == b.lf_bell && a.lmf_gain == b.lmf_gain && a.lmf_khz == b.lmf_khz
                    && a.lmf_q == b.lmf_q && a.hmf_gain == b.hmf_gain && a.hmf_khz == b.hmf_khz
                    && a.hmf_q == b.hmf_q && a.hf_gain == b.hf_gain && a.hf_khz == b.hf_khz && a.hf_bell == b.hf_bell
                    && a.model == b.model && a.colour == b.colour && a.pink == b.pink && a.lmf_div3 == b.lmf_div3
                    && a.hmf_mult3 == b.hmf_mult3 && a.k4g == b.k4g && a.e18_high_pass == b.e18_high_pass
                    && a.g_law == b.g_law
            };
            if self.designed_once && eq(s, &self.designed) {
                return;
            }
            self.designed = *s;
            self.designed_once = true;
            let mut a = Biquad::new();
            let mut b = Biquad::new();
            fn coefs(to: &mut Biquad, from: &Biquad) {
                to.b0 = from.b0;
                to.b1 = from.b1;
                to.b2 = from.b2;
                to.a1 = from.a1;
                to.a2 = from.a2;
            }
            self.hp_on = high_pass(s, self.sr, &mut a, &mut b);
            if self.hp_on {
                coefs(&mut self.hp1, &a);
                coefs(&mut self.hp2, &b);
            }
            self.lp_on = low_pass(s, self.sr, &mut a);
            if self.lp_on {
                coefs(&mut self.lp, &a);
            }
            for i in 0..4 {
                self.band_on[i] = band_biquad(i as i32, s, self.sr, &mut a);
                if self.band_on[i] {
                    coefs(&mut self.bands[i], &a);
                }
            }
            for c in &mut self.sc {
                coefs(&mut c.hp1, &self.hp1);
                coefs(&mut c.hp2, &self.hp2);
                coefs(&mut c.lp, &self.lp);
                for i in 0..4 {
                    let src = self.bands[i];
                    coefs(&mut c.bands[i], &src);
                }
            }
        }

        fn run_filters(&mut self, a: &mut f64, b: &mut f64) {
            if self.hp_on {
                *a = self.hp2.process(self.hp1.process(*a as f32, 0), 0) as f64;
                *b = self.hp2.process(self.hp1.process(*b as f32, 1), 1) as f64;
            }
            if self.lp_on {
                *a = self.lp.process(*a as f32, 0) as f64;
                *b = self.lp.process(*b as f32, 1) as f64;
            }
        }

        fn run_eq(&mut self, a: &mut f64, b: &mut f64) {
            for i in 0..4 {
                if self.band_on[i] {
                    *a = self.bands[i].process(*a as f32, 0) as f64;
                    *b = self.bands[i].process(*b as f32, 1) as f64;
                }
            }
        }

        fn side_chain(&mut self, idx: usize, mut a: f64, mut b: f64, s: &Settings) -> f64 {
            if !s.filters_before_dynamics {
                if self.hp_on {
                    a = self.sc[idx].hp2.process(self.sc[idx].hp1.process(a as f32, 0), 0) as f64;
                    b = self.sc[idx].hp2.process(self.sc[idx].hp1.process(b as f32, 1), 1) as f64;
                }
                if self.lp_on {
                    a = self.sc[idx].lp.process(a as f32, 0) as f64;
                    b = self.sc[idx].lp.process(b as f32, 1) as f64;
                }
            }
            if s.eq_on {
                for k in 0..4 {
                    if self.band_on[k] {
                        a = self.sc[idx].bands[k].process(a as f32, 0) as f64;
                        b = self.sc[idx].bands[k].process(b as f32, 1) as f64;
                    }
                }
            }
            a.abs().max(b.abs())
        }

        pub fn process(&mut self, l: &mut [f32], r: &mut [f32], n: usize, s: &Settings) {
            self.design(s);
            let in_g = db_to_gain(round_to(s.input_db, 0.1));
            let out_g = db_to_gain(round_to(s.output_db, 0.1)) * (if s.phase { -1.0 } else { 1.0 });
            let law = law_of(s);
            let comp_on = s.dyn_on && s.comp_ratio > 1.0005;
            let ca = coef_ms(if s.comp_fast { law.attack_fast_ms } else { law.attack_slow_ms }, self.sr);
            let cr = coef_ms(law.release_ms, self.sr);
            let cr1 = coef_ms(law.release1_ms, self.sr);
            let frac = law.release1_fraction;
            let da = coef_ms(law.detector_attack_ms, self.sr);
            let dr = coef_ms(law.detector_release_ms, self.sr);
            let makeup = if s.dyn_on { db_to_gain(law.makeup) } else { 1.0 };
            let gl = gate_of(s);
            let gate_on = s.dyn_on && gl.range > 0.05;
            let ga = coef_ms(gl.attack_ms, self.sr);
            let gr_coef = coef_ms(gl.release_ms, self.sr);
            let gd = coef_ms(gl.detector_release_ms, self.sr);
            let mut max_comp = 0.0f32;
            let mut max_gate = 0.0f32;
            let mic_on = s.model == 1 && s.pre;
            let mic_drive = db_to_gain(0.744 * s.mic_db.clamp(0.0, 50.0));
            let mic_inv = 1.0 / mic_drive;
            let mix = s.comp_mix.clamp(0.0, 1.0);
            let mixed = s.model == 1 && mix < 0.9995;
            let hiss = if s.model != 1 {
                0.0
            } else {
                (((if s.vca { 2.188e-11f64 } else { 0.0 }) + (if s.pre { 3.802e-11 } else { 0.0 })).sqrt())
            };
            let gauss = |st: &mut u32| -> f64 {
                let mut sum = 0.0;
                for _ in 0..4 {
                    *st ^= *st << 13;
                    *st ^= *st >> 17;
                    *st ^= *st << 5;
                    sum += (*st >> 8) as f64 * (1.0 / 16777216.0);
                }
                (sum - 2.0) * 1.7320508
            };
            let eq_sc = s.eq_to_sidechain && s.model == 0;
            for i in 0..n {
                let mut a = l[i] as f64;
                let mut b = r[i] as f64;
                if mic_on {
                    a = mic_pre(a, mic_drive, mic_inv);
                    b = mic_pre(b, mic_drive, mic_inv);
                }
                a *= in_g;
                b *= in_g;
                if if eq_sc { s.filters_before_dynamics } else { s.filters_before_dynamics || s.dynamics_after_eq } {
                    self.run_filters(&mut a, &mut b);
                }
                if !eq_sc && s.dynamics_after_eq && s.eq_on {
                    self.run_eq(&mut a, &mut b);
                }
                if gate_on {
                    let lev = if eq_sc {
                        self.side_chain(0, a, b, s)
                    } else {
                        a.abs().max(b.abs())
                    };
                    self.genv = if lev > self.genv { lev } else { self.genv + gd * (lev - self.genv) };
                    let lev_db = gain_to_db(self.genv);
                    let target = if gl.gate {
                        if lev_db >= gl.threshold {
                            self.gate_open = true;
                        } else if lev_db < gl.threshold - gl.hysteresis {
                            self.gate_open = false;
                        }
                        if self.gate_open { 0.0 } else { gl.range }
                    } else {
                        let u = gl.threshold - lev_db;
                        gl.range.min(gl.slope * softplus(u, gl.knee))
                    };
                    self.ggr += (if target < self.ggr { ga } else { gr_coef }) * (target - self.ggr);
                    let g = db_to_gain(-self.ggr);
                    a *= g;
                    b *= g;
                    max_gate = max_gate.max(self.ggr as f32);
                }
                if comp_on {
                    let det = if eq_sc {
                        self.side_chain(1, self.yl, self.yr, s)
                    } else {
                        self.yl.abs().max(self.yr.abs())
                    };
                    self.env += (if det > self.env { da } else { dr }) * (det - self.env);
                    let o = gain_to_db(self.env) - (s.comp_threshold + law.threshold_offset);
                    let target = law.slope * softplus(o, law.knee);
                    self.gr1 += (if target > self.gr1 { ca } else { cr1 }) * (target - self.gr1);
                    self.gr += (if target > self.gr { ca } else { cr }) * (target - self.gr);
                    let gr_now = frac * self.gr1 + (1.0 - frac) * self.gr;
                    let g = db_to_gain(-gr_now);
                    self.yl = a * g;
                    self.yr = b * g;
                    if mixed {
                        let gm = db_to_gain(-gr_now * mix);
                        a *= gm;
                        b *= gm;
                    } else {
                        a = self.yl;
                        b = self.yr;
                    }
                    max_comp = max_comp.max((frac * self.gr1 + (1.0 - frac) * self.gr) as f32);
                }
                if s.model == 1 && s.vca {
                    a = self.vca_hp.process(vca_colour(a) as f32, 0) as f64;
                    b = self.vca_hp.process(vca_colour(b) as f32, 1) as f64;
                }
                a *= makeup;
                b *= makeup;
                if !s.dynamics_after_eq && !eq_sc {
                    if !s.filters_before_dynamics {
                        self.run_filters(&mut a, &mut b);
                    }
                    if s.eq_on {
                        self.run_eq(&mut a, &mut b);
                    }
                }
                if hiss > 0.0 {
                    a += hiss * gauss(&mut self.noise[0]);
                    b += hiss * gauss(&mut self.noise[1]);
                }
                if s.k4g {
                    a = a.clamp(-t::PINKCEILING, t::PINKCEILING);
                    b = b.clamp(-t::PINKCEILING, t::PINKCEILING);
                }
                l[i] = (a * out_g) as f32;
                r[i] = (b * out_g) as f32;
            }
            self.last_comp = max_comp;
            self.last_gate = max_gate;
        }

        pub fn comp_reduction_db(&self) -> f32 {
            self.last_comp
        }
        pub fn gate_reduction_db(&self) -> f32 {
            self.last_gate
        }
    }

}

// The split-band de-esser, the single-vocal de-esser and the opto leveler are already ported in
// `lynx-dsp` (`voicematch::{deesser, vocalds, opto}`, incl. the round-190 revisions); re-exported
// here so this crate carries the whole VoiceMatch surface without a second copy.
pub use lynx_dsp::voicematch::{deesser, opto, vocalds};

// ---------------------------------------------------------------------------------------------
// programme compressor (+ the round-190mg Renaissance law)

pub mod progcomp {
    use super::*;
    use crate::voice_match_tables2 as t2;

    const THR_OFFSET: f64 = -2.8056;
    const KNEE_DB: f64 = 21.7431;
    const RATIO_SCALE: f64 = 1.3191;
    const ATTACK_SCALE: f64 = 2.1395;
    const FAST_RELEASE_MS: f64 = 24.5151;
    const SLOW_CHARGE_MS: f64 = 222.5718;
    const SLOW_RATE: f64 = 3.8413;
    const SLOW_SHAPE: f64 = -1.1528;
    const DETECTOR_RELEASE_MS: f64 = 9.2761;

    pub fn measured_static_delta(ratio: f64, over: f64) -> f64 {
        let nr = t2::RCSTATICRATIOS.len();
        let nc = t2::RCSTATICDELTA[0].len();
        if ratio <= 1.0 || over <= t2::RCSTATICOVER0 {
            return 0.0;
        }
        let c = ((over - t2::RCSTATICOVER0) / t2::RCSTATICSTEP).min((nc - 1) as f64);
        let c0 = (c as usize).min(nc - 2);
        let cf = c - c0 as f64;
        let at = |k: usize| t2::RCSTATICDELTA[k][c0] + (t2::RCSTATICDELTA[k][c0 + 1] - t2::RCSTATICDELTA[k][c0]) * cf;
        let lr = ratio.ln();
        if lr <= t2::RCSTATICRATIOS[0].ln() {
            return at(0) * lr / t2::RCSTATICRATIOS[0].ln();
        }
        for k in 0..nr - 1 {
            if lr <= t2::RCSTATICRATIOS[k + 1].ln() {
                let f = (lr - t2::RCSTATICRATIOS[k].ln())
                    / (t2::RCSTATICRATIOS[k + 1].ln() - t2::RCSTATICRATIOS[k].ln());
                return at(k) + (at(k + 1) - at(k)) * f;
            }
        }
        at(nr - 1)
    }

    #[derive(Clone, Copy, Debug)]
    pub struct Settings {
        pub threshold_db: f64,
        pub ratio: f64,
        pub attack_ms: f64,
        pub release_ms: f64,
        pub gain_db: f64,
        pub mix: f64,
        pub trim_db: f64,
        pub manual: bool,
        pub opto: bool,
        pub smooth: bool,
        pub measured_static: bool,
    }
    impl Default for Settings {
        fn default() -> Self {
            Self {
                threshold_db: -15.0,
                ratio: 3.0,
                attack_ms: 0.5,
                release_ms: 160.0,
                gain_db: 0.0,
                mix: 1.0,
                trim_db: 0.0,
                manual: false,
                opto: false,
                smooth: false,
                measured_static: false,
            }
        }
    }

    pub const LOOKAHEAD: i32 = 64;

    pub struct Compressor {
        sr: f64,
        delay_len: usize,
        pos: usize,
        dl: [f32; 1024],
        dr: [f32; 1024],
        env: f64,
        grf: f64,
        grs: f64,
        last: f32,
        change: f32,
    }
    impl Default for Compressor {
        fn default() -> Self {
            Self::new()
        }
    }
    impl Compressor {
        pub fn new() -> Self {
            Self {
                sr: 48000.0,
                delay_len: 64,
                pos: 0,
                dl: [0.0; 1024],
                dr: [0.0; 1024],
                env: 0.0,
                grf: 0.0,
                grs: 0.0,
                last: 0.0,
                change: 0.0,
            }
        }
        pub fn prepare(&mut self, sample_rate: f64) {
            self.sr = sample_rate;
            self.delay_len = ((LOOKAHEAD as f64 * sample_rate / 48000.0).round() as i32)
                .clamp(1, 1023) as usize;
            self.reset();
        }
        pub fn reset(&mut self) {
            self.dl = [0.0; 1024];
            self.dr = [0.0; 1024];
            self.pos = 0;
            self.env = 0.0;
            self.grf = 0.0;
            self.grs = 0.0;
        }
        pub fn latency(&self) -> usize {
            self.delay_len
        }
        pub fn reduction_db(&self) -> f32 {
            self.last
        }
        pub fn change_db(&self) -> f32 {
            self.change
        }
        pub fn process(&mut self, l: &mut [f32], r: &mut [f32], n: usize, s: &Settings) {
            let t = s.threshold_db + THR_OFFSET;
            let ratio_eff = 1.0 + (s.ratio.max(1.0) - 1.0)
                * (if s.smooth && !s.measured_static { 1.0 } else { RATIO_SCALE });
            let w = KNEE_DB;
            let aa = coef_ms(s.attack_ms.max(0.01) * ATTACK_SCALE, self.sr);
            let sc = coef_ms(SLOW_CHARGE_MS, self.sr);
            let fr = coef_ms(if s.manual { s.release_ms.max(1.0) } else { FAST_RELEASE_MS }, self.sr);
            let shape = if s.opto { -SLOW_SHAPE } else { SLOW_SHAPE };
            let dr = coef_ms(DETECTOR_RELEASE_MS, self.sr);
            let rel_k = 160.0 / s.release_ms.max(1.0);
            let dt = 1.0 / self.sr;
            let makeup = s.gain_db;
            let trim = db_to_gain(s.trim_db);
            let expand = s.ratio < 0.999;
            let mut exp_slope = 0.0;
            if expand {
                let v = 0.625 + 0.375 * (s.ratio.max(0.5)).ln() / (0.5f64).ln();
                const AT: [f64; 4] = [0.625, 0.68, 0.75, 1.0];
                const SL: [f64; 4] = [0.0, 0.179, 0.403, 0.902];
                let mut k = 0;
                while k < 2 && v > AT[k + 1] {
                    k += 1;
                }
                exp_slope = SL[k]
                    + (SL[k + 1] - SL[k]) * ((v - AT[k]) / (AT[k + 1] - AT[k])).clamp(0.0, 1.0);
            }
            let te = s.threshold_db - 2.28;
            let we = 4.55;
            let nn = self.dl.len();
            let corrected = s.measured_static && !expand && s.ratio > 1.0;
            let mut max_gr = 0.0f64;
            let mut extreme = 0.0f64;
            for i in 0..n {
                let a = (l[i] as f64).abs().max((r[i] as f64).abs());
                self.env = if a > self.env { a } else { self.env + dr * (a - self.env) };
                let x = gain_to_db(self.env);
                let o = x - t;
                if expand {
                    let oe = x - te;
                    let b = if 2.0 * oe < -we {
                        0.0
                    } else if (2.0 * oe).abs() <= we {
                        exp_slope * (oe + we / 2.0) * (oe + we / 2.0) / (2.0 * we)
                    } else {
                        exp_slope * oe
                    };
                    self.grf += (if -b < self.grf { aa } else { fr }) * (-b - self.grf);
                    self.grs = 0.0;
                } else {
                    let y = if 2.0 * o < -w {
                        x
                    } else if (2.0 * o).abs() <= w {
                        x + (1.0 / ratio_eff - 1.0) * (o + w / 2.0) * (o + w / 2.0) / (2.0 * w)
                    } else {
                        t + o / ratio_eff
                    };
                    let target = (x - y
                        - (if corrected {
                            measured_static_delta(s.ratio, x - s.threshold_db)
                        } else {
                            0.0
                        }))
                    .max(0.0);
                    self.grf += (if target > self.grf { aa } else { fr }) * (target - self.grf);
                    if s.manual {
                        self.grs = 0.0;
                    } else if self.grf > self.grs {
                        self.grs += sc * (self.grf - self.grs);
                    } else {
                        let mut gs = db_to_gain(-self.grs);
                        gs += SLOW_RATE * rel_k * (1.0 + shape * (1.0 - gs)) * dt;
                        self.grs = if gs >= 1.0 { 0.0 } else { -gain_to_db(gs) };
                        self.grs = self.grs.max(self.grf);
                    }
                }
                let gr = if expand { self.grf } else { self.grf.max(self.grs) };
                max_gr = max_gr.max(gr);
                if gr.abs() > extreme.abs() {
                    extreme = gr;
                }
                let g = (db_to_gain(makeup - gr) * s.mix + (1.0 - s.mix)) * trim;
                self.dl[self.pos] = l[i];
                self.dr[self.pos] = r[i];
                let rd = if self.pos >= self.delay_len {
                    self.pos - self.delay_len
                } else {
                    self.pos + nn - self.delay_len
                };
                l[i] = (self.dl[rd] as f64 * g) as f32;
                r[i] = (self.dr[rd] as f64 * g) as f32;
                self.pos += 1;
                if self.pos == nn {
                    self.pos = 0;
                }
            }
            self.last = max_gr as f32;
            self.change = (-extreme) as f32;
        }
    }

    // ---- Renaissance law (round 190mg/190mt) ----
    const REN_F0: f64 = 0.00615309;
    const REN_F1: f64 = -2.99994666;
    const REN_F2: f64 = 0.43417198;
    const REN_F3: f64 = 0.00620109;
    const REN_E0: f64 = 5.5452;
    const REN_S0: f64 = 25.0;
    const REN_S1: f64 = 20.0;
    const REN_BEND_COMP: f64 = 1.5;
    const REN_BEND_EXP: f64 = 1.25;
    const REN_ATTACK_K: f64 = 1.0;
    const REN_RELEASE_K: f64 = 0.9998;
    const REN_PDR_ARC: f64 = 0.003911;
    const REN_PDR_MANUAL: f64 = 0.0003532;
    const REN_PDR_OFFSET: f64 = 0.003941;
    const REN_SLOW_FALL_MS: f64 = 149.58;
    const REN_SLOW_RISE_MS: f64 = 56.24;
    const REN_RELEASE_FLOOR_MS: f64 = 0.002;
    const REN_SHAPE_POW: f64 = 4.0;
    const REN_SHAPE_EXP: f64 = 4.0;
    const REN_LIMIT_MS: f64 = 1.5;
    const REN_LIMIT_MANUAL: f64 = 5.0;
    const REN_LIMIT_MAX: f64 = 16.0;
    const REN_MIX_MS: f64 = 10.0;
    const REN_ALLPASS_HZ: [f64; 3] = [49.50, 130.74, 280.18];
    const REN_BOX_SHARE: f64 = 0.42;
    const REN_FIX: f64 = 1073741824.0;

    fn ren_coef(ms: f64, sr: f64) -> f64 {
        if ms <= 0.0 { 0.0 } else { (-1000.0 / (ms * sr)).exp() }
    }

    pub fn ren_floor(ratio: f64) -> f64 {
        if ratio < 1.0 {
            return (REN_E0 * (1.0 - ratio.max(0.5))).exp();
        }
        let u = ratio.ln();
        ((REN_F0 + REN_F1 * u + REN_F2 * u * u).exp() - REN_F3).max(0.0)
    }
    pub fn ren_shift_db(ratio: f64) -> f64 {
        (REN_S0 - REN_S1 * ratio).max(0.0)
    }
    pub fn ren_static_gain(x: f64, threshold_db: f64, ratio: f64) -> f64 {
        let a = ren_floor(ratio);
        let c = if a < 1.0 { REN_BEND_COMP } else { REN_BEND_EXP };
        let mut g = 1.0 / (1.0 + x / db_to_gain(threshold_db + ren_shift_db(ratio)));
        g = (g + c * g * g * (1.0 - g)).min(1.0);
        (1.0 - a) * g + a
    }

    #[derive(Clone, Copy, Debug)]
    pub struct RenSettings {
        pub threshold_db: f64,
        pub ratio: f64,
        pub attack_ms: f64,
        pub release_ms: f64,
        pub gain_db: f64,
        pub mix: f64,
        pub trim_db: f64,
        pub manual: bool,
        pub opto: bool,
        pub smooth: bool,
        pub limiter: bool,
        pub vox_curve: bool,
    }
    impl Default for RenSettings {
        fn default() -> Self {
            Self {
                threshold_db: 0.0,
                ratio: 1.0,
                attack_ms: 16.0,
                release_ms: 160.0,
                gain_db: 0.0,
                mix: 1.0,
                trim_db: 0.0,
                manual: false,
                opto: false,
                smooth: false,
                limiter: true,
                vox_curve: false,
            }
        }
    }

    pub struct Renaissance {
        sr: f64,
        win: usize,
        box_a: usize,
        box_b: usize,
        apc: [f64; 3],
        apx: [[f64; 3]; 2],
        apy: [[f64; 3]; 2],
        qv: [f64; 512],
        qi: [i32; 512],
        qh: i32,
        qt: i32,
        n0: i32,
        s: f64,
        q: f64,
        lim: f64,
        b1: [i64; 512],
        b2: [i64; 512],
        sum1: i64,
        sum2: i64,
        p1: usize,
        p2: usize,
        dl: [f32; 512],
        dr: [f32; 512],
        dp: usize,
        wet_g: f64,
        dry_g: f64,
        started: bool,
        rel_t: [f64; 256],
        pdr_t: [f64; 256],
        t_release: f64,
        t_mode: i32,
        last: f32,
        change: f32,
    }
    impl Default for Renaissance {
        fn default() -> Self {
            Self::new()
        }
    }
    impl Renaissance {
        pub fn new() -> Self {
            Self {
                sr: 48000.0,
                win: 64,
                box_a: 27,
                box_b: 38,
                apc: [0.0; 3],
                apx: [[0.0; 3]; 2],
                apy: [[0.0; 3]; 2],
                qv: [0.0; 512],
                qi: [0; 512],
                qh: 0,
                qt: 0,
                n0: 0,
                s: 1.0,
                q: 1.0,
                lim: REN_LIMIT_MAX,
                b1: [0; 512],
                b2: [0; 512],
                sum1: 0,
                sum2: 0,
                p1: 0,
                p2: 0,
                dl: [0.0; 512],
                dr: [0.0; 512],
                dp: 0,
                wet_g: 1.0,
                dry_g: 0.0,
                started: false,
                rel_t: [0.0; 256],
                pdr_t: [0.0; 256],
                t_release: -1.0,
                t_mode: -1,
                last: 0.0,
                change: 0.0,
            }
        }
        pub fn window_for(sample_rate: f64) -> usize {
            if sample_rate < 64000.0 {
                64
            } else if sample_rate < 128000.0 {
                128
            } else {
                256
            }
        }
        pub fn prepare(&mut self, sample_rate: f64) {
            self.sr = sample_rate;
            self.win = Self::window_for(sample_rate);
            self.box_a = (REN_BOX_SHARE * self.win as f64).round() as usize;
            self.box_b = self.win + 1 - self.box_a;
            for k in 0..3 {
                let t = (PI * REN_ALLPASS_HZ[k].min(0.45 * sample_rate) / sample_rate).tan();
                self.apc[k] = (t - 1.0) / (t + 1.0);
            }
            self.t_release = -1.0;
            self.reset();
        }
        pub fn reset(&mut self) {
            self.apx = [[0.0; 3]; 2];
            self.apy = [[0.0; 3]; 2];
            self.qh = 0;
            self.qt = 0;
            self.n0 = 0;
            self.s = 1.0;
            self.q = 1.0;
            self.lim = REN_LIMIT_MAX;
            let fix = REN_FIX as i64;
            self.b1 = [fix; 512];
            self.b2 = [fix; 512];
            self.sum1 = fix * self.box_a as i64;
            self.sum2 = fix * self.box_b as i64;
            self.p1 = 0;
            self.p2 = 0;
            self.dl = [0.0; 512];
            self.dr = [0.0; 512];
            self.dp = 0;
            self.started = false;
            self.last = 0.0;
            self.change = 0.0;
        }
        pub fn latency(&self) -> usize {
            self.win
        }
        pub fn reduction_db(&self) -> f32 {
            self.last
        }
        pub fn change_db(&self) -> f32 {
            self.change
        }
        pub fn process(&mut self, l: &mut [f32], r: &mut [f32], n: usize, st: &RenSettings) {
            let opto = st.opto || st.vox_curve;
            let mode = (if st.manual { 1 } else { 0 }) | (if opto { 2 } else { 0 });
            if st.release_ms != self.t_release || mode != self.t_mode {
                self.t_release = st.release_ms;
                self.t_mode = mode;
                let d = if st.manual { REN_PDR_MANUAL } else { REN_PDR_ARC };
                for k in 0..256 {
                    let v = if opto { 1.0 - k as f64 / 256.0 } else { k as f64 / 256.0 };
                    let tau = (st.release_ms.max(1.0) * REN_RELEASE_K
                        * (1.0 - v.powf(REN_SHAPE_POW)).powf(REN_SHAPE_EXP))
                    .max(REN_RELEASE_FLOOR_MS);
                    self.pdr_t[k] = (-d / (k as f64 / 255.0 + REN_PDR_OFFSET)).exp2();
                    self.rel_t[k] = ren_coef(tau, self.sr) / self.pdr_t[k];
                }
            }
            let at = |u: f64| ((u * 255.0) as i32).clamp(0, 255) as usize;
            let ratio = st.ratio.clamp(0.5, 50.0);
            let a = if st.vox_curve { 0.0 } else { ren_floor(ratio) };
            let bend = if st.vox_curve {
                0.0
            } else if a < 1.0 {
                REN_BEND_COMP
            } else {
                REN_BEND_EXP
            };
            let inv_t = if st.vox_curve {
                1.0 / db_to_gain(st.threshold_db) - 0.1
            } else {
                1.0 / db_to_gain(st.threshold_db + ren_shift_db(ratio))
            };
            let ac = ren_coef(st.attack_ms.max(0.01) * REN_ATTACK_K, self.sr);
            let qf = ren_coef(REN_SLOW_FALL_MS, self.sr);
            let qr = ren_coef(REN_SLOW_RISE_MS, self.sr);
            let makeup = db_to_gain(st.gain_db);
            let ceiling = 1.0 / makeup;
            let lr = ren_coef(REN_LIMIT_MS * (if st.manual { REN_LIMIT_MANUAL } else { 1.0 }), self.sr);
            let mc = ren_coef(REN_MIX_MS, self.sr);
            let trim = db_to_gain(st.trim_db);
            let wet_t = trim * st.mix.clamp(0.0, 1.0);
            let dry_t = trim * (1.0 - st.mix.clamp(0.0, 1.0));
            if !self.started {
                self.wet_g = wet_t;
                self.dry_g = dry_t;
                self.started = true;
            }
            let nap = if st.smooth { 3 } else { 0 };
            let inv_b = 1.0 / self.box_b as f64;
            let mut min_g = 1e9f64;
            let mut max_g = 0.0f64;
            let win = self.win as i32;
            for i in 0..n {
                let inp = [l[i] as f64, r[i] as f64];
                let mut x = 0.0f64;
                for ch in 0..2 {
                    let v = inp[ch];
                    let mut m = v.abs();
                    for k in 0..nap {
                        let y = self.apc[k] * (v - self.apy[ch][k]) + self.apx[ch][k];
                        self.apx[ch][k] = v;
                        self.apy[ch][k] = y;
                        m = m.max(y.abs());
                    }
                    x = x.max(m);
                }
                while self.qt != self.qh
                    && self.qv[((self.qt - 1) & 511) as usize] <= x
                {
                    self.qt -= 1;
                }
                self.qv[(self.qt & 511) as usize] = x;
                self.qi[(self.qt & 511) as usize] = self.n0;
                self.qt += 1;
                if self.qi[(self.qh & 511) as usize] <= self.n0 - win {
                    self.qh += 1;
                }
                if self.qh >= 512 {
                    self.qh -= 512;
                    self.qt -= 512;
                }
                self.n0 += 1;
                if self.n0 >= (1 << 30) {
                    for k in self.qh..self.qt {
                        self.qi[(k & 511) as usize] -= 1 << 29;
                    }
                    self.n0 -= 1 << 29;
                }
                let peak = self.qv[(self.qh & 511) as usize];
                let lt = if peak * REN_LIMIT_MAX > ceiling {
                    if peak != 0.0 { ceiling / peak } else { REN_LIMIT_MAX }
                } else {
                    REN_LIMIT_MAX
                };
                self.lim = lt.min((self.lim - lt) * lr + lt);
                let mut g = 1.0 / (1.0 + peak * inv_t);
                g = (g + bend * g * g * (1.0 - g)).min(1.0);
                let co = if g < self.s {
                    ac
                } else {
                    self.rel_t[at(self.q)] * self.pdr_t[at(self.s.min(self.q))]
                };
                self.s = (self.s - g) * co + g;
                self.q = (self.q - self.s) * (if self.s < self.q { qf } else { qr }) + self.s;
                let big_g = ((1.0 - a) * self.s + a).min(if st.limiter { self.lim } else { 1e9 });
                let gi = (big_g.min(64.0) * REN_FIX).round() as i64;
                self.sum1 += gi - self.b1[self.p1];
                self.b1[self.p1] = gi;
                self.p1 += 1;
                if self.p1 == self.box_a {
                    self.p1 = 0;
                }
                let m1 = (self.sum1 as f64 / self.box_a as f64).round() as i64;
                self.sum2 += m1 - self.b2[self.p2];
                self.b2[self.p2] = m1;
                self.p2 += 1;
                if self.p2 == self.box_b {
                    self.p2 = 0;
                }
                let gs = self.sum2 as f64 * inv_b / REN_FIX;
                min_g = min_g.min(gs);
                max_g = max_g.max(gs);
                let xl = self.dl[self.dp];
                let xr = self.dr[self.dp];
                self.dl[self.dp] = l[i];
                self.dr[self.dp] = r[i];
                self.dp += 1;
                if self.dp == self.win {
                    self.dp = 0;
                }
                self.wet_g = (self.wet_g - wet_t) * mc + wet_t;
                self.dry_g = (self.dry_g - dry_t) * mc + dry_t;
                let w = makeup * gs * self.wet_g + self.dry_g;
                l[i] = (xl as f64 * w) as f32;
                r[i] = (xr as f64 * w) as f32;
            }
            let red_db = if min_g < 1.0 { -gain_to_db(min_g) } else { 0.0 };
            let boost_db = if max_g > 1.0 { gain_to_db(max_g) } else { 0.0 };
            self.last = red_db as f32;
            self.change = (if boost_db > red_db { boost_db } else { -red_db }) as f32;
        }
    }
}

// ---------------------------------------------------------------------------------------------
// modern console strip (ConsoleStrip2.inc)

pub mod strip2 {
    use super::*;
    use crate::voice_match_tables2 as t2;

    #[derive(Clone, Copy, Debug, PartialEq)]
    pub struct Settings {
        pub input_db: f64,
        pub output_db: f64,
        pub phase: bool,
        pub hp_hz: f64,
        pub lp_khz: f64,
        pub type_g: bool,
        pub lf_gain: f64,
        pub lf_hz: f64,
        pub lf_bell: bool,
        pub lmf_gain: f64,
        pub lmf_khz: f64,
        pub lmf_q: f64,
        pub hmf_gain: f64,
        pub hmf_khz: f64,
        pub hmf_q: f64,
        pub hf_gain: f64,
        pub hf_khz: f64,
        pub hf_bell: bool,
        pub eq_on: bool,
        pub comp_ratio: f64,
        pub comp_threshold: f64,
        pub comp_release: f64,
        pub comp_fast: bool,
        pub comp_peak: bool,
        pub auto_makeup: bool,
        pub makeup_offset_db: f64,
        pub comp_mix: f64,
        pub expander: bool,
        pub gate_fast: bool,
        pub gate_threshold: f64,
        pub gate_range: f64,
        pub gate_release: f64,
        pub gate_hold: f64,
        pub dyn_on: bool,
        pub dynamics_pre_eq: bool,
    }
    impl Default for Settings {
        fn default() -> Self {
            Self {
                input_db: 0.0,
                output_db: 0.0,
                phase: false,
                hp_hz: 0.0,
                lp_khz: 0.0,
                type_g: false,
                lf_gain: 0.0,
                lf_hz: 182.0,
                lf_bell: false,
                lmf_gain: 0.0,
                lmf_khz: 0.8,
                lmf_q: 1.5,
                hmf_gain: 0.0,
                hmf_khz: 2.45,
                hmf_q: 1.5,
                hf_gain: 0.0,
                hf_khz: 7.5,
                hf_bell: false,
                eq_on: true,
                comp_ratio: 1.0,
                comp_threshold: 10.0,
                comp_release: 0.1,
                comp_fast: false,
                comp_peak: false,
                auto_makeup: true,
                makeup_offset_db: 0.0,
                comp_mix: 1.0,
                expander: false,
                gate_fast: false,
                gate_threshold: 10.0,
                gate_range: 0.0,
                gate_release: 0.1,
                gate_hold: 0.25,
                dyn_on: true,
                dynamics_pre_eq: false,
            }
        }
    }

    fn locate(x: f64, grid: &[f64]) -> (usize, f64) {
        let n = grid.len();
        if x <= grid[0] {
            return (0, 0.0);
        }
        if x >= grid[n - 1] {
            return (n - 2, 1.0);
        }
        let mut i = 0;
        while i < n - 2 && x > grid[i + 1] {
            i += 1;
        }
        (i, (x - grid[i]) / (grid[i + 1] - grid[i]))
    }

    #[derive(Clone, Copy)]
    struct GainPos {
        i: usize,
        t: f64,
        scale: f64,
    }
    fn gain_pos(g: f64, grid: &[f64]) -> GainPos {
        let n = grid.len();
        let mut small = 0;
        while small < n && grid[small] < 0.0 {
            small += 1;
        }
        if g.abs() < grid[small] {
            let mut p = GainPos {
                i: if g >= 0.0 { small } else { small - 1 },
                t: 0.0,
                scale: g.abs() / grid[small],
            };
            if p.i >= n - 1 {
                p.i = n - 2;
                p.t = 1.0;
            }
            return p;
        }
        let (i, t) = locate(g, grid);
        GainPos { i, t, scale: 1.0 }
    }

    fn lookup2(tab: &[f32], ng: usize, stride: usize, fi: usize, ft: f64, gp: GainPos, k: usize) -> f64 {
        let at = |f: usize, g: usize| tab[(f * ng + g) * stride + k] as f64;
        let a = at(fi, gp.i) + gp.t * (at(fi, gp.i + 1) - at(fi, gp.i));
        let b = at(fi + 1, gp.i) + gp.t * (at(fi + 1, gp.i + 1) - at(fi, gp.i));
        a + ft * (b - a)
    }

    const K_LF_F: [f64; 5] = [40.0, 100.0, 182.0, 400.0, 600.0];
    const K_HF_F: [f64; 5] = [1500.0, 3000.0, 7500.0, 12000.0, 22000.0];
    const K_LF_G: [f64; 6] = [-16.5, -8.0, -3.0, 3.0, 8.0, 16.5];
    const K_HF_G: [f64; 6] = [-20.0, -8.0, -3.0, 3.0, 8.0, 20.0];
    const K_LMF_F: [f64; 5] = [200.0, 500.0, 800.0, 1200.0, 2000.0];
    const K_HMF_F: [f64; 5] = [600.0, 1500.0, 2450.0, 4000.0, 7000.0];
    const K_MID_Q: [f64; 5] = [0.5, 1.0, 1.5, 2.0, 2.5];
    const K_MID_Q3: [f64; 3] = [0.5, 1.5, 2.5];
    const K_MID_G: [f64; 8] = [-20.0, -12.0, -6.0, -3.0, 3.0, 6.0, 12.0, 20.0];
    const K_HP_DIAL: [f64; 7] = [25.0, 40.0, 60.0, 100.0, 200.0, 350.0, 500.0];
    const K_HP_HZ: [f64; 7] = [18.1, 38.1, 74.0, 108.2, 224.8, 379.0, 478.0];
    const K_LP_DIAL: [f64; 5] = [3.0, 5.0, 8.0, 12.0, 20.0];
    const K_LP_HZ: [f64; 5] = [3418.8, 4308.2, 8676.2, 13313.6, 23900.0];

    fn table_interp(x: f64, xs: &[f64], ys: &[f64], log_y: bool) -> f64 {
        let lx: Vec<f64> = xs.iter().map(|v| v.ln()).collect();
        let ly: Vec<f64> = ys.iter().map(|v| if log_y { v.ln() } else { *v }).collect();
        let v = x.max(1e-9).ln();
        if v < lx[0] {
            return ys[0] / xs[0] * x;
        }
        let (i, t) = locate(v, &lx);
        let y = ly[i] + t * (ly[i + 1] - ly[i]);
        if log_y { y.exp() } else { y }
    }

    fn peaking(q: &mut Biquad, sr: f64, f0: f64, qq: f64, g: f64) {
        let f0 = f0.min(0.47 * sr);
        let a = 10f64.powf(g / 40.0);
        let w = 2.0 * PI * f0 / sr;
        let cw = w.cos();
        let al = w.sin() / (2.0 * qq);
        q.set(1.0 + al * a, -2.0 * cw, 1.0 - al * a, 1.0 + al / a, -2.0 * cw, 1.0 - al / a);
    }

    fn shelf1(q: &mut Biquad, sr: f64, fc: f64, g: f64, high: bool) {
        let big_g = db_to_gain(g);
        let k = (PI * fc.min(0.47 * sr) / sr).tan();
        let (b0, b1, a0, a1) = if !high {
            if big_g >= 1.0 {
                (k * big_g + 1.0, k * big_g - 1.0, k + 1.0, k - 1.0)
            } else {
                (k + 1.0, k - 1.0, k / big_g + 1.0, k / big_g - 1.0)
            }
        } else if big_g >= 1.0 {
            (big_g + k, k - big_g, 1.0 + k, k - 1.0)
        } else {
            (1.0 + k, k - 1.0, 1.0 / big_g + k, k - 1.0 / big_g)
        };
        q.set(b0, b1, 0.0, a0, a1, 0.0);
    }

    fn shelf2(q: &mut Biquad, sr: f64, fp: f64, qz: f64, qp: f64, g: f64, high: bool) {
        let big_g = db_to_gain(g);
        let wp = (PI * fp.min(0.47 * sr) / sr).tan();
        let wz = if high { wp / big_g.sqrt() } else { wp * big_g.sqrt() };
        let k = if high { (wp * wp) / (wz * wz) } else { 1.0 };
        q.set(
            k * (1.0 + wz / qz + wz * wz),
            k * (2.0 * wz * wz - 2.0),
            k * (1.0 - wz / qz + wz * wz),
            1.0 + wp / qp + wp * wp,
            2.0 * wp * wp - 2.0,
            1.0 - wp / qp + wp * wp,
        );
    }

    fn shelf_or_bell(q: &mut Biquad, sr: f64, s: &Settings, high: bool) -> bool {
        let g = if high { s.hf_gain } else { s.lf_gain };
        if g.abs() < 0.05 {
            return false;
        }
        let fd = if high { s.hf_khz * 1000.0 } else { s.lf_hz };
        let fs: &[f64] = if high { &K_HF_F } else { &K_LF_F };
        let gs: &[f64] = if high { &K_HF_G } else { &K_LF_G };
        let lf: Vec<f64> = fs.iter().map(|v| v.ln()).collect();
        let (fi, ft) = locate(fd.ln(), &lf);
        let gp = gain_pos(g, gs);
        let bell = if high { s.hf_bell } else { s.lf_bell };
        if bell {
            let tab: &[f32] = if s.type_g {
                if high { &t2::KGHFBELL } else { &t2::KGLFBELL }
            } else if high {
                &t2::KEHFBELL
            } else {
                &t2::KELFBELL
            };
            peaking(
                q,
                sr,
                fd * lookup2(tab, 6, 3, fi, ft, gp, 0),
                lookup2(tab, 6, 3, fi, ft, gp, 1),
                gp.scale * lookup2(tab, 6, 3, fi, ft, gp, 2),
            );
        } else if !s.type_g {
            let tab: &[f32] = if high { &t2::KEHFSHELF } else { &t2::KELFSHELF };
            shelf1(
                q,
                sr,
                fd * lookup2(tab, 6, 2, fi, ft, gp, 0),
                gp.scale * lookup2(tab, 6, 2, fi, ft, gp, 1),
                high,
            );
        } else {
            let tab: &[f32] = if high { &t2::KGHFSHELF } else { &t2::KGLFSHELF };
            shelf2(
                q,
                sr,
                fd * lookup2(tab, 6, 4, fi, ft, gp, 0),
                lookup2(tab, 6, 4, fi, ft, gp, 1),
                lookup2(tab, 6, 4, fi, ft, gp, 2),
                gp.scale * lookup2(tab, 6, 4, fi, ft, gp, 3),
                high,
            );
        }
        true
    }

    fn mid_bell(q: &mut Biquad, sr: f64, s: &Settings, high: bool) -> bool {
        let g = if high { s.hmf_gain } else { s.lmf_gain };
        if g.abs() < 0.05 {
            return false;
        }
        let fd = (if high { s.hmf_khz } else { s.lmf_khz }) * 1000.0;
        let qd = (if high { s.hmf_q } else { s.lmf_q }).clamp(0.5, 2.5);
        let fs: &[f64] = if high { &K_HMF_F } else { &K_LMF_F };
        let grid: &[f32] = if s.type_g {
            if high { &t2::KGHMFGRID } else { &t2::KGLMFGRID }
        } else if high {
            &t2::KEHMFGRID
        } else {
            &t2::KELMFGRID
        };
        let gain: &[f32] = if s.type_g {
            if high { &t2::KGHMFGAIN } else { &t2::KGLMFGAIN }
        } else if high {
            &t2::KEHMFGAIN
        } else {
            &t2::KELMFGAIN
        };
        let lf: Vec<f64> = fs.iter().map(|v| v.ln()).collect();
        let (fi, ft) = locate(fd.ln(), &lf);
        let (qi, qt) = locate(qd, &K_MID_Q);
        let (q3, q3t) = locate(qd, &K_MID_Q3);
        let qp = GainPos { i: qi, t: qt, scale: 1.0 };
        let f12 = lookup2(grid, 5, 2, fi, ft, qp, 0);
        let q12 = lookup2(grid, 5, 2, fi, ft, qp, 1);
        let gp = gain_pos(g, &K_MID_G);
        let gt = |k: usize, p: GainPos| -> f64 {
            let at = |qq: usize, gg: usize| gain[(qq * 8 + gg) * 3 + k] as f64;
            let a = at(q3, p.i) + p.t * (at(q3, p.i + 1) - at(q3, p.i));
            let b = at(q3 + 1, p.i) + p.t * (at(q3 + 1, p.i + 1) - at(q3, p.i));
            a + q3t * (b - a)
        };
        let at12 = GainPos { i: 6, t: 0.0, scale: 1.0 };
        let fr = f12 * gt(0, gp) / gt(0, at12);
        let qq = q12 * gt(1, gp) / gt(1, at12);
        peaking(q, sr, fd * fr, qq, gp.scale * gt(2, gp));
        true
    }

    struct Design {
        hp1: Biquad,
        hp2: Biquad,
        lp: Biquad,
        bands: [Biquad; 4],
        hp_on: bool,
        lp_on: bool,
        band_on: [bool; 4],
    }
    // names in tables2 are upper-cased by the generator (KEHMFGain -> KEHMFGAIN handled above)

    impl Design {
        fn make(s: &Settings, sr: f64) -> Self {
            let mut d = Self {
                hp1: Biquad::new(),
                hp2: Biquad::new(),
                lp: Biquad::new(),
                bands: [Biquad::new(); 4],
                hp_on: s.hp_hz >= 20.5,
                lp_on: false,
                band_on: [false; 4],
            };
            if d.hp_on {
                let fc = table_interp(s.hp_hz, &K_HP_DIAL, &K_HP_HZ, true);
                let k = (PI * fc / sr).tan();
                d.hp1.set(1.0, -1.0, 0.0, 1.0 + k, k - 1.0, 0.0);
                let w = 2.0 * PI * fc * 0.996 / sr;
                let cw = w.cos();
                let al = w.sin() / 2.0;
                d.hp2.set((1.0 + cw) / 2.0, -(1.0 + cw), (1.0 + cw) / 2.0, 1.0 + al, -2.0 * cw, 1.0 - al);
            }
            let lp_hz = if s.lp_khz > 0.0 && s.lp_khz < 27.6 {
                table_interp(s.lp_khz, &K_LP_DIAL, &K_LP_HZ, true)
            } else {
                0.0
            };
            d.lp_on = lp_hz > 0.0 && lp_hz < 0.45 * sr;
            if d.lp_on {
                let w = 2.0 * PI * lp_hz / sr;
                let cw = w.cos();
                let al = w.sin() / (2.0 * 0.706);
                d.lp.set((1.0 - cw) / 2.0, 1.0 - cw, (1.0 - cw) / 2.0, 1.0 + al, -2.0 * cw, 1.0 - al);
            }
            d.band_on[0] = s.eq_on && shelf_or_bell(&mut d.bands[0], sr, s, false);
            d.band_on[1] = s.eq_on && mid_bell(&mut d.bands[1], sr, s, false);
            d.band_on[2] = s.eq_on && mid_bell(&mut d.bands[2], sr, s, true);
            d.band_on[3] = s.eq_on && shelf_or_bell(&mut d.bands[3], sr, s, true);
            d
        }
    }

    fn soft(o: f64, k: f64) -> f64 {
        if o > 30.0 * k { o } else { k * (o / k).exp().ln_1p() }
    }

    fn peak_slope(ratio: f64) -> f64 {
        const INV: [f64; 5] = [0.0, 0.1, 0.25, 0.5, 1.0];
        const SL: [f64; 5] = [1.0, 0.88, 0.753, 0.593, 0.0];
        let x = if ratio >= 1e6 { 0.0 } else { 1.0 / ratio.max(1.0) };
        let (i, t) = locate(x, &INV);
        SL[i] + t * (SL[i + 1] - SL[i])
    }

    pub fn makeup_db(s: &Settings) -> f64 {
        if !s.auto_makeup || s.comp_ratio <= 1.0005 {
            return 0.0;
        }
        (5.0 / 6.0) * peak_slope(s.comp_ratio) * (3.0 - s.comp_threshold).max(0.0) + s.makeup_offset_db
    }

    pub fn comp_static_db(s: &Settings, input_db: f64) -> f64 {
        if s.comp_ratio <= 1.0005 {
            return input_db;
        }
        let u = (-s.comp_threshold / 15.0).clamp(-0.7, 1.4);
        let slope = peak_slope(s.comp_ratio) * (if s.comp_peak { 1.0 } else { 1.135 + 0.03 * u });
        let thr = s.comp_threshold + (if s.comp_peak { -17.9 } else { -13.5 + 0.5 * u });
        let knee = if s.comp_peak { 0.06 } else { (0.68 + 0.82 * u).max(0.1) };
        input_db - slope * soft(input_db - thr, knee) + makeup_db(s)
    }

    pub fn response_db(s: &Settings, sample_rate: f64, hz: f64) -> f64 {
        let d = Design::make(s, sample_rate);
        let w = 2.0 * PI * hz / sample_rate;
        let mut m = 1.0;
        if d.hp_on {
            m *= biquad_magnitude(&d.hp1, w) * biquad_magnitude(&d.hp2, w);
        }
        if d.lp_on {
            m *= biquad_magnitude(&d.lp, w);
        }
        for k in 0..4 {
            if d.band_on[k] {
                m *= biquad_magnitude(&d.bands[k], w);
            }
        }
        gain_to_db(m)
    }

    pub struct Strip {
        sr: f64,
        designed: Settings,
        designed_once: bool,
        hp1: Biquad,
        hp2: Biquad,
        lp: Biquad,
        bands: [Biquad; 4],
        hp_on: bool,
        lp_on: bool,
        band_on: [bool; 4],
        env: f64,
        gr: f64,
        genv: f64,
        ggr: f64,
        hold_left: f64,
        gate_open: bool,
        last_comp: f32,
        last_gate: f32,
    }
    impl Default for Strip {
        fn default() -> Self {
            Self::new()
        }
    }
    impl Strip {
        pub fn new() -> Self {
            Self {
                sr: 48000.0,
                designed: Settings::default(),
                designed_once: false,
                hp1: Biquad::new(),
                hp2: Biquad::new(),
                lp: Biquad::new(),
                bands: [Biquad::new(); 4],
                hp_on: false,
                lp_on: false,
                band_on: [false; 4],
                env: 0.0,
                gr: 0.0,
                genv: 0.0,
                ggr: 0.0,
                hold_left: 0.0,
                gate_open: false,
                last_comp: 0.0,
                last_gate: 0.0,
            }
        }
        pub fn prepare(&mut self, sample_rate: f64) {
            self.sr = sample_rate;
            self.designed_once = false;
            self.reset();
        }
        pub fn reset(&mut self) {
            self.hp1.reset();
            self.hp2.reset();
            self.lp.reset();
            for b in &mut self.bands {
                b.reset();
            }
            self.env = 0.0;
            self.gr = 0.0;
            self.genv = 0.0;
            self.ggr = 0.0;
            self.hold_left = 0.0;
            self.gate_open = false;
        }
        fn design(&mut self, s: &Settings) {
            if self.designed_once && *s == self.designed {
                return;
            }
            self.designed = *s;
            self.designed_once = true;
            let d = Design::make(s, self.sr);
            fn copy(to: &mut Biquad, from: &Biquad) {
                to.b0 = from.b0;
                to.b1 = from.b1;
                to.b2 = from.b2;
                to.a1 = from.a1;
                to.a2 = from.a2;
            }
            copy(&mut self.hp1, &d.hp1);
            copy(&mut self.hp2, &d.hp2);
            copy(&mut self.lp, &d.lp);
            for k in 0..4 {
                copy(&mut self.bands[k], &d.bands[k]);
            }
            self.hp_on = d.hp_on;
            self.lp_on = d.lp_on;
            self.band_on = d.band_on;
        }
        fn run_eq(&mut self, a: &mut f64, b: &mut f64) {
            if self.hp_on {
                *a = self.hp2.process(self.hp1.process(*a as f32, 0), 0) as f64;
                *b = self.hp2.process(self.hp1.process(*b as f32, 1), 1) as f64;
            }
            if self.lp_on {
                *a = self.lp.process(*a as f32, 0) as f64;
                *b = self.lp.process(*b as f32, 1) as f64;
            }
            for k in 0..4 {
                if self.band_on[k] {
                    *a = self.bands[k].process(*a as f32, 0) as f64;
                    *b = self.bands[k].process(*b as f32, 1) as f64;
                }
            }
        }
        pub fn process(&mut self, l: &mut [f32], r: &mut [f32], n: usize, s: &Settings) {
            self.design(s);
            let in_g = db_to_gain(s.input_db);
            let out_g = db_to_gain(s.output_db) * (if s.phase { -1.0 } else { 1.0 });
            let comp_on = s.dyn_on && s.comp_ratio > 1.0005;
            let u = (-s.comp_threshold / 15.0).clamp(-0.7, 1.4);
            let slope = peak_slope(s.comp_ratio) * (if s.comp_peak { 1.0 } else { 1.135 + 0.03 * u });
            let thr = s.comp_threshold + (if s.comp_peak { -17.9 } else { -13.5 + 0.5 * u });
            let knee = if s.comp_peak { 0.06 } else { (0.68 + 0.82 * u).max(0.1) };
            let atk_ms = if s.comp_fast {
                (3.0 + 1.5 * u).max(2.0)
            } else {
                (35.0 + 18.0 * u).max(20.0)
            };
            let rel_ms = if s.comp_peak {
                (680.0 * s.comp_release - 63.0).max(5.0)
            } else {
                680.0 * s.comp_release
            };
            let ca = coef_ms(atk_ms, self.sr);
            let cr = coef_ms(rel_ms, self.sr);
            let da = coef_ms(
                if s.comp_peak {
                    if s.comp_fast { 0.04 } else { 0.001 }
                } else {
                    0.05
                },
                self.sr,
            );
            let dr = coef_ms(
                if s.comp_peak { 16.7 * peak_slope(s.comp_ratio) } else { 1.0 },
                self.sr,
            );
            let mix = s.comp_mix.clamp(0.0, 1.0);
            let makeup = if comp_on { db_to_gain(makeup_db(s)) } else { 1.0 };
            let gate_on = s.dyn_on && s.gate_range > 0.05;
            let g_range = 0.3976 * s.gate_range.max(0.0).powf(1.298);
            let gt = s.gate_threshold - 17.7;
            let ga = coef_ms(if s.gate_fast { 0.1 } else { 1.0 }, self.sr);
            let gd = coef_ms(10.0, self.sr);
            let g_slew = 8.4 / s.gate_release.max(0.05) / self.sr;
            let mut max_comp = 0.0f32;
            let mut max_gate = 0.0f32;
            for i in 0..n {
                let mut a = l[i] as f64 * in_g;
                let mut b = r[i] as f64 * in_g;
                if !s.dynamics_pre_eq {
                    self.run_eq(&mut a, &mut b);
                }
                if gate_on {
                    let lev = a.abs().max(b.abs());
                    self.genv = if lev > self.genv { lev } else { self.genv + gd * (lev - self.genv) };
                    let lev_db = gain_to_db(self.genv);
                    let target = if !s.expander {
                        if lev_db >= gt + 3.2 {
                            self.gate_open = true;
                            self.hold_left = s.gate_hold * self.sr;
                        } else if lev_db < gt - 1.3 && self.gate_open {
                            self.hold_left -= 1.0;
                            if self.hold_left <= 0.0 {
                                self.gate_open = false;
                            }
                        }
                        if self.gate_open { 0.0 } else { g_range }
                    } else {
                        g_range.min(0.86 * soft(gt - lev_db, 0.3))
                    };
                    if target < self.ggr {
                        self.ggr += ga * (target - self.ggr);
                    } else {
                        self.ggr = target.min(self.ggr + g_slew);
                    }
                    let g = db_to_gain(-self.ggr);
                    a *= g;
                    b *= g;
                    max_gate = max_gate.max(self.ggr as f32);
                }
                if comp_on {
                    let lev_db = if s.comp_peak {
                        let lev = a.abs().max(b.abs());
                        self.env += (if lev > self.env { da } else { dr }) * (lev - self.env);
                        gain_to_db(self.env)
                    } else {
                        let ms = 0.5 * (a * a + b * b);
                        self.env += (if ms > self.env { da } else { dr }) * (ms - self.env);
                        10.0 * self.env.max(1e-24).log10() + 3.0103
                    };
                    let target = slope * soft(lev_db - thr, knee);
                    self.gr += (if target > self.gr { ca } else { cr }) * (target - self.gr);
                    let g = db_to_gain(-self.gr) * makeup;
                    a = a * (1.0 - mix) + a * g * mix;
                    b = b * (1.0 - mix) + b * g * mix;
                    max_comp = max_comp.max(self.gr as f32);
                }
                if s.dynamics_pre_eq {
                    self.run_eq(&mut a, &mut b);
                }
                l[i] = (a * out_g) as f32;
                r[i] = (b * out_g) as f32;
            }
            self.last_comp = max_comp;
            self.last_gate = max_gate;
        }
        pub fn comp_reduction_db(&self) -> f32 {
            self.last_comp
        }
        pub fn gate_reduction_db(&self) -> f32 {
            self.last_gate
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tables_have_their_ranges() {
        assert_eq!(t::QTEXT.len(), 21);
        assert_eq!(t::LFLAWTEXT.len(), t::LFLAWLOGW.len());
        assert_eq!(t::HFFEAT.len(), 2 * 21 * t::HFNODELOGW.len() * 5);
        // the frequency grids are sorted
        assert!(t::LFNODELOGW.windows(2).all(|w| w[0] <= w[1]));
        assert!(t::HFNODELOGW.windows(2).all(|w| w[0] <= w[1]));
        // Q falls from the dial's low end to its high end
        assert!(t::QTEXT[0] > t::QTEXT[20]);
    }

    #[test]
    fn q_laws_are_inverses() {
        use echannel::*;
        for k in 0..=20 {
            let v = k as f64 / 20.0;
            let q = q_from_dial(v);
            let back = dial_from_q(q);
            assert!((back - v).abs() < 1e-6, "v {} q {} back {}", v, q, back);
        }
    }

    #[test]
    fn interp_hits_its_nodes() {
        let xs = [0.0f32, 1.0, 2.0];
        let ys = [1.0f32, 3.0, 5.0];
        assert_eq!(interp(&xs, &ys, -1.0), 1.0);
        assert_eq!(interp(&xs, &ys, 1.0), 3.0);
        assert_eq!(interp(&xs, &ys, 3.0), 5.0);
        assert!((interp(&xs, &ys, 0.5) - 2.0).abs() < 1e-12);
    }

    #[test]
    fn e_band_law_is_finite_and_shaped() {
        use echannel::*;
        let mut s = Settings::default();
        s.lf_gain = 6.0;
        s.lf_hz = 100.0;
        let mut n = [0.0; 3];
        let mut d = [0.0; 2];
        let wref = band_analog(0, &s, &mut n, &mut d).expect("a boosted band");
        assert!(wref > 0.0 && wref.is_finite());
        assert!(n.iter().chain(d.iter()).all(|v| v.is_finite()));
        let mut b = Biquad::new();
        bilinear(&n, &d, 2.0 * 48000.0, &mut b);
        let mag = biquad_magnitude(&b, 2.0 * PI * 100.0 / 48000.0);
        assert!(mag > 1.0, "boost at its frequency: {}", mag);
        s.lf_gain = 0.0;
        assert!(band_analog(0, &s, &mut n, &mut d).is_none());
    }

    #[test]
    fn rate_scale_is_one_at_reference() {
        use echannel::*;
        assert_eq!(rate_scale(0.3, 48000.0), 1.0);
        let s = rate_scale(0.3, 96000.0);
        assert!(s.is_finite() && s > 0.0);
    }

    #[test]
    fn k4_and_g_laws_shape_their_bands() {
        use echannel::*;
        let mut s = Settings::default();
        s.model = 1;
        s.lf_gain = 6.0;
        s.lf_hz = 100.0;
        let mut b = Biquad::new();
        assert!(band_biquad(0, &s, 48000.0, &mut b));
        let w = 2.0 * PI * 100.0 / 48000.0;
        assert!(biquad_magnitude(&b, w) > 1.0);
        s.model = 0;
        s.g_law = 1;
        let mut c = Biquad::new();
        assert!(band_biquad(0, &s, 48000.0, &mut c));
        assert!(biquad_magnitude(&c, w) > 1.0);
        let mut f1 = Biquad::new();
        let mut f2 = Biquad::new();
        s.hp_hz = 100.0;
        assert!(high_pass(&s, 48000.0, &mut f1, &mut f2));
        let mut lp = Biquad::new();
        s.lp_khz = 10.0;
        assert!(low_pass(&s, 48000.0, &mut lp));
    }

    #[test]
    fn response_is_finite_and_eq_matters() {
        use echannel::*;
        let mut s = Settings::default();
        s.eq_on = false;
        let flat = response_db(&s, 48000.0, 1000.0);
        s.eq_on = true;
        s.lf_gain = 9.0;
        s.lf_hz = 100.0;
        let boosted = response_db(&s, 48000.0, 100.0);
        assert!(flat.is_finite() && boosted.is_finite());
        assert!(boosted > flat);
    }

    #[test]
    fn g_tables_are_sorted_and_sized() {
        assert!(t::GLFHZ.windows(2).all(|w| w[0] < w[1]));
        assert!(t::GSHELFDB.windows(2).all(|w| w[0] < w[1]));
        assert_eq!(t::GLF.len(), t::GLFHZ.len() * t::GSHELFDB.len() * 5);
        assert_eq!(t::GLMF.len(), t::GLMFKHZ.len() * t::GBELLDB.len() * t::GBELLQ.len() * 5);
    }

    fn sine(n: usize, hz: f64, amp: f32) -> Vec<f32> {
        (0..n)
            .map(|i| (2.0 * PI * hz * i as f64 / 48000.0).sin() as f32 * amp)
            .collect()
    }

    #[test]
    fn channel_dynamics_reduce_a_loud_sine() {
        use echannel::*;
        for model in [0, 1] {
            let mut s = Settings::default();
            s.model = model;
            s.comp_threshold = -10.0;
            s.comp_ratio = 4.0;
            let mut ch = Channel::new();
            ch.prepare(48000.0);
            let mut l = sine(48000, 1000.0, 0.5);
            let mut r = l.clone();
            ch.process(&mut l, &mut r, 48000, &s);
            assert!(ch.comp_reduction_db() > 1.0, "model {} gr {}", model, ch.comp_reduction_db());
            let peak = l.iter().fold(0.0f32, |m, v| m.max(v.abs()));
            assert!(peak < 0.9 && peak > 0.0, "model {} peak {}", model, peak);
            // the static law agrees in sign: a loud sine comes out quieter than in
            let g = comp_static_gain_db(&s, -6.0);
            assert!(g < 0.0 && g.is_finite());
            assert!(comp_makeup_db(&s) >= 0.0);
            let mut flat_s = s;
            flat_s.comp_ratio = 1.0;
            assert_eq!(comp_makeup_db(&flat_s), 0.0);
        }
    }

    #[test]
    fn channel_gate_and_bypass_behave() {
        use echannel::*;
        let mut s = Settings::default();
        s.gate = true;
        s.exp_range = 20.0;
        s.exp_threshold = 0.0;
        let mut ch = Channel::new();
        ch.prepare(48000.0);
        let mut l = sine(4800, 1000.0, 0.001);
        let mut r = l.clone();
        ch.process(&mut l, &mut r, 4800, &s);
        assert!(ch.gate_reduction_db() > 1.0, "quiet signal gated: {}", ch.gate_reduction_db());
        // bypass (dyn off, flat EQ/filters) is identity up to the trims
        let mut s2 = Settings::default();
        s2.dyn_on = false;
        s2.eq_on = false;
        s2.hp_hz = 0.0;
        s2.lp_khz = 0.0;
        let inp = sine(64, 1000.0, 0.4);
        let mut l2 = inp.clone();
        let mut r2 = inp.clone();
        let mut ch2 = Channel::new();
        ch2.prepare(48000.0);
        ch2.process(&mut l2, &mut r2, 64, &s2);
        assert_eq!(l2, inp);
    }

    #[test]
    fn deesser_opto_vocalds_reexported_behave() {
        // split-band de-esser (lynx-dsp port): a loud 8 kHz sine is reduced, a quiet one is not
        let mut d = deesser::DeEsser::new();
        d.prepare(48000.0);
        let s = deesser::Settings::default();
        let mut l = sine(48000, 8000.0, 0.5);
        let mut r = l.clone();
        d.process(&mut l, &mut r, 48000, &s);
        assert!(d.reduction_db() > 0.5, "deesser gr {}", d.reduction_db());
        // opto: laws are monotone in the dials, and a loud tone is levelled down
        assert!(opto::makeup_db(80.0) > opto::makeup_db(20.0));
        assert!(opto::sensitivity_db(80.0, 50.0) < opto::sensitivity_db(40.0, 50.0));
        let mut lv = opto::Leveler::new();
        lv.prepare(48000.0);
        let os = opto::Settings { gain: 49.0, peak_reduction: 62.6, ..Default::default() };
        let mut l = sine(48000, 1000.0, 0.5);
        let mut r = l.clone();
        lv.process(&mut l, &mut r, 48000, &os);
        assert!(lv.reduction_db() > 0.5, "opto gr {}", lv.reduction_db());
        // vocal de-esser: reports its look-ahead latency and stays finite
        let mut v = vocalds::DeEsser::new();
        v.prepare(48000.0);
        assert!(v.latency_samples() > 0);
        let vs = vocalds::Settings::default();
        let mut l = sine(48000, 9000.0, 0.4);
        let mut r = l.clone();
        v.process(&mut l, &mut r, 48000, &vs);
        assert!(l.iter().all(|x| x.is_finite()));
    }

    #[test]
    fn progcomp_reduces_and_delays() {
        use progcomp::*;
        let mut c = Compressor::new();
        c.prepare(48000.0);
        assert_eq!(c.latency(), 64);
        let s = Settings { threshold_db: -20.0, ratio: 4.0, ..Default::default() };
        let mut l = sine(48000, 1000.0, 0.5);
        let first = l[0];
        let mut r = l.clone();
        c.process(&mut l, &mut r, 48000, &s);
        assert!(c.reduction_db() > 1.0, "gr {}", c.reduction_db());
        assert!(l.iter().all(|x| x.is_finite()));
        let _ = first;
        // expansion below 1:1 boosts: sign of change is the boost magnitude
        assert_eq!(measured_static_delta(1.0, 10.0), 0.0);
        assert_eq!(measured_static_delta(4.0, -20.0), 0.0);
        assert!(measured_static_delta(50.0, 30.0).is_finite());
    }

    #[test]
    fn renaissance_laws_and_process() {
        use progcomp::*;
        assert!(ren_floor(1.0) > 0.9 && ren_floor(1.0) <= 1.0 + 1e-9);
        assert!(ren_floor(50.0) < ren_floor(2.0));
        assert!(ren_floor(0.5) > 1.0, "expansion floor {}", ren_floor(0.5));
        assert_eq!(ren_shift_db(2.0), 0.0);
        assert!(ren_shift_db(0.5) > 0.0);
        let g = ren_static_gain(1.0, -20.0, 4.0);
        assert!(g > 0.0 && g < 1.0, "static gain {}", g);
        assert_eq!(Renaissance::window_for(44100.0), 64);
        assert_eq!(Renaissance::window_for(96000.0), 128);
        assert_eq!(Renaissance::window_for(192000.0), 256);
        let mut ren = Renaissance::new();
        ren.prepare(48000.0);
        assert_eq!(ren.latency(), 64);
        let st = RenSettings { threshold_db: -20.0, ratio: 4.0, ..Default::default() };
        let mut l = sine(48000, 1000.0, 0.5);
        let mut r = l.clone();
        ren.process(&mut l, &mut r, 48000, &st);
        assert!(ren.reduction_db() > 0.5, "ren gr {}", ren.reduction_db());
        assert!(l.iter().all(|x| x.is_finite()));
    }

    #[test]
    fn strip2_eq_dynamics_and_gate() {
        use strip2::*;
        let mut s = Settings::default();
        s.type_g = true;
        s.lf_gain = -12.0;
        s.lf_hz = 100.0;
        s.hf_gain = 10.0;
        s.hf_khz = 8.0;
        s.lmf_gain = 6.0;
        s.lmf_khz = 1.0;
        let lf_resp = response_db(&s, 48000.0, 100.0);
        let flat = response_db(&Settings::default(), 48000.0, 100.0);
        assert!(lf_resp < flat - 3.0, "{} vs {}", lf_resp, flat);
        assert!(response_db(&s, 48000.0, 8000.0) > flat);
        // compressor static: above threshold the output grows slower than the input
        s.comp_ratio = 4.0;
        s.comp_threshold = -10.0;
        let lo = comp_static_db(&s, -20.0);
        let hi = comp_static_db(&s, 0.0);
        assert!(hi - lo < 20.0 && hi - lo > 0.0, "{} {}", lo, hi);
        assert!(makeup_db(&s) >= 0.0);
        assert_eq!(makeup_db(&Settings::default()), 0.0);
        // process: loud sine reduced, gate closes on silence, bypass is identity
        let mut st = strip2::Strip::new();
        st.prepare(48000.0);
        let mut l = sine(48000, 1000.0, 0.5);
        let mut r = l.clone();
        st.process(&mut l, &mut r, 48000, &s);
        assert!(st.comp_reduction_db() > 0.5, "strip2 gr {}", st.comp_reduction_db());
        let mut gs = Settings::default();
        gs.gate_range = 20.0;
        gs.gate_threshold = 0.0;
        let mut st2 = strip2::Strip::new();
        st2.prepare(48000.0);
        let mut l = sine(4800, 1000.0, 0.001);
        let mut r = l.clone();
        st2.process(&mut l, &mut r, 4800, &gs);
        assert!(st2.gate_reduction_db() > 0.5, "gate gr {}", st2.gate_reduction_db());
        let inp = sine(64, 1000.0, 0.4);
        let mut l = inp.clone();
        let mut r = inp.clone();
        let mut st3 = strip2::Strip::new();
        st3.prepare(48000.0);
        st3.process(&mut l, &mut r, 64, &Settings::default());
        assert_eq!(l, inp);
    }

    // ---- tests/VoiceMatchTests123.inc (round 123 matched voicings), the slices that live in this
    // crate: the SSL E channel's EQ response and compressor stairs, the opto dial laws and the
    // de-esser's stairs. The substitute-slot translation itself is lynx-core-e's.

    /// Steady gain (dB) of `run` on a sine at `hz` / `db` dBFS peak, last 150 ms of 0.6 s
    /// (the C++ test's `sineGainDb`).
    fn sine_gain_db(hz: f64, db: f64, mut run: impl FnMut(&mut [f32], &mut [f32])) -> f64 {
        let n = (0.6 * 48000.0) as usize;
        let amp = 10f64.powf(db / 20.0) as f32;
        let mut l: Vec<f32> = (0..n).map(|i| amp * (2.0 * PI * hz * i as f64 / 48000.0).sin() as f32).collect();
        let x = l.clone();
        let mut r = l.clone();
        for off in (0..n).step_by(256) {
            let m = 256.min(n - off);
            run(&mut l[off..off + m], &mut r[off..off + m]);
        }
        let tail = n - (0.15 * 48000.0) as usize;
        let (ey, ex): (f64, f64) = (tail..n).map(|i| (l[i] as f64 * l[i] as f64, x[i] as f64 * x[i] as f64)).fold((0.0, 0.0), |(ey, ex), (a, b)| (ey + a, ex + b));
        10.0 * (ey / ex).log10()
    }

    #[test]
    fn ssl_e_channel_eq_response_matches_round123() {
        use echannel::*;
        // her SSL E state (the C++ test's `e`): EQ + filters, dynamics bypassed.
        let mut e = Settings::default();
        e.hp_hz = 116.0;
        e.lf_gain = -6.0;
        e.lf_hz = 60.0;
        e.lmf_gain = 0.0;
        e.lmf_khz = 0.5;
        e.lmf_q = 2.5;
        e.hmf_gain = 3.0;
        e.hmf_khz = 3.5;
        e.hmf_q = 1.5;
        e.hf_gain = 4.8;
        e.hf_khz = 10.16;
        const GOLDEN: [(f64, f64); 13] = [
            (40.0, -28.667), (60.0, -17.681), (100.0, -6.385), (150.0, -2.861), (300.0, -0.928),
            (1000.0, 0.311), (2000.0, 1.481), (3500.0, 3.960), (5000.0, 5.172), (8000.0, 4.828),
            (10160.0, 4.693), (14000.0, 4.387), (18000.0, 3.391),
        ];
        let mut worst = 0.0f64;
        for &(hz, want) in &GOLDEN {
            let got = response_db(&e, 48000.0, hz);
            worst = worst.max((got - want).abs());
            assert!((got - want).abs() < 0.08, "{} Hz: got {} want {}", hz, got, want);
        }
        assert!(worst < 0.08, "worst {}", worst);
        // the console's dial goldens from the same test
        assert!((q_from_dial(0.5) - 1.5).abs() < 1e-9);
        assert!((dial_from_q(2.0) - 0.3).abs() < 1e-9);
    }

    #[test]
    fn echannel_comp_stairs_match_round123() {
        use echannel::*;
        // her state through `consoleSettingsOf` with EQ off and no HPF (the C++ test zeroes
        // `eqOn` and `hpf` on the slot): threshold -1.3 dB, ratio 1.8, fast attack, 0.35 s release.
        let mut s = Settings::default();
        s.eq_on = false;
        s.hp_hz = 0.0;
        s.comp_threshold = -1.3;
        s.comp_ratio = 1.8;
        s.comp_release = 0.35;
        s.comp_fast = true;
        const STAIRS: [(f64, f64); 6] = [(-50.0, 0.879), (-26.0, 0.879), (-20.0, 0.610), (-14.0, -0.331), (-8.0, -1.702), (-2.0, -3.369)];
        for &(db, want) in &STAIRS {
            let mut ch = Channel::new();
            ch.prepare(48000.0);
            let got = sine_gain_db(1000.0, db, |l, r| ch.process(l, r, l.len(), &s));
            assert!((got - want).abs() < 0.15, "{} dBFS: got {} want {}", db, got, want);
        }
    }

    #[test]
    fn deesser_stairs_match_round123() {
        // her DeEsser state is exactly this crate's re-exported default (5506 Hz, -24.2 dB,
        // split band, no listen).
        let s = deesser::Settings::default();
        assert_eq!(s.hz, 5506.0);
        assert_eq!(s.threshold_db, -24.2);
        const STAIRS: [(f64, f64); 7] = [(-30.0, 0.0), (-22.0, 0.0), (-18.0, -1.414), (-14.0, -4.310), (-10.0, -6.775), (-6.0, -8.630), (-2.0, -9.832)];
        for &(db, want) in &STAIRS {
            let mut d = deesser::DeEsser::new();
            d.prepare(48000.0);
            let got = sine_gain_db(6000.0, db, |l, r| d.process(l, r, l.len(), &s));
            assert!((got - want).abs() < 0.2, "6 kHz {} dBFS: got {} want {}", db, got, want);
        }
        let mut d = deesser::DeEsser::new();
        d.prepare(48000.0);
        let got = sine_gain_db(1000.0, -2.0, |l, r| d.process(l, r, l.len(), &s));
        assert!(got.abs() < 0.05, "1 kHz passes untouched: {}", got);
    }

    #[test]
    fn opto_and_progcomp_laws_match_round123() {
        // exact points from `opto_and_program_compressor_voicings_round123`
        assert!((opto::makeup_db(80.0) - 33.68).abs() < 1e-9, "{}", opto::makeup_db(80.0));
        assert!((opto::sensitivity_db(80.0, 0.0) - (-34.05 + 24.78 + 6.15)).abs() < 1e-9, "{}", opto::sensitivity_db(80.0, 0.0));
        // the inverse law at the same node, and the programme compressor's look-ahead const
        assert!((opto::gain_for_makeup_db(33.68) - 80.0).abs() < 1e-9, "{}", opto::gain_for_makeup_db(33.68));
        assert_eq!(progcomp::LOOKAHEAD, 64);
    }

    // ---- tests/Parity190mgRenTests.inc (round 190mg Renaissance law), the pieces that live in
    // this crate: the static stairs, the release bursts and the limiter/mix/gain points. The
    // RComp slot translation itself is lynx-core-e's; here `RenSettings` takes the translated
    // values directly (threshold -30, Warm = not smooth, limiter on).
    #[test]
    fn renaissance_static_stairs_match_reference_round190mg() {
        use progcomp::*;
        const LEVELS: [f64; 7] = [-39.0, -33.0, -27.0, -21.0, -15.0, -9.0, -3.0];
        const ROWS: [(f64, [f64; 7]); 4] = [
            (1.5, [-0.3, -1.3, -3.1, -5.3, -7.2, -8.5, -9.2]),
            (4.0, [-0.4, -1.9, -4.8, -8.9, -13.8, -18.5, -22.6]),
            (50.0, [-0.4, -2.0, -5.0, -9.4, -14.9, -20.8, -26.9]),
            (0.9, [0.1, 0.4, 1.2, 2.4, 3.4, 4.1, 3.0]), // expansion; at -3 dBFS the 0 dBFS limiter
        ];
        let mut worst = 0.0f64;
        for &(ratio, want) in &ROWS {
            let st = RenSettings { threshold_db: -30.0, ratio, attack_ms: 0.5, release_ms: 50.0, manual: true, ..Default::default() };
            for (k, &db) in LEVELS.iter().enumerate() {
                let mut ren = Renaissance::new();
                ren.prepare(48000.0);
                let got = sine_gain_db(1000.0, db, |l, r| ren.process(l, r, l.len(), &st));
                worst = worst.max((got - want[k]).abs());
                assert!((got - want[k]).abs() < 0.1, "ratio {} at {} dBFS: got {} want {}", ratio, db, got, want[k]);
            }
        }
        assert!(worst < 0.1, "worst {}", worst);
        // the law's own pieces
        assert_eq!(ren_floor(20.0), 0.0);
        assert!(ren_floor(0.5) > 15.0);
        assert!(ren_floor(1.0) > 0.99);
        assert!((ren_shift_db(0.5) - 15.0).abs() < 1e-9);
        assert_eq!(ren_shift_db(2.0), 0.0);
    }

    #[test]
    fn renaissance_release_bursts_match_reference_round190mg() {
        use progcomp::*;
        // the C++ probe: 1 kHz at -40 dBFS, a burst to -10 dBFS of `ms`, then -40 again;
        // gain over one 1 ms cycle `ms` after the burst end (output is the window late).
        fn burst(ms: f64) -> (Vec<f32>, usize) {
            let a = 48000usize;
            let b = a + (ms * 48.0) as usize;
            let n = b + 48000;
            let x: Vec<f32> = (0..n)
                .map(|i| {
                    let amp = if i >= a && i < b { 0.316228 } else { 0.01 };
                    (amp * (2.0 * PI * 1000.0 * i as f64 / 48000.0).sin()) as f32
                })
                .collect();
            (x, b)
        }
        fn gain_at(y: &[f32], x: &[f32], at: usize, ms: f64) -> f64 {
            let i = at + (ms * 48.0) as usize;
            let (mut ey, mut ex) = (0.0f64, 0.0f64);
            for k in 0..48 {
                ey += y[i + 64 + k] as f64 * y[i + 64 + k] as f64;
                ex += x[i + k] as f64 * x[i + k] as f64;
            }
            10.0 * (ey / ex).log10()
        }
        struct Case { manual: bool, opto: bool, ms: f64, db: [f64; 3] }
        const CASES: [Case; 4] = [
            Case { manual: true, opto: false, ms: 2000.0, db: [-16.22, -9.01, -2.25] },
            Case { manual: false, opto: true, ms: 2000.0, db: [-2.23, -0.89, -0.51] },
            Case { manual: false, opto: false, ms: 100.0, db: [-5.54, -2.86, -0.28] },
            Case { manual: true, opto: true, ms: 100.0, db: [-10.46, -4.69, -1.63] },
        ];
        let mut worst = 0.0f64;
        for c in &CASES {
            let st = RenSettings { threshold_db: -30.0, ratio: 4.0, attack_ms: 16.0, release_ms: 160.0, manual: c.manual, opto: c.opto, ..Default::default() };
            let (x, end) = burst(c.ms);
            let mut ren = Renaissance::new();
            ren.prepare(48000.0);
            let mut l = x.clone();
            let mut r = x.clone();
            for off in (0..l.len()).step_by(256) {
                let m = 256.min(l.len() - off);
                ren.process(&mut l[off..off + m], &mut r[off..off + m], m, &st);
            }
            for (k, &at) in [5.0f64, 50.0, 200.0].iter().enumerate() {
                let got = gain_at(&l, &x, end, at);
                worst = worst.max((got - c.db[k]).abs());
                assert!((got - c.db[k]).abs() < 0.1, "manual {} opto {} burst {} ms at {} ms: got {} want {}", c.manual, c.opto, c.ms, at, got, c.db[k]);
            }
        }
        assert!(worst < 0.1, "worst {}", worst);
    }

    #[test]
    fn renaissance_limiter_mix_and_gain_round190mg() {
        use progcomp::*;
        // 0.50 : 1 expands upward and its limiter holds the output at 0 dBFS (-9 in -> +9 dB)
        let st = RenSettings { threshold_db: -30.0, ratio: 0.5, attack_ms: 0.5, release_ms: 50.0, manual: true, ..Default::default() };
        let mut ren = Renaissance::new();
        ren.prepare(48000.0);
        let got = sine_gain_db(1000.0, -9.0, |l, r| ren.process(l, r, l.len(), &st));
        assert!((got - 9.0).abs() < 0.15, "limiter expansion: {} want 9", got);
        // mix 40 % with +6 dB of gain: below threshold 0.4*2 + 0.6 = +2.92 dB
        let st = RenSettings { threshold_db: -30.0, ratio: 10.0, attack_ms: 0.5, release_ms: 50.0, gain_db: 6.0, mix: 0.4, manual: true, ..Default::default() };
        let mut ren = Renaissance::new();
        ren.prepare(48000.0);
        let got = sine_gain_db(1000.0, -51.0, |l, r| ren.process(l, r, l.len(), &st));
        assert!((got - 2.92).abs() < 0.05, "mix/gain below threshold: {} want 2.92", got);
        let mut ren = Renaissance::new();
        ren.prepare(48000.0);
        let got = sine_gain_db(1000.0, -12.0, |l, r| ren.process(l, r, l.len(), &st));
        assert!((got - (-3.0)).abs() < 0.15, "mix/gain above threshold: {} want -3", got);
    }

    // ---- tests/Vox148Tests.inc (round 148 4K voicing), the echannel slices: the model-1 EQ
    // response points and the dynamics stairs / mic-pre / VCA points.
    #[test]
    fn k4_voicing_eq_and_dynamics_match_round148() {
        use echannel::*;
        fn band(colour: i32, lmf_db: f64) -> Settings {
            let mut s = Settings::default();
            s.model = 1;
            s.colour = colour;
            s.lmf_gain = lmf_db;
            s.lmf_khz = 1.0;
            s.lmf_q = 1.5;
            s.lf_gain = 0.0;
            s.hmf_gain = 0.0;
            s.hf_gain = 0.0;
            s
        }
        assert!((response_db(&band(0, 10.0), 48000.0, 1038.0) - 7.77).abs() < 0.15, "Brown {}", response_db(&band(0, 10.0), 48000.0, 1038.0));
        assert!((response_db(&band(1, 10.0), 48000.0, 818.0) - 8.43).abs() < 0.15, "Black {}", response_db(&band(1, 10.0), 48000.0, 818.0));
        assert!((response_db(&band(2, 10.0), 48000.0, 998.0) - 11.50).abs() < 0.15, "Orange {}", response_db(&band(2, 10.0), 48000.0, 998.0));
        let mut hf = Settings::default();
        hf.model = 1;
        hf.colour = 1;
        hf.lmf_gain = 0.0;
        hf.hmf_gain = 0.0;
        hf.lf_gain = 0.0;
        hf.hf_gain = 15.0;
        hf.hf_khz = 8.0;
        assert!((response_db(&hf, 48000.0, 16000.0) - 15.49).abs() < 0.3, "HF {}", response_db(&hf, 48000.0, 16000.0));
        let mut lf = band(0, 0.0);
        lf.lf_gain = -10.0;
        lf.lf_hz = 100.0;
        assert!((response_db(&lf, 48000.0, 30.0) + 7.57).abs() < 0.2, "LF {}", response_db(&lf, 48000.0, 30.0));
        let mut f = band(0, 0.0);
        f.hp_hz = 100.0;
        assert!((response_db(&f, 48000.0, 50.0) + 6.49).abs() < 0.2, "HPF 50 {}", response_db(&f, 48000.0, 50.0));
        assert!(response_db(&f, 48000.0, 200.0).abs() < 0.2, "HPF 200 {}", response_db(&f, 48000.0, 200.0));
        f.hp_hz = 0.0;
        f.lp_khz = 5.0;
        assert!((response_db(&f, 48000.0, 10000.0) + 9.78).abs() < 0.3, "LPF {}", response_db(&f, 48000.0, 10000.0));

        // dynamics: steady level change over the last 0.1 s of 2.5 s (the 4K's slow attack)
        fn gain_db(s: &Settings, dbfs: f64) -> f64 {
            let n = (2.5 * 48000.0) as usize;
            let amp = 10f64.powf(dbfs / 20.0) as f32;
            let mut l: Vec<f32> = (0..n).map(|i| amp * (2.0 * PI * 1000.0 * i as f64 / 48000.0).sin() as f32).collect();
            let x = l.clone();
            let mut r = l.clone();
            let mut ch = Channel::new();
            ch.prepare(48000.0);
            let mut off = 0;
            while off < n {
                let m = 256.min(n - off);
                ch.process(&mut l[off..off + m], &mut r[off..off + m], m, s);
                off += m;
            }
            let tail = n - (0.1 * 48000.0) as usize;
            let (mut ey, mut ex) = (0.0f64, 0.0f64);
            for i in tail..n {
                ey += l[i] as f64 * l[i] as f64;
                ex += x[i] as f64 * x[i] as f64;
            }
            10.0 * (ey / ex).log10()
        }
        let mut comp = Settings::default();
        comp.model = 1;
        comp.auto_makeup = false;
        comp.comp_ratio = 5.0;
        comp.comp_threshold = -10.0;
        assert!((gain_db(&comp, 0.0) + 15.5).abs() < 1.2, "5:1 at 0 dBFS {}", gain_db(&comp, 0.0));
        assert!(gain_db(&comp, -36.0).abs() < 0.1, "at -36 {}", gain_db(&comp, -36.0));
        let mut comp_mu = comp;
        comp_mu.auto_makeup = true;
        assert!((gain_db(&comp_mu, -50.0) - 3.37).abs() < 0.1, "makeup {}", gain_db(&comp_mu, -50.0));
        // mic pre: Mic 40 dB with the input trim at -20 dB
        let mut mic = Settings::default();
        mic.model = 1;
        mic.auto_makeup = false;
        mic.pre = true;
        mic.mic_db = 40.0;
        mic.input_db = -20.0;
        assert!((gain_db(&mic, 0.0) + 35.6).abs() < 0.6, "mic pre {} ", gain_db(&mic, 0.0));
        assert!((gain_db(&mic, -40.0) + 20.27).abs() < 0.1, "mic pre clean {}", gain_db(&mic, -40.0));
        // the Analogue VCA leaves a 1 kHz tone's level alone
        let mut vca = Settings::default();
        vca.model = 1;
        vca.auto_makeup = false;
        vca.vca = true;
        assert!(gain_db(&vca, -10.0).abs() < 0.05, "vca {}", gain_db(&vca, -10.0));
    }

    #[test]
    fn tables2_are_sized_and_sorted() {
        use crate::voice_match_tables2 as t2;
        assert_eq!(t2::COMPGRID.len(), 8 * 8 * 6);
        assert_eq!(t2::K4STATIC.len(), 7 * 5 * 3);
        assert_eq!(t2::K4MAKEUP.len(), 7 * 5);
        assert_eq!(t2::RCSTATICDELTA.len(), 11);
        assert_eq!(t2::RCSTATICDELTA[0].len(), 16);
        assert_eq!(t2::KELFSHELF.len(), 60);
        assert!(t2::COMPTHR.windows(2).all(|w| w[0] > w[1]));
        assert!(t2::RCSTATICRATIOS.windows(2).all(|w| w[0] < w[1]));
    }
}
