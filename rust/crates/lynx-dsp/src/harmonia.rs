//! Port of `src/core/Harmonia.h` (round 190ko): LYNX's spectral resonator.
//!
//! The input's spectrum (after an optional shift of its pitch) excites a bank of partials — the
//! harmonics of a frequency, stretched or squeezed, up to 256 of them — that ring on with a decay,
//! damped at the high and low ends; the partials can be chorused, made to wander, or broken into
//! random grains, doubled by detuned unison copies, and the result is limited and mixed with the
//! dry signal. Clean-room: every law comes from LYNX's own measurements of Live 12.4's output
//! (round 190ko). The partials are an oscillator bank (complex rotators, amplitudes moved once a
//! hop), so they sound at their exact frequencies whatever the analysis size.

use crate::spectral_core::{self, Fft, Rand, PI};
use crate::complex::C32;

pub const COUNT: usize = 14;

pub mod param {
    pub const FREQUENCY: usize = 0;
    pub const DECAY: usize = 1;
    pub const STRETCH: usize = 2;
    pub const SHIFT: usize = 3;
    pub const HF_DAMP: usize = 4;
    pub const LF_DAMP: usize = 5;
    pub const MIX: usize = 6;
    pub const MOD_MODE: usize = 7;
    pub const MOD_RATE: usize = 8;
    pub const PITCH_MOD: usize = 9;
    pub const HARMONICS: usize = 10;
    pub const UNISON: usize = 11;
    pub const UNISON_AMOUNT: usize = 12;
    pub const INPUT: usize = 13;
}

fn clamp01(v: f32) -> f64 {
    v.clamp(0.0, 1.0) as f64
}

// ---- the knob laws (all parameters 0..1) ----
pub fn log_law(v: f32, lo: f64, hi: f64) -> f64 {
    lo * (hi / lo).powf(clamp01(v))
}

pub fn log_value(x: f64, lo: f64, hi: f64) -> f32 {
    ((x.max(lo) / lo).ln() / (hi / lo).ln()).clamp(0.0, 1.0) as f32
}

pub fn lin_law(v: f32, lo: f64, hi: f64) -> f64 {
    lo + (hi - lo) * clamp01(v)
}

pub fn lin_value(x: f64, lo: f64, hi: f64) -> f32 {
    ((x - lo) / (hi - lo)).clamp(0.0, 1.0) as f32
}

pub fn step_of(v: f32, steps: usize) -> usize {
    ((v * (steps - 1) as f32).round() as i32).clamp(0, steps as i32 - 1) as usize
}

pub fn step_value(i: usize, steps: usize) -> f32 {
    if steps > 1 {
        i.min(steps - 1) as f32 / (steps - 1) as f32
    } else {
        0.0
    }
}

pub fn frequency_hz(v: f32) -> f64 {
    log_law(v, 8.2, 2000.0)
}
pub fn frequency_value(hz: f64) -> f32 {
    log_value(hz, 8.2, 2000.0)
}
pub fn shift_semis(v: f32) -> f64 {
    lin_law(v, -48.0, 48.0)
}
pub fn stretch_of(v: f32) -> f64 {
    lin_law(v, -1.0, 1.0)
}
pub fn decay_seconds(v: f32) -> f64 {
    log_law(v, 0.001, 20.0)
}
pub fn pitch_mod_semis(v: f32) -> f64 {
    lin_law(v, 0.0, 4.0)
}
pub fn harmonic_count(v: f32) -> usize {
    (lin_law(v, 1.0, 256.0).round() as i32).clamp(1, 256) as usize
}
pub fn harmonic_value(n: usize) -> f32 {
    lin_value(n as f64, 1.0, 256.0)
}
/// Unison 0…3 → copies of the partials: 1, 3, 5, 9
pub fn unison_voices(v: f32) -> usize {
    const N: [usize; 4] = [1, 3, 5, 9];
    N[step_of(v, 4)]
}
pub fn unison_spread(v: f32, amount: f64) -> f64 {
    const D: [f64; 4] = [0.0, 0.058, 0.14, 0.4];
    D[step_of(v, 4)] * amount
}
pub fn input_db(v: f32) -> f64 {
    lin_law(v, -24.0, 24.0)
}
pub fn mode_of(v: f32) -> usize {
    step_of(v, 4)
}

// ---- the measured laws ----
/// the partial's frequency: n-th harmonic, stretched
pub fn partial_ratio(n: usize, s: f64) -> f64 {
    1.0 + (n as f64 - 1.0) * (1.0 + s)
}

