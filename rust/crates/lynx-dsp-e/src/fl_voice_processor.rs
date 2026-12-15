//! Port of `src/core/FlVoiceProcessor.h`: the plugin voice processor FL's Delphi generators carry.
//!
//! Five channel articulators (pan, volume, cutoff, resonance, pitch: envelopes with tensions and
//! LFOs, stepped once per sequencer tick), the channel filter (fast LP, 12 dB LP/BP/HP/BS, 24 dB
//! LP, SVF LP ×1/×2, Mod X/Y), FL's x87 pan law, the gain ramps and the 3x Osc mix with the end
//! fade.
//!
//! Float/double operation order follows the original. The C++ runs some stages on the x87 in
//! 80-bit `long double`; stable Rust has no 80-bit float, so those stages use `f64` (the same
//! choice `lynx-dsp` documents for the x87 precision control). Everything stored between calls
//! keeps the original type (`f32` state, `f64` fast-filter state).

use std::sync::OnceLock;

use crate::ipp_cos::{cos32f_a11, end_fade_table};

const SNAPSHOT_SIZE: usize = 364;

fn bits_of(x: f32) -> i32 {
    x.to_bits() as i32
}

/// cvtsd2si: round half to even
fn round_even(x: f64) -> i64 {
    x.round_ties_even() as i64
}

// ----------------------------------------------------------------------------------------- tables

struct LfoTables {
    tri: [f32; 16384],
    sqr: [f32; 16384],
}

fn sine_table() -> &'static [f32; 16384] {
    static TABLE: OnceLock<[f32; 16384]> = OnceLock::new();
    TABLE.get_or_init(|| {
        let mut t = [0.0f32; 16384];
        for (i, v) in t.iter_mut().enumerate() {
            *v = ((2 * i) as f64 * std::f64::consts::PI / 16384.0).sin() as f32;
        }
        t
    })
}

fn lfo_tables() -> &'static LfoTables {
    static TABLES: OnceLock<LfoTables> = OnceLock::new();
    TABLES.get_or_init(|| {
        let mut tri = [0.0f32; 16384];
        let mut sqr = [0.0f32; 16384];
        for i in 0..8192 {
            tri[(i + 0x3000) & 0x3fff] = ((i << 2) as f64 / 16384.0 - 1.0) as f32;
        }
        for i in 8192..16384 {
            tri[(i + 0x3000) & 0x3fff] = (1.0 - ((i - 0x2000) * 4) as f64 / 16384.0) as f32;
        }
        for (i, v) in sqr.iter_mut().enumerate() {
            *v = if i < 8192 { 1.0 } else { -1.0 };
        }
        LfoTables { tri, sqr }
    })
}

fn lfo_table(shape: i32) -> &'static [f32; 16384] {
    let shape = shape.clamp(0, 2);
    match shape {
        0 => sine_table(),
        1 => &lfo_tables().tri,
        _ => &lfo_tables().sqr,
    }
}

/// knob value → ticks
fn to_ticks(v: i32, e: f64) -> i32 {
    if v < 0x65 {
        return 0;
    }
    let x = (v as f64 * 1.52587890625e-05) as f32;
    let d = ((x as f64) * 1001.0f64.ln()).exp();
    round_even((d - 1.0) as f32 as f64 * e) as i32
}

// ---------------------------------------------------------------------------------------- tension

#[derive(Clone, Copy, Default)]
pub struct Tension {
    pub v: f32,
    pub inv: f32,
    pub l: f32,
}

fn make_tension(t: i32) -> Tension {
    let sign = if t == 0 { 0 } else if t < 0 { -1 } else { 1 };
    let a = ((t as f32 * 0.0078125f32) as f64).abs();
    let d = (a as f32 as f64 * 6347.0f64.ln()).exp();
    let mut r = Tension { v: (sign as f32 * (d - 1.0) as f32) * 0.1f32, inv: 0.0, l: 0.0 };
    if r.v != 0.0 {
        r.inv = (1.0 / (r.v as f64).abs()) as f32;
        r.l = ((r.v as f64).abs() + 1.0).ln() as f32;
    }
    r
}

fn shape(x: f32, t: &Tension) -> f32 {
    let mut d = x as f64;
    if bits_of(t.v) != 0 {
        if bits_of(t.v) >= 0 {
            d = 1.0 - (((1.0 - d) * t.l as f64).exp() - 1.0) * t.inv as f64;
        } else {
            d = ((d * t.l as f64).exp() - 1.0) * t.inv as f64;
        }
    }
    d as f32
}

fn unshape(y: f32, t: &Tension) -> f32 {
    let mut d = y as f64;
    if t.v != 0.0 {
        if bits_of(t.v) >= 0 {
            d = 1.0 - ((1.0 - d) * (t.v as f64).abs() + 1.0).ln() / t.l as f64;
        } else {
            d = (d * (t.v as f64).abs() + 1.0).ln() / t.l as f64;
        }
    }
    d as f32
}

// ------------------------------------------------------------------------------------ articulator

/// One articulator's settings (a 0xDA record of 17 ints).
#[derive(Clone, Copy)]
pub struct Rec {
    pub flags: i32,
    pub enabled: i32,
    pub attack_raw: i32,
    pub amount_raw: i32,
    pub lfo_amount_raw: i32,
    pub delay: i32,
    pub hold: i32,
    pub lfo_delay: i32,
    pub att: f32,
    pub sus: f32,
    pub dec: f32,
    pub rel: f32,
    pub amt: f32,
    pub lfo_fade: f32,
    pub lfo_amt: f32,
    pub lfo_inc: u32,
    pub global_phase: u32,
    pub table: &'static [f32; 16384],
    pub tens: [Tension; 3],
    /// FL Studio Mobile's build of the envelope (predelay and hold last one tick more, the
    /// attack's position is not clamped to 1).
    pub mobile: bool,
}

impl Default for Rec {
    fn default() -> Self {
        Self {
            flags: 0,
            enabled: 0,
            attack_raw: 0,
            amount_raw: 0,
            lfo_amount_raw: 0,
            delay: 0,
            hold: 0,
            lfo_delay: 0,
            att: 0.0,
            sus: 0.0,
            dec: 0.0,
            rel: 0.0,
            amt: 0.0,
            lfo_fade: 0.0,
            lfo_amt: 0.0,
            lfo_inc: 0,
            global_phase: 0,
            table: sine_table(),
            tens: [Tension::default(); 3],
            mobile: false,
        }
    }
}

