//! Port of `src/core/DrumSynthLive.{h,cpp}`: FL Studio's Fruity DrumSynth Live engine.
//!
//! 120 patches, one per key, each synthesised by two filtered noise/sine oscillators with a tone filter, a
//! waveshaper and a ring-modulated second envelope. The optional recorded waveforms come from the user's
//! own `drumsynth_eng_x64.dll`; they are never shipped, so the engine runs without them (the recorded wave
//! is silent, the noise keeps FL's balance) unless the caller passes the samples.
//!
//! The C++ engine is specified in float32 operations; this port keeps the same types and operation order.
//!
//! The recorded waves are loaded from the user's `drumsynth_eng_x64.dll` through a [`FileProvider`]
//! (PE resource "WAVES" id 4003, SHA-256 checked against the decoded builds), falling back to LYNX's own
//! waves ([`crate::native_data::drum_synth_wave`]) when the path says so or the DLL is not there.

use lynx_core::song::ChannelDef;
use lynx_instruments::instrument::{Instrument, NoteIdentity};

use crate::drum_param_ranges;
use crate::file_provider::{self, FileProvider, NoFiles};
use crate::native_data;

pub const DRUM_SYNTH_PATCHES: usize = 120;
pub const DRUM_SYNTH_PATCH_PARAMS: usize = 38;
pub const DRUM_SYNTH_PARAM_COUNT: usize = DRUM_SYNTH_PATCHES * DRUM_SYNTH_PATCH_PARAMS + 2;
pub const DRUM_SYNTH_EDITOR_KEY_INDEX: usize = DRUM_SYNTH_PATCHES * DRUM_SYNTH_PATCH_PARAMS;

/// Without the DLL the noise starts from the engine's base constant (the same character, another sequence).
const FALLBACK_SEED: u32 = 0x56CE;

/// start, end, loop length of the 18 waves, in 1/4096 sample of the resource.
pub const WAVE_TABLE: [[u32; 3]; 18] = [
    [0x1a80d000, 0x1fc62000, 0x05455000],
    [0x19203000, 0x1a831000, 0x00c57000],
    [0x1fc93000, 0x24efd000, 0x0526b000],
    [0x00000000, 0x0178e000, 0x00010000],
    [0x0178f000, 0x0707d000, 0x00010000],
    [0x0707e000, 0x0ee8a000, 0x072cb000],
    [0x0ee90000, 0x191e5000, 0x06b90000],
    [0x24f09000, 0x262d7000, 0x00010000],
    [0x262f6000, 0x280c4000, 0x00010000],
    [0x280c4000, 0x2932b000, 0x00010000],
    [0x2932c000, 0x31912000, 0x00010000],
    [0x31912000, 0x3345f000, 0x00010000],
    [0x3345f000, 0x35890000, 0x00010000],
    [0x358ab000, 0x39065000, 0x00010000],
    [0x39065000, 0x3cc0d000, 0x00010000],
    [0x3cc0d000, 0x40958000, 0x00010000],
    [0x40958000, 0x444ec000, 0x00010000],
    [0x444ec000, 0x47936000, 0x00010000],
];

pub type Patches = [i32; DRUM_SYNTH_PATCHES * DRUM_SYNTH_PATCH_PARAMS];
pub type EngineParams = [i32; 35];

/// Key → patch slot: keys 48…71 → slots 0…23, keys < 48 → key + 24, keys 72…119 → same; −1 = no patch.
pub fn key_to_slot(key: i32) -> i32 {
    let s = if (48..=71).contains(&key) {
        key - 48
    } else if key < 48 {
        key + 24
    } else {
        key
    };
    if (0..DRUM_SYNTH_PATCHES as i32).contains(&s) { s } else { -1 }
}

/// `(11^(v/128) − 1)/10`, exactly 1 at 128.
pub fn patch_gain(level: i32) -> f32 {
    let x = level as f32 * 0.0078125;
    if x == 1.0 {
        return 1.0;
    }
    ((((x * 2.3978953f32) as f64).exp() - 1.0) * 0.1) as f32
}

fn morph_fraction(amount: i32) -> f32 {
    let m = (amount as f32 * 0.0078125).min(1.0);
    let mut f = (m as f64 * 1.6 - 0.3) as f32;
    if 0.9 < f as f64 {
        f = (m as f64 * 0.4 + 0.6) as f32;
    }
    if (f as f64) < 0.1 {
        f = (m as f64 * 0.4) as f32;
    }
    f
}

/// Patch of `key` → the engine's 35 integers, with morph.
pub fn engine_params(patches: &Patches, key: i32) -> EngineParams {
    let mut out = [0i32; 35];
    out[0] = 45000;
    let slot = key_to_slot(key);
    if slot < 0 {
        return out;
    }
    let src = &patches[DRUM_SYNTH_PATCH_PARAMS * slot as usize..][..DRUM_SYNTH_PATCH_PARAMS];
    let target = src[34];
    // a morph target outside the 120 keys is treated as no morph (LYNX's choice; not observed in FL data)
    let target_slot = if target >= 0 && target != key { key_to_slot(target) } else { -1 };
    let dst: Option<&[i32]> = if target_slot >= 0 {
        Some(&patches[DRUM_SYNTH_PATCH_PARAMS * target_slot as usize..][..DRUM_SYNTH_PATCH_PARAMS])
    } else {
        None
    };
    let f = if dst.is_some() { morph_fraction(src[37]) } else { 0.0 };
    for i in 2..34 {
        if i == 24 && dst.is_none() {
            continue;
        }
        let mut v = src[i];
        if let Some(dst) = dst {
            if i != 15 && i != 24 {
                // Delphi Round: half to even
                v = (v as f32 + f * (dst[i] - v) as f32).round_ties_even() as i32;
            }
        }
        if i == 15 && v == -1 {
            v = 0x80;
        }
        out[i] = v;
    }
    out
}

/// Engine integer → float (TriggerVoice prologue).
pub fn scale_params(raw: &EngineParams) -> [f32; 35] {
    let mut p = [0.0f32; 35];
    for i in 0..35 {
        let v = raw[i] as f32;
        p[i] = match i {
            15 | 18 | 22 | 24 | 32 => v, // used as integers
            0 | 1 => v * 1.52587890625e-05,
            4 | 10 => v * 0.001,
            5 | 6 | 7 | 8 | 9 | 11 | 12 | 13 | 14 | 17 | 19 | 20 | 21 | 33 => v * 0.007874,
            23 => v * 0.01,
            _ => v * 0.01 + 0.5,
        };
    }
    p
}

/// The levels a voice plays at (the plugin wrapper's Init.Vol / Final.Vol / pitch / cutoff / resonance).
#[derive(Clone, Copy, Debug)]
pub struct Levels {
    pub init_vol: f32,
    pub final_vol: f32,
    pub pitch_cents: f32,
    pub fcut: f32,
    pub fres: f32,
}

impl Default for Levels {
    fn default() -> Self {
        Self { init_vol: 1.0, final_vol: 1.0, pitch_cents: 0.0, fcut: 0.0, fres: 0.0 }
    }
}

/// The engine instance: one noise generator shared by its voices, and the optional recorded waveforms.
pub struct Engine<'a> {
    fs: f32,
    inv: f32,
    seed: u32,
    waves: Option<&'a [i16]>,
}

impl<'a> Engine<'a> {
    pub fn new(rate: f64, waves: Option<&'a [i16]>) -> Self {
        let fs = rate as f32;
        Self { fs, inv: 1.0 / fs, seed: FALLBACK_SEED, waves }
    }

    /// The noise seed (the DLL's base constant + its resource samples, or [`FALLBACK_SEED`]).
    pub fn set_seed(&mut self, seed: u32) {
        self.seed = seed;
    }

    fn decay(&self, x: f32) -> f32 {
        let e = (8.16 - x as f64 * 9.21).exp();
        (1.0 - (e * -(self.inv as f64)).exp()) as f32
    }

    fn level(x: f32, s: f32, v: f32) -> f32 {
        let mut a = (s * 3.0 - 1.5) * v + x * 6.9;
        a -= 4.6999998;
        let mut r = (a as f64).exp() as f32;
        if 0.01 > x {
            r = 0.0;
        }
        r
    }

    fn coefficient(&self, x: f32, r: f32, s: f32, v: f32, q: f32) -> f32 {
        let m = (s - 0.5) * 2.23;
        let a = m * v * m * m + x * 6.90777;
        let hz = ((a as f64).exp() * 16.0).floor() as f32;
        let f = 16000.0f32.min(hz * r);
        let w0 = self.inv * 6.2831855;
        let w = f * w0;
        let t = (0.04 - q * 0.07) * w + q * 0.3;
        w - t * (w * w)
    }
}

