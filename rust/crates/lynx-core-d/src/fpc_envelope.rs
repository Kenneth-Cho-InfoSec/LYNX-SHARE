//! A pad envelope of FL's FPC (volume or pan) as the plugin plays it (round 190z). Port of
//! `src/core/FpcEnvelope.{h,cpp}`, including the envelope `Curve` of `src/core/FlCurves.inc` it
//! evaluates: Image-Line's articulator curve with FPC's envelope class — the decay, loop and
//! sustain points kept, the ATT / DEC / SUS / REL knobs on the segment times and the sustain
//! level, a release that leaves from the level reached, no arpeggio points. The volume
//! envelope's level is a gain (0…1), the pan envelope's level is centred (0.5 = centre). FPC
//! steps both once per tick of `ticks_for(rate)` samples, counted from the voice's start; a
//! time unit of the points is half a second.
//!
//! The C++ evaluates the curve's exponentials through the Delphi run-time's Exp/Ln/Sin/Cos
//! (`DelphiMath`); no Delphi-math module is reachable from this crate, so the standard
//! library's transcendentals are used, as `lynx_core::flcurve` does for `FlCurve.cpp`. The
//! arithmetic otherwise follows `FlCurves.inc` operation by operation (floats rounded where
//! the C++ rounds them through its `F` helper).

use crate::fpc::Envelope as StoredEnvelope;