/// the decay of partial n: every partial's T60 is Decay, HF damping divides it by 1 + 0.54 h^3.27 (n − 1),
/// LF damping the lowest 10 l partials by 1 + 0.29 (10 l + 1 − n)
pub fn partial_t60(decay: f64, n: usize, hf: f64, lf: f64) -> f64 {
    let hi = 1.0 + 0.54 * hf.clamp(0.0, 1.0).powf(3.27) * (n as f64 - 1.0);
    let lo = 1.0 + 0.29 * (10.0 * lf.clamp(0.0, 1.0) + 1.0 - n as f64).max(0.0);
    (decay / (hi * lo)).max(1.0e-3)
}

pub const FRAME_SIZE: usize = 2048;
pub const MAX_PARTIALS: usize = 256;
pub const MAX_UNISON: usize = 9;
const HOP: usize = FRAME_SIZE / 4;
const LATENCY: usize = FRAME_SIZE / 2;
const COUPLING: f32 = 0.8;

#[derive(Clone)]
struct Bank {
    count: usize,
    re: [f32; MAX_PARTIALS],
    im: [f32; MAX_PARTIALS],
    wr: [f32; MAX_PARTIALS],
    wi: [f32; MAX_PARTIALS],
    amp_l: [f32; MAX_PARTIALS],
    amp_r: [f32; MAX_PARTIALS],
    d_amp_l: [f32; MAX_PARTIALS],
    d_amp_r: [f32; MAX_PARTIALS],
    target_l: [f32; MAX_PARTIALS],
    target_r: [f32; MAX_PARTIALS],
    hz: [f32; MAX_PARTIALS],
    mod_phase: [f32; MAX_PARTIALS],
    mod_value: [f32; MAX_PARTIALS],
    grain: [f32; MAX_PARTIALS],
}

impl Default for Bank {
    fn default() -> Self {
        Self {
            count: 0,
            re: [0.0; MAX_PARTIALS],
            im: [0.0; MAX_PARTIALS],
            wr: [0.0; MAX_PARTIALS],
            wi: [0.0; MAX_PARTIALS],
            amp_l: [0.0; MAX_PARTIALS],
            amp_r: [0.0; MAX_PARTIALS],
            d_amp_l: [0.0; MAX_PARTIALS],
            d_amp_r: [0.0; MAX_PARTIALS],
            target_l: [0.0; MAX_PARTIALS],
            target_r: [0.0; MAX_PARTIALS],
            hz: [0.0; MAX_PARTIALS],
            mod_phase: [0.0; MAX_PARTIALS],
            mod_value: [0.0; MAX_PARTIALS],
            grain: [0.0; MAX_PARTIALS],
        }
    }
}

pub struct Engine {
    rate: f64,
    fft: Fft,
    window: Vec<f32>,
    in_l: Vec<f32>,
    in_r: Vec<f32>,
    work: Vec<C32>,
    spec_l: Vec<C32>,
    spec_r: Vec<C32>,
    dry: Vec<[f32; 2]>,
    bank: [Bank; MAX_UNISON],
    fill: usize,
    since_hop: usize,
    dry_pos: usize,
    lim_gain: f32,
    rng: Rand,
}

impl Default for Engine {
    fn default() -> Self {
        Self::new()
    }
}

impl Engine {
    pub fn new() -> Self {
        Self {
            rate: 48000.0,
            fft: Fft::default(),
            window: Vec::new(),
            in_l: Vec::new(),
            in_r: Vec::new(),
            work: Vec::new(),
            spec_l: Vec::new(),
            spec_r: Vec::new(),
            dry: Vec::new(),
            bank: std::array::from_fn(|_| Bank::default()),
            fill: 0,
            since_hop: 0,
            dry_pos: 0,
            lim_gain: 1.0,
            rng: Rand::default(),
        }
    }

    pub fn prepare(&mut self, sample_rate: f64) {
        self.rate = if sample_rate > 0.0 { sample_rate } else { 48000.0 };
        self.fft.prepare(FRAME_SIZE);
        self.window = (0..FRAME_SIZE).map(|i| (0.5 - 0.5 * (2.0 * PI * i as f64 / FRAME_SIZE as f64).cos()) as f32).collect();
        self.in_l = vec![0.0; FRAME_SIZE];
        self.in_r = vec![0.0; FRAME_SIZE];
        self.work = vec![C32::default(); FRAME_SIZE];
        self.spec_l = vec![C32::default(); FRAME_SIZE / 2 + 1];
        self.spec_r = vec![C32::default(); FRAME_SIZE / 2 + 1];
        self.dry = vec![[0.0; 2]; FRAME_SIZE];
        self.reset();
    }