/// One voice of the engine.
#[derive(Clone, Debug, Default)]
pub struct EngineVoice {
    a: f32,
    b: f32,
    pn: f32,
    c: f32,
    d: f32,
    pa: f32,
    e2: f32,
    g2: f32,
    pn2: f32,
    h2: f32,
    k2: f32,
    pe2: f32,
    lp: f32,
    q1: f32,
    c64: f32,
    f1: f32,
    f1t: f32,
    df1: f32,
    sweep: f32,
    q2: f32,
    c2: f32,
    f2: f32,
    fq2: f32,
    env1: f32,
    dec1: f32,
    env2: f32,
    tgt2: f32,
    dec2: f32,
    att: f32,
    attinc: f32,
    rl1: f32,
    rl2: f32,
    rdec1: f32,
    rdec2: f32,
    count: i32,
    period: u32,
    counter: u32,
    gn: f32,
    gw: f32,
    pos: u32,
    end: u32,
    loop_len: u32,
    step: u32,
    dry: f32,
    lpk: f32,
    s80: f32,
    s7c: f32,
    s78: f32,
    s74: f32,
    ring: f32,
    out: f32,
}

impl EngineVoice {
    pub fn trigger(&mut self, e: &mut Engine, raw: &EngineParams, lv: &Levels) {
        *self = Self::default();
        let p = scale_params(raw);
        let two_fv = lv.final_vol * 2.0;
        let w = e.inv * 6.2831855;
        let v = (lv.init_vol + lv.init_vol) - 1.0 + lv.fres;
        let x = lv.pitch_cents * 0.01 + 60.0;
        let r = ((x - 60.0) as f64 * 0.05776226504666211).exp() as f32;
        // noise / wave source
        let x29 = (p[29] + p[29]) - 1.0;
        let ew = ((v * 0.5 * x29 * x29 * x29 + p[16] * 1.3863) as f64).exp() as f32;
        let k = e.inv * 22050.0 * r;
        self.step = ((8.0f32.min(ew * k) * 4096.0) as i32) as u32;
        let wi = raw[15] as u32;
        let mut mixn = 1.0f32;
        if wi < 18 {
            self.pos = WAVE_TABLE[wi as usize][0];
            self.end = WAVE_TABLE[wi as usize][1];
            self.loop_len = WAVE_TABLE[wi as usize][2];
            self.gw = p[17] * 3.0;
            mixn = 1.0001 - p[17];
            if e.waves.is_none() {
                self.step = 0; // no DLL (or another build): the recorded wave is silent, the noise keeps FL's balance
            }
        } else {
            self.step = 0;
            self.gw = 0.0;
        }
        self.gn = (e.fs as f64).sqrt() as f32 * 0.0047619 * mixn;
        // Osc1
        if raw[32] != 0 {
            // noise band
            let a5 = p[5];
            let mut x1 = a5 + a5;
            if a5 > 0.5 {
                x1 = 1.0;
            }
            let q = x1 * x1;
            self.q1 = q;
            self.c64 = q * x1;
            let mut lim = 1.98 - q;
            let f = e.coefficient(p[4], r, p[25], v, q);
            lim = if f < lim { f } else { lim };
            self.f1 = lim;
            self.df1 = 0.0;
            if a5 > 0.5 {
                let t = 1.0 - a5;
                let kk = 0.999 - t * 4.0 * t;
                self.df1 = 0.0 - (kk + kk) * lim;
                self.f1 = lim * kk + lim;
                self.f1t = self.f1;
            } else {
                self.f1t = lim;
            }
        } else {
            // swept tone
            self.q1 = 0.0;
            self.c64 = 0.0;
            self.df1 = 0.0;
            self.f1t = e.coefficient(p[4], r, 0.5, 0.0, 0.0);
            let a5 = p[5];
            let xs = if 0.5 > a5 { (a5 + a5) * p[4] } else { ((a5 + a5) - 1.0) * (1.0 - p[4]) + p[4] };
            self.f1 = e.coefficient(xs, r, p[25], v, 0.0);
        }
        // Osc2
        {
            let b11 = p[11];
            let mut x1 = b11 + b11;
            if b11 > 0.5 {
                x1 = 1.0;
            }
            self.q2 = x1 * x1;
            self.c2 = self.q2 * x1;
            let mut lim = 1.98 - self.q2;
            let f = e.coefficient(lv.fcut * 0.5 + p[10], r, p[27], v, self.q2);
            lim = if f < lim { f } else { lim };
            self.fq2 = lim;
            self.f2 = lim;
            if b11 > 0.5 {
                let t = 1.0 - b11;
                let kk = 0.999 - t * 4.0 * t;
                self.f2 = lim * kk + lim;
                self.fq2 = lim - lim * kk;
            }
        }
        // envelope 2: attack, then decay toward −L₂·E
        let l2 = Engine::level(p[14], p[28], v);
        self.env2 = l2;
        let tgt = -((p[9] * 9.0 - 7.0) as f64).exp() as f32;
        self.tgt2 = l2 * tgt;
        let ratio = (0.03 - tgt) / (1.0 - tgt);
        let lg = (ratio as f64).ln() * e.inv as f64;
        let e13 = (6.91 - p[13] * 9.21) as f64;
        self.dec2 = 1.0 - (e13.exp() * lg).exp() as f32;
        self.att = 0.0;
        self.attinc = l2;
        if p[12] > 0.005 {
            self.attinc = l2 / (((p[12] * 8.5169 - 9.21) as f64).exp() as f32 * e.fs);
        }
        // click at note-on / phase invert: initial states of the second sections
        let h = p[23];
        let mut c0 = h * h;
        if h > 0.9 {
            c0 = ((e.seed >> 8) & 0xff) as f32 * 0.0036; // "at maximum, the offset is random"
        }
        self.c = c0;
        self.h2 = c0;
        self.d = c0 * c0 * c0 - 1.0;
        self.k2 = self.d;
        if raw[22] != 0 {
            self.c64 = -self.c64;
            self.c = -c0;
            self.d = -self.d;
        }
        // envelope 1, sweep
        let l1 = Engine::level(p[8], p[26], v);
        self.env1 = l1;
        self.dec1 = e.decay(p[7]);
        self.sweep = e.decay(p[6]);
        // retrigger
        let n = raw[18];
        self.count = n;
        self.period = 0;
        self.counter = 0;
        if n < 0 {
            self.count = 0;
        } else {
            if n > 100 {
                self.count = 100;
            }
            if self.count != 0 {
                self.rl2 = l2;
                self.rdec2 = self.dec2;
                self.rl1 = l1;
                self.rdec1 = self.dec1;
                self.period = (((p[19] * 8.5169 - 9.21) as f64).exp() as f32 * e.fs) as i32 as u32;
                self.counter = self.period;
                if 0.995 > p[20] {
                    self.dec2 = e.decay(p[20]);
                    self.dec1 = self.dec2;
                } else {
                    self.dec2 = 0.0;
                    self.dec1 = 0.0;
                }
            }
        }
        // tone filter
        let mut t = (p[30] - 0.5) * v + p[2];
        t = t.clamp(0.0, 1.0);
        self.dry = 1e-4;
        if t > 0.5 {
            t -= 0.5;
            self.dry = -1.0;
        }
        let g = (t as f64 * 14.0).exp();
        self.lpk = 1.0 - (g * (-(w as f64) * 20.0)).exp() as f32;
        // waveshaper
        let dd = ((p[31] + p[31]) - 1.0) * v + ((p[3] + p[3]) - 1.0);
        if 0.0 > dd {
            let dc = (-1.0f32).max(dd);
            let a1 = dc * -6.6667 * dc;
            self.s80 = a1;
            self.s7c = -a1;
            self.s78 = 1.0 + a1;
            self.s74 = 0.0;
        } else {
            let dc = 1.0f32.min(dd);
            let a1 = dc * 4.708 * dc;
            self.s80 = a1;
            self.s7c = 0.0;
            self.s78 = dc * dc + 1.0;
            self.s74 = a1 * -0.25;
        }
        self.ring = p[33];
        self.out = Engine::level(p[0], 0.5, 0.0) * two_fv;
    }