impl Rec {
    pub fn build(&mut self, r: &[i32; 17], ppq: i32, tempo: f64) {
        self.flags = r[0];
        self.enabled = r[1];
        self.attack_raw = r[3];
        self.amount_raw = r[8];
        self.lfo_amount_raw = r[11];
        let d6 = (((ppq >> 2) as f64 / 48.0) * 24576.0) / 1000.0;
        let e = if self.flags & 1 != 0 { d6 } else { d6 * tempo / 120.0 };
        self.delay = to_ticks(r[2], e);
        self.att = (1.0 / (to_ticks(r[3], e) as f64 + 1.0)) as f32;
        self.hold = to_ticks(r[4], e);
        self.dec = (-1.0 / (to_ticks(r[5], e) as f64 + 1.0)) as f32;
        self.sus = r[6] as f32 * 0.0078125;
        self.rel = (-1.0 / (to_ticks(r[7], e) as f64 + 1.0)) as f32;
        self.amt = r[8] as f32 * 0.0078125;
        for k in 0..3 {
            self.tens[k] = make_tension(r[14 + k]);
        }
        let e2 = if self.flags & 2 != 0 { d6 } else { d6 * tempo / 120.0 };
        self.lfo_delay = to_ticks(r[9], e2);
        self.lfo_fade = (1.0 / (to_ticks(r[10], e2) as f64 + 1.0)) as f32;
        self.lfo_inc = (0x100000000u64 / to_ticks(r[12], e2).max(3) as u64) as u32;
        self.lfo_amt = r[11] as f32 * 0.0078125;
        self.table = lfo_table(r[13]);
    }
}

/// The 364-byte snapshot: pan, volume, cutoff, resonance, pitch; Mod X (0x15c), Mod Y (0x160),
/// type (0x168).
#[derive(Clone)]
pub struct Settings {
    pub recs: [Rec; 5],
    pub mod_x: i32,
    pub mod_y: i32,
    pub r#type: i32,
    pub has_global: bool,
    /// the library's rate ratio `float(44100/fs)` and ramp limit `float(ratio·0.001)`
    pub rate_ratio: f32,
    pub ramp_limit: f32,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            recs: [Rec::default(); 5],
            mod_x: 256,
            mod_y: 0,
            r#type: 0,
            has_global: false,
            rate_ratio: 1.0,
            ramp_limit: 0.001,
        }
    }
}

fn read_i32(s: &[u8], o: usize) -> i32 {
    i32::from_le_bytes([s[o], s[o + 1], s[o + 2], s[o + 3]])
}

impl Settings {
    pub fn set_mobile(&mut self, on: bool) {
        for r in &mut self.recs {
            r.mobile = on;
        }
    }

    pub fn set_rate(&mut self, fs: f64) {
        self.rate_ratio = (44100.0 / fs) as f32;
        self.ramp_limit = (self.rate_ratio as f64 * 0.001) as f32;
    }

    /// ProcessEvent 0 / SetTimeSig: new tick counts, the global LFO phases kept.
    pub fn retime(&mut self, s: &[u8], ppq: i32, tempo: f64) {
        let keep = self.has_global;
        let mut phases = [0u32; 5];
        for k in 0..5 {
            phases[k] = self.recs[k].global_phase;
        }
        self.build(s, ppq, tempo);
        if keep {
            for k in 0..5 {
                self.recs[k].global_phase = phases[k];
            }
        }
    }

    /// NewTick: the global LFOs advance.
    pub fn advance_global(&mut self) {
        for r in &mut self.recs {
            if r.flags & 0x20 != 0 {
                r.global_phase = r.global_phase.wrapping_add(r.lfo_inc);
            }
        }
    }

    pub fn build(&mut self, s: &[u8], ppq: i32, tempo: f64) {
        self.has_global = false;
        for k in 0..5 {
            let mut r = [0i32; 17];
            for (j, v) in r.iter_mut().enumerate() {
                *v = read_i32(s, 0x44 * k + 4 * j);
            }
            self.recs[k].build(&r, ppq, tempo);
            self.has_global = self.has_global || (self.recs[k].flags & 0x20) != 0;
        }
        self.mod_x = read_i32(s, 0x15c);
        self.mod_y = read_i32(s, 0x160);
        self.r#type = read_i32(s, 0x168);
    }
}

/// The plugin's defaults: neutral records, the volume one with flag 4 and release tension −101.
pub fn default_snapshot() -> [u8; SNAPSHOT_SIZE] {
    let mut s = [0u8; SNAPSHOT_SIZE];
    for k in 0..5 {
        let r: [i32; 17] = [
            if k == 1 { 4 } else { 0 },
            0,
            100,
            20000,
            20000,
            30000,
            50,
            20000,
            0,
            100,
            20000,
            0,
            32950,
            0,
            0,
            0,
            if k == 1 { -101 } else { 0 },
        ];
        for (j, v) in r.iter().enumerate() {
            s[0x44 * k + 4 * j..0x44 * k + 4 * j + 4].copy_from_slice(&v.to_le_bytes());
        }
    }
    s[0x15c..0x160].copy_from_slice(&256i32.to_le_bytes());
    s
}

/// Per-voice articulator state.
#[derive(Clone, Copy)]
pub struct Art {
    pub cnt: i32,
    pub state: i32,
    pub lfo_delay: i32,
    pub phase: u32,
    pub pos: f32,
    pub val: f32,
    pub fade: f32,
    pub lfo: f32,
}

impl Default for Art {
    fn default() -> Self {
        Self { cnt: 0, state: 1, lfo_delay: 0, phase: 0, pos: 0.0, val: 0.0, fade: 0.0, lfo: 0.0 }
    }
}

impl Art {
    pub fn init(&mut self, s: &Rec) {
        self.cnt = 0;
        if s.delay < 1 || s.enabled == 0 {
            self.state = 1;
            if (s.flags & 4 == 0 || s.enabled != 0) && (s.enabled == 0 || s.attack_raw != 100) {
                self.pos = 0.0;
            } else {
                self.pos = 1.0;
                self.state = if s.hold < 1 { 3 } else { 2 };
            }
        } else {
            self.state = 0;
            self.pos = 0.0;
        }
        self.val = self.pos;
        self.lfo_delay = s.lfo_delay;
        self.phase = 0;
        self.fade = 0.0;
        self.lfo = 0.0;
    }