    pub fn reset(&mut self) {
        self.in_l.fill(0.0);
        self.in_r.fill(0.0);
        self.dry.fill([0.0; 2]);
        self.bank = std::array::from_fn(|_| Bank::default());
        self.fill = 0;
        self.since_hop = 0;
        self.dry_pos = 0;
        self.lim_gain = 1.0;
        self.rng.s = 0x13579bd;
    }

    pub fn latency(&self) -> usize {
        LATENCY
    }

    pub fn process(&mut self, l: &mut [f32], r: &mut [f32], n: usize, p: &[f32]) {
        let wet = p[param::MIX].clamp(0.0, 1.0) as f64;
        let send = 10.0f64.powf(input_db(p[param::INPUT]) / 20.0) as f32;
        for i in 0..n {
            // the analysis history
            self.in_l[self.fill] = l[i] * send;
            self.in_r[self.fill] = r[i] * send;
            self.fill = (self.fill + 1) % FRAME_SIZE;
            self.since_hop += 1;
            if self.since_hop >= HOP {
                self.since_hop = 0;
                self.analyse(p);
            }
            // the dry path, delayed like the wet one
            let d = self.dry[self.dry_pos];
            let (dl, dr) = (d[0], d[1]);
            self.dry[self.dry_pos] = [l[i], r[i]];
            self.dry_pos = (self.dry_pos + 1) % LATENCY;
            // the partials
            let mut yl = 0.0f32;
            let mut yr = 0.0f32;
            self.synth(&mut yl, &mut yr);
            // the limiter (Live's: no clipping whatever Input Send does)
            let peak = yl.abs().max(yr.abs());
            let want = if peak * self.lim_gain > 0.98 { 0.98 / peak } else { 1.0 };
            self.lim_gain = if want < self.lim_gain { want } else { self.lim_gain + (1.0 - self.lim_gain) * 0.0002 };
            yl *= self.lim_gain;
            yr *= self.lim_gain;
            l[i] = dl * Self::dry_law(wet) as f32 + yl * Self::wet_law(wet) as f32;
            r[i] = dr * Self::dry_law(wet) as f32 + yr * Self::wet_law(wet) as f32;
        }
    }

    /// Dry/Wet: equal power
    pub fn dry_law(w: f64) -> f64 {
        (w * PI * 0.5).cos()
    }
    pub fn wet_law(w: f64) -> f64 {
        (w * PI * 0.5).sin()
    }