    pub fn release(&mut self, e: &Engine, raw: &EngineParams) {
        let p = scale_params(raw);
        let p7 = p[7].clamp(0.0, 1.0);
        let p13 = p[13].clamp(0.0, 1.0);
        let p21 = p[21].clamp(0.0, 1.0);
        if self.period > 0 {
            self.count = 0;
        }
        if p21 < 0.95 {
            // release ≥ 121 ignores note-off
            if self.att < self.env2 {
                self.env2 = self.att;
            }
            let f = p21 * 0.5 + 0.5;
            self.dec1 = e.decay(f * p7);
            self.rdec1 = self.dec1;
            self.attinc = e.decay(f * p13);
            self.dec2 = self.attinc;
            self.rdec2 = self.dec2;
        }
    }

    /// Renders `y.len()` samples; returns true when the voice has finished.
    pub fn render(&mut self, e: &mut Engine, y: &mut [f32]) -> bool {
        for yi in y.iter_mut() {
            self.counter = self.counter.wrapping_sub(1);
            if self.counter == 0 {
                self.count -= 1;
                self.env2 = self.rl2;
                self.env1 = self.rl1;
                self.att = 0.0;
                if self.count > 0 {
                    self.counter = self.period;
                } else {
                    self.dec2 = self.rdec2;
                    self.dec1 = self.rdec1;
                }
            }
            e.seed = e.seed.wrapping_mul(0x0BB38435).wrapping_add(0x3619636B);
            let mut nz = (f32::from_bits((e.seed & 0x7fffff) + 0x40000000) - 3.0) * self.gn;
            if self.step != 0 {
                self.pos = self.pos.wrapping_add(self.step);
                if self.pos > self.end {
                    self.pos -= self.loop_len;
                }
                let idx = (self.pos >> 12) as usize;
                let fr = ((self.pos >> 5) & 0x7f) as i32;
                let waves = e.waves.expect("step is 0 without waves");
                let s0 = waves[idx] as i32;
                let s1 = waves[idx + 1] as i32;
                let u = (((s1 - s0) * fr) as u32).wrapping_add(((s0 + 0x808000) as u32) << 7);
                nz += (f32::from_bits(u) - 3.0) * self.gw;
            }
            // Osc1
            let f = (self.f1t - self.f1) * self.sweep + self.f1;
            self.f1 = f;
            let fq = f + self.df1;
            let mut t0 = self.q1 * self.a + self.b + nz + self.pn;
            self.pn = nz;
            let an = self.a - t0 * f;
            self.a = an;
            self.b = an * fq + self.b;
            let t1 = self.c * self.q1 + self.d;
            let t2 = (an + self.pa) * self.c64;
            self.pa = an;
            let cc = self.c - (t1 + t2) * f;
            self.c = cc;
            self.d = cc * fq + self.d;
            let s = if cc > 0.0 { self.s7c } else { self.s80 };
            let env_old = self.env1;
            self.env1 = (9.9999997e-06 - self.env1) * self.dec1 + self.env1;
            let mut o = ((cc * s + self.s78) * cc + self.s74) * env_old;
            // Osc2 (ring-modulated by Osc1)
            if self.env2 > 0.0 {
                let mut m = (cc - 1.0) * self.ring + 1.0;
                t0 = self.q2 * self.e2 + self.g2 + self.pn2 + nz;
                self.pn2 = nz;
                let en = self.e2 - t0 * self.f2;
                self.e2 = en;
                self.g2 = self.fq2 * en + self.g2;
                let u1 = (en + self.pe2) * self.c2;
                self.pe2 = en;
                let u3 = self.h2 * self.q2 + self.k2;
                let hn = self.h2 - (u1 + u3) * self.f2;
                self.h2 = hn;
                self.k2 = hn * self.fq2 + self.k2;
                m *= hn;
                let val;
                if self.att >= self.env2 {
                    self.env2 = (self.tgt2 - self.env2) * self.dec2 + self.env2;
                    val = self.env2;
                } else {
                    self.att += self.attinc;
                    val = self.att;
                }
                o += val * m;
            }
            let xc = o.min(1.0).max(-1.0); // hard clip
            let l = (xc - self.lp) * self.lpk + self.lp;
            self.lp = l;
            *yi = (xc * self.dry + l) * self.out;
        }
        self.count < 1 && 1e-4 > self.env1 && 1e-4 > self.env2
    }
}

/// FL project state (plugin record 0xD5) → modelParams; `None` if it is not a version 2…4 state.
pub fn live_params(state: &[u8]) -> Option<Vec<f32>> {
    // u32 version, u32 editor key, 120 Pascal names, 120 × 38 int32, (version > 2) u32 flags
    let u32_at = |at: usize| -> u32 {
        let mut b = [0u8; 4];
        b.copy_from_slice(&state[at..at + 4]);
        u32::from_le_bytes(b)
    };
    if state.len() < 8 {
        return None;
    }
    let version = u32_at(0);
    if !(2..=4).contains(&version) {
        return None; // version 1 (24-patch kits) is not handled
    }
    let mut pos = 8usize;
    for _ in 0..DRUM_SYNTH_PATCHES {
        if pos >= state.len() {
            return None;
        }
        pos += 1 + state[pos] as usize;
    }
    if pos + DRUM_SYNTH_PATCHES * DRUM_SYNTH_PATCH_PARAMS * 4 > state.len() {
        return None;
    }
    let mut out = vec![0.0f32; DRUM_SYNTH_PARAM_COUNT];
    for i in 0..DRUM_SYNTH_PATCHES * DRUM_SYNTH_PATCH_PARAMS {
        let mut v = u32_at(pos + 4 * i) as i32;
        if version < 4 && i % DRUM_SYNTH_PATCH_PARAMS == 36 && v == -1 {
            v = 0;
        }
        out[i] = v as f32;
    }
    out[DRUM_SYNTH_EDITOR_KEY_INDEX] = (u32_at(4) as i32).clamp(0, 131) as f32;
    out[DRUM_SYNTH_EDITOR_KEY_INDEX + 1] = version as f32;
    Some(out)
}

// ---- the recorded waves: FL's DLL (PE resources + SHA-256), or LYNX's own ----

/// SHA-256 (FIPS 180-4) of `data`, lower-case hex (`core/Sha256.h`).
pub fn sha256_hex(data: &[u8]) -> String {
    const K: [u32; 64] = [
        0x428a2f98, 0x71374491, 0xb5c0fbcf, 0xe9b5dba5, 0x3956c25b, 0x59f111f1, 0x923f82a4, 0xab1c5ed5, 0xd807aa98, 0x12835b01,
        0x243185be, 0x550c7dc3, 0x72be5d74, 0x80deb1fe, 0x9bdc06a7, 0xc19bf174, 0xe49b69c1, 0xefbe4786, 0x0fc19dc6, 0x240ca1cc,
        0x2de92c6f, 0x4a7484aa, 0x5cb0a9dc, 0x76f988da, 0x983e5152, 0xa831c66d, 0xb00327c8, 0xbf597fc7, 0xc6e00bf3, 0xd5a79147,
        0x06ca6351, 0x14292967, 0x27b70a85, 0x2e1b2138, 0x4d2c6dfc, 0x53380d13, 0x650a7354, 0x766a0abb, 0x81c2c92e, 0x92722c85,
        0xa2bfe8a1, 0xa81a664b, 0xc24b8b70, 0xc76c51a3, 0xd192e819, 0xd6990624, 0xf40e3585, 0x106aa070, 0x19a4c116, 0x1e376c08,
        0x2748774c, 0x34b0bcb5, 0x391c0cb3, 0x4ed8aa4a, 0x5b9cca4f, 0x682e6ff3, 0x748f82ee, 0x78a5636f, 0x84c87814, 0x8cc70208,
        0x90befffa, 0xa4506ceb, 0xbef9a3f7, 0xc67178f2,
    ];
    let mut h: [u32; 8] = [0x6a09e667, 0xbb67ae85, 0x3c6ef372, 0xa54ff53a, 0x510e527f, 0x9b05688c, 0x1f83d9ab, 0x5be0cd19];
    let mut msg = data.to_vec();
    let bits = (data.len() as u64).wrapping_mul(8);
    msg.push(0x80);
    while msg.len() % 64 != 56 {
        msg.push(0);
    }
    msg.extend_from_slice(&bits.to_be_bytes());
    for block in msg.chunks_exact(64) {
        let mut w = [0u32; 64];
        for i in 0..16 {
            w[i] = u32::from_be_bytes([block[4 * i], block[4 * i + 1], block[4 * i + 2], block[4 * i + 3]]);
        }
        for i in 16..64 {
            let s0 = w[i - 15].rotate_right(7) ^ w[i - 15].rotate_right(18) ^ (w[i - 15] >> 3);
            let s1 = w[i - 2].rotate_right(17) ^ w[i - 2].rotate_right(19) ^ (w[i - 2] >> 10);
            w[i] = w[i - 16].wrapping_add(s0).wrapping_add(w[i - 7]).wrapping_add(s1);
        }
        let (mut a, mut b, mut c, mut d, mut e, mut f, mut g, mut hh) = (h[0], h[1], h[2], h[3], h[4], h[5], h[6], h[7]);
        for i in 0..64 {
            let t1 = hh
                .wrapping_add(e.rotate_right(6) ^ e.rotate_right(11) ^ e.rotate_right(25))
                .wrapping_add((e & f) ^ (!e & g))
                .wrapping_add(K[i])
                .wrapping_add(w[i]);
            let t2 = (a.rotate_right(2) ^ a.rotate_right(13) ^ a.rotate_right(22))
                .wrapping_add((a & b) ^ (a & c) ^ (b & c));
            hh = g;
            g = f;
            f = e;
            e = d.wrapping_add(t1);
            d = c;
            c = b;
            b = a;
            a = t1.wrapping_add(t2);
        }
        h[0] = h[0].wrapping_add(a);
        h[1] = h[1].wrapping_add(b);
        h[2] = h[2].wrapping_add(c);
        h[3] = h[3].wrapping_add(d);
        h[4] = h[4].wrapping_add(e);
        h[5] = h[5].wrapping_add(f);
        h[6] = h[6].wrapping_add(g);
        h[7] = h[7].wrapping_add(hh);
    }
    h.iter().map(|v| format!("{v:08x}")).collect()
}