    pub fn step(&mut self, s: &Rec) {
        if s.enabled != 0 {
            match self.state {
                2 => {
                    self.cnt += 1;
                    if if s.mobile { s.hold < self.cnt } else { s.hold <= self.cnt } {
                        self.state = 3;
                    }
                }
                0 => {
                    self.cnt += 1;
                    if if s.mobile { s.delay < self.cnt } else { s.delay <= self.cnt } {
                        self.state = 1;
                    }
                }
                1 => {
                    self.pos += s.att;
                    if 1.0f32 <= self.pos {
                        if !s.mobile {
                            self.pos = 1.0;
                        }
                        if s.hold < 1 {
                            self.state = 3;
                        } else {
                            self.cnt = 0;
                            self.state = 2;
                        }
                    }
                    self.val = shape(self.pos, &s.tens[0]);
                }
                3 => {
                    self.pos += s.dec;
                    self.val = shape(self.pos, &s.tens[1]);
                    if self.val <= s.sus {
                        self.val = s.sus;
                        self.pos = unshape(self.val, &s.tens[1]);
                        self.cnt = 0;
                        self.state = 4;
                    }
                }
                6 => {
                    self.pos += s.rel;
                    self.val = shape(self.pos, &s.tens[2]);
                }
                _ => {}
            }
            if self.state > 2 && self.val < 5.96046448e-08 {
                self.val = 0.0;
                self.state = 9;
            }
        }
        if self.lfo_delay == 0 {
            self.phase = if s.flags & 0x20 != 0 {
                s.global_phase
            } else {
                self.phase.wrapping_add(s.lfo_inc)
            };
            self.lfo = s.table[(self.phase >> 18) as usize];
            if self.fade != 1.0 {
                self.fade += s.lfo_fade;
                if 1.0 < self.fade {
                    self.fade = 1.0;
                }
                self.lfo *= self.fade;
            }
        } else {
            self.lfo_delay -= 1;
        }
    }

    /// The release stage starts from the current level.
    pub fn release(&mut self, s: &Rec) {
        if self.state < 7 {
            self.pos = unshape(self.val, &s.tens[2]);
            self.cnt = 0;
            self.state = 6;
        }
    }
}

// ----------------------------------------------------------------------------------------- filters

/// filter kinds by type index: (kind, second stage)
const FILTER_KIND: [[i32; 2]; 8] =
    [[0, 0], [1, 0], [2, 0], [3, 0], [4, 0], [1, 1], [6, 0], [6, 1]];

fn ln601f() -> f32 {
    601.0f64.ln() as f32
}
const INV600F: f32 = 1.0 / 600.0;

fn ln51f() -> f32 {
    51.0f64.ln() as f32
}
fn ln51r() -> f32 {
    (51.0f64.ln() * 80.0 / 128.0) as f32
}

/// the fast LP's coefficient and feedback
fn coef_fast(x: f32, y: f32, c: &mut f32, q: &mut f32, r: f32) {
    if !(0.0 < x) {
        *c = 0.0;
    } else if !(x < 1.0) {
        *c = 1.0;
    } else {
        *c = ((((x * ln601f()) as f64).exp() - 1.0) * INV600F as f64) as f32 * r;
        if !(1.0 > *c) {
            *c = 1.0;
        }
    }
    if !(0.0 < y) {
        *q = 0.0;
    } else {
        let y = y.min(1.0);
        let e = (((1.0 - y * 0.625) * ln601f()) as f64).exp();
        *q = 1.0 - (e - 1.0) as f32 * INV600F;
    }
}

/// 12 dB biquads (kinds 1 LP, 2 BP, 3 HP, 4 band stop) → b0 b1 b2 a1 a2
fn coef_biquad(kind: i32, x: f32, y: f32, fc: &mut f32, fq: &mut f32, b: &mut [f32; 5], r: f32) {
    *fc = (((((x * ln51f()) as f64).exp() - 1.0) * 0.0596f32 as f64 + 0.02) * r as f64) as f32;
    let lo = (r as f64 * 0.02) as f32;
    if lo > *fc {
        *fc = lo;
    } else if *fc > 3.0 {
        *fc = 3.0;
    }
    if 0.0 < y {
        let y = y.min(1.0);
        *fq = ((((y * ln51r()) as f64).exp() - 1.0) * 0.4f32 as f64 + 0.1) as f32;
    } else {
        *fq = 0.1;
    }
    let s = (*fc as f64).sin() as f32;
    let co = (*fc as f64).cos() as f32;
    let alpha = (s / (*fq * 2.0)) as f64;
    let cs = co as f64;
    let d = 1.0 / (alpha + 1.0);
    let a1 = (d * cs * -2.0) as f32;
    let a2 = (d * (1.0 - alpha)) as f32;
    let (b0, b1, b2);
    if kind == 1 {
        b1 = (d * (1.0 - cs)) as f32;
        b0 = b1 * 0.5;
        b2 = b0;
    } else if kind == 2 {
        b1 = 0.0;
        b0 = (d * alpha) as f32;
        b2 = (d * -alpha) as f32;
    } else if kind == 3 {
        b1 = (d * -(cs + 1.0)) as f32;
        b0 = -b1 * 0.5;
        b2 = b0;
    } else {
        b1 = a1;
        b0 = d as f32;
        b2 = d as f32;
    }
    b[0] = b0;
    b[1] = b1;
    b[2] = b2;
    b[3] = a1;
    b[4] = a2;
}

/// state-variable filter frequency and damping
fn coef_svf(x: f32, y: f32, c: &mut f32, q: &mut f32, r: f32) {
    if !(0.0 < x) {
        *c = 0.0;
    } else {
        *c = ((((x as f64) * 26.0f64.ln()).exp() - 1.0) as f32 * 0.04) * r;
        if !(1.0 > *c) {
            *c = 1.0;
        }
    }
    if !(0.0 < y) {
        *q = 1.0;
    } else if !(y < 1.0) {
        *q = 0.2;
    } else {
        *q = 1.0 - y * 0.8;
    }
}

/// values below 2^-24 in magnitude become 0
fn flush_small(v: &mut [f32]) {
    for x in v.iter_mut() {
        if (x.to_bits() << 1) < (864026624u32 << 1) {
            *x = 0.0;
        }
    }
}