    fn analyse(&mut self, p: &[f32]) {
        for j in 0..FRAME_SIZE {
            let s = (self.fill + j) % FRAME_SIZE;
            self.work[j] = C32::new(self.in_l[s] * self.window[j], self.in_r[s] * self.window[j]);
        }
        self.fft.run(&mut self.work, false);
        spectral_core::unpack(&self.work, FRAME_SIZE, &mut self.spec_l, &mut self.spec_r);
        let bin_hz = self.rate / FRAME_SIZE as f64;
        let f0 = frequency_hz(p[param::FREQUENCY]);
        let st = stretch_of(p[param::STRETCH]);
        let sh = (shift_semis(p[param::SHIFT]) / 12.0).exp2();
        let h_count = harmonic_count(p[param::HARMONICS]);
        let u_amt = clamp01(p[param::UNISON_AMOUNT]);
        // copies with no spread fall together with the partial itself: one copy
        let u_count = if u_amt < 0.01 { 1 } else { unison_voices(p[param::UNISON]) };
        let dec = decay_seconds(p[param::DECAY]);
        let hf = clamp01(p[param::HF_DAMP]);
        let lf = clamp01(p[param::LF_DAMP]);
        let mode = mode_of(p[param::MOD_MODE]);
        let m_rate = clamp01(p[param::MOD_RATE]);
        let pm = pitch_mod_semis(p[param::PITCH_MOD]);
        let hop_s = HOP as f64 / self.rate;
        let norm = 4.0f32 / FRAME_SIZE as f32; // a sine of amplitude a gives a·N/4 at its bin (Hann)
        let spacing = f0 * (1.0 + st).max(0.25);
        for u in 0..u_count {
            let mut b = std::mem::take(&mut self.bank[u]);
            // unison copies detuned symmetrically
            let spread = if u_count > 1 { (-1.0 + 2.0 * u as f64 / (u_count - 1) as f64) * unison_spread(p[param::UNISON], u_amt) } else { 0.0 };
            let detune = 1.0 + spread;
            // the centre copy 6 dB above the others, the copies together 4.3 dB above one
            let w = if u_count > 1 { 0.67 * (2.7 / (4.0 + (u_count - 1) as f64)).sqrt() as f32 } else { 1.0 };
            let voice_gain = if u_count > 1 {
                if u == u_count / 2 {
                    2.0 * w
                } else {
                    w
                }
            } else {
                1.0
            };
            let mut count = 0usize;
            let mut n = 1usize;
            while n <= h_count && count < MAX_PARTIALS {
                let fn_ = f0 * partial_ratio(n, st) * detune;
                if fn_ >= self.rate * 0.45 || fn_ <= 0.0 {
                    break;
                }
                let mut freq = fn_;
                let mut grain_gain = 1.0f32;
                if mode == 1 {
                    // chorus: a triangle per partial on its pitch
                    b.mod_phase[count] = ((b.mod_phase[count] as f64 + hop_s * (0.1 + 8.0 * m_rate) * (1.0 + 0.1 * n as f64)) % 1.0) as f32;
                    freq *= (pm * (1.0 - 4.0 * (b.mod_phase[count] as f64 - 0.5).abs()) / 12.0 * 0.5).exp2();
                } else if mode == 2 {
                    // wander: a random saw per partial
                    b.mod_phase[count] += (hop_s * (0.1 + 8.0 * m_rate)) as f32;
                    if b.mod_phase[count] >= 1.0 {
                        b.mod_phase[count] -= 1.0;
                        b.mod_value[count] = self.rng.bi();
                    }
                    freq *= (pm * b.mod_value[count] as f64 * b.mod_phase[count] as f64 / 12.0).exp2();
                } else if mode == 3 {
                    // granular: random decaying bursts per partial
                    let g = &mut b.grain[count];
                    *g *= (-hop_s / 0.05).exp() as f32;
                    if self.rng.uni() < (hop_s * (1.0 + 60.0 * m_rate)) as f32 {
                        *g = 1.0;
                    }
                    grain_gain = *g;
                }
                // the excitation: the input's energy around the partial, weighted down linearly to 0.9 of the
                // partials' spacing away
                let at = fn_ / sh / bin_hz;
                let reach = (0.9 * spacing / sh / bin_hz).max(1.5);
                let k0 = 1.max((at - reach).ceil() as i32);
                let k1 = ((at + reach).floor() as i32).min(FRAME_SIZE as i32 / 2 - 1);
                let mut el = 0.0f64;
                let mut er = 0.0f64;
                for k in k0..=k1 {
                    let w = 1.0 - (k as f64 - at).abs() / reach;
                    let sl = self.spec_l[k as usize];
                    let sr = self.spec_r[k as usize];
                    el += w * w * (sl.re * sl.re + sl.im * sl.im) as f64;
                    er += w * w * (sr.re * sr.re + sr.im * sr.im) as f64;
                }
                let el = el.sqrt();
                let er = er.sqrt();
                let t60 = partial_t60(dec, n, hf, lf);
                let g = (-6.907755 * hop_s / t60).exp() as f32;
                // a partial rings on at least as loud as its excitation now, then decays
                b.target_l[count] = (b.target_l[count] * g).max(el as f32 * norm * COUPLING);
                b.target_r[count] = (b.target_r[count] * g).max(er as f32 * norm * COUPLING);
                let amp_tl = b.target_l[count] * grain_gain * voice_gain;
                let amp_tr = b.target_r[count] * grain_gain * voice_gain;
                b.d_amp_l[count] = (amp_tl - b.amp_l[count]) / HOP as f32;
                b.d_amp_r[count] = (amp_tr - b.amp_r[count]) / HOP as f32;
                // the rotator for this hop's frequency
                let w = 2.0 * PI * freq / self.rate;
                b.wr[count] = w.cos() as f32;
                b.wi[count] = w.sin() as f32;
                if count >= b.count {
                    // a new partial starts at phase 0; its unison copies at their own random phases
                    let a = if u == u_count / 2 { 0.0 } else { self.rng.uni() * 6.2831853 };
                    b.re[count] = a.cos();
                    b.im[count] = a.sin();
                } else {
                    // renormalise the rotator against drift
                    let m = (b.re[count] * b.re[count] + b.im[count] * b.im[count]).sqrt();
                    if m > 0.0 {
                        b.re[count] /= m;
                        b.im[count] /= m;
                    }
                }
                b.hz[count] = freq as f32;
                count += 1;
                n += 1;
            }
            for i in count..b.count {
                b.amp_l[i] = 0.0;
                b.amp_r[i] = 0.0;
                b.target_l[i] = 0.0;
                b.target_r[i] = 0.0;
            }
            b.count = count;
            self.bank[u] = b;
        }
        for u in u_count..MAX_UNISON {
            self.bank[u].count = 0;
        }
    }