/// SHA-256 of a PE image without its Authenticode signature (checksum and the certificate directory
/// entry zeroed; an unsigned file's whole-file hash when there is no certificate).
pub fn pe_image_sha256_hex(b: &[u8]) -> String {
    let u16_at = |at: usize| -> u32 {
        if at + 2 <= b.len() { b[at] as u32 | (b[at + 1] as u32) << 8 } else { 0 }
    };
    let u32_at = |at: usize| -> u32 { u16_at(at) | u16_at(at + 2) << 16 };
    let pe = u32_at(0x3c) as usize;
    if b.len() < 0x100 || pe + 24 + 0x90 > b.len() || u32_at(pe) != 0x0000_4550 {
        return sha256_hex(b);
    }
    let opt = pe + 24;
    let security = opt + (if u16_at(opt) == 0x20b { 112 } else { 96 }) + 4 * 8;
    if security + 8 > b.len() {
        return sha256_hex(b);
    }
    let cert_at = u32_at(security) as usize;
    let end = if cert_at > security + 8 && cert_at <= b.len() { cert_at } else { b.len() };
    let mut image = b[..end].to_vec();
    image[opt + 64..opt + 68].fill(0);
    image[security..security + 8].fill(0);
    sha256_hex(&image)
}

/// The decoded `drumsynth_eng_x64.dll` builds (image SHA-256; the 2025 build differs only in stamps).
pub const ENGINE_SHA256: &str = "9a5f168219c702514f07f3d568a348fc1438d9ffa287310467dd7887cc74c637";
pub const ENGINE_IMAGE_SHA256_FL25: &str = "1b503eb29b3a4c724dcc45e86c3fc0293dfcdba6a98595b613a666263362d818";

/// The recorded waves and the noise seed they imply.
#[derive(Clone, Debug)]
pub struct Waves {
    pub samples: Vec<i16>,
    pub seed: u32,
}

/// LYNX's own waves in the resource's places (the table says where each starts, ends and loops).
pub fn own_waves() -> Waves {
    let mut samples = vec![0i16; (WAVE_TABLE[17][1] >> 12) as usize + 2];
    for (k, w) in WAVE_TABLE.iter().enumerate() {
        let from = (w[0] >> 12) as usize;
        let to = (w[1] >> 12) as usize;
        let made = native_data::drum_synth_wave(k as i32, to - from + 1);
        for (i, &v) in made.iter().enumerate() {
            if from + i < samples.len() {
                // `lround` of the C++ (half away from zero): Rust's `round` agrees
                samples[from + i] = (v.clamp(-1.0, 1.0) * 32767.0).round() as i32 as i16;
            }
        }
    }
    Waves { samples, seed: FALLBACK_SEED }
}

/// The PE resource walk (`loadFlWaves` without the build check): type "WAVES", id 4003, first language.
fn parse_fl_waves(b: &[u8]) -> Option<Waves> {
    let u32_at = |off: usize| -> u32 {
        if off + 4 <= b.len() {
            u32::from_le_bytes([b[off], b[off + 1], b[off + 2], b[off + 3]])
        } else {
            0
        }
    };
    let u16_at = |off: usize| -> u16 {
        if off + 2 <= b.len() { u16::from_le_bytes([b[off], b[off + 1]]) } else { 0 }
    };
    let pe = u32_at(0x3c) as usize;
    let sections = u16_at(pe + 6) as usize;
    let opt_size = u16_at(pe + 20) as usize;
    let resource_rva = u32_at(pe + 24 + 112 + 16); // PE32+ data directory 2
    let offset = |rva: u32| -> usize {
        for i in 0..sections {
            let o = pe + 24 + opt_size + 40 * i;
            let (vs, va, rs, ro) = (u32_at(o + 8), u32_at(o + 12), u32_at(o + 16), u32_at(o + 20));
            if rva >= va && (rva as u64) < va as u64 + vs.max(rs) as u64 {
                return ro as usize + (rva - va) as usize;
            }
        }
        b.len()
    };
    let base = offset(resource_rva);
    if base >= b.len() {
        return None;
    }
    // directory entries: (id or name, offset); names are length-prefixed UTF-16
    let find = |dir: usize, mut matches: &mut dyn FnMut(u32) -> bool| -> u32 {
        let count = u16_at(base + dir + 12) as u32 + u16_at(base + dir + 14) as u32;
        for i in 0..count {
            let id = u32_at(base + dir + 16 + 8 * i as usize);
            let to = u32_at(base + dir + 20 + 8 * i as usize);
            if matches(id) {
                return to;
            }
        }
        0xffff_ffff
    };
    let type_dir = find(0, &mut |id| {
        if id & 0x8000_0000 == 0 {
            return false;
        }
        let at = base + (id & 0x7fff_ffff) as usize;
        if u16_at(at) != 5 {
            return false;
        }
        (0..5).all(|k| {
            let v = u16_at(at + 2 + 2 * k);
            if v < 128 {
                (v as u8).to_ascii_uppercase() == b"WAVES"[k]
            } else {
                false
            }
        })
    });
    if type_dir & 0x8000_0000 == 0 {
        return None;
    }
    let id_dir = find((type_dir & 0x7fff_ffff) as usize, &mut |id| id == 4003);
    if id_dir & 0x8000_0000 == 0 {
        return None;
    }
    let leaf = find((id_dir & 0x7fff_ffff) as usize, &mut |_| true); // the first language
    if leaf == 0xffff_ffff || leaf & 0x8000_0000 != 0 {
        return None;
    }
    let (data_rva, data_size) = (u32_at(base + leaf as usize), u32_at(base + leaf as usize + 4));
    let at = offset(data_rva);
    if at + data_size as usize > b.len()
        || data_size < 0x8f5c2
        || data_size / 2 < (WAVE_TABLE[17][1] >> 12) + 2
    {
        return None;
    }
    let samples: Vec<i16> = (0..(data_size / 2) as usize)
        .map(|i| i16::from_le_bytes([b[at + 2 * i], b[at + 2 * i + 1]]))
        .collect();
    // noise seed: base constant + the int16 at every 254th byte below 0x8F5C0 (mod 2^32)
    let mut seed = FALLBACK_SEED;
    for k in (0..0x8f5c0usize).step_by(0xfe) {
        let s = i16::from_le_bytes([b[at + k], b[at + k + 1]]);
        seed = seed.wrapping_add(s as i32 as u32);
    }
    Some(Waves { samples, seed })
}

/// FL's waves from the DLL bytes at `path` through `provider` (only the decoded builds).
pub fn load_fl_waves(provider: &dyn FileProvider, path: &str) -> Option<Waves> {
    let b = file_provider::read_any_separator(provider, path)?;
    if b.len() < 0x1000 {
        return None;
    }
    let image = pe_image_sha256_hex(&b);
    if image != ENGINE_SHA256 && image != ENGINE_IMAGE_SHA256_FL25 {
        return None; // only the decoded builds
    }
    parse_fl_waves(&b)
}

/// What a channel plays: FL's waves; LYNX's own when its path says so or FL's are not there; none
/// without a path.
pub fn load_waves(provider: &dyn FileProvider, path: &str) -> Option<Waves> {
    if path.is_empty() {
        return None;
    }
    if !native_data::is_own(path) {
        if let Some(fl) = load_fl_waves(provider, path) {
            return Some(fl);
        }
    }
    Some(own_waves())
}