/// one-pole with feedback, coefficient ramped per sample; state yL yR vL vR.
fn render_fast(st: &mut [f64; 4], damp: f32, x: &[f32], y: &mut [f32], n: usize, c0: f32, dc: f32) {
    let mut yl = st[0];
    let mut yr = st[1];
    let mut vl = st[2];
    let mut vr = st[3];
    let mut c = c0 as f64;
    let dcl = dc as f64;
    let dm = damp as f64;
    for i in 0..n {
        let mut t = (x[2 * i] as f64 - yl) * c;
        vl += t;
        yl += vl;
        vl *= dm;
        y[2 * i] = yl as f32;
        t = (x[2 * i + 1] as f64 - yr) * c;
        vr += t;
        yr += vr;
        vr *= dm;
        y[2 * i + 1] = yr as f32;
        c += dcl;
    }
    let flush = |v: f64| if v.abs() <= 5.96046448e-08f32 as f64 { 0.0 } else { v };
    st[2] = flush(vl);
    st[0] = flush(yl);
    st[3] = flush(vr);
    st[1] = flush(yr);
}

/// direct-form-I biquad; state x1L x1R x2L x2R y1L y1R y2L y2R (floats)
fn render_biquad(st: &mut [f32; 16], b: &[f32; 5], x: &[f32], y: &mut [f32], n: usize) {
    let b0 = b[0] as f64;
    let b1 = b[1] as f64;
    let b2 = b[2] as f64;
    let a1 = b[3] as f64;
    let a2 = b[4] as f64;
    for i in 0..n {
        for ch in 0..2 {
            let x2 = st[2 + ch] as f64;
            let x1 = st[ch] as f64;
            st[2 + ch] = st[ch];
            let mut acc = x1 * b1 + x2 * b2;
            let y2 = st[6 + ch] as f64;
            let y1 = st[4 + ch] as f64;
            st[6 + ch] = st[4 + ch];
            acc -= y1 * a1;
            acc -= y2 * a2;
            let inp = x[2 * i + ch];
            st[ch] = inp;
            let out = (acc + inp as f64 * b0) as f32;
            st[4 + ch] = out;
            y[2 * i + ch] = out;
        }
    }
    flush_small(&mut st[..8]);
}

/// in-place second stage: chunked so the input and output buffers never alias
fn render_biquad_in_place(st: &mut [f32; 16], b: &[f32; 5], y: &mut [f32], n: usize) {
    let mut tmp = [0.0f32; 512];
    let mut off = 0;
    while off < n {
        let m = (n - off).min(256);
        tmp[..2 * m].copy_from_slice(&y[2 * off..2 * off + 2 * m]);
        render_biquad(st, b, &tmp[..2 * m], &mut y[2 * off..2 * off + 2 * m], m);
        off += m;
    }
}

/// state-variable low-pass; state lowL lowR bandL bandR (extended within the block).
fn render_svf(st: &mut [f32; 16], fc: f32, fq: f32, x: &[f32], y: &mut [f32], n: usize) {
    let f = fc as f64;
    let q = fq as f64;
    let mut low_l = st[0] as f64;
    let mut low_r = st[1] as f64;
    let mut bl = st[2] as f64;
    let mut br = st[3] as f64;
    for i in 0..n {
        low_l += bl * f;
        bl += (-(bl * q + low_l) + x[2 * i] as f64) * f;
        y[2 * i] = low_l as f32;
        low_r += br * f;
        br += (-(br * q + low_r) + x[2 * i + 1] as f64) * f;
        y[2 * i + 1] = low_r as f32;
    }
    st[0] = low_l as f32;
    st[1] = low_r as f32;
    st[2] = bl as f32;
    st[3] = br as f32;
    flush_small(&mut st[..8]);
}

fn render_svf_in_place(st: &mut [f32; 16], fc: f32, fq: f32, y: &mut [f32], n: usize) {
    let mut tmp = [0.0f32; 512];
    let mut off = 0;
    while off < n {
        let m = (n - off).min(256);
        tmp[..2 * m].copy_from_slice(&y[2 * off..2 * off + 2 * m]);
        render_svf(st, fc, fq, &tmp[..2 * m], &mut y[2 * off..2 * off + 2 * m], m);
        off += m;
    }
}

// ------------------------------------------------------------------------------------------ proc

/// Per-voice processor.
#[derive(Clone)]
pub struct Proc {
    pub arts: [Art; 5],
    /// 2 = the volume articulator starts above "attack" (gains start at their target)
    pub first: i32,
    pub gains_set: bool,
    pub released: bool,
    pub gl: f32,
    pub gr: f32,
    pub pan: f32,
    pub vol: f32,
    pub cut: f32,
    pub res: f32,
    pub pitch: f32,
    pub note_cut: f32,
    pub note_res: f32,
    pub kind: i32,
    pub stage2: i32,
    pub active: bool,
    pub fc: f32,
    pub fq: f32,
    pub b: [f32; 5],
    pub fst: [f64; 4],
    pub st1: [f32; 16],
    pub st2: [f32; 16],
    pub end_pos: i32,
}

impl Default for Proc {
    fn default() -> Self {
        Self {
            arts: [Art::default(); 5],
            first: 2,
            gains_set: false,
            released: false,
            gl: 0.0,
            gr: 0.0,
            pan: 0.0,
            vol: 1.0,
            cut: 0.0,
            res: 0.0,
            pitch: 0.0,
            note_cut: 0.0,
            note_res: 0.0,
            kind: 0,
            stage2: 0,
            active: false,
            fc: 0.0,
            fq: 0.0,
            b: [0.0; 5],
            fst: [0.0; 4],
            st1: [0.0; 16],
            st2: [0.0; 16],
            end_pos: -1,
        }
    }
}

