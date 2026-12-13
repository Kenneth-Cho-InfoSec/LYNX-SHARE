//! Port of the shared foundations of `src/core/MixSuite.{h,cpp}`.
//!
//! LYNX's own mixing suite (REA_rodada96): five native effects built only from published DSP
//! knowledge (textbooks, papers, AES / DAFx literature and public circuit analyses of classic
//! studio hardware). None of them is a model of a particular product.
//!
//!   Ridge Strip     channel strip: HPF / LPF, 4-band EQ (two curve families), compressor,
//!                   gate / expander, processing order, filters to the sidechain, metering
//!   Glow Leveler    optical leveler
//!   Hush            de-esser
//!   Aether          air band (high shelf) + harmonic exciter, oversampled
//!   Ember           analog-style saturator
//!
//! This module holds the shared helpers every strip effect is built from (the same ones the C++
//! exposes for the tests and the editor graphs), the `Oversampler` lives in `oversampler.rs`.
//! The strip effects themselves are ported one at a time on top of these.

use crate::biquad::Biquad;
use std::sync::atomic::{AtomicU32, Ordering};

pub const PI: f64 = 3.141592653589793;

pub fn db_to_gain(db: f64) -> f64 {
    10.0f64.powf(db / 20.0)
}

pub fn gain_to_db(g: f64) -> f64 {
    20.0 * g.max(1e-12).log10()
}

pub fn log_map(v: f32, lo: f64, hi: f64) -> f64 {
    lo * (hi / lo).powf(v.clamp(0.0, 1.0) as f64)
}

pub fn lin(v: f32, lo: f64, hi: f64) -> f64 {
    lo + (hi - lo) * v.clamp(0.0, 1.0) as f64
}

pub fn on(v: f32) -> bool {
    v >= 0.5
}

/// one-pole smoothing coefficient for a time constant in seconds
pub fn coef(seconds: f64, sr: f64) -> f64 {
    if seconds <= 0.0 { 0.0 } else { (-1.0 / (seconds * sr)).exp() }
}

/// |H(e^jw)| of a biquad
pub fn biquad_mag(b: &Biquad, w: f64) -> f64 {
    let (c1, s1, c2, s2) = (w.cos(), w.sin(), (2.0 * w).cos(), (2.0 * w).sin());
    let nr = b.b0 + b.b1 * c1 + b.b2 * c2;
    let ni = -(b.b1 * s1 + b.b2 * s2);
    let dr = 1.0 + b.a1 * c1 + b.a2 * c2;
    let di = -(b.a1 * s1 + b.a2 * s2);
    (((nr * nr + ni * ni) / (dr * dr + di * di).max(1e-300)) as f64).sqrt()
}

/// first-order high-pass (bilinear), stereo
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct OnePoleHp {
    pub b0: f64,
    pub b1: f64,
    pub a1: f64,
    pub x1: [f64; 2],
    pub y1: [f64; 2],
}

impl Default for OnePoleHp {
    fn default() -> Self {
        Self { b0: 1.0, b1: 0.0, a1: 0.0, x1: [0.0; 2], y1: [0.0; 2] }
    }
}

impl OnePoleHp {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn set(&mut self, sr: f64, hz: f64) {
        let k = (PI * hz.min(sr * 0.45) / sr).tan();
        self.b0 = 1.0 / (1.0 + k);
        self.b1 = -self.b0;
        self.a1 = (k - 1.0) / (k + 1.0);
    }

    /// a pass-through (the 32C's high-pass is second order)
    pub fn bypass(&mut self) {
        self.b0 = 1.0;
        self.b1 = 0.0;
        self.a1 = 0.0;
    }

    pub fn reset(&mut self) {
        self.x1 = [0.0; 2];
        self.y1 = [0.0; 2];
    }

    pub fn process(&mut self, x: f32, ch: usize) -> f32 {
        let x = x as f64;
        let y = self.b0 * x + self.b1 * self.x1[ch] - self.a1 * self.y1[ch];
        self.x1[ch] = x;
        self.y1[ch] = y;
        y as f32
    }