    fn synth(&mut self, yl: &mut f32, yr: &mut f32) {
        for b in &mut self.bank {
            let n = b.count;
            let mut sl = 0.0f32;
            let mut sr = 0.0f32;
            for i in 0..n {
                let (re, im) = (b.re[i], b.im[i]);
                let nr = re * b.wr[i] - im * b.wi[i];
                let ni = re * b.wi[i] + im * b.wr[i];
                b.re[i] = nr;
                b.im[i] = ni;
                b.amp_l[i] += b.d_amp_l[i];
                b.amp_r[i] += b.d_amp_r[i];
                sl += ni * b.amp_l[i];
                sr += ni * b.amp_r[i];
            }
            *yl += sl;
            *yr += sr;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn measured_t60_and_stretch_laws() {
        assert!((partial_t60(1.0, 40, 0.5, 0.0) - 0.31).abs() < 0.02);
        assert!((partial_t60(1.0, 5, 1.0, 0.0) - 0.32).abs() < 0.02);
        assert!((partial_t60(1.0, 1, 0.0, 1.0) - 0.256).abs() < 0.01);
        assert_eq!(partial_t60(1.0, 11, 0.0, 1.0), 1.0);
        assert_eq!(partial_ratio(2, 1.0), 3.0);
        assert_eq!(partial_ratio(3, -0.5), 2.0);
    }

    #[test]
    fn knob_laws_round_trip() {
        for i in 0..=10 {
            let v = i as f32 / 10.0;
            assert!((frequency_value(frequency_hz(v)) - v).abs() < 1e-5);
            assert!((log_value(decay_seconds(v), 0.001, 20.0) - v).abs() < 1e-5);
        }
        assert_eq!(harmonic_count(0.0), 1);
        assert_eq!(harmonic_count(1.0), 256);
        assert_eq!(unison_voices(0.0), 1);
        assert_eq!(unison_voices(1.0), 9);
        assert_eq!(mode_of(1.0), 3);
        assert!((input_db(0.5)).abs() < 1e-12);
    }

    #[test]
    fn impulse_rings_the_harmonics() {
        // an impulse rings every harmonic of 110 Hz, about −49 dB each, and nothing between them
        let mut e = Engine::new();
        e.prepare(48000.0);
        let mut p = [0.0f32; 192];
        p[param::FREQUENCY] = frequency_value(110.0);
        p[param::DECAY] = log_value(1.0, 0.001, 20.0);
        p[param::STRETCH] = 0.5;
        p[param::SHIFT] = 0.5;
        p[param::HF_DAMP] = 0.0;
        p[param::LF_DAMP] = 0.0;
        p[param::MIX] = 1.0;
        p[param::HARMONICS] = 1.0;
        p[param::UNISON] = 0.0;
        p[param::INPUT] = 0.5;
        p[param::MOD_MODE] = 0.0;
        let n = 48000;
        let mut l = vec![0.0f32; n];
        let mut r = vec![0.0f32; n];
        l[4800] = 1.0;
        r[4800] = 1.0;
        for at in (0..n).step_by(256) {
            let m = 256.min(n - at);
            e.process(&mut l[at..at + m], &mut r[at..at + m], m, &p);
        }
        let lat = e.latency();
        let out: Vec<f32> = l[lat..].to_vec();
        let tone = |hz: f64| {
            let (a, b) = ((0.12 * 48000.0) as usize, (0.32 * 48000.0) as usize);
            let mut acc = (0.0f64, 0.0f64);
            for i in a..b.min(out.len()) {
                let ph = -2.0 * PI * hz * i as f64 / 48000.0;
                acc.0 += out[i] as f64 * ph.cos();
                acc.1 += out[i] as f64 * ph.sin();
            }
            2.0 * (acc.0 * acc.0 + acc.1 * acc.1).sqrt() / (b - a) as f64
        };
        let a2 = tone(220.0);
        let a3 = tone(330.0);
        let mid = tone(275.0);
        let db = |x: f64| 20.0 * x.max(1e-12).log10();
        assert!((db(a2) - db(a3)).abs() < 1.5, "{} {}", db(a2), db(a3));
        assert!(db(a2 / (mid + 1e-12)) > 20.0, "{}", db(a2 / (mid + 1e-12)));
        assert!(db(a2) > -60.0 && db(a2) < -44.0, "{}", db(a2));
    }
}