/// True when `path` is the decoded drumsynth_eng_x64.dll build (its recorded waves can be read).
pub fn dll_usable(provider: &dyn FileProvider, path: &str) -> bool {
    !native_data::is_own(path) && load_fl_waves(provider, path).is_some()
}

// ---- the front-end (DrumSynthInstrument): voices, key -> patch, morph, voice modes, levels and pan ----

const INSTRUMENT_MAX_VOICES: usize = 16;
const INSTRUMENT_BLOCK: usize = 512;
const INSTRUMENT_CUT_FADE: f32 = 256.0;

#[derive(Clone, Default)]
struct InstrumentVoice {
    active: bool,
    released: bool,
    cut: bool,
    key: i32,
    slot: i32,
    mode: i32,
    note_id: u32,
    note_pan: f32,
    fade: f32,
    engine: EngineVoice,
}

#[derive(Clone)]
struct InstrumentSettings {
    patches: [i32; DRUM_SYNTH_PATCHES * DRUM_SYNTH_PATCH_PARAMS],
    pitch_cents: f32,
}

impl Default for InstrumentSettings {
    fn default() -> Self {
        let mut patches = [0i32; DRUM_SYNTH_PATCHES * DRUM_SYNTH_PATCH_PARAMS];
        for i in 0..patches.len() {
            patches[i] = DrumSynthInstrument::default_param(i % DRUM_SYNTH_PATCH_PARAMS);
        }
        Self { patches, pitch_cents: 0.0 }
    }
}

/// The DrumSynth Live instrument (`lynx::DrumSynthInstrument`).
pub struct DrumSynthInstrument {
    provider: Box<dyn FileProvider>,
    rate: f64,
    seed: u32,
    waves: Option<Waves>,
    loaded_path: String,
    voices: [InstrumentVoice; INSTRUMENT_MAX_VOICES],
    order: [usize; INSTRUMENT_MAX_VOICES],
    order_count: usize,
    buffer: [f32; INSTRUMENT_BLOCK],
    settings: InstrumentSettings,
    next_pan: f32,
    identity: NoteIdentity,
}

impl Default for DrumSynthInstrument {
    fn default() -> Self {
        Self::new(Box::new(NoFiles))
    }
}

impl DrumSynthInstrument {
    pub fn new(provider: Box<dyn FileProvider>) -> Self {
        Self {
            provider,
            rate: 44100.0,
            seed: FALLBACK_SEED,
            waves: None,
            loaded_path: String::new(),
            voices: std::array::from_fn(|_| InstrumentVoice::default()),
            order: [0; INSTRUMENT_MAX_VOICES],
            order_count: 0,
            buffer: [0.0; INSTRUMENT_BLOCK],
            settings: InstrumentSettings::default(),
            next_pan: 0.0,
            identity: NoteIdentity::default(),
        }
    }

    /// A fresh patch is silent (level 0); the knobs keep FL's centred defaults.
    fn default_param(i: usize) -> i32 {
        if i == 15 || i == 34 { -1 } else { 0 }
    }

    fn kill(&mut self, order_index: usize) {
        self.voices[self.order[order_index]].active = false;
        for k in order_index..self.order_count - 1 {
            self.order[k] = self.order[k + 1];
        }
        self.order_count -= 1;
    }

    fn make_engine(&self) -> Engine<'_> {
        let mut e = Engine::new(self.rate, self.waves.as_ref().map(|w| w.samples.as_slice()));
        e.set_seed(self.seed);
        e
    }
}

impl Instrument for DrumSynthInstrument {
    fn prepare(&mut self, sample_rate: f64) {
        self.rate = sample_rate;
        self.seed = self.waves.as_ref().map_or(FALLBACK_SEED, |w| w.seed);
        for v in &mut self.voices {
            v.active = false;
        }
        self.order_count = 0;
    }

    fn configure(&mut self, channel: &ChannelDef, _bpm: f64) {
        if channel.sample_path != self.loaded_path {
            self.loaded_path = channel.sample_path.clone();
            if let Some(w) = load_waves(self.provider.as_ref(), &self.loaded_path) {
                for v in &mut self.voices {
                    v.active = false;
                }
                self.order_count = 0;
                self.seed = w.seed;
                self.waves = Some(w);
            }
        }
        for i in 0..self.settings.patches.len() {
            self.settings.patches[i] = match channel.model_params.get(i).copied() {
                Some(v) if v.is_finite() => v.round() as i32,
                _ => Self::default_param(i % DRUM_SYNTH_PATCH_PARAMS),
            };
        }
        self.settings.pitch_cents = channel.sampler.pitch * 100.0;
    }

    fn set_next_note_expression(&mut self, pan: f32, _cents: f32, _porta: bool) {
        self.next_pan = pan;
    }

    fn set_parameter(&mut self, index: i32, value: f32) {
        let r = drum_param_ranges::drum_synth(index);
        if r.valid && value.is_finite() {
            self.settings.patches[index as usize] = r.raw(value) as i32;
        }
    }

    fn note_on(&mut self, key: i32, velocity: f32) {
        let pan = self.next_pan;
        self.next_pan = 0.0;
        let slot = key_to_slot(key);
        if slot < 0 {
            return;
        }
        let slot_u = slot as usize;
        let mode = self.settings.patches[DRUM_SYNTH_PATCH_PARAMS * slot_u + 24];
        if mode != 1 {
            for i in 0..self.order_count {
                let v = &mut self.voices[self.order[i]];
                if !v.cut && ((v.mode == 0 && v.slot == slot) || (v.mode > 1 && v.mode == mode)) {
                    v.cut = true;
                    v.fade = 1.0;
                }
            }
        }
        if self.order_count == INSTRUMENT_MAX_VOICES {
            self.kill(0);
        }
        let mut index = 0;
        while self.voices[index].active {
            index += 1;
        }
        let note_id = self.starting_note_id();
        let mut v = InstrumentVoice::default();
        v.active = true;
        v.key = key;
        v.slot = slot;
        v.mode = mode;
        v.note_pan = pan;
        v.note_id = note_id;
        let lv = Levels {
            init_vol: ((11.0f64.powf(1.28 * (velocity as f64).clamp(0.0, 1.0)) - 1.0) / 10.0) as f32,
            final_vol: 1.0,
            pitch_cents: self.settings.pitch_cents,
            fcut: 0.0,
            fres: 0.0,
        };
        let raw = engine_params(&self.settings.patches, key);
        let mut engine = self.make_engine();
        v.engine.trigger(&mut engine, &raw, &lv);
        self.seed = engine.seed;
        self.voices[index] = v;
        self.order[self.order_count] = index;
        self.order_count += 1;
    }

    fn note_off(&mut self, key: i32) {
        let off_id = self.ending_note_id();
        let raw = engine_params(&self.settings.patches, key);
        let waves = self.waves.as_ref().map(|w| w.samples.as_slice());
        let mut engine = Engine::new(self.rate, waves);
        engine.set_seed(self.seed);
        for v in &mut self.voices {
            if v.active && !v.released && v.key == key && (off_id == 0 || v.note_id == off_id) {
                v.released = true;
                v.engine.release(&engine, &raw);
            }
        }
    }

    fn all_notes_off(&mut self) {
        for v in &mut self.voices {
            if v.active && !v.cut {
                v.cut = true;
                v.fade = 1.0;
            }
        }
    }

    fn idle(&self) -> bool {
        self.order_count == 0
    }