    pub fn mag(&self, w: f64) -> f64 {
        let nr = self.b0 + self.b1 * w.cos();
        let ni = -self.b1 * w.sin();
        let dr = 1.0 + self.a1 * w.cos();
        let di = -self.a1 * w.sin();
        ((nr * nr + ni * ni) / (dr * dr + di * di)).sqrt()
    }
}

/// Stereo delay line of fixed capacity (no allocation).
#[derive(Clone, Debug, PartialEq)]
pub struct Delay2<const N: usize> {
    pub l: [f32; N],
    pub r: [f32; N],
    pub pos: usize,
    pub len: usize,
}

impl<const N: usize> Default for Delay2<N> {
    fn default() -> Self {
        Self { l: [0.0; N], r: [0.0; N], pos: 0, len: 0 }
    }
}

impl<const N: usize> Delay2<N> {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn set_length(&mut self, n: i32) {
        self.len = n.clamp(0, N as i32 - 1) as usize;
    }

    pub fn reset(&mut self) {
        self.l.fill(0.0);
        self.r.fill(0.0);
        self.pos = 0;
    }

    pub fn process(&mut self, a: &mut f32, b: &mut f32) {
        if self.len == 0 {
            return;
        }
        self.l[self.pos] = *a;
        self.r[self.pos] = *b;
        let mut rd = self.pos as i64 - self.len as i64;
        if rd < 0 {
            rd += N as i64;
        }
        *a = self.l[rd as usize];
        *b = self.r[rd as usize];
        self.pos += 1;
        if self.pos == N {
            self.pos = 0;
        }
    }
}

/// The live meters of a strip (atomics in the C++, read lock-free by the UI).
#[derive(Debug)]
pub struct Meters {
    gr0: AtomicU32,
    gr1: AtomicU32,
    input: AtomicU32,
    output: AtomicU32,
}

fn store_f32(a: &AtomicU32, v: f32) {
    a.store(v.to_bits(), Ordering::Relaxed);
}

fn load_f32(a: &AtomicU32) -> f32 {
    f32::from_bits(a.load(Ordering::Relaxed))
}

impl Default for Meters {
    fn default() -> Self {
        Self::new()
    }
}

impl Meters {
    pub fn new() -> Self {
        Self { gr0: AtomicU32::new(0.0f32.to_bits()), gr1: AtomicU32::new(0.0f32.to_bits()), input: AtomicU32::new(0.0f32.to_bits()), output: AtomicU32::new(0.0f32.to_bits()) }
    }

    pub fn read(&self, k: usize) -> f32 {
        match k {
            0 => load_f32(&self.gr0),
            1 => load_f32(&self.gr1),
            2 => load_f32(&self.input),
            3 => load_f32(&self.output),
            _ => 0.0,
        }
    }

    pub fn peak(l: &[f32], r: &[f32], n: usize) -> f32 {
        let mut p = 0.0f32;
        for i in 0..n {
            p = p.max(l[i].abs()).max(r[i].abs());
        }
        p.min(1.0)
    }

    pub fn set(&self, gr_db0: f32, gr_db1: f32, in_peak: f32, out_peak: f32) {
        store_f32(&self.gr0, (gr_db0 / 30.0).clamp(0.0, 1.0));
        store_f32(&self.gr1, (gr_db1 / 30.0).clamp(0.0, 1.0));
        store_f32(&self.input, in_peak);
        store_f32(&self.output, out_peak);
    }