impl Proc {
    pub fn init(&mut self, s: &Settings) {
        for k in 0..5 {
            self.arts[k].init(&s.recs[k]);
        }
        self.first = if self.arts[1].state > 1 { 2 } else { 1 };
        self.gains_set = false;
        self.released = false;
        self.gl = 0.0;
        self.gr = 0.0;
        self.pan = 0.0;
        self.cut = 0.0;
        self.res = 0.0;
        self.pitch = 0.0;
        self.vol = 1.0;
        self.note_cut = 0.0;
        self.note_res = 0.0;
        let t = if (0..8).contains(&s.r#type) { s.r#type } else { 0 };
        self.kind = FILTER_KIND[t as usize][0];
        self.stage2 = FILTER_KIND[t as usize][1];
        self.active = self.kind > 0;
        self.fc = 0.0;
        self.fq = 0.0;
        self.b = [0.0; 5];
        self.fst = [0.0; 4];
        self.st1 = [0.0; 16];
        self.st2 = [0.0; 16];
        self.end_pos = -1;
    }

    pub fn control(&mut self, s: &Settings) {
        for k in 0..5 {
            self.arts[k].step(&s.recs[k]);
        }
        let a = &self.arts;
        let r = &s.recs;
        self.pan = (a[0].lfo * r[0].lfo_amt) * 2.0;
        self.vol = a[1].val * (a[1].lfo * r[1].lfo_amt + 1.0);
        if self.vol < 0.0 {
            self.vol = 0.0;
        }
        self.cut = a[2].val * r[2].amt + a[2].lfo * r[2].lfo_amt;
        self.res = a[3].val * r[3].amt + a[3].lfo * r[3].lfo_amt;
        self.pitch = a[4].val * r[4].amount_raw as f32 + a[4].lfo * r[4].lfo_amount_raw as f32;
        if a[1].state == 9 && self.end_pos < 0 {
            self.end_pos = 0;
        }
    }

    /// released, end fade started (3x Osc's voice stealing)
    pub fn kill(&mut self) {
        self.released = true;
        if self.end_pos < 0 {
            self.end_pos = 0;
        }
    }

    /// the volume, cutoff, resonance and pitch articulators go to their release stage; with the
    /// volume envelope off the end fade starts at once.
    pub fn release(&mut self, s: &Settings) {
        self.released = true;
        for k in 1..5 {
            self.arts[k].release(&s.recs[k]);
        }
        if s.recs[1].enabled == 0 {
            self.kill();
        }
    }
}

/// per-sample step towards the target, limited to `limit`
fn ramp_step(target: &mut f32, prev: f32, n: i32, limit: f32) -> f32 {
    let mut step = *target - prev;
    if step != 0.0 {
        step /= n as f32;
        if step.abs() > limit {
            step = limit.copysign(step);
            *target = prev + step * n as f32;
            if (*target).to_bits() & 0x7fffffff < 864026624 {
                *target = 0.0;
                step = -prev / n as f32;
            }
        }
    }
    step
}

/// the channel filter on `x` (interleaved stereo), result in `y`; may scale the target gains
fn filter(s: &Settings, pr: &mut Proc, x: &[f32], y: &mut [f32], n: usize, tl: &mut f32, tr: &mut f32) -> bool {
    let old = pr.fc;
    let cx = (s.mod_x as f32 * 0.00390625 + pr.note_cut) + pr.cut;
    let cy = (s.mod_y as f32 * 0.00390625 + pr.note_res) + pr.res;
    if pr.kind == 0 {
        coef_fast(cx, cy, &mut pr.fc, &mut pr.fq, s.rate_ratio);
        if pr.fc.to_bits() != 0x3f800000 || pr.fq.to_bits() != 0 {
            pr.active = true;
        }
    } else if (1..=4).contains(&pr.kind) {
        coef_biquad(pr.kind, cx, cy, &mut pr.fc, &mut pr.fq, &mut pr.b, s.rate_ratio);
    } else if pr.kind == 6 {
        coef_svf(cx, cy, &mut pr.fc, &mut pr.fq, s.rate_ratio);
    }
    if !pr.active {
        return false;
    }
    if pr.kind == 0 {
        let start = if pr.first > 0 { pr.fc } else { old };
        let step = ramp_step(&mut pr.fc, start, n as i32, s.ramp_limit);
        render_fast(&mut pr.fst, pr.fq, x, y, n, start, step);
    } else if (1..=4).contains(&pr.kind) {
        render_biquad(&mut pr.st1, &pr.b, x, y, n);
        if pr.stage2 != 0 {
            render_biquad_in_place(&mut pr.st2, &pr.b, y, n);
            let g = (1.0 - pr.fq as f64 * (3.2 - pr.fc as f64) * 0.046875) as f32;
            *tl *= g;
            *tr *= g;
        }
    } else if pr.kind == 6 {
        render_svf(&mut pr.st1, pr.fc, pr.fq, x, y, n);
        if pr.stage2 != 0 {
            render_svf_in_place(&mut pr.st2, pr.fc, pr.fq + (1.0 - pr.fq) * 0.25, y, n);
        }
    } else {
        return false;
    }
    true
}

// ------------------------------------------------------------------------------------------- mix

/// lanes [L0, R0, L1, R1] start at g and g + s, +2s per pair of frames, single frames +s
fn mix_ramp(x: &[f32], l: &mut [f32], r: &mut [f32], n: usize, gl: f32, gr: f32, sl: f32, sr: f32) {
    let mut a0 = gl;
    let mut a1 = gr;
    let mut a2 = gl + sl;
    let mut a3 = gr + sr;
    let s2l = sl + sl;
    let s2r = sr + sr;
    let full = (n >> 3) << 3;
    let mut i = 0;
    while i < full {
        l[i] = x[2 * i] * a0 + l[i];
        r[i] = x[2 * i + 1] * a1 + r[i];
        l[i + 1] = x[2 * i + 2] * a2 + l[i + 1];
        r[i + 1] = x[2 * i + 3] * a3 + r[i + 1];
        a0 += s2l;
        a1 += s2r;
        a2 += s2l;
        a3 += s2r;
        i += 2;
    }
    while i < n {
        l[i] = x[2 * i] * a0 + l[i];
        r[i] = x[2 * i + 1] * a1 + r[i];
        a0 += sl;
        a1 += sr;
        i += 1;
    }
}

/// the 10 ms end-fade table, 441 entries at every rate
pub fn end_table() -> &'static [f32; 441] {
    static TABLE: OnceLock<[f32; 441]> = OnceLock::new();
    TABLE.get_or_init(|| {
        let mut t = [0.0f32; 441];
        end_fade_table(&mut t);
        t
    })
}