    fn render(&mut self, left: &mut [f32], right: &mut [f32], n: usize, gl: f32, gr: f32) {
        if self.order_count == 0 || n == 0 {
            return;
        }
        let vol = ((gl * gl + gr * gr) * 0.5).sqrt();
        let channel_pan = if vol > 0.0 { gr.atan2(gl) * 1.2732395 - 1.0 } else { 0.0 };
        let mut done = 0;
        while done < n && self.order_count > 0 {
            let m = INSTRUMENT_BLOCK.min(n - done);
            let mut i = 0;
            while i < self.order_count {
                let vi = self.order[i];
                let mut engine = Engine::new(self.rate, self.waves.as_ref().map(|w| w.samples.as_slice()));
                engine.set_seed(self.seed);
                let finished = self.voices[vi].engine.render(&mut engine, &mut self.buffer[..m]);
                self.seed = engine.seed;
                let patch_base = DRUM_SYNTH_PATCH_PARAMS * self.voices[vi].slot as usize;
                let patch_level = self.settings.patches[patch_base];
                let patch_pan = self.settings.patches[patch_base + 1];
                let pan = (channel_pan + self.voices[vi].note_pan + patch_pan as f32 / 64.0).clamp(-1.0, 1.0);
                let angle = (1.0 + pan) * 0.78539816;
                let level = vol * vol * patch_gain(patch_level);
                let (vl, vr) = (level * angle.cos(), level * angle.sin());
                if self.voices[vi].cut {
                    for k in 0..m {
                        if self.voices[vi].fade <= 0.0 {
                            break;
                        }
                        left[done + k] += self.buffer[k] * vl * self.voices[vi].fade;
                        right[done + k] += self.buffer[k] * vr * self.voices[vi].fade;
                        self.voices[vi].fade -= 1.0 / INSTRUMENT_CUT_FADE;
                    }
                } else {
                    for k in 0..m {
                        left[done + k] += self.buffer[k] * vl;
                        right[done + k] += self.buffer[k] * vr;
                    }
                }
                if finished || (self.voices[vi].cut && self.voices[vi].fade <= 0.0) {
                    self.kill(i);
                } else {
                    i += 1;
                }
            }
            done += INSTRUMENT_BLOCK;
        }
    }

    fn note_identity(&self) -> &NoteIdentity {
        &self.identity
    }