    /// a level for the second meter slot when an engine has no second reduction
    /// (Hush: the detector's energy, -60 … 0 dB as 0 … 1)
    pub fn set_detector(&self, db: f32) {
        store_f32(&self.gr1, ((db + 60.0) / 60.0).clamp(0.0, 1.0));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parameter_maps() {
        assert_eq!(db_to_gain(0.0), 1.0);
        assert!((db_to_gain(6.0) - 1.9952623149688795).abs() < 1e-12);
        assert!((gain_to_db(1.0)).abs() < 1e-12);
        assert_eq!(gain_to_db(0.0), 20.0 * 1e-12f64.log10());
        assert_eq!(log_map(0.0, 20.0, 18000.0), 20.0);
        assert!((log_map(1.0, 20.0, 18000.0) - 18000.0).abs() < 1e-9);
        assert_eq!(lin(0.5, 0.0, 10.0), 5.0);
        assert!(on(0.5) && !on(0.49));
        assert_eq!(coef(0.0, 48000.0), 0.0);
        assert!(coef(0.01, 48000.0) > 0.99);
    }

    #[test]
    fn one_pole_high_pass_blocks_dc_and_passes_highs() {
        let mut hp = OnePoleHp::new();
        hp.set(48000.0, 100.0);
        // DC settles to zero
        let mut y = 0.0;
        for _ in 0..48000 {
            y = hp.process(1.0, 0);
        }
        assert!(y.abs() < 1e-7, "y = {y}");
        // a 10 kHz tone comes through nearly unchanged
        hp.reset();
        let mut out = Vec::new();
        for i in 0..480 {
            out.push(hp.process((2.0 * std::f32::consts::PI * 10000.0 * i as f32 / 48000.0).sin(), 0));
        }
        let e: f32 = out[100..].iter().map(|v| v * v).sum();
        assert!(e > 200.0 * 0.9, "e = {e}");
        // magnitude response at DC is 0, at Nyquist about 1
        assert!(hp.mag(0.0) < 1e-3);
        assert!((hp.mag(std::f64::consts::PI) - 1.0).abs() < 0.05);
        hp.bypass();
        assert_eq!(hp.process(0.25, 0), 0.25);
    }

    #[test]
    fn delay2_delays_by_its_length() {
        let mut d: Delay2<16> = Delay2::new();
        d.set_length(3);
        let mut outs = Vec::new();
        for i in 0..10 {
            let (mut a, mut b) = (i as f32, -(i as f32));
            d.process(&mut a, &mut b);
            outs.push((a, b));
        }
        assert_eq!(outs[3], (0.0, -0.0));
        assert_eq!(outs[4], (1.0, -1.0));
        assert_eq!(outs[9], (6.0, -6.0));
        // length 0 is a pass-through
        let mut e: Delay2<4> = Delay2::new();
        let (mut a, mut b) = (0.5f32, 0.25f32);
        e.process(&mut a, &mut b);
        assert_eq!((a, b), (0.5, 0.25));
        d.reset();
        assert_eq!(d.pos, 0);
        assert!(d.l.iter().all(|v| *v == 0.0));
    }

    #[test]
    fn delay2_wraps_around_its_ring() {
        let mut d: Delay2<8> = Delay2::new();
        d.set_length(2);
        let mut last = (0.0, 0.0);
        for i in 0..20 {
            let (mut a, mut b) = (i as f32, 0.0);
            d.process(&mut a, &mut b);
            last = (a, b);
        }
        assert_eq!(last.0, 17.0); // 20 - 1 stored, 2 back
        assert_eq!(d.pos, 20 % 8);
    }

    #[test]
    fn meters_store_and_read() {
        let m = Meters::new();
        assert_eq!(m.read(0), 0.0);
        m.set(15.0, -3.0, 0.5, 0.25);
        assert_eq!(m.read(0), 0.5);
        assert_eq!(m.read(1), 0.0); // -3 dB clamps to 0
        assert_eq!(m.read(2), 0.5);
        assert_eq!(m.read(3), 0.25);
        assert_eq!(m.read(9), 0.0);
        m.set(60.0, 0.0, 0.0, 0.0);
        assert_eq!(m.read(0), 1.0); // clamped
        m.set_detector(-30.0);
        assert_eq!(m.read(1), 0.5);
    }

    #[test]
    fn meters_peak_is_clamped_to_one() {
        let l = [0.5f32, -2.0, 0.1];
        let r = [0.2f32, 0.3, -0.4];
        assert_eq!(Meters::peak(&l, &r, 3), 1.0);
        let l2 = [0.5f32, 0.2];
        let r2 = [0.1f32, 0.3];
        assert_eq!(Meters::peak(&l2, &r2, 2), 0.5);
    }
}