fn f(v: f64) -> f32 {
    v as f32
}
fn rnd(x: f64) -> i64 {
    x.round_ties_even() as i64 // nearbyint, round half to even
}
fn phase_wrap(x: f64) -> bool {
    ((x.to_bits() >> 32) as u32) > 0x3fef_ffff
}
fn hi_below_half(x: f64) -> bool {
    ((x.to_bits() >> 32) as u32) < 0x3fe0_0000
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
struct Pt {
    dt: f32,
    y: f32,
    t: f32,
    mode: u8,
    sign: i32,
    k: f32,
    ilk: f32,
    l: f32,
    p4: f32,
    p5: f32,
    p6: f32,
    w: f32,
}

/// The envelope curve of `FlCurves.inc`, restricted to what an FPC pad envelope uses
/// (`prepare` / `shape` / `level` / `time`).
#[derive(Clone, Debug, Default)]
struct Curve {
    pts: Vec<Pt>,
    offset: f64, // 0.5 for the pan envelope
    flags: i32,
    on: i32,
    decay: i32,
    loop_: i32,
    sus: i32,
    endpt: i32,
    zeroloop: bool,
}

impl Curve {
    fn step_count(p: &Pt) -> i32 {
        if p.mode > 7 || ((0x78u32 >> p.mode) & 1) == 0 {
            return -1;
        }
        let a = f(1.0 - (p.t as f64).abs() * 0.6);
        let mut n = rnd(f((a as f64 * 1_000_001.0f64.ln()).exp() - 1.0) as f64 * 0.001) as i32;
        if p.mode == 3 && p.t >= 0.0 {
            n += 1;
        }
        n
    }

    // curve mode 10 ("smooth"): slopes from the neighbouring points
    fn prepare_smooth(&mut self, i: usize) {
        const EPS: f64 = 5.960464477539063e-08;
        let n = self.pts.len() as i32;
        let h = if (self.pts[i].dt as f64) > EPS { self.pts[i].dt as f64 } else { EPS };
        let y1 = self.pts[i].y as f64;
        let j = i as i32 - 1;
        let y0 = if j >= 0 { self.pts[j as usize].y as f64 } else { y1 };
        let mut rp = 1.0f64;
        let mut ypp = y0;
        if j >= 0 && self.pts[j as usize].mode == 10 {
            rp = self.pts[j as usize].dt as f64 / h;
            if i as i32 - 2 >= 0 {
                ypp = self.pts[(i - 2) as usize].y as f64;
            }
        }
        let mut rn = 1.0f64;
        let mut yn = y1;
        if (i as i32 + 1) < n && self.pts[i + 1].mode == 10 {
            rn = self.pts[i + 1].dt as f64 / h;
            yn = self.pts[i + 1].y as f64;
        }
        let d = y1 - y0;
        if d.abs() < EPS {
            self.pts[i].sign = 2;
            return;
        }
        let a = (ypp - y0) / d;
        let b = (yn - y0) / d;
        rp = if rp > EPS { rp } else { EPS };
        rn = if rn > EPS { rn } else { EPS };
        let sr = (b - 1.0) / rn;
        let sl = -a / rp;
        if !(f(sr) * 1.0f32 > 0.0f32) {
            self.pts[i].p4 = 0.0;
        } else {
            let w1 = f(rn) * 2.0f32 + 1.0;
            let w2 = f(rn) + 2.0;
            self.pts[i].p4 = (f(sr) * 1.0f32 * (w1 + w2)) / (w1 * f(sr) + w2 * 1.0f32);
        }
        if !(1.0f32 * f(sl) > 0.0f32) {
            self.pts[i].p5 = 0.0;
        } else {
            let w1 = 2.0f32 + f(rp);
            let w2 = 1.0f32 + f(rp) * 2.0;
            self.pts[i].p5 = (1.0f32 * f(sl) * (w1 + w2)) / (w1 * 1.0f32 + w2 * f(sl));
        }
        self.pts[i].p6 = f(1.0 - (self.pts[i].t as f64).abs());
    }

    fn time(&self, i: i32) -> f64 {
        let mut s = 0.0;
        if i >= 0 && (i as usize) < self.pts.len() {
            for p in &self.pts[..=(i as usize)] {
                s += p.dt as f64;
            }
        }
        s
    }

    fn prepare(&mut self) {
        let n = self.pts.len() as i32;
        self.endpt = self.sus;
        if self.endpt < 0 && self.loop_ >= 0 {
            self.endpt = n - 1;
        }
        let d_pt = self.decay.max(0);
        let s_pt = if self.sus >= 0 { self.sus } else { n - 1 };
        let l_pt = if self.loop_ >= 0 { self.loop_ } else { s_pt };
        let (mut a_time, mut m_time, mut r_time) = (0.0f64, 0.0f64, 0.0f64);
        for i in 0..n as usize {
            if self.pts[i].dt <= 0.0 {
                self.pts[i].dt = 0.0;
            }
            if (i as i32) > d_pt {
                if (i as i32) <= l_pt {
                    m_time += self.pts[i].dt as f64;
                }
            } else {
                a_time += self.pts[i].dt as f64;
            }
            if (i as i32) > s_pt {
                r_time += self.pts[i].dt as f64;
            }
            if i == 0 {
                continue;
            }
            let t = self.pts[i].t;
            self.pts[i].sign = if t == 0.0 { 0 } else if t.is_sign_negative() { -1 } else { 1 };
            let cnt = Self::step_count(&self.pts[i].clone());
            let m = self.pts[i].mode;
            if m == 6 {
                self.pts[i].p4 = f(cnt as f64 + 0.5);
                self.pts[i].p5 = 6.2831855;
                if cnt == 0 && self.pts[i].sign > 0 {
                    self.pts[i].sign = 2;
                }
            } else if m < 2 {
                let e1 = f(((t as f64).abs() * 1_000_001.0f64.ln()).exp() - 1.0);
                let sg = if t > 0.0 { 1.0f32 } else if t < 0.0 { -1.0 } else { 0.0 };
                self.pts[i].k = e1 * sg;
                if self.pts[i].k != 0.0 {
                    self.pts[i].ilk = f(1.0 / (self.pts[i].k as f64).abs());
                    self.pts[i].l = f(((self.pts[i].k as f64).abs() + 1.0).ln());
                }
            } else if m == 3 {
                let sg = if t < 0.0 { -1 } else { 1 };
                self.pts[i].p6 = sg as f32 * 0.5;
                self.pts[i].p4 = (cnt + 1) as f32;
                self.pts[i].p5 = 1.0 / (self.pts[i].p4 - sg as f32);
            } else if m == 4 {
                self.pts[i].p4 = (cnt + 1) as f32;
                self.pts[i].p5 = 1.0 / self.pts[i].p4;
            } else if m == 5 {
                let sg = if t < 0.0 { -1 } else { 1 };
                self.pts[i].p6 = sg as f32 * 0.5;
                self.pts[i].p4 = ((cnt + 1) * 2) as f32;
                self.pts[i].p5 = 6.2831855;
            } else if m == 7 || m == 8 {
                self.pts[i].p4 = t;
            } else if m == 9 {
                self.pts[i].p4 = f((t as f64).abs());
            } else if m == 10 {
                self.prepare_smooth(i);
            } else if m == 11 || m == 12 {
                let mut dd = (t as f64).abs() * 0.9;
                if dd <= 1.52587890625e-05 {
                    dd = 1.52587890625e-05;
                }
                let uu = 1.0 - dd;
                self.pts[i].p4 = f(1.0 - uu * uu * uu);
                self.pts[i].p5 = (1.0f32 - self.pts[i].p4) / self.pts[i].p4;
                self.pts[i].p6 = self.pts[i].p5;
                if self.pts[i].sign > 0 {
                    self.pts[i].p5 = -self.pts[i].p5;
                    self.pts[i].p6 = self.pts[i].p5 - 1.0;
                }
                if m == 12 {
                    self.pts[i].p5 = f(self.pts[i].p5 as f64 * 0.5);
                    self.pts[i].p6 = f(self.pts[i].p6 as f64 * 0.5);
                }
            }
            if m < 16 && ((0x1b83u32 >> m) & 1) != 0 && t == 0.0 {
                self.pts[i].sign = 2;
            }
        }
        // modulation weights (only used with a sustain offset)
        let mut r = a_time;
        for i in 0..n as usize {
            let mut nr = 0.0f64;
            self.pts[i].w = 0.0;
            if (i as i32) > d_pt {
                self.pts[i].w = 1.0;
                if (i as i32) > s_pt {
                    nr = r - self.pts[i].dt as f64;
                    self.pts[i].w = f(nr / r_time.max(1.52587890625e-05));
                } else {
                    if (i as i32) <= l_pt {
                        self.pts[i].w = f((r + self.pts[i].dt as f64) / m_time.max(1.52587890625e-05));
                    }
                    nr = r + self.pts[i].dt as f64;
                    if (i as i32) == s_pt {
                        nr = r_time;
                    }
                }
            } else if (i as i32) != d_pt {
                nr = r - self.pts[i].dt as f64;
                self.pts[i].w = f(nr / a_time.max(1.52587890625e-05));
            }
            r = nr;
        }
        self.zeroloop = false;
        if self.endpt >= 0 && self.loop_ >= 0 {
            self.zeroloop = self.time(self.endpt) - self.time(self.loop_) <= 0.0;
        }
    }

    // FlCurves.inc's plain level; kept for completeness with the curve record (the FPC
    // envelope reads levels through the sustain-shifted `EnvCurve::level`)
    #[allow(dead_code)]
    fn level(&self, i: i32) -> f64 {
        if i < 0 || (i as usize) >= self.pts.len() {
            return 0.0;
        }
        self.pts[i as usize].y as f64 - self.offset
    }

    fn curve_k(p: &Pt, x: f64) -> f64 {
        if p.k == 0.0 {
            return x;
        }
        if p.k > 0.0 {
            1.0 - (((1.0 - x) * p.l as f64).exp() - 1.0) * p.ilk as f64
        } else {
            ((x * p.l as f64).exp() - 1.0) * p.ilk as f64
        }
    }

    fn shape(&self, i: i32, ph: f64) -> f32 {
        if i < 0 || (i as usize) >= self.pts.len() {
            return 0.0;
        }
        let p = &self.pts[i as usize];
        if p.sign == 2 {
            return f(ph);
        }
        let (p4, p5, p6) = (p.p4 as f64, p.p5 as f64, p.p6 as f64);
        match p.mode {
            0 => f(Self::curve_k(p, ph)),
            1 => {
                if hi_below_half(ph) {
                    f(Self::curve_k(p, ph * 2.0) * 0.5)
                } else {
                    f(1.0 - Self::curve_k(p, (1.0 - ph) * 2.0) * 0.5)
                }
            }
            3 => (rnd(ph * p4 - p6) as f32) * p.p5,
            4 => {
                let v = ph * p4 - 0.5;
                let i2 = rnd(v - 0.5) as i32;
                let mut dd = (v - i2 as f64) * 2.0 - 1.0;
                if p.sign < 0 {
                    let z = 1.0 - dd.abs();
                    dd = (1.0 - z * z * z) * if dd.is_sign_negative() { -1.0 } else { 1.0 };
                } else {
                    dd = dd * dd * dd;
                }
                f(((i2 as f64) + dd * 0.5 + 1.0) * p5)
            }
            5 => (rnd(ph * p4 - p6) & 1) as f32,
            6 => {
                if p.sign < 0 {
                    f((((ph * p4 + 0.75) * p5).sin() + 1.0) * 0.5)
                } else {
                    let v = ph * p4 - 0.5;
                    let i2 = rnd(v - 0.5) as i32;
                    f(((v - i2 as f64) * 2.0 - 1.0).abs())
                }
            }
            7 => {
                let dd = if p.sign > 0 { 1.0 - ph } else { ph };
                let d3 = dd * dd * dd;
                f(ph - (d3 * d3 - dd) * p4)
            }
            8 => {
                if hi_below_half(ph) {
                    let x = ph * 2.0;
                    let dd = if p.sign > 0 { 1.0 - x } else { x };
                    let d3 = dd * dd * dd;
                    f((x - (d3 * d3 - dd) * p4) * 0.5)
                } else {
                    let x = (1.0 - ph) * 2.0;
                    let dd = if p.sign > 0 { 1.0 - x } else { x };
                    let d3 = dd * dd * dd;
                    f(1.0 - (x - (d3 * d3 - dd) * p4) * 0.5)
                }
            }
            9 => {
                let hp = 1.5707963705062866f64;
                let dd = if p.sign > 0 { (ph * hp).sin() } else { 1.0 - (ph * hp).cos() };
                f(ph - (ph - dd) * p4)
            }
            10 => {
                let x2 = ph * ph;
                let x1 = ph - 1.0;
                f(ph + ((((x2 * 3.0 - x2 * 2.0 * ph) + x2 * x1 * p4) + ph * x1 * x1 * p5) - ph) * p6)
            }
            11 => {
                if p.sign < 1 {
                    f(p5 / (1.0 - p4 * ph) - p6)
                } else {
                    f(p5 / (1.0 - p4 * (1.0 - ph)) - p6)
                }
            }
            12 => {
                if hi_below_half(ph) {
                    if p.sign < 1 {
                        f(p5 / (1.0 - p4 * ph * 2.0) - p6)
                    } else {
                        f(p5 / (1.0 - p4 * (1.0 - ph * 2.0)) - p6)
                    }
                } else {
                    let x = (1.0 - ph) * 2.0;
                    if p.sign < 1 {
                        f((1.0 - p5 / (1.0 - p4 * x)) + p6)
                    } else {
                        f((1.0 - p5 / (1.0 - p4 * (1.0 - x))) + p6)
                    }
                }
            }
            _ => 0.0, // 2 (hold) and unknown modes
        }
    }
}

#[derive(Clone, Debug)]
struct EnvCurve {
    c: Curve,
    ka: f32,
    kd: f32,
    ks: f32,
    kr: f32,
}

impl EnvCurve {
    // the point's level, lifted by the sustain shift × its weight (clipped to 0…1 when
    // lifted and `clip`), less the offset
    fn level(&self, i: i32, shift: f32, clip: bool) -> f64 {
        if i < 0 || (i as usize) >= self.c.pts.len() {
            return 0.0;
        }
        let p = &self.c.pts[i as usize];
        let mut v = p.y as f64;
        if shift != 0.0 {
            v += (p.w * shift) as f64;
            if clip {
                v = if v < 0.0 { 0.0 } else if v > 1.0 { 1.0 } else { v };
            }
        }
        v - self.c.offset
    }
}

/// FPC's pad envelope as it plays it. `pan`: the pan envelope (its level is read around 0.5).
#[derive(Clone, Debug, Default)]
pub struct FpcEnvelope {
    curve: Option<Box<EnvCurve>>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct EnvelopeState {
    pub stage: i32,
    pub idx: i32,
    pub sub: i32,
    pub phase: f64,
    pub rate: f64,
    pub start: f32,
    pub delta: f32,
    pub shift: f32,
    pub out: f32,
    /// the S knob's lift once the decay point is passed (0 without sustain)
    pub sus: f32,
    pub ka: f32,
    pub kd: f32,
    pub ks: f32,
    pub kr: f32,
    pub hold: bool,
}

impl Default for EnvelopeState {
    fn default() -> Self {
        Self {
            stage: 9,
            idx: 0,
            sub: 9,
            phase: 0.0,
            rate: 0.0,
            start: 0.0,
            delta: 0.0,
            shift: 0.0,
            out: 0.0,
            sus: 0.0,
            ka: 1.0,
            kd: 1.0,
            ks: 0.0,
            kr: 1.0,
            hold: false,
        }
    }
}

impl EnvelopeState {
    pub fn finished(&self) -> bool {
        self.stage > 8
    }
}

impl FpcEnvelope {
    pub fn new(stored: &StoredEnvelope, pan: bool) -> Self {
        if !stored.unparsed.is_empty() {
            return Self::default();
        }
        let mut c = Curve::default();
        let mut last = 0.0f32;
        for p in &stored.points {
            let mut q = Pt::default();
            q.dt = p.time as f32;
            q.y = if p.value.is_nan() { last } else { p.value as f32 }; // the loader keeps the previous level for a NaN
            q.t = p.tension;
            q.mode = (p.kind & 0xFF) as u8;
            last = q.y;
            c.pts.push(q);
        }
        if c.pts.is_empty() {
            c.pts.push(Pt::default());
        }
        let n = c.pts.len() as i32;
        let index = |i: i32| if i >= 0 && i < n { i } else { -1 };
        c.offset = if pan { 0.5 } else { 0.0 };
        c.flags = stored.tail[0];
        c.on = stored.tail[1];
        c.decay = index(stored.tail[2]);
        c.loop_ = index(stored.tail[3]);
        c.sus = index(stored.tail[4]);
        c.prepare();
        let e = EnvCurve {
            c,
            ka: stored.tail[5] as f32 / 128.0,
            kd: stored.tail[6] as f32 / 128.0,
            ks: stored.tail[7] as f32 / 128.0,
            kr: stored.tail[8] as f32 / 128.0,
        };
        Self { curve: Some(Box::new(e)) }
    }

    pub fn enabled(&self) -> bool {
        self.curve.as_ref().is_some_and(|e| e.c.on != 0)
    }

    /// FPC's tick at a sample rate: 48 samples at 44.1 kHz,
    /// max(4, 4·round(48·rate/44100/4)) else.
    pub fn ticks_for(rate: f64) -> i32 {
        let x = (48 * rate as i32) as f64 / 44100.0;
        (rnd(x / 4.0) * 4).max(4) as i32
    }

    /// The time scale the plugin derives from the tick (2·tick/rate, computed the plugin's way).
    pub fn scale_for(rate: f64) -> f64 {
        let x = (48 * rate as i32) as f64 / 44100.0;
        let tick = Self::ticks_for(rate);
        let u = (tick * 48) as f64 / (x * 96.0);
        u * 96.0 / 44100.0 * 2.0
    }

    pub fn start(&self, s: &mut EnvelopeState, scale: f64) {
        if !self.enabled() {
            s.stage = 9;
            s.sub = 9;
            s.start = 0.0;
            s.delta = 0.0;
            s.out = 0.0;
            return;
        }
        let e = self.curve.as_ref().unwrap();
        let c = &e.c;
        s.idx = 0;
        s.shift = 0.0;
        s.stage = if c.decay < 0 { 3 } else { 1 };
        if c.pts[0].dt == 0.0 {
            s.rate = 1.0;
            s.phase = 1.0;
        } else {
            s.rate = scale / c.pts[0].dt as f64;
            s.phase = 0.0;
        }
        s.sub = s.stage;
        s.start = f(e.level(0, 0.0, true));
        s.delta = 0.0;
        s.out = s.start;
        s.ka = e.ka;
        s.kd = e.kd;
        s.ks = e.ks;
        s.kr = e.kr;
        s.sus = if c.sus < 0 { 0.0 } else { s.ks };
        s.hold = c.zeroloop || s.kd <= 0.0;
        s.shift = if s.stage < 2 { s.shift } else { s.sus };
        s.out = f(e.level(0, s.shift, true));
    }

    pub fn step(&self, s: &mut EnvelopeState, scale: f64, ticks: f64) {
        let Some(e) = &self.curve else { return };
        let c = &e.c;
        let n = c.pts.len() as i32;
        if s.idx < 0 || s.idx > n - 1 {
            return;
        }
        s.phase += ticks * s.rate;
        while phase_wrap(s.phase) {
            if s.rate == 0.0 {
                s.phase = ticks;
            } else {
                s.phase = (s.phase - 1.0) / s.rate;
            }
            s.start = f(e.level(s.idx, s.shift, true));
            let stop;
            if s.idx < c.endpt || c.endpt < 0 || s.stage > 5 {
                if c.decay <= s.idx && c.decay >= 0 && s.sub < 3 {
                    s.stage = s.stage.max(3);
                    s.sub = 3;
                    s.shift = s.sus;
                }
                if s.idx < n - 1 {
                    s.idx += 1;
                    stop = false;
                } else {
                    s.stage = 9;
                    stop = true;
                }
            } else if c.loop_ < 0 {
                stop = true;
            } else {
                s.sub = 4;
                s.idx = c.loop_ + 1;
                stop = s.hold;
            }
            s.delta = f(e.level(s.idx, s.shift, true) - s.start as f64);
            if !stop {
                let released = s.stage >= 6 && c.sus >= 0;
                let k = if released { s.kr } else if s.stage > 2 { s.kd } else { s.ka };
                let dur = c.pts[s.idx as usize].dt as f64 * k as f64;
                if dur <= 0.0 {
                    s.rate = 1.0;
                    s.phase += 1.0;
                } else {
                    s.rate = scale / dur;
                    s.phase *= s.rate;
                }
            } else {
                s.phase = 0.0;
                s.rate = 0.0;
            }
        }
        if s.delta == 0.0 {
            s.out = s.start;
        } else {
            s.out = f(s.start as f64 + c.shape(s.idx, s.phase) as f64 * s.delta as f64);
        }
    }

    pub fn release(&self, s: &mut EnvelopeState) {
        let Some(e) = &self.curve else { return };
        if s.stage >= 6 {
            return;
        }
        let c = &e.c;
        if c.sus >= 0 {
            s.idx = c.sus;
            let at = e.level(s.idx, s.shift, false);
            s.shift = f(s.shift as f64 + (s.out as f64 - at));
            s.phase = 1.0;
            s.sub = 6;
        }
        s.stage = 6;
        if s.rate == 0.0 {
            s.phase = 1.0;
        }
    }

    // for drawing: the points, the segment shapes and the decay / loop / sustain points
    pub fn point_count(&self) -> i32 {
        self.curve.as_ref().map_or(0, |e| e.c.pts.len() as i32)
    }
    pub fn point_time(&self, i: i32) -> f64 {
        match &self.curve {
            Some(e) if i >= 0 && i < self.point_count() => e.c.pts[i as usize].dt as f64,
            _ => 0.0,
        }
    }
    pub fn point_level(&self, i: i32) -> f64 {
        match &self.curve {
            Some(e) if i >= 0 && i < self.point_count() => e.c.pts[i as usize].y as f64,
            _ => 0.0,
        }
    }
    pub fn shape(&self, i: i32, x: f64) -> f32 {
        match &self.curve {
            Some(e) => e.c.shape(i, x),
            None => x as f32,
        }
    }
    pub fn decay_point(&self) -> i32 {
        self.curve.as_ref().map_or(-1, |e| e.c.decay)
    }
    pub fn loop_point(&self) -> i32 {
        self.curve.as_ref().map_or(-1, |e| e.c.loop_)
    }
    pub fn sustain_point(&self) -> i32 {
        self.curve.as_ref().map_or(-1, |e| e.c.sus)
    }
    // the knobs as factors: ATT, DEC, REL on times, SUS on levels (S/128)
    pub fn attack(&self) -> f32 {
        self.curve.as_ref().map_or(1.0, |e| e.ka)
    }
    pub fn decay(&self) -> f32 {
        self.curve.as_ref().map_or(1.0, |e| e.kd)
    }
    pub fn sustain(&self) -> f32 {
        self.curve.as_ref().map_or(0.0, |e| e.ks)
    }
    pub fn release_time(&self) -> f32 {
        self.curve.as_ref().map_or(1.0, |e| e.kr)
    }

    /// The envelope as it plays: its level for each tick from the note's start, the note
    /// released after `held_ticks` ticks (< 0: never), until it ends or `max_ticks`.
    pub fn trace(&self, rate: f64, held_ticks: i32, max_ticks: i32) -> Vec<f32> {
        let mut out = Vec::new();
        if !self.enabled() {
            return out;
        }
        let scale = Self::scale_for(rate);
        let mut s = EnvelopeState::default();
        self.start(&mut s, scale);
        let offset = self.curve.as_ref().unwrap().c.offset as f32;
        for t in 0..max_ticks {
            if t == held_ticks {
                self.release(&mut s);
            }
            out.push(s.out + offset);
            self.step(&mut s, scale, 1.0);
            if s.finished() && t >= held_ticks {
                out.push(s.out + offset);
                break;
            }
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::fpc::EnvelopePoint;

    fn pt(time: f64, value: f64, tension: f32, kind: u32) -> EnvelopePoint {
        EnvelopePoint { time, value, tension, kind }
    }

    fn envelope(
        points: Vec<EnvelopePoint>,
        decay: i32,
        loop_: i32,
        sus: i32,
        knobs: [i32; 4],
        on: bool,
    ) -> StoredEnvelope {
        let mut e = StoredEnvelope::default();
        e.points = points;
        e.tail = [0, if on { -1 } else { 0 }, decay, loop_, sus, knobs[0], knobs[1], knobs[2], knobs[3]];
        e
    }

    fn env(points: Vec<EnvelopePoint>, decay: i32, loop_: i32, sus: i32) -> StoredEnvelope {
        envelope(points, decay, loop_, sus, [128, 128, 0, 128], true)
    }

    // FL's renders of round 190z's projects (Fpc190zTests.inc): the level at the start of a tick.
    fn fl_cases() -> Vec<(StoredEnvelope, i32, Vec<(i32, f32)>)> {
        let adsr = vec![
            pt(0.0, 0.0, 0.0, 0),
            pt(0.75, 1.0, 0.2, 0),
            pt(1.5, 0.5, 0.2, 0),
            pt(0.25, 0.0, 0.2, 0),
        ];
        vec![
            (
                env(vec![pt(0.0, 1.0, 0.0, 0), pt(1.25, 0.0, 0.2, 0)], -1, -1, -1),
                6,
                vec![(0, 1.0), (1, 0.99999), (50, 0.77578), (200, 0.34232), (400, 0.08911), (560, 0.00513), (574, 0.00043), (575, 0.0)],
            ),
            (
                envelope(adsr.clone(), 1, -1, 2, [128, 128, 0, 128], true),
                2757,
                vec![(0, 0.0), (100, 0.58487), (345, 0.99975), (500, 0.75360), (1500, 0.49999), (2757, 0.5), (2800, 0.16062), (2870, 0.00234), (2872, 0.0)],
            ),
            (
                envelope(adsr, 1, -1, 2, [64, 192, 64, 256], true),
                2297,
                vec![(0, 0.0), (100, 0.84922), (200, 0.99997), (900, 0.99995), (2297, 1.0), (2400, 0.24554), (2520, 0.00648)],
            ),
            (
                env(
                    vec![
                        pt(0.0, 0.0, 0.0, 0),
                        pt(0.5, 1.0, -0.6, 0),
                        pt(1.0, 0.3, 0.7, 1),
                        pt(0.6, 0.6, 0.5, 7),
                        pt(0.5, 0.0, 0.0, 0),
                    ],
                    -1, -1, -1,
                ),
                6,
                vec![(0, 0.0), (100, 0.00873), (230, 0.97546), (400, 0.65023), (700, 0.33510), (900, 0.56419), (1100, 0.24916)],
            ),
            (
                envelope(
                    vec![pt(0.0, 0.0, 0.0, 0), pt(0.2, 1.0, 0.0, 0), pt(0.6, 0.4, 0.0, 0), pt(0.4, 0.0, 0.0, 0)],
                    -1, -1, 2, [128, 128, 64, 128], true,
                ),
                1838,
                vec![(0, 0.0), (50, 0.53333), (92, 0.99052), (200, 0.96114), (1000, 0.89997), (1838, 0.90001), (1900, 0.60125)],
            ),
            (
                env(
                    vec![
                        pt(0.0, 0.0, 0.0, 0),
                        pt(0.1, 1.0, 0.0, 0),
                        pt(0.3, 0.2, 0.0, 0),
                        pt(0.3, 1.0, 0.0, 0),
                        pt(0.4, 0.0, 0.0, 0),
                    ],
                    -1, 1, 3,
                ),
                2020,
                vec![(0, 0.0), (50, 0.98219), (100, 0.69197), (300, 0.86903), (1000, 0.26749), (2019, 0.75223), (2022, 0.73655), (2100, 0.42217), (2203, 0.00705), (2204, 0.0)],
            ),
        ]
    }

    #[test]
    fn tick_and_time_scale() {
        assert_eq!(FpcEnvelope::ticks_for(44100.0), 48);
        assert_eq!(FpcEnvelope::ticks_for(48000.0), 52);
        assert_eq!(FpcEnvelope::ticks_for(96000.0), 104);
        assert!((FpcEnvelope::scale_for(44100.0) - 2.0 * 48.0 / 44100.0).abs() < 1e-15);
        assert!((FpcEnvelope::scale_for(48000.0) - 2.0 * 52.0 / 48000.0).abs() < 1e-12);
    }

    #[test]
    fn fpc190z_envelopes_follow_fl_tick_by_tick() {
        for (n, (stored, released, fl)) in fl_cases().iter().enumerate() {
            let e = FpcEnvelope::new(stored, false);
            assert!(e.enabled(), "case {n}");
            let trace = e.trace(44100.0, *released, 4000);
            assert!(!trace.is_empty(), "case {n}");
            for &(tick, want) in fl {
                let at = (tick - 1).max(0) as usize;
                let mine = if at + 2 < trace.len() { trace[at] } else { 0.0 };
                assert!(
                    (mine - want).abs() <= 3.0e-4,
                    "envelope {n} tick {tick}: FL {want}, port {mine}"
                );
            }
        }
    }

    #[test]
    fn off_envelope_and_pan_centre() {
        let mut off = fl_cases().into_iter().next().unwrap().0;
        off.tail[1] = 0;
        let e = FpcEnvelope::new(&off, false);
        assert!(!e.enabled());
        assert!(e.trace(44100.0, 6, 4000).is_empty());

        // FL's default pan envelope (0.5) is the centre
        let pan = FpcEnvelope::new(&env(vec![pt(0.0, 0.5, 0.2, 0)], -1, -1, -1), true);
        let mut s = EnvelopeState::default();
        pan.start(&mut s, FpcEnvelope::scale_for(44100.0));
        assert_eq!(s.out, 0.0);
        // trace adds the 0.5 offset back, so the centred pan reads 0.5 throughout
        assert!(pan.trace(44100.0, -1, 4).iter().all(|v| *v == 0.5));
    }

    #[test]
    fn drawing_accessors_and_knobs() {
        let stored = envelope(
            vec![pt(0.0, 0.0, 0.0, 0), pt(0.75, 1.0, 0.2, 0), pt(1.5, 0.5, 0.2, 0), pt(0.25, 0.0, 0.2, 0)],
            1, -1, 2, [64, 192, 64, 256], true,
        );
        let e = FpcEnvelope::new(&stored, false);
        assert_eq!(e.point_count(), 4);
        assert_eq!(e.point_time(2), 1.5);
        assert_eq!(e.point_level(2), 0.5);
        assert_eq!(e.point_time(9), 0.0);
        assert_eq!(e.decay_point(), 1);
        assert_eq!(e.loop_point(), -1);
        assert_eq!(e.sustain_point(), 2);
        assert_eq!(e.attack(), 0.5);
        assert_eq!(e.decay(), 1.5);
        assert_eq!(e.sustain(), 0.5);
        assert_eq!(e.release_time(), 2.0);
        // t == 0 on a single-curve point is straight
        assert_eq!(e.shape(0, 0.25), 0.25);
        assert!((e.shape(1, 0.5) - 0.5).abs() > 0.0); // tensioned single curve, not yet asserted exactly here
        let none = FpcEnvelope::default();
        assert_eq!(none.decay_point(), -1);
        assert_eq!(none.attack(), 1.0);
        assert_eq!(none.sustain(), 0.0);
        assert_eq!(none.shape(3, 0.25), 0.25);
    }

    #[test]
    fn nan_level_keeps_previous_and_unparsed_disables() {
        let stored = env(vec![pt(0.0, 0.25, 0.0, 0), pt(0.5, f64::NAN, 0.0, 0), pt(0.5, 0.75, 0.0, 0)], -1, -1, -1);
        let e = FpcEnvelope::new(&stored, false);
        assert_eq!(e.point_level(1), 0.25);
        let mut raw = stored;
        raw.unparsed = vec![1, 2, 3];
        assert!(!FpcEnvelope::new(&raw, false).enabled());
        assert_eq!(FpcEnvelope::new(&raw, false).point_count(), 0);
    }

    #[test]
    fn sustain_without_decay_lifts_from_the_start() {
        // case 5 above: SUS 64 with no decay point — the held level is lifted to ~0.9, not 0.4
        let stored = envelope(
            vec![pt(0.0, 0.0, 0.0, 0), pt(0.2, 1.0, 0.0, 0), pt(0.6, 0.4, 0.0, 0), pt(0.4, 0.0, 0.0, 0)],
            -1, -1, 2, [128, 128, 64, 128], true,
        );
        let e = FpcEnvelope::new(&stored, false);
        let trace = e.trace(44100.0, 1838, 4000);
        let at = trace.get(999).copied().unwrap_or(0.0);
        assert!((at - 0.89997).abs() <= 3.0e-4, "held level {at}");
    }
}