    fn note_identity_mut(&mut self) -> &mut NoteIdentity {
        &mut self.identity
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn key_to_slot_maps_the_120_keys() {
        // keys 48…71 are slots 0…23; keys below 48 sit 24 slots higher; keys above 71 are their own slot
        assert_eq!(key_to_slot(48), 0);
        assert_eq!(key_to_slot(60), 12);
        assert_eq!(key_to_slot(71), 23);
        assert_eq!(key_to_slot(36), 60);
        assert_eq!(key_to_slot(47), 71);
        assert_eq!(key_to_slot(72), 72);
        assert_eq!(key_to_slot(84), 84);
        assert_eq!(key_to_slot(119), 119);
        assert_eq!(key_to_slot(120), -1);
    }

    #[test]
    fn a_patch_on_its_key_wins() {
        let mut patches = [0i32; DRUM_SYNTH_PATCHES * DRUM_SYNTH_PATCH_PARAMS];
        patches[DRUM_SYNTH_PATCH_PARAMS * key_to_slot(48) as usize..][..DRUM_SYNTH_PATCH_PARAMS].fill(10);
        patches[DRUM_SYNTH_PATCH_PARAMS * key_to_slot(60) as usize..][..DRUM_SYNTH_PATCH_PARAMS].fill(20);
        // no morph target, so each patch plays on its own
        patches[DRUM_SYNTH_PATCH_PARAMS * key_to_slot(48) as usize + 34] = -1;
        patches[DRUM_SYNTH_PATCH_PARAMS * key_to_slot(60) as usize + 34] = -1;
        let level = |key: i32| engine_params(&patches, key)[2] as f32;
        assert_eq!(level(48), 10.0);
        assert_eq!(level(60), 20.0);
        assert_eq!(level(72), 0.0);
        assert_eq!(level(49), 0.0); // no patch in that slot
    }

    #[test]
    fn patch_gain_is_one_at_128() {
        assert_eq!(patch_gain(128), 1.0);
        assert!(patch_gain(0) == 0.0);
        assert!(patch_gain(64) > 0.0 && patch_gain(64) < 1.0);
    }

    /// `morphFraction` of the C++ (Delphi's `Round` is applied later, in `engine_params`): the
    /// two-segment curve, its low branch, and 0 / 1 at the ends.
    #[test]
    fn morph_fraction_curve() {
        assert_eq!(morph_fraction(0), 0.0);
        assert!((morph_fraction(16) - 0.05).abs() < 1e-6); // m·0.4 (the low branch)
        assert!((morph_fraction(32) - 0.1).abs() < 1e-6); // exactly 0.1: not the low branch
        assert!((morph_fraction(64) - 0.5).abs() < 1e-6);
        assert!((morph_fraction(96) - 0.9).abs() < 1e-6); // exactly 0.9: the first segment
        assert!((morph_fraction(104) - 0.925).abs() < 1e-6); // above 0.9: the second segment
        assert_eq!(morph_fraction(128), 1.0);
        assert_eq!(morph_fraction(255), 1.0); // clamped at 128
    }

    /// Morph in `engineParams` (the C++): a full morph takes the target's values, a half morph
    /// rounds half to even as Delphi does, and the wave (15) and the second (24) are never morphed.
    #[test]
    fn engine_params_morph_rounds_half_to_even() {
        let mut patches = [0i32; DRUM_SYNTH_PATCHES * DRUM_SYNTH_PATCH_PARAMS];
        let (s, d) = (0usize, DRUM_SYNTH_PATCH_PARAMS * 12);
        patches[s + 2] = 10;
        patches[s + 3] = 0;
        patches[s + 4] = 0;
        patches[s + 15] = -1;
        patches[s + 24] = 7;
        patches[s + 34] = 60; // the target key (slot 12)
        patches[s + 37] = 128; // morph fully
        patches[d + 2] = 20;
        patches[d + 3] = 1;
        patches[d + 4] = 3;
        patches[d + 15] = 5;
        patches[d + 24] = 9;
        let p = engine_params(&patches, 48);
        assert_eq!(p[0], 45000);
        assert_eq!(p[2], 20);
        assert_eq!(p[3], 1);
        assert_eq!(p[4], 3);
        assert_eq!(p[15], 0x80); // −1 means wave 128, and the target's wave is ignored
        assert_eq!(p[24], 7); // the second is kept from the source

        patches[s + 37] = 64; // m = 0.5 → f = 0.5: 0.5 → 0, 1.5 → 2
        let p = engine_params(&patches, 48);
        assert_eq!(p[3], 0);
        assert_eq!(p[4], 2);

        patches[s + 34] = 200; // no target patch: no morph, and 24 is left at 0
        patches[s + 24] = 7;
        let p = engine_params(&patches, 48);
        assert_eq!(p[2], 10);
        assert_eq!(p[3], 0);
        assert_eq!(p[24], 0);
        assert_eq!(engine_params(&patches, 120)[0], 45000); // no slot
        assert!(engine_params(&patches, 120)[2..].iter().all(|&v| v == 0));
    }

    #[test]
    fn live_params_reads_a_version_four_state() {
        let mut state = Vec::new();
        state.extend_from_slice(&4u32.to_le_bytes());
        state.extend_from_slice(&60u32.to_le_bytes());
        for _ in 0..DRUM_SYNTH_PATCHES {
            state.push(0); // an empty name per patch
        }
        for i in 0..DRUM_SYNTH_PATCHES * DRUM_SYNTH_PATCH_PARAMS {
            state.extend_from_slice(&(i as i32).to_le_bytes());
        }
        let m = live_params(&state).expect("version 4");
        assert_eq!(m.len(), DRUM_SYNTH_PARAM_COUNT);
        assert_eq!(m[0], 0.0);
        assert_eq!(m[DRUM_SYNTH_PATCH_PARAMS], DRUM_SYNTH_PATCH_PARAMS as f32);
        assert_eq!(m[DRUM_SYNTH_EDITOR_KEY_INDEX], 60.0);
        assert_eq!(m[DRUM_SYNTH_EDITOR_KEY_INDEX + 1], 4.0);
        // version 1 is not handled
        state[0] = 1;
        assert!(live_params(&state).is_none());
    }

    #[test]
    fn a_triggered_voice_makes_sound_and_decays() {
        // a patch with a high level and short decay: the voice plays and then reports finished
        let mut patches = [0i32; DRUM_SYNTH_PATCHES * DRUM_SYNTH_PATCH_PARAMS];
        let patch = &mut patches[..DRUM_SYNTH_PATCH_PARAMS];
        patch[0] = 128; // level
        patch[4] = 128; // cutoff
        patch[7] = 100; // amp decay
        patch[13] = 100;
        patch[15] = 18; // no recorded wave
        patch[32] = 1; // noise band
        let mut engine = Engine::new(48000.0, None);
        let raw = engine_params(&patches, 60);
        let mut voice = EngineVoice::default();
        voice.trigger(&mut engine, &raw, &Levels::default());
        let mut first = vec![0.0f32; 512];
        voice.render(&mut engine, &mut first);
        assert!(first.iter().any(|&x| x != 0.0));
        let mut rest = vec![0.0f32; 48000];
        voice.render(&mut engine, &mut rest);
        // the short decay leaves the voice quiet
        assert!(rest.iter().rev().take(256).all(|&x| x.abs() < 1e-3));
    }

    #[test]
    fn sha256_matches_the_known_vectors() {
        assert_eq!(sha256_hex(b""), "e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855");
        assert_eq!(sha256_hex(b"abc"), "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad");
        assert_eq!(
            sha256_hex(b"abcdbcdecdefdefgefghfghighijhijkijkljklmklmnlmnomnopnopq"),
            "248d6a61d20638b8e5c026930c3e6039a33ce45964ff2167f6ecedd419db06c1"
        );
        // a non-PE file hashes whole; the synthetic PE below hashes with checksum + certificate zeroed
        assert_eq!(pe_image_sha256_hex(b"abc"), sha256_hex(b"abc"));
    }

    /// A minimal PE32+ with one section and a WAVES/4003 resource holding `data_size` bytes of a ramp.
    fn synthetic_dll(data_size: usize) -> Vec<u8> {
        const PE: usize = 0x80;
        const OPT: usize = 240;
        const RAW: usize = 0x400;
        let mut b = vec![0u8; RAW + 0x800 + data_size + 0x100];
        let put16 = |b: &mut Vec<u8>, at: usize, v: u16| b[at..at + 2].copy_from_slice(&v.to_le_bytes());
        let put32 = |b: &mut Vec<u8>, at: usize, v: u32| b[at..at + 4].copy_from_slice(&v.to_le_bytes());
        put32(&mut b, 0x3c, PE as u32);
        put32(&mut b, PE, 0x4550);
        put16(&mut b, PE + 6, 1); // sections
        put16(&mut b, PE + 20, OPT as u16);
        put16(&mut b, PE + 24, 0x20b); // PE32+
        put32(&mut b, PE + 24 + 112 + 16, 0x1000); // resource directory RVA
        let sec = PE + 24 + OPT;
        put32(&mut b, sec + 8, 0x200000); // virtual size
        put32(&mut b, sec + 12, 0x1000); // virtual address
        put32(&mut b, sec + 16, 0x200000); // raw size
        put32(&mut b, sec + 20, RAW as u32); // raw pointer
        let r = RAW; // resource base (file offset)
        put16(&mut b, r + 14, 1); // root: one id entry
        put32(&mut b, r + 16, 0x8000_0000 | 0x30); // name at +0x30 -> subdir at +0x40
        put32(&mut b, r + 20, 0x8000_0000 | 0x40);
        put16(&mut b, r + 0x30, 5);
        for (k, c) in b"WAVES".iter().enumerate() {
            put16(&mut b, r + 0x30 + 2 + 2 * k, *c as u16);
        }
        put16(&mut b, r + 0x40 + 14, 1); // id dir: one entry, id 4003
        put32(&mut b, r + 0x40 + 16, 4003);
        put32(&mut b, r + 0x40 + 20, 0x8000_0000 | 0x50);
        put16(&mut b, r + 0x50 + 14, 1); // language dir: first entry -> data entry at +0x60
        put32(&mut b, r + 0x50 + 16, 0);
        put32(&mut b, r + 0x50 + 20, 0x70);
        put32(&mut b, r + 0x70, 0x1800); // data RVA
        put32(&mut b, r + 0x70 + 4, data_size as u32);
        for i in 0..data_size / 2 {
            let v = (i % 251) as i16 - 125;
            b[RAW + 0x800 + 2 * i..RAW + 0x800 + 2 * i + 2].copy_from_slice(&v.to_le_bytes());
        }
        b
    }

    #[test]
    fn pe_resource_walk_reads_the_waves_and_seed() {
        let b = synthetic_dll(0x8f5c2);
        // the build check rejects it (its hash is not a decoded build's), the walk itself reads it
        let mut files = crate::file_provider::MemoryFiles::default();
        files.insert("drumsynth_eng_x64.dll", b.clone());
        assert!(load_fl_waves(&files, "drumsynth_eng_x64.dll").is_none());
        assert!(!dll_usable(&files, "drumsynth_eng_x64.dll"));

        let w = parse_fl_waves(&b).expect("resource walk");
        assert_eq!(w.samples.len(), 0x8f5c2 / 2);
        assert_eq!(w.samples[0], -125);
        assert_eq!(w.samples[250], 125);
        // seed: fallback + every 254th byte's int16 below 0x8F5C0
        let at = 0x400 + 0x800;
        let mut seed = FALLBACK_SEED;
        for k in (0..0x8f5c0usize).step_by(0xfe) {
            seed = seed.wrapping_add(i16::from_le_bytes([b[at + k], b[at + k + 1]]) as i32 as u32);
        }
        assert_eq!(w.seed, seed);
        assert_ne!(w.seed, FALLBACK_SEED);
        // too small a resource, and a missing WAVES type, are rejected
        assert!(parse_fl_waves(&synthetic_dll(0x100)).is_none());
        let mut no_type = b.clone();
        no_type[0x400 + 0x30] = 9; // name length 9, not "WAVES"
        assert!(parse_fl_waves(&no_type).is_none());
        assert!(parse_fl_waves(b"not a dll").is_none());
    }

    #[test]
    fn load_waves_falls_back_to_own_waves() {
        use crate::file_provider::{FileProvider, MemoryFiles, NoFiles};
        assert!(load_waves(&NoFiles, "").is_none());
        // no DLL on this computer: LYNX's own waves (both for a saved FL path and an own path)
        for path in ["C:\\FL\\drumsynth_eng_x64.dll", "lynxdata:drumsynth/1"] {
            let w = load_waves(&NoFiles, path).expect("own waves");
            assert_eq!(w.samples.len(), (WAVE_TABLE[17][1] >> 12) as usize + 2);
            assert_eq!(w.seed, FALLBACK_SEED);
            assert!(w.samples.iter().any(|&s| s != 0));
            assert!(!dll_usable(&NoFiles, path));
        }
        let mut files = MemoryFiles::default();
        files.insert("C:\\FL\\drumsynth_eng_x64.dll", synthetic_dll(0x8f5c2));
        assert_eq!(files.read("drumsynth_eng_x64.dll"), None);
        // the synthetic DLL is not a decoded build: own waves play instead
        let w = load_waves(&files, "C:\\FL\\drumsynth_eng_x64.dll").expect("fallback");
        assert_eq!(w.seed, FALLBACK_SEED);
        assert_eq!(load_waves(&files, "C:\\FL\\drumsynth_eng_x64.dll").unwrap().samples, own_waves().samples);
    }

    #[test]
    fn a_voice_plays_the_own_waves() {
        let w = own_waves();
        let mut patches = [0i32; DRUM_SYNTH_PATCHES * DRUM_SYNTH_PATCH_PARAMS];
        let patch = &mut patches[..DRUM_SYNTH_PATCH_PARAMS];
        patch[0] = 128;
        patch[4] = 128;
        patch[7] = 100;
        patch[13] = 100;
        patch[15] = 0; // recorded wave 0
        patch[16] = 64;
        patch[17] = 64; // wave level
        patch[32] = 1;
        let mut engine = Engine::new(48000.0, Some(&w.samples));
        engine.set_seed(w.seed);
        let raw = engine_params(&patches, 60);
        let mut voice = EngineVoice::default();
        voice.trigger(&mut engine, &raw, &Levels::default());
        let mut out = vec![0.0f32; 512];
        voice.render(&mut engine, &mut out);
        assert!(out.iter().any(|&x| x != 0.0));
        assert!(out.iter().all(|x| x.is_finite()));
    }

    #[test]
    fn drumsynth_live_engine_from_the_cpp_reference() {
        // Port of tests/tests.cpp TEST (drumsynth_live_engine): key mapping, a version-3 state, and the
        // engine's golden samples (the REA reference model at 48 kHz, fallback seed, FL velocity 100).
        assert_eq!(key_to_slot(48), 0);
        assert_eq!(key_to_slot(71), 23);
        assert_eq!(key_to_slot(0), 24);
        assert_eq!(key_to_slot(47), 71);
        assert_eq!(key_to_slot(72), 72);
        assert_eq!(key_to_slot(119), 119);
        assert_eq!(key_to_slot(120), -1);

        // a version-3 state: 120 names, 120 × 38 ints (send track −1 becomes 0 below version 4), flags
        let mut blob = Vec::new();
        let put = |blob: &mut Vec<u8>, v: u32| blob.extend_from_slice(&v.to_le_bytes());
        put(&mut blob, 3);
        put(&mut blob, 66);
        for i in 0..120 {
            blob.push(2);
            blob.push(b'a');
            blob.push(b'0' + (i % 10) as u8);
        }
        for i in 0..120 * 38 {
            put(&mut blob, (if i % 38 == 36 { -1 } else if i % 38 == 4 { 300 } else { 0 }) as u32);
        }
        put(&mut blob, 0);
        let parsed = live_params(&blob).expect("version 3");
        assert_eq!(parsed.len(), DRUM_SYNTH_PARAM_COUNT);
        assert_eq!(parsed[36], 0.0);
        assert_eq!(parsed[38 * 7 + 4], 300.0);
        assert_eq!(parsed[DRUM_SYNTH_EDITOR_KEY_INDEX], 66.0);
        blob.resize(500, 0);
        assert!(live_params(&blob).is_none());

        // patch on key 60 (slot 12): tone-mode Osc1 with sweep and click, noise-band Osc2, ring, 2 retriggers
        let patch: [i32; 38] = [
            100, 0, 10, -20, 300, 40, 50, 70, 90, 30, 600, 60, 10, 60, 80, -1, 0, 0, 2, 40, 60, 127, 0, 20, 0, 0, 0, 0,
            0, 0, 0, 0, 0, 30, -1, 0, 0, 64,
        ];
        let mut c = ChannelDef::default();
        c.model_params = vec![0.0; DRUM_SYNTH_PARAM_COUNT];
        for s in 0..120 {
            c.model_params[38 * s + 15] = -1.0;
            c.model_params[38 * s + 34] = -1.0;
        }
        for i in 0..38 {
            c.model_params[38 * 12 + i] = patch[i] as f32;
        }
        fn render(
            def: &ChannelDef,
            keys: &[(i32, usize)],
            total: usize,
            gl: f32,
            gr: f32,
        ) -> (Vec<f32>, Vec<f32>, DrumSynthInstrument) {
            let mut inst = DrumSynthInstrument::new(Box::new(NoFiles));
            inst.configure(def, 120.0);
            inst.prepare(48000.0);
            let mut l = vec![0.0f32; total];
            let mut r = vec![0.0f32; total];
            let mut s = 0;
            while s < total {
                for &(k, at) in keys {
                    if at == s {
                        inst.note_on(k, 100.0 / 128.0);
                    }
                }
                let m = 512.min(total - s);
                inst.render(&mut l[s..s + m], &mut r[s..s + m], m, gl, gr);
                s += 512;
            }
            (l, r, inst)
        }
        fn energy(x: &[f32], from: usize, to: usize) -> f64 {
            x[from..to].iter().map(|&v| (v as f64) * (v as f64)).sum()
        }

        let (l, r, mut inst) = render(&c, &[(60, 0)], 9600, 1.0, 1.0);
        // reference model (REA round 30 dsl_model.py, seed 0x56CE, FL velocity 100, V = 1, centre: × g(100)·cos(π/4))
        let golden: [(usize, f32); 7] = [
            (0, -0.0074092713),
            (10, -0.13961405),
            (100, -0.47290668),
            (1000, -0.29188696),
            (3000, -0.22130175),
            (6000, -0.049537566),
            (9599, 0.010392102),
        ];
        for (i, v) in golden {
            // 1e-5 instead of the C++ test's 2e-6: the reference model used the C++ CRT's exp,
            // the Rust libm differs in the last bits (the largest difference is 3.4e-6).
            assert!((l[i] - v).abs() < 1e-5, "left[{i}] = {} not {v}", l[i]);
            assert!((r[i] - v).abs() < 1e-5, "right[{i}] = {} not {v}", r[i]);
        }
        let mut tail = vec![0.0f32; 48000 * 4];
        let mut tail_r = vec![0.0f32; tail.len()];
        let tail_len = tail.len();
        inst.render(&mut tail, &mut tail_r, tail_len, 1.0, 1.0);
        assert!(inst.idle()); // the engine reported the voice finished

        // a key without a patch level (slot 0, level 0) and a key outside the 120 patches are silent
        assert_eq!(energy(&render(&c, &[(48, 0), (125, 0)], 4096, 1.0, 1.0).0, 0, 4096), 0.0);
        // mono: a second hit on the same key cuts the first; poly: both ring together (Osc2 off: no noise)
        let mut tone = c.clone();
        tone.model_params[38 * 12 + 14] = 0.0;
        let single = render(&tone, &[(60, 0)], 8192, 1.0, 1.0).0;
        let mono = render(&tone, &[(60, 0), (60, 2048)], 8192, 1.0, 1.0).0;
        let mut poly = tone.clone();
        poly.model_params[38 * 12 + 24] = 1.0;
        let both = render(&poly, &[(60, 0), (60, 2048)], 8192, 1.0, 1.0).0;
        let (mut mono_diff, mut poly_diff) = (0.0f64, 0.0f64);
        for i in 2048 + 300..8192 {
            // after the cut fade: mono = only the second hit, a copy of the first
            mono_diff += (mono[i] - single[i - 2048]).abs() as f64;
            poly_diff += (both[i] - single[i - 2048]).abs() as f64;
        }
        assert!(mono_diff < 1e-3 && poly_diff > 1.0);
        // patch pan +64 → right only; channel volume counts twice (FL applies Final.Vol in the engine and at the host)
        let mut right = c.clone();
        right.model_params[38 * 12 + 1] = 64.0;
        let (pl, pr, _) = render(&right, &[(60, 0)], 4096, 1.0, 1.0);
        assert!(energy(&pl, 0, 4096) < 1e-12 * energy(&pr, 0, 4096) && energy(&pr, 0, 4096) > 1.0);
        let full = render(&tone, &[(60, 0)], 4096, 1.0, 1.0).0;
        let half = render(&tone, &[(60, 0)], 4096, 0.5, 0.5).0;
        assert!((half[100] - 0.25 * full[100]).abs() < 1e-6 && full[100].abs() > 0.01);
    }

    #[test]
    fn instrument_plays_configures_chokes_and_stops() {
        let mut inst = DrumSynthInstrument::new(Box::new(NoFiles));
        inst.prepare(48000.0);
        assert!(inst.idle());

        let mut ch = ChannelDef::default();
        ch.sample_path = "lynxdata:drumsynth/1".to_string();
        ch.model_params = vec![0.0; DRUM_SYNTH_PATCHES * DRUM_SYNTH_PATCH_PARAMS];
        let slot = key_to_slot(60) as usize;
        let base = slot * DRUM_SYNTH_PATCH_PARAMS;
        ch.model_params[base] = 128.0; // level
        ch.model_params[base + 4] = 128.0; // cutoff
        ch.model_params[base + 7] = 100.0; // amp decay
        ch.model_params[base + 8] = 100.0; // amp level (env 1 starts above the finished threshold)
        ch.model_params[base + 13] = 100.0;
        ch.model_params[base + 15] = -1.0; // no recorded wave
        ch.model_params[base + 24] = 0.0; // Mono mode (same slot chokes)
        ch.model_params[base + 32] = 1.0; // noise band
        ch.model_params[base + 34] = -1.0; // no morph
        inst.configure(&ch, 120.0);

        inst.set_next_note_id(1);
        inst.note_on(60, 1.0);
        assert!(!inst.idle());
        let (mut l, mut r) = (vec![0.0f32; 512], vec![0.0f32; 512]);
        inst.render(&mut l, &mut r, 512, 1.0, 1.0);
        assert!(l.iter().any(|&x| x != 0.0));
        assert!(r.iter().any(|&x| x != 0.0));
        assert!(l.iter().chain(r.iter()).all(|x| x.is_finite()));

        // A second hit on the same Mono slot cuts the first voice (order_count drops back to 1 after 256 samples).
        inst.set_next_note_id(2);
        inst.note_on(60, 1.0);
        assert_eq!(inst.order_count, 2);
        l.fill(0.0);
        r.fill(0.0);
        inst.render(&mut l, &mut r, 512, 1.0, 1.0);
        assert_eq!(inst.order_count, 1);

        // note_off with non-matching id leaves the voice unreleased; matching id releases it.
        inst.set_next_note_off_id(1);
        inst.note_off(60);
        assert!(!inst.voices[inst.order[0]].released);
        inst.set_next_note_off_id(2);
        inst.note_off(60);
        assert!(inst.voices[inst.order[0]].released);

        // all_notes_off cuts all active voices and finishes within 512 samples.
        inst.all_notes_off();
        l.fill(0.0);
        r.fill(0.0);
        inst.render(&mut l, &mut r, 512, 1.0, 1.0);
        assert!(inst.idle());

        // set_parameter(base, 0.0) silences the patch level.
        inst.set_parameter(base as i32, 0.0);
        inst.note_on(60, 1.0);
        l.fill(0.0);
        r.fill(0.0);
        inst.render(&mut l, &mut r, 512, 1.0, 1.0);
        assert!(l.iter().all(|&x| x == 0.0));
    }
}