/// FL's x87 pan law: `t = (1 + pan)·π/4` in extended precision, `gl = cos(t)·vol`, `gr = sin(t)·vol`.
pub fn pan_law(pan: f32, vol: f32, gl: &mut f32, gr: &mut f32) {
    let pan = pan.clamp(-1.0, 1.0);
    let quarter = 0.7853981633974483f64;
    let t = (1.0 + pan as f64) * quarter;
    let (c, s) = if t > quarter {
        let hi = 0xC90FDAA22168C234u64 as f64 * 2f64.powi(-63);
        let lo = 3.0 * 2f64.powi(-65);
        let r = (hi - t) + lo;
        (r.sin(), r.cos())
    } else {
        (t.cos(), t.sin())
    };
    *gl = (c * vol as f64) as f32;
    *gr = (s * vol as f64) as f32;
}

/// pan-law gains and the articulators, the channel filter (into `scratch`), the end fade, the
/// ramped mix added into `l`/`r`. `x` and `scratch` are interleaved stereo blocks of `n` frames.
/// Returns true when the end fade has finished (the voice is done).
#[allow(clippy::too_many_arguments)]
pub fn mix_voice(
    s: &Settings,
    pr: &mut Proc,
    x: &mut [f32],
    scratch: &mut [f32],
    n: usize,
    final_vol: f32,
    final_pan: f32,
    l: &mut [f32],
    r: &mut [f32],
) -> bool {
    let (mut tl, mut tr) = (0.0f32, 0.0f32);
    pan_law(final_pan + pr.pan, final_vol * pr.vol, &mut tl, &mut tr);
    if !pr.gains_set {
        pr.gl = 0.0;
        pr.gr = 0.0;
        pr.gains_set = true;
    }
    if pr.first > 1 {
        pr.gl = tl;
        pr.gr = tr;
    }
    let filtered = filter(s, pr, x, scratch, n, &mut tl, &mut tr);
    let w: &mut [f32] = if filtered { scratch } else { x };
    let mut ended = false;
    if pr.end_pos >= 0 {
        let tab = end_table();
        let len = tab.len() as i32;
        let k = (len - pr.end_pos).clamp(0, n as i32) as usize;
        for j in 0..k {
            let t = tab[(pr.end_pos + j as i32) as usize];
            w[2 * j] *= t;
            w[2 * j + 1] *= t;
        }
        for v in &mut w[2 * k..2 * n] {
            *v = 0.0;
        }
        pr.end_pos += n as i32;
        if pr.end_pos >= len {
            ended = true;
        }
    }
    let sl = ramp_step(&mut tl, pr.gl, n as i32, s.ramp_limit);
    let sr = ramp_step(&mut tr, pr.gr, n as i32, s.ramp_limit);
    if sl == 0.0 && sr == 0.0 {
        for j in 0..n {
            l[j] = w[2 * j] * tl + l[j];
            r[j] = w[2 * j + 1] * tr + r[j];
        }
    } else {
        mix_ramp(w, l, r, n, pr.gl, pr.gr, sl, sr);
    }
    pr.gl = tl;
    pr.gr = tr;
    pr.first = 0;
    ended
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn default_snapshot_builds_neutral_records() {
        let s = default_snapshot();
        assert_eq!(s.len(), 364);
        let mut st = Settings::default();
        st.build(&s, 96, 120.0);
        assert_eq!(st.mod_x, 256);
        assert_eq!(st.recs[1].flags, 4);
        assert_eq!(st.recs[1].sus, 50.0 * 0.0078125);
        assert!(!st.has_global);
    }

    #[test]
    fn pan_law_is_equal_power_at_centre() {
        let (mut l, mut r) = (0.0f32, 0.0f32);
        pan_law(0.0, 1.0, &mut l, &mut r);
        assert!((l - std::f32::consts::FRAC_1_SQRT_2).abs() < 1e-6);
        assert!((r - std::f32::consts::FRAC_1_SQRT_2).abs() < 1e-6);
        pan_law(-1.0, 1.0, &mut l, &mut r);
        assert!(l > 0.999 && r.abs() < 1e-6);
    }

    #[test]
    fn ramp_step_is_limited() {
        let mut t = 1.0f32;
        let s = ramp_step(&mut t, 0.0, 1000, 0.001);
        assert!((s - 0.001).abs() < 1e-9);
        assert!((t - 1.0).abs() < 1e-6);
    }

    #[test]
    fn fast_filter_processes_and_flushes() {
        let mut st = [0.0f64; 4];
        let x: Vec<f32> = (0..16).map(|i| if i % 2 == 0 { 0.5 } else { -0.25 }).collect();
        let mut y = vec![0.0f32; 16];
        render_fast(&mut st, 0.5, &x, &mut y, 8, 0.25, 0.0);
        assert!(y.iter().any(|v| *v != 0.0));
        assert!(y.iter().all(|v| v.is_finite()));
    }

    #[test]
    fn mix_voice_end_fade_finishes() {
        let mut st = Settings::default();
        st.build(&default_snapshot(), 96, 120.0);
        let mut pr = Proc::default();
        pr.init(&st);
        pr.kill();
        let n = 64;
        let mut x = vec![0.25f32; 2 * n];
        let mut scratch = vec![0.0f32; 2 * n];
        let mut l = vec![0.0f32; n];
        let mut r = vec![0.0f32; n];
        let mut ended = false;
        let mut blocks = 0;
        while !ended && blocks < 20 {
            ended = mix_voice(&st, &mut pr, &mut x, &mut scratch, n, 1.0, 0.0, &mut l, &mut r);
            blocks += 1;
        }
        assert!(ended);
        assert!(pr.end_pos >= 441);
        assert!(l.iter().all(|v| v.is_finite()));
    }

    #[test]
    fn end_table_matches_its_formula() {
        let t = end_table();
        assert_eq!(t.len(), 441);
        let expected = (0.5 * (1.0 + (std::f64::consts::PI / 442.0).cos())) as f32;
        assert!((t[0] - expected).abs() < 1e-5);
        assert!(t[440] < 1e-3);
    }

    /// `tests/FlmEngines190uTests.inc` (`flm190ab_three_osc_envelope_steps_as_flm`): the
    /// articulator's own stepping. FLM's build holds one tick longer and does not clamp the
    /// attack position; the predelay is one tick longer too.
    #[test]
    fn flm_envelope_steps_as_flm() {
        const R: [i32; 17] = [4, 1, 0, 16384, 6554, 26214, 64, 22938, 0, 100, 20000, 0, 32950, 0, 51, -51, 26];
        let run = |mobile: bool| {
            let mut rec = Rec::default();
            rec.build(&R, 96, 120.0);
            rec.mobile = mobile;
            assert_eq!(rec.hold, 12);
            assert!((1.0 / rec.att - 58.0).abs() < 1e-3);
            assert!((-1.0 / rec.dec - 184.0).abs() < 1e-2);
            let mut art = Art::default();
            art.init(&rec);
            let (mut top, mut peak, mut below) = (0, 0, 0);
            let (mut top_value, mut peak_value) = (0.0f32, 0.0f32);
            for step in 1..=200 {
                art.step(&rec);
                if top == 0 && art.val >= 1.0 {
                    top = step;
                    top_value = art.val;
                }
                if art.val > peak_value {
                    peak = step;
                    peak_value = art.val;
                }
                if top != 0 && below == 0 && art.val < 1.0 {
                    below = step;
                }
            }
            assert_eq!(art.state, 4);
            assert_eq!(art.val, 0.5);
            (top, top_value, peak, peak_value, below)
        };
        let (top, top_value, peak, peak_value, below) = run(true);
        assert_eq!(top, 59);
        assert!((top_value - 1.0076666).abs() < 2e-5);
        assert_eq!(peak, 73);
        assert!((peak_value - 1.0223727).abs() < 2e-5);
        assert_eq!(below, 76);
        let (top, top_value, _peak, peak_value, below) = run(false); // the desktop: clamped, hold one tick shorter
        assert_eq!(top, 59);
        assert_eq!(top_value, 1.0);
        assert_eq!(peak_value, 1.0);
        assert_eq!(below, 72);

        // the predelay: one tick more
        let mut d = R;
        d[2] = 6554;
        for mobile in [false, true] {
            let mut rec = Rec::default();
            rec.build(&d, 96, 120.0);
            rec.mobile = mobile;
            let mut art = Art::default();
            art.init(&rec);
            let mut first = 0;
            for step in 1..=40 {
                art.step(&rec);
                if art.val > 0.0 {
                    first = step;
                    break;
                }
            }
            assert_eq!(rec.delay, 12);
            assert_eq!(first, if mobile { 14 } else { 13 });
        }
    }

    /// The global LFO phases are kept by a retime and advanced by a tick; the rate sets the
    /// library's ratio.
    #[test]
    fn retime_keeps_global_lfo_phases_and_rate_ratio() {
        let mut s = default_snapshot();
        s[0] = 0x24; // record 0: flags |= 0x20 (a global LFO)
        let mut st = Settings::default();
        st.build(&s, 96, 120.0);
        assert!(st.has_global);
        let inc = st.recs[0].lfo_inc;
        st.recs[0].global_phase = 12345;
        st.advance_global();
        assert_eq!(st.recs[0].global_phase, 12345u32.wrapping_add(inc));
        st.recs[0].global_phase = 777;
        st.retime(&s, 96, 140.0);
        assert_eq!(st.recs[0].global_phase, 777);
        st.set_rate(48000.0);
        assert!((st.rate_ratio - 44100.0 / 48000.0).abs() < 1e-6);
        assert!((st.ramp_limit - (44100.0 / 48000.0 * 0.001) as f32).abs() < 1e-12);
    }

    // ------------------------------------------------------------------ filter design (C++ formulas)

    fn cpp_ln51f() -> f32 {
        51.0f64.ln() as f32
    }
    fn cpp_ln51r() -> f32 {
        (51.0f64.ln() * 80.0 / 128.0) as f32
    }

    /// `coefBiquad` of `src/core/FlVoiceProcessor.h`, transcribed.
    fn cpp_coef_biquad(kind: i32, x: f32, y: f32, r: f32) -> (f32, f32, [f32; 5]) {
        let fc = ((((x * cpp_ln51f()) as f64).exp() - 1.0) * 0.0596f32 as f64 + 0.02) * r as f64;
        let mut fc = fc as f32;
        let lo = r * 0.02;
        if lo > fc {
            fc = lo;
        } else if fc > 3.0 {
            fc = 3.0;
        }
        let fq = if 0.0 < y {
            let y = y.min(1.0);
            ((((y * cpp_ln51r()) as f64).exp() - 1.0) * 0.4f32 as f64 + 0.1) as f32
        } else {
            0.1
        };
        let s = (fc as f64).sin() as f32;
        let co = (fc as f64).cos() as f32;
        let alpha = (s / (fq * 2.0)) as f64;
        let cs = co as f64;
        let d = 1.0 / (alpha + 1.0);
        let a1 = (d * cs * -2.0) as f32;
        let a2 = (d * (1.0 - alpha)) as f32;
        let (b0, b1, b2);
        if kind == 1 {
            b1 = (d * (1.0 - cs)) as f32;
            b0 = b1 * 0.5;
            b2 = b0;
        } else if kind == 2 {
            b1 = 0.0;
            b0 = (d * alpha) as f32;
            b2 = (d * -alpha) as f32;
        } else if kind == 3 {
            b1 = (d * -(cs + 1.0)) as f32;
            b0 = -b1 * 0.5;
            b2 = b0;
        } else {
            b1 = a1;
            b0 = d as f32;
            b2 = d as f32;
        }
        (fc, fq, [b0, b1, b2, a1, a2])
    }

    #[test]
    fn coef_biquad_matches_the_cpp() {
        for kind in 1..=4 {
            for x in [-1.0f32, 0.0, 0.25, 0.5, 1.0, 2.0] {
                for y in [-1.0f32, 0.0, 0.3, 0.7, 1.0, 3.0] {
                    for r in [1.0f32, 44100.0 / 48000.0, 0.5] {
                        let (efc, efq, eb) = cpp_coef_biquad(kind, x, y, r);
                        let (mut fc, mut fq) = (0.0f32, 0.0f32);
                        let mut b = [0.0f32; 5];
                        coef_biquad(kind, x, y, &mut fc, &mut fq, &mut b, r);
                        assert_eq!((fc, fq, b), (efc, efq, eb), "kind {kind} x {x} y {y} r {r}");
                        assert!((r * 0.02..=3.0).contains(&fc));
                        assert!((0.1..=4.4).contains(&fq));
                    }
                }
            }
        }
        // the four kinds' DC / Nyquist gains, from the difference equation
        let gain = |b: &[f32; 5], z: f64| {
            let (b0, b1, b2, a1, a2) = (b[0] as f64, b[1] as f64, b[2] as f64, b[3] as f64, b[4] as f64);
            ((b0 + b1 * z + b2 * z * z) / (1.0 + a1 * z + a2 * z * z)).abs()
        };
        let mut fc = 0.0;
        let mut fq = 0.0;
        let mut lp = [0.0f32; 5];
        coef_biquad(1, 0.5, 0.3, &mut fc, &mut fq, &mut lp, 1.0);
        let mut hp = [0.0f32; 5];
        coef_biquad(3, 0.5, 0.3, &mut fc, &mut fq, &mut hp, 1.0);
        assert!((gain(&lp, 1.0) - 1.0).abs() < 0.05 && gain(&lp, -1.0) < 0.05);
        assert!(gain(&hp, 1.0) < 0.05 && (gain(&hp, -1.0) - 1.0).abs() < 0.05);
    }

    /// `coefSvf` of `src/core/FlVoiceProcessor.h`, transcribed.
    fn cpp_coef_svf(x: f32, y: f32, r: f32) -> (f32, f32) {
        let c = if !(0.0 < x) {
            0.0
        } else {
            let c = (((x as f64) * 26.0f64.ln()).exp() - 1.0) as f32 * 0.04 * r;
            if !(1.0 > c) {
                1.0
            } else {
                c
            }
        };
        let q = if !(0.0 < y) {
            1.0
        } else if !(y < 1.0) {
            0.2
        } else {
            1.0 - y * 0.8
        };
        (c, q)
    }

    #[test]
    fn coef_svf_matches_the_cpp() {
        for x in [-1.0f32, 0.0, 0.1, 0.5, 0.9, 1.0, 2.0] {
            for y in [-1.0f32, 0.0, 0.25, 0.5, 0.99, 1.0, 2.0] {
                for r in [1.0f32, 44100.0 / 48000.0] {
                    let (ec, eq) = cpp_coef_svf(x, y, r);
                    let (mut c, mut q) = (0.0f32, 0.0f32);
                    coef_svf(x, y, &mut c, &mut q, r);
                    assert_eq!((c, q), (ec, eq), "x {x} y {y} r {r}");
                    assert!((0.0..=1.0).contains(&c));
                    assert!((0.2..=1.0).contains(&q));
                }
            }
        }
    }

    #[test]
    fn render_biquad_is_direct_form_i() {
        let n = 64;
        let (mut fc, mut fq) = (0.0f32, 0.0f32);
        let mut b = [0.0f32; 5];
        coef_biquad(1, 0.5, 0.3, &mut fc, &mut fq, &mut b, 1.0);
        let mut x = vec![0.0f32; 2 * n];
        x[0] = 1.0; // left impulse
        x[1] = 0.0; // right silent
        for i in 1..n {
            x[2 * i + 1] = 0.5;
        }
        let mut y = vec![0.0f32; 2 * n];
        let mut st = [0.0f32; 16];
        render_biquad(&mut st, &b, &x, &mut y, n);
        // the same difference equation, read straight from the C++
        let mut st2 = [0.0f32; 16];
        for i in 0..n {
            for ch in 0..2 {
                let x2 = st2[2 + ch] as f64;
                let x1 = st2[ch] as f64;
                st2[2 + ch] = st2[ch];
                let mut acc = x1 * b[1] as f64 + x2 * b[2] as f64;
                let y2 = st2[6 + ch] as f64;
                let y1 = st2[4 + ch] as f64;
                st2[6 + ch] = st2[4 + ch];
                acc -= y1 * b[3] as f64;
                acc -= y2 * b[4] as f64;
                let inp = x[2 * i + ch];
                st2[ch] = inp;
                let out = (acc + inp as f64 * b[0] as f64) as f32;
                st2[4 + ch] = out;
                assert_eq!(y[2 * i + ch], out, "sample {i} channel {ch}");
            }
        }
        // the analytic impulse response: b0, b1 − a1·b0, b2 − a1·y1 − a2·y0
        let (b0, b1, b2, a1, a2) = (b[0] as f64, b[1] as f64, b[2] as f64, b[3] as f64, b[4] as f64);
        let y0 = b0;
        let y1 = b1 - a1 * y0;
        let y2 = b2 - a1 * y1 - a2 * y0;
        assert!((y[0] as f64 - y0).abs() < 1e-7);
        assert!((y[2] as f64 - y1).abs() < 1e-7);
        assert!((y[4] as f64 - y2).abs() < 1e-7);
    }

    #[test]
    fn render_svf_matches_its_recurrence() {
        let n = 256;
        let (fc, fq) = (0.2f32, 0.5f32);
        let x: Vec<f32> = (0..2 * n)
            .map(|i| 0.4 * ((i / 2) as f32 * 0.05).sin() + if i % 2 == 0 { 0.1 } else { 0.0 })
            .collect();
        let mut y = vec![0.0f32; 2 * n];
        let mut st = [0.0f32; 16];
        render_svf(&mut st, fc, fq, &x, &mut y, n);
        // the C++ recurrence
        let (f, q) = (fc as f64, fq as f64);
        let (mut low_l, mut low_r) = (0.0f64, 0.0f64);
        let (mut bl, mut br) = (0.0f64, 0.0f64);
        for i in 0..n {
            low_l += bl * f;
            bl += (-(bl * q + low_l) + x[2 * i] as f64) * f;
            low_r += br * f;
            br += (-(br * q + low_r) + x[2 * i + 1] as f64) * f;
            assert_eq!(y[2 * i], low_l as f32, "sample {i} left");
            assert_eq!(y[2 * i + 1], low_r as f32, "sample {i} right");
        }
        // a constant input settles at the input (the low-pass's unit DC gain)
        let mut flat = vec![0.0f32; 2 * 8000];
        for v in &mut flat {
            *v = 1.0;
        }
        let mut out = vec![0.0f32; 2 * 8000];
        let mut st = [0.0f32; 16];
        render_svf(&mut st, 0.1, 0.7, &flat, &mut out, 8000);
        assert!((out[2 * 7999] - 1.0).abs() < 1e-3, "settled at {}", out[2 * 7999]);
    }
}
