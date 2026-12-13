//! Morphine's voice engine: modulation processor, master ADSR, generators, the partial bank, the noise player and
//! the synth that owns the voices. Port of the engine structs of `src/core/Morphine.cpp`.

use std::sync::Arc;

use super::fx::FxHost;
use super::noise::NoiseSample;
use super::{bp_eval, clamp_d, f, loopmap, py_int, rate2, Env, Gen, MorphLine, Slot, PARTIALS, TINY_D, TWO_PI, VOICE_COUNT};
use crate::host_slide::HostSlide;

#[derive(Clone)]
pub struct Patch {
    pub gens: [Gen; 4],
    pub morph: MorphLine,
    pub envs: Vec<Env>,
    pub matrix: Vec<Slot>,
    pub a: [f64; 40],
    pub f6a8: f64,
    pub f6ac: f64,
    pub f6b0: f64,
    pub f6b4: f64,
    pub f6b8: f64,
    pub f6bc: f64,
    pub f6c0: f64,
    pub noise: String,
    pub name: String,
    pub global_offset: i32,
}

impl Default for Patch {
    fn default() -> Self {
        Self {
            gens: std::array::from_fn(|_| Gen::default()),
            morph: MorphLine::default(),
            envs: Vec::new(),
            matrix: Vec::new(),
            a: [0.0; 40],
            f6a8: 0.0,
            f6ac: 0.0,
            f6b0: 0.0,
            f6b4: 0.0,
            f6b8: 0.0,
            f6bc: 0.0,
            f6c0: 0.0,
            noise: String::new(),
            name: String::new(),
            global_offset: -1,
        }
    }
}

/// The scalars every voice reads from its synth (the C++ `Voice::syn` fields it touches).
pub struct Shared {
    pub fs: f64,
    pub tempo: f64,
    pub cc: [f64; 128],
    pub bend: f64,
    pub chanpress: f64,
    pub level: f64,
    pub finetr: f64,
    pub bendrange: f64,
    pub velcurve: f64,
    pub glidet: f64,
    pub rdetscale: f64,
    pub transpose: i32,
    pub glidemode: i32,
    pub poly: i32,
    pub hostmax: i32,
    pub mono: bool,
    pub ptab: [f64; 128],
    pub lrl: [f64; 128],
    pub lrr: [f64; 128],
    pub has_ptab: [bool; 128],
    pub has_lr: [bool; 128],
    pub held: [i32; 128],
    pub note_pofs: [f64; 128],
    pub slides: [HostSlide; 128],
    pub noise: Option<Arc<NoiseSample>>,
    pub rng: u32,
    pub lastnote: i32,
    pub age: i64,
    pub gl: f64,
    pub gr: f64,
}

impl Shared {
    pub fn lr(&self, key: i32, l: &mut f64, r: &mut f64) {
        let k = key as usize;
        *l = if self.has_lr[k] { self.lrl[k] } else { 0.0 };
        *r = if self.has_lr[k] { self.lrr[k] } else { 0.0 };
    }
}

// CModProcessor: Eg1...Eg4 and the 12-slot matrix
#[derive(Clone, Copy, Default)]
pub struct EgState {
    pub pos: f64,
    pub vs: f64,
    pub rel: bool,
    pub rl: bool,
}

#[derive(Clone)]
pub struct ModProc {
    pub dst: [f32; 48],
    pub eg: [EgState; 4],
    pub ev: [f64; 4],
    pub key: i32,
    pub vel: f64,
}

impl Default for ModProc {
    fn default() -> Self {
        Self { dst: [-1000.0; 48], eg: [EgState::default(); 4], ev: [0.0; 4], key: 0, vel: 0.0 }
    }
}

impl ModProc {
    pub fn get(&self, k: usize) -> f64 {
        let v = self.dst[k] as f64;
        if v < -999.9000244140625 { 0.0 } else { v }
    }
    pub fn knob(&self, x: f64, k: usize) -> f64 {
        clamp_d(f(self.get(k) + x), 0.0, 1.0)
    }
    pub fn note_on(&mut self, patch: &Patch, sh: &Shared, k: i32, v: f64) {
        self.key = k;
        self.vel = v;
        self.ev = [0.0; 4];
        let ne = patch.envs.len().min(4);
        for i in 0..ne {
            self.eg[i].pos = 0.0;
            self.eg[i].rel = false;
            self.eg[i].rl = patch.envs[i].rel_loop;
            self.eg[i].vs = f(1.0 - f(1.0 - v) * f(patch.envs[i].velocity));
        }
        self.matrix(patch, sh);
    }
    pub fn release(&mut self) {
        for e in &mut self.eg {
            e.rel = true;
        }
    }
    pub fn update(&mut self, patch: &Patch, _sh: &Shared, b: f64, fs: f64, tempo: f64) {
        let ne = patch.envs.len().min(4);
        for k in 0..ne {
            let e = &patch.envs[k];
            let rate = self.knob(e.rate, 0x29 + 2 * k);
            let st = &mut self.eg[k];
            let r = rate2(rate, e.keytrk, e.veltrk, self.key, self.vel);
            let mul = if e.tsync { tempo * 0.4166666666666667 } else { 100.0 };
            let d = (1.0 / fs) * mul * r * b;
            let mut amt = self.dst[0x28 + 2 * k] as f64;
            if amt < -999.9000244140625 {
                amt = 1.0;
            }
            st.pos += d;
            let mut pp = st.pos;
            if !(st.rel && st.rl) {
                pp = loopmap(pp, e.o40, e.o44, e.loop_mode);
            }
            let mut v = bp_eval(&e.pts, 0, pp);
            if e.o49 {
                v = f(v * 2.0 - 1.0);
            }
            self.ev[k] = f(f(v * st.vs) * f(amt));
        }
        self.matrix(patch, _sh);
    }
    pub fn matrix(&mut self, patch: &Patch, sh: &Shared) {
        self.dst.fill(-1000.0);
        for s in &patch.matrix {
            if s.src == 0 || s.dst == 0 {
                continue;
            }
            let d = if s.dst < 0 { s.dst + 48 } else { s.dst };
            if d < 0 || d >= 48 {
                continue;
            }
            let di = d as usize;
            let mut cur = self.dst[di] as f64;
            if cur < -999.9000244140625 {
                cur = 0.0;
                self.dst[di] = 0.0;
            }
            let v = if s.src == 1 {
                f(self.key as f64 * f(0.008333333767950535))
            } else if s.src == 2 {
                self.vel
            } else if s.src == 3 {
                sh.bend
            } else if s.src == 4 {
                sh.chanpress
            } else if (5..=8).contains(&s.src) {
                self.ev[(s.src - 5) as usize]
            } else {
                sh.cc[((s.src - 9) & 0x7f) as usize]
            };
            let mut x = f(v * f(f(s.amt + s.amt) - 1.0));
            x = clamp_d(x, -1.0, 1.0);
            self.dst[di] = f(x + cur) as f32;
        }
    }
}

// FUN_1800da760 / FUN_1800da830 / FUN_1800daa00
#[derive(Clone)]
pub struct Adsr {
    pub done: bool,
    pub last: f64,
    pub pos: f64,
    pub fs: f64,
    pub from: f64,
    pub ra: f64,
    pub rd: f64,
    pub s: f64,
    pub rr: f64,
    pub relfrom: f64,
    pub stage: i32,
}

impl Default for Adsr {
    fn default() -> Self {
        Self { done: false, last: 0.0, pos: 0.0, fs: 44100.0, from: 0.0, ra: 0.0, rd: 0.0, s: 0.0, rr: 0.0, relfrom: 0.0, stage: 3 }
    }
}

impl Adsr {
    pub fn start(&mut self, rate: f64, mut a: f64, mut d: f64, s: f64) {
        self.fs = rate;
        self.from = if self.done { 0.0 } else { self.last };
        a = a.max(0.001);
        d = d.max(0.001);
        self.ra = 1.0 / (a * self.fs);
        self.rd = 1.0 / (d * self.fs);
        self.s = s;
        self.done = false;
        self.stage = 0;
        self.pos = 0.0;
        self.rr = 1.0 / (0.001 * self.fs);
    }
    pub fn set_release(&mut self, r: f64) {
        if self.stage != 2 {
            self.rr = 1.0 / (r.max(0.001) * self.fs);
        }
    }
    pub fn release(&mut self) {
        if self.stage != 2 {
            self.relfrom = self.last;
            self.stage = 2;
            self.pos = 0.0;
        }
    }
    fn curve(t: f64, a: f64, b: f64, c: f64) -> f64 {
        let t = if c != 0.0 { 1.0 - 10.0f64.powf(t * c) * (1.0 - t) } else { t };
        (b - a) * t + a
    }
    pub fn step(&mut self, b: f64) -> f64 {
        let mut v = 0.0;
        if self.stage == 0 {
            self.pos += b * self.ra;
            if self.pos >= 1.0 {
                v = 1.0;
                self.stage = 1;
                self.pos = 0.0;
            } else {
                v = Self::curve(self.pos, self.from, 1.0, 0.0);
            }
        } else if self.stage == 1 {
            self.pos += b * self.rd;
            if self.pos >= 1.0 {
                if self.s == 0.0 {
                    self.stage = 2;
                    self.done = true;
                }
                v = self.s;
                self.pos = 1.0;
            } else {
                v = Self::curve(self.pos, 1.0, self.s, -2.0);
            }
        } else if self.stage == 2 {
            self.pos += b * self.rr;
            if self.pos >= 1.0 {
                self.done = true;
                v = 0.0;
                self.pos = 1.0;
            } else {
                v = Self::curve(self.pos, self.relfrom, 0.0, -2.0);
            }
        }
        self.last = v;
        if v < 0.0 {
            self.last = 0.0;
            return 0.0;
        }
        f(v)
    }
}

#[derive(Clone)]
pub struct GenOut {
    pub amp: [f32; PARTIALS],
    pub pan: [f32; PARTIALS],
    pub rat: [f32; PARTIALS],
}

// one generator (CZoneGen) of one voice
pub struct GenPlayer {
    pub fs: f64,
    pub tempo: f64,
    pub pwm_ph: [f64; PARTIALS],
    pub key: i32,
    pub mode: i32,
    pub vel: f64,
    pub l: f64,
    pub pos: f64,
    pub rel: bool,
    pub started: bool,
    pub zi: Option<usize>,
}

impl Default for GenPlayer {
    fn default() -> Self {
        Self {
            fs: 44100.0,
            tempo: 120.0,
            pwm_ph: [0.0; PARTIALS],
            key: 0,
            mode: 0,
            vel: 0.0,
            l: 0.0,
            pos: 0.0,
            rel: false,
            started: false,
            zi: None,
        }
    }
}

impl GenPlayer {
    pub fn note_on(&mut self, g: &Gen, k: i32, v: f64, first: bool) {
        self.key = k;
        self.vel = v;
        self.zi = None;
        if !g.zones.is_empty() {
            let mut zi = g.zones.len() - 1;
            let mut kk = k;
            for (i, zz) in g.zones.iter().enumerate() {
                let k2 = kk - zz.key;
                if k2 < 0 {
                    zi = i;
                    break;
                }
                kk = k2;
            }
            self.zi = Some(zi);
        }
        let lv = match self.zi {
            Some(i) => g.zones[i].level,
            None => 0.0,
        };
        self.l = if lv != 0.0 { f(lv.abs().powf(0.3333333432674408f64).copysign(lv)) } else { 0.0 };
        self.pos = 0.0;
        self.rel = false;
        self.mode = py_int(f(f(g.pwm_mode + g.pwm_mode) + 0.5));
        if first && !g.pwm_free {
            self.pwm_reset(g);
        }
    }
    pub fn pwm_reset(&mut self, g: &Gen) {
        let ph = clamp_d(g.pwm_phase, 0.0, 1.0);
        for k in 0..PARTIALS {
            let x = (k + 1) as f64 * ph;
            self.pwm_ph[k] = if x >= 1.0 { x - x.trunc() } else { x };
        }
    }
    pub fn voice_reset(&mut self, g: &Gen) {
        if !g.pwm_free {
            self.pwm_reset(g);
        }
    }
    // FUN_18012c850
    pub fn render(&mut self, g: &Gen, b: f64, modp: &ModProc, gi: usize, out: &mut GenOut) {
        const RATE_IDX: [usize; 4] = [0xd, 0x11, 0x15, 0x19];
        const DET_IDX: [usize; 4] = [0xf, 0x13, 0x17, 0x1b];
        const PAN_IDX: [usize; 4] = [0x10, 0x14, 0x18, 0x1c];
        const PWM_IDX: [usize; 4] = [0xe, 0x12, 0x16, 0x1a];
        let Some(zi) = self.zi else {
            out.amp = [0.0; PARTIALS];
            out.pan = [0.0; PARTIALS];
            for k in 0..PARTIALS {
                out.rat[k] = (k + 1) as f32;
            }
            return;
        };
        let z = &g.zones[zi];
        if z.frames.is_empty() {
            out.amp = [0.0; PARTIALS];
            out.pan = [0.0; PARTIALS];
            for k in 0..PARTIALS {
                out.rat[k] = (k + 1) as f32;
            }
            return;
        }
        let so = &z.opt;
        let fr = &z.frames;
        let rate = modp.knob(so.rate, RATE_IDX[gi]);
        let r = rate2(rate, so.keytrk, so.veltrk, self.key, self.vel);
        let step = if so.tsync { r * (self.tempo * 0.4166666666666667 / self.fs) } else { r * (100.0 / self.fs) };
        let mut pp = self.pos;
        if !(self.rel && so.rel_loop) {
            pp = loopmap(pp, so.o40, so.o44, so.loop_mode);
        }
        let mut i = 0usize;
        while i < fr.len() && pp >= fr[i].dur as f64 && i + 1 < fr.len() {
            pp -= fr[i].dur as f64;
            i += 1;
        }
        let a = &fr[i];
        let mut bi: Option<usize> = None;
        let (ga, gb, wa, wb);
        if i + 1 < fr.len() && !(pp >= a.dur as f64) {
            bi = Some(i + 1);
            let bfr = &fr[i + 1];
            let frac = pp / a.dur as f64;
            let w0 = 1.0 - frac;
            ga = f(a.gain * w0);
            gb = f(bfr.gain * frac);
            wa = f(w0);
            wb = f(frac);
        } else {
            ga = f(a.gain);
            gb = 0.0;
            wa = 1.0;
            wb = 0.0;
        }
        self.pos = self.pos + b * step;
        let m8a0 = f(self.l * ga) as f32;
        let m8a4 = f(self.l * gb) as f32;
        let m898 = f(self.l * wa) as f32;
        let m89c = f(self.l * wb) as f32;
        let mut det = modp.knob(g.detune_range, DET_IDX[gi]);
        det = f(det * det);
        let mut pnr = modp.knob(g.pan_range, PAN_IDX[gi]);
        pnr = f(pnr * pnr);
        let vm1 = f(self.vel - 1.0) as f32;
        let fdet = det as f32;
        let fpnr = pnr as f32;
        for k in 0..PARTIALS {
            let vs = so.arr60[k];
            let gk = so.arr68[k];
            let hk = (k + 1) as f32;
            if let Some(bi) = bi {
                let bfr = &fr[bi];
                let m = m8a4 * bfr.amp[k] + m8a0 * a.amp[k];
                out.amp[k] = (vm1 * vs + 1.0) * m * m * m * gk;
                out.pan[k] = fpnr * bfr.pan[k] * m89c + fpnr * a.pan[k] * m898;
                out.rat[k] = (m89c * bfr.det[k] + m898 * a.det[k]) * fdet + hk;
            } else {
                let m = m8a0 * a.amp[k];
                out.amp[k] = (vm1 * vs + 1.0) * m * m * m * gk;
                out.pan[k] = fpnr * a.pan[k] * m898;
                out.rat[k] = m898 * a.det[k] * fdet + hk;
            }
        }
        if self.mode == 1 || self.mode == 2 {
            // PWM (FUN_1800f8460)
            let prate = modp.knob(g.pwm_rate, PWM_IDX[gi]);
            let inc = f(prate * 0.25) / self.fs;
            for k in 0..PARTIALS {
                let mut ph = out.rat[k] as f64 * inc * b + self.pwm_ph[k];
                if ph > 1.0 {
                    ph = ph - ph.trunc();
                }
                self.pwm_ph[k] = ph;
                let c = (ph * TWO_PI).cos();
                out.amp[k] = (if self.mode == 2 { 1.0 - c } else { c }) as f32 * out.amp[k];
            }
        }
    }
}

// partial bank (CResynth): FUN_1801220c0, FUN_180122ae0, FUN_180115860
pub struct Resynth {
    pub idx: [i32; PARTIALS],
    pub ph: [f64; PARTIALS],
    pub n: usize,
    pub gl: [f32; PARTIALS],
    pub gr: [f32; PARTIALS],
    pub x: [f32; PARTIALS],
    pub y: [f32; PARTIALS],
    pub w: [f32; PARTIALS],
    pub dgl: [f32; PARTIALS],
    pub dgr: [f32; PARTIALS],
    pub dw: [f32; PARTIALS],
    pub q: [f32; 4],
    pub c: [f32; 4],
    pub t: f32,
    pub dt: f32,
    pub gain_l: f64,
    pub gain_r: f64,
}

impl Default for GenOut {
    fn default() -> Self {
        Self { amp: [0.0; PARTIALS], pan: [0.0; PARTIALS], rat: [0.0; PARTIALS] }
    }
}

impl Default for Resynth {
    fn default() -> Self {
        Self {
            idx: [-1; PARTIALS],
            ph: [0.0; PARTIALS],
            n: 0,
            gl: [0.0; PARTIALS],
            gr: [0.0; PARTIALS],
            x: [0.0; PARTIALS],
            y: [0.0; PARTIALS],
            w: [0.0; PARTIALS],
            dgl: [0.0; PARTIALS],
            dgr: [0.0; PARTIALS],
            dw: [0.0; PARTIALS],
            q: [0.0; 4],
            c: [0.0; 4],
            t: 0.0,
            dt: 0.0,
            gain_l: 0.0,
            gain_r: 0.0,
        }
    }
}

impl Resynth {
    pub fn reset(&mut self) {
        self.idx = [-1; PARTIALS];
        self.ph = [0.0; PARTIALS];
        self.n = 0;
        self.q = [0.0; 4];
        self.c = [0.0; 4];
        self.t = 0.0;
        self.dt = 0.0;
        self.gain_l = 0.0;
        self.gain_r = 0.0;
    }
    pub fn set_amp(&mut self, a: f64, b: f64) {
        let q0 = self.q[1];
        let q1 = self.q[2];
        let q2 = self.q[3];
        let q3 = a as f32;
        self.q[0] = q0;
        self.q[1] = q1;
        self.q[2] = q2;
        self.q[3] = q3;
        let c3 = ((q1 - q2) * 1.5) + ((q3 - q0) * 0.5);
        let c1 = (q2 - q0) * 0.5;
        let c2 = ((q0 - q1) + c1) - c3;
        self.c[0] = q1;
        self.c[1] = c1;
        self.c[2] = c2;
        self.c[3] = c3;
        self.t = 0.0;
        self.dt = 1.0 / b as f32;
    }
    pub fn update(&mut self, amp: &[f32; PARTIALS], pan: &[f32; PARTIALS], rat: &[f32; PARTIALS], b: f64, f0: f64, panmod: f64, fs: f64) {
        let nyq = fs * 0.4535;
        let inv = 1.0 / fs;
        let invn = 1.0 / nyq;
        let mut al = [0.0f32; PARTIALS];
        let mut ar = [0.0f32; PARTIALS];
        let mut wn = [0.0f32; PARTIALS];
        let mut old = [0.0f64; PARTIALS];
        for k in 0..PARTIALS {
            let mut fr = fmax64(rat[k] as f64 * f0, 1.0);
            let mut p = (panmod as f32 + pan[k] + 1.0) * 0.5;
            p = fmin32(fmax32(p, 0.0), 1.0);
            let mut r = (p * amp[k]) * self.gain_r as f32;
            let mut l = ((1.0 - p) * amp[k]) * self.gain_l as f32;
            if fr > nyq {
                r = 0.0;
                l = 0.0;
            }
            fr = fmin64(fr, nyq);
            wn[k] = (fr * 3.141592653589793 * inv).sin() as f32 * 2.0;
            let tap = ((1.0 - invn * fr) * 0.6 + 0.4) as f32;
            al[k] = l * tap;
            ar[k] = r * tap;
            old[k] = self.ph[k];
            let np = inv * fr * b + self.ph[k];
            self.ph[k] = if np >= 1.0 { np - np.trunc() } else { np };
        }
        let inb = 1.0 / b as f32;
        let mut new_idx = [-1i32; PARTIALS];
        let mut nl = [0.0f32; PARTIALS];
        let mut nr = [0.0f32; PARTIALS];
        let mut nx = [0.0f32; PARTIALS];
        let mut ny = [0.0f32; PARTIALS];
        let mut nw = [0.0f32; PARTIALS];
        let mut ndl = [0.0f32; PARTIALS];
        let mut ndr = [0.0f32; PARTIALS];
        let mut ndw = [0.0f32; PARTIALS];
        let mut m = 0usize;
        for k in 0..PARTIALS {
            let o = self.idx[k];
            let cl = if o >= 0 { self.gl[o as usize] } else { 0.0 };
            let cr = if o >= 0 { self.gr[o as usize] } else { 0.0 };
            let keep = al[k].abs() >= 1e-6 || ar[k].abs() >= 1e-6 || cl.abs() >= 1e-6 || cr.abs() >= 1e-6;
            if !keep {
                new_idx[k] = -1;
                continue;
            }
            let (x, y, w0);
            if o < 0 {
                let a2 = old[k] * TWO_PI;
                x = a2.cos() as f32;
                y = a2.sin() as f32;
                w0 = wn[k];
            } else {
                x = self.x[o as usize];
                y = self.y[o as usize];
                w0 = self.w[o as usize];
            }
            let mut dl = (al[k] - cl) * inb;
            let mut dr = (ar[k] - cr) * inb;
            let mut dww = (wn[k] - w0) * inb;
            if dl.abs() < 1e-9 {
                dl = 0.0;
            }
            if dr.abs() < 1e-9 {
                dr = 0.0;
            }
            if dww.abs() < 1e-9 {
                dww = 0.0;
            }
            nl[m] = cl;
            nr[m] = cr;
            nx[m] = x;
            ny[m] = y;
            nw[m] = w0;
            ndl[m] = dl;
            ndr[m] = dr;
            ndw[m] = dww;
            new_idx[k] = m as i32;
            m += 1;
        }
        self.n = m;
        self.gl[..m].copy_from_slice(&nl[..m]);
        self.gr[..m].copy_from_slice(&nr[..m]);
        self.x[..m].copy_from_slice(&nx[..m]);
        self.y[..m].copy_from_slice(&ny[..m]);
        self.w[..m].copy_from_slice(&nw[..m]);
        self.dgl[..m].copy_from_slice(&ndl[..m]);
        self.dgr[..m].copy_from_slice(&ndr[..m]);
        self.dw[..m].copy_from_slice(&ndw[..m]);
        self.idx = new_idx;
    }
    pub fn render(&mut self, count: usize, out_l: &mut [f32], out_r: &mut [f32]) {
        let c0 = self.c[0];
        let c1 = self.c[1];
        let c2 = self.c[2];
        let c3 = self.c[3];
        for i in 0..count {
            let mut sl = 0.0f32;
            let mut sr = 0.0f32;
            for k in 0..self.n {
                self.gl[k] = self.gl[k] + self.dgl[k];
                self.gr[k] = self.gr[k] + self.dgr[k];
                self.x[k] = self.x[k] - self.w[k] * self.y[k];
                self.y[k] = self.y[k] + self.w[k] * self.x[k];
                self.w[k] = self.w[k] + self.dw[k];
                sl = sl + self.gl[k] * self.x[k];
                sr = sr + self.gr[k] * self.x[k];
            }
            let env = ((((self.t * c3) + c2) * self.t) + c1) * self.t + c0;
            self.t = self.t + self.dt;
            out_l[i] = sl * env + out_l[i];
            out_r[i] = sr * env + out_r[i];
        }
    }
}

#[inline]
fn fmax32(a: f32, b: f32) -> f32 {
    if a < b { b } else { a }
}
#[inline]
fn fmin32(a: f32, b: f32) -> f32 {
    if b < a { b } else { a }
}
use super::fmax64;
use super::fmin64;

pub struct Voice {
    pub fs: f64,
    pub b: i32,
    pub state: i32,
    pub key: i32,
    pub pos: i32,
    pub donecnt: i32,
    pub alive: bool,
    pub released: bool,
    pub flag160: bool,
    pub age: i64,
    pub glide: f64,
    pub vel: f64,
    pub rdet: f64,
    pub grate: f64,
    pub morph_pos: f64,
    pub panmod: f64,
    pub pfac: f64,
    pub env: f64,
    // noise
    pub npos: f64,
    pub ndir: f64,
    pub ngl: f64,
    pub ngr: f64,
    pub ndl: f64,
    pub ndr: f64,
    pub ninc: f64,
    pub nmode: i32,
    pub ns: i32,
    pub ne: i32,
    pub nl: i32,
    pub fmode: i32,
    pub nmono: bool,
    pub fc: [f64; 3],
    pub fst: [[f32; 4]; 2],
    pub res: Resynth,
    pub adsr: Adsr,
    pub modp: ModProc,
    pub gens: [GenPlayer; 4],
    pub outs: [GenOut; 4],
}

impl Default for Voice {
    fn default() -> Self {
        Self {
            fs: 44100.0,
            b: 127,
            state: -1,
            key: -1,
            pos: 0,
            donecnt: 0,
            alive: false,
            released: false,
            flag160: false,
            age: 0,
            glide: 0.0,
            vel: 0.0,
            rdet: 0.0,
            grate: 0.0,
            morph_pos: 0.0,
            panmod: 0.0,
            pfac: 1.0,
            env: 0.0,
            npos: 0.0,
            ndir: 1.0,
            ngl: 0.0,
            ngr: 0.0,
            ndl: 0.0,
            ndr: 0.0,
            ninc: 0.0,
            nmode: 0,
            ns: 0,
            ne: 0,
            nl: 0,
            fmode: 0,
            nmono: false,
            fc: [0.0; 3],
            fst: [[0.0; 4]; 2],
            res: Resynth::default(),
            adsr: Adsr::default(),
            modp: ModProc::default(),
            gens: std::array::from_fn(|_| GenPlayer::default()),
            outs: std::array::from_fn(|_| GenOut::default()),
        }
    }
}

impl Voice {
    pub fn init(&mut self, sh: &Shared) {
        self.fs = sh.fs;
        self.b = (self.fs * 0.0029) as i32;
        self.state = -1;
        self.alive = false;
        self.released = false;
        self.age = 0;
        self.key = -1;
        self.glide = 0.0;
        self.pos = 0;
        self.npos = 0.0;
        self.ndir = 1.0;
        self.ngl = 0.0;
        self.ngr = 0.0;
        self.ndl = 0.0;
        self.ndr = 0.0;
        self.fst = [[0.0; 4]; 2];
        self.res.reset();
        self.adsr = Adsr::default();
        self.modp = ModProc::default();
        for g in &mut self.gens {
            *g = GenPlayer::default();
            g.fs = self.fs;
        }
    }

    // FUN_1800fffa0
    pub fn start(&mut self, k: i32, v: f64, patch: &Patch, sh: &Shared) {
        let a = &patch.a;
        self.key = k;
        self.vel = v;
        self.alive = true;
        self.released = false;
        self.modp.note_on(patch, sh, k, v);
        let aa = self.modp.knob(a[9], 4);
        let dd = self.modp.knob(a[10], 5);
        let ss = self.modp.knob(a[11], 7);
        let d = fmax64(f(f(dd * dd * dd) * 30.0), f(0.003));
        let at = fmax64(f(f(f(f(aa.sqrt()) * aa) * aa * aa) * 15.0), f(0.003));
        self.adsr.start(self.fs, at, d, ss * ss);
        for (gi, g) in self.gens.iter_mut().enumerate() {
            g.tempo = sh.tempo;
            let first = !g.started;
            g.note_on(&patch.gens[gi], k + sh.transpose, v, first);
            g.started = true;
        }
        self.morph_pos = 0.0;
        self.npos = 0.0;
        self.flag160 = true;
        self.donecnt = 0;
    }
    // FUN_180100620
    pub fn release(&mut self, patch: &Patch) {
        self.released = true;
        self.modp.release();
        for g in &mut self.gens {
            g.rel = true;
        }
        let r = self.modp.knob(patch.a[12], 6);
        self.adsr.set_release(fmax64(f(r * r * r * 10.0), f(0.003)));
        self.adsr.release();
    }
    // FUN_1800e9e90
    pub fn pitch_semis(&self, sh: &Shared) -> f64 {
        let k = self.key;
        let pt = if k >= 0 && k < 128 && sh.has_ptab[k as usize] { sh.ptab[k as usize] } else { 0.0 };
        f(sh.finetr + self.glide + 0.0 + pt + 0.0 + self.rdet + sh.bendrange * sh.bend + 0.0)
    }
    // FUN_1800e9e50
    pub fn freq(&self, sh: &Shared) -> f64 {
        f(220.0 * 2.0f64.powf(f(f(self.pitch_semis(sh) - 57.0) * f(0.0833333358168602))))
    }
    // FUN_180100cd0
    pub fn mod_update(&mut self, patch: &Patch, sh: &Shared, b: f64) {
        self.modp.update(patch, sh, b, self.fs, sh.tempo);
        self.panmod = self.modp.get(2);
        let m3 = self.modp.get(3);
        self.pfac = f(2.0f64.powf(f((m3 * m3).copysign(m3))));
    }
    // FUN_180100c20
    pub fn amp_update(&mut self, patch: &Patch, b: f64) -> bool {
        if self.adsr.done {
            self.donecnt += 1;
        }
        if self.donecnt > 1 {
            self.alive = false;
            self.res.reset();
            self.state = -1;
            self.key = -1;
            self.pos = 0;
            self.ndir = 1.0;
            self.npos = 0.0;
            for (gi, g) in self.gens.iter_mut().enumerate() {
                g.voice_reset(&patch.gens[gi]);
            }
            return false;
        }
        let e = self.adsr.step(b);
        let m1 = self.modp.get(1);
        let a = f(f(10.0f64.powf(f(m1))) * e);
        self.env = a;
        self.res.set_amp(a, b);
        true
    }

    // FUN_180100300
    pub fn noise_update(&mut self, patch: &Patch, sh: &Shared, b: f64) {
        let Some(w) = sh.noise.as_ref() else { return };
        let a = &patch.a;
        let mut g = self.modp.knob(a[36], 8);
        g = f(f(f(g * g) * g) * g);
        g = f(g + g);
        if a[38] != 0.0 {
            g = 0.0;
        }
        let n9 = self.modp.knob(a[37], 9);
        let mut pn = f(f(f(f(f(n9 + n9) + self.panmod) - 1.0) + 1.0) * 0.5);
        pn = clamp_d(pn, 0.0, 1.0);
        let mut tl = 0.0;
        let mut tr = 0.0;
        if self.key >= 0 && self.key < 128 {
            sh.lr(self.key, &mut tl, &mut tr);
        }
        let hr = f(f(clamp_d(1.0 - 0.0, 0.0, 1.0) * tr) * 0.5);
        let mut hl = f(f(clamp_d(1.0 + 0.0, 0.0, 1.0) * tl) * 0.5);
        let vv = f(f(1.0 - f(f(1.0 - self.vel) * a[39])) * g);
        hl = f(f(f(hl * f(1.0 - pn)) * self.env) * vv);
        let inv = f(1.0 / f(b));
        self.ndr = f(f(f(f(f(f(self.env + self.env) * vv) * pn) * hr) - self.ngr) * inv);
        self.ndl = f(f(f(hl + hl) - self.ngl) * inv);
        let rr = self.modp.knob(patch.f6a8, 10);
        self.ninc = 2.0f64.powf((rr - 0.5) * 4.0) * f(w.sr / self.fs);
        self.nmode = py_int(patch.f6ac);
        let mut s = w.ls.clamp(0, w.len - 1);
        let mut e = w.le.clamp(0, w.len - 1);
        if s == e {
            s = 0;
            e = w.len - 1;
        }
        self.ns = s;
        self.ne = e;
        self.nl = e - s;
        self.nmono = patch.f6c0 != 0.0;
        self.fmode = py_int(patch.f6bc);
        if (1..=3).contains(&self.fmode) {
            // noise filter coefficients (FUN_180113b70)
            let resv = self.modp.knob(patch.f6b4, 0xc);
            let cut = self.modp.knob(patch.f6b0, 0xb);
            let pitch = self.pitch_semis(sh);
            let mut wv = (2.0f64.powf((pitch - 57.0) * 0.15789473684210525 * patch.f6b8 + cut * 9.0) * 219.9114857512855) / self.fs;
            wv = clamp_d(wv, 0.0, 3.1);
            let q = clamp_d(f(resv * resv) * 30.0 + 1.0, 1.0, 31.0);
            let sn = wv.sin();
            let cs = wv.cos();
            let (c0, c1, c2);
            if self.fmode == 2 {
                let al = (0.5 / q) * sn;
                let iv = 1.0 / (al + 1.0);
                c0 = f(f(sn * 0.5) * iv);
                c2 = f(f(1.0 - al) * iv);
                c1 = f(f(cs + cs) * iv);
            } else {
                c0 = f((if self.fmode == 1 { 1.0 - cs } else { cs + 1.0 }) / (sn / q + 2.0));
                let iv = 1.0 / (sn + q);
                c1 = f(cs * iv * (q * -2.0));
                c2 = f((q - sn) * iv);
            }
            let fl = |v: f64| if -1e-9 < v && v < TINY_D { 0.0 } else { v };
            self.fc = [fl(c0), fl(c1), fl(c2)];
        }
    }

    // FUN_180113df0
    pub fn nfilt(&mut self, c: usize, x: f32) -> f32 {
        let st = &mut self.fst[c];
        let c0 = self.fc[0] as f32;
        let c1 = self.fc[1] as f32;
        let c2 = self.fc[2] as f32;
        let x1 = st[0];
        let x2 = st[1];
        let y1 = st[2];
        let y2 = st[3];
        let y = if self.fmode == 1 {
            (((((x1 + x1) + x) + x2) * c0) - (c1 * y1)) - (c2 * y2)
        } else if self.fmode == 3 {
            ((((x - (x1 + x1)) + x2) * c0) - (c1 * y1)) - (c2 * y2)
        } else {
            (((x - x2) * c0) + (c1 * y1)) - (c2 * y2)
        };
        let fl = |v: f32| if -9.999999717180685e-10f32 < v && v < 9.999999717180685e-10f32 { 0.0f32 } else { v };
        st[0] = fl(x);
        st[1] = fl(x1);
        st[2] = fl(y);
        st[3] = fl(y1);
        y
    }

    // FUN_180100880
    pub fn noise_render(&mut self, n: usize, out_l: &mut [f32], out_r: &mut [f32], sh: &Shared) {
        let Some(w) = sh.noise.as_ref() else { return };
        if n == 0 {
            return;
        }
        let l = w.len;
        let mut ps = self.npos;
        let inc = self.ninc;
        let mut gl = self.ngl;
        let mut gr = self.ngr;
        for k in 0..n {
            let mut vl = 0.0f32;
            let mut vr = 0.0f32;
            let i = ps as i32;
            if 0 <= i && i < l {
                let fr = f(ps - i as f64) as f32;
                let interp = |xv: &[f32], fr: f32| {
                    let i = i as usize;
                    let x0 = xv[i];
                    let x1 = xv[i + 1];
                    let x2 = xv[i + 2];
                    let x3 = xv[i + 3];
                    let a = (x2 - x0) * 0.5;
                    let b = ((x3 - x0) * 0.5) + ((x1 - x2) * 1.5);
                    ((((((x0 - x1) + a) - b) + (b * fr)) * fr) + a) * fr + x1
                };
                vl = interp(&w.data[0], fr);
                vr = vl;
                if w.ch == 2 {
                    vr = interp(&w.data[1], fr);
                }
                if self.nmono {
                    vl = (vl + vr) * 0.5;
                    vr = vl;
                }
            }
            if (1..=3).contains(&self.fmode) {
                vl = self.nfilt(0, vl);
                vr = self.nfilt(1, vr);
            }
            if self.nmode == 0 {
                ps = ps + inc;
            } else if self.nmode == 1 {
                ps = ps + inc;
                if self.ne as f64 <= ps {
                    ps = ps - self.nl as f64;
                }
            } else if self.nmode == 2 {
                if ps < self.ne as f64 {
                    ps = self.ndir * inc + ps;
                    if self.ndir < 0.0 && ps <= self.ns as f64 {
                        ps = self.nl as f64 + ps;
                    }
                } else {
                    ps = ps - inc;
                    self.ndir = -1.0;
                    if ps <= self.ns as f64 {
                        ps = self.nl as f64 + ps;
                    }
                }
            } else if self.nmode == 3 {
                let mut d;
                if ps < self.ne as f64 {
                    d = self.ndir;
                    if d < 0.0 && ps <= self.ns as f64 {
                        self.ndir = 1.0;
                        d = 1.0;
                    }
                } else {
                    self.ndir = -1.0;
                    d = -1.0;
                    if ps <= self.ns as f64 {
                        self.ndir = 1.0;
                        d = 1.0;
                    }
                }
                ps = d * inc + ps;
            }
            out_l[k] = vl * gl as f32 + out_l[k];
            out_r[k] = vr * gr as f32 + out_r[k];
            gr = f(self.ndr + gr);
            gl = f(self.ndl + gl);
        }
        self.npos = ps;
        self.ngl = gl;
        self.ngr = gr;
    }

    // FUN_1801001c0 (+ FUN_1801054b0 morph line)
    pub fn resynth_update(&mut self, patch: &Patch, sh: &Shared, b: f64) {
        let ml = &patch.morph;
        // glide FUN_1800e9d90
        if self.glide < self.key as f64 {
            self.glide = f(f(b * self.grate) + self.glide);
            if self.glide > self.key as f64 {
                self.glide = self.key as f64;
            }
        } else if self.glide > self.key as f64 {
            self.glide = f(self.glide - f(b * self.grate));
            if self.glide < self.key as f64 {
                self.glide = self.key as f64;
            }
        }
        let mp = loopmap(self.morph_pos, ml.o40, ml.o44, ml.loop_mode);
        let mut xx = bp_eval(&ml.pts, 0, mp);
        let mut yy = bp_eval(&ml.pts, 1, mp);
        xx = self.modp.knob(xx, 0x1e);
        yy = self.modp.knob(yy, 0x1f);
        let wb = f(yy * xx);
        let wc = f(f(1.0 - yy) * xx);
        let wa = f(f(1.0 - xx) * yy);
        let wd = f(f(1.0 - yy) * f(1.0 - xx));
        let mut mix = [0.0f64; 4];
        for k in 0..4 {
            let v = self.modp.knob(ml.mix[k], 0x20 + 2 * k);
            mix[k] = if ml.mute[k] { 0.0 } else { f(v * v) };
        }
        let mut w = [wa, wb, wc, wd];
        if (1..=4).contains(&ml.o80) {
            for k in 0..4 {
                let on = k == (ml.o80 - 1) as usize;
                mix[k] = if on { 1.0 } else { 0.0 };
                w[k] = if on { 1.0 } else { 0.0 };
            }
        }
        let mut gp = [0.0f64; 4];
        for k in 0..4 {
            gp[k] = f(f(self.modp.knob(ml.pan[k], 0x21 + 2 * k) * 2.0) - 1.0);
        }
        let (fs, tempo) = (self.fs, sh.tempo);
        for k in 0..4 {
            self.gens[k].render(&patch.gens[k], b, &self.modp, k, &mut self.outs[k]);
        }
        let _ = (fs, tempo);
        let mut gg = [0.0f32; 4];
        let mut fw = [0.0f32; 4];
        let mut fgp = [0.0f32; 4];
        for k in 0..4 {
            gg[k] = f(mix[k] * w[k]) as f32;
            fw[k] = w[k] as f32;
            fgp[k] = gp[k] as f32;
        }
        let mut amp = [0.0f32; PARTIALS];
        let mut pan = [0.0f32; PARTIALS];
        let mut rat = [0.0f32; PARTIALS];
        for k in 0..PARTIALS {
            amp[k] = gg[0] * self.outs[0].amp[k] + gg[1] * self.outs[1].amp[k] + gg[2] * self.outs[2].amp[k] + gg[3] * self.outs[3].amp[k];
            pan[k] = (fgp[0] + self.outs[0].pan[k]) * fw[0]
                + (fgp[1] + self.outs[1].pan[k]) * fw[1]
                + (fgp[2] + self.outs[2].pan[k]) * fw[2]
                + (fgp[3] + self.outs[3].pan[k]) * fw[3];
            rat[k] = fw[0] * self.outs[0].rat[k] + fw[1] * self.outs[1].rat[k] + fw[2] * self.outs[2].rat[k] + fw[3] * self.outs[3].rat[k];
        }
        let mr = self.modp.knob(ml.rate, 0x1d);
        let r = rate2(mr, ml.keytrk, ml.veltrk, self.key + sh.transpose, self.vel);
        let m208 = if ml.tsync { sh.tempo * 0.4166666666666667 / self.fs } else { 100.0 / self.fs };
        self.morph_pos = r * m208 * b + self.morph_pos;
        let mut tl = 0.0;
        let mut tr = 0.0;
        if self.key >= 0 && self.key < 128 {
            sh.lr(self.key, &mut tl, &mut tr);
        }
        self.res.gain_l = f(f(clamp_d(1.0 + 0.0, 0.0, 1.0) * tl * 0.5) * 2.0);
        self.res.gain_r = f(f(clamp_d(1.0 - 0.0, 0.0, 1.0) * tr * 0.5) * 2.0);
        let f0 = self.freq(sh) * self.pfac;
        self.res.update(&amp, &pan, &rat, b, f0, self.panmod, self.fs);
    }

    // FUN_1801006a0
    pub fn render(&mut self, patch: &Patch, sh: &Shared, out_l: &mut [f32], out_r: &mut [f32], mut n: usize) {
        if !self.alive {
            return;
        }
        if self.state < 0 {
            self.mod_update(patch, sh, 1.0);
            self.resynth_update(patch, sh, 1.0);
            let mut dl = 0.0f32;
            let mut dr = 0.0f32;
            self.res.render(1, std::slice::from_mut(&mut dl), std::slice::from_mut(&mut dr));
            self.state = 0;
        }
        let mut off = 0usize;
        while n > 0 {
            if self.pos == 0 {
                self.mod_update(patch, sh, self.b as f64);
                if !self.amp_update(patch, self.b as f64) {
                    return;
                }
                self.noise_update(patch, sh, self.b as f64);
                let st = self.state;
                if st == 3 {
                    self.state = 1;
                    self.resynth_update(patch, sh, if self.flag160 { self.b as f64 } else { 3.0 * self.b as f64 });
                } else {
                    self.state = st + 1;
                    if st == 0 {
                        self.resynth_update(patch, sh, if self.flag160 { self.b as f64 } else { 3.0 * self.b as f64 });
                    }
                }
                if self.flag160 {
                    self.state = 0;
                }
                self.flag160 = false;
            }
            let k = n.min((self.b - self.pos) as usize);
            self.res.render(k, &mut out_l[off..], &mut out_r[off..]);
            self.noise_render(k, &mut out_l[off..], &mut out_r[off..], sh);
            self.pos += k as i32;
            if self.pos >= self.b {
                self.pos = 0;
            }
            off += k;
            n -= k;
        }
    }
}

pub struct Synth {
    pub patch: Patch,
    pub shared: Shared,
    pub fx: FxHost,
    pub pool: Vec<Voice>,
}

impl Synth {
    pub fn new() -> Self {
        Self {
            patch: Patch::default(),
            shared: Shared {
                fs: 44100.0,
                tempo: 120.0,
                cc: [0.0; 128],
                bend: 0.0,
                chanpress: 0.0,
                level: 0.0,
                finetr: 0.0,
                bendrange: 0.0,
                velcurve: 0.0,
                glidet: 0.0,
                rdetscale: 0.0,
                transpose: 0,
                glidemode: 0,
                poly: 32,
                hostmax: 32,
                mono: false,
                ptab: [0.0; 128],
                lrl: [0.0; 128],
                lrr: [0.0; 128],
                has_ptab: [false; 128],
                has_lr: [false; 128],
                held: [0; 128],
                note_pofs: [0.0; 128],
                slides: [HostSlide::default(); 128],
                noise: None,
                rng: 2222,
                lastnote: -1,
                age: 0,
                gl: 0.5,
                gr: 0.5,
            },
            fx: FxHost::default(),
            pool: Vec::new(),
        }
    }

    pub fn init(&mut self, patch: &Patch, ns: Option<NoiseSample>, rate: f64, bpm: f64, rate_change: bool) {
        self.patch = patch.clone();
        self.shared.noise = ns.map(Arc::new);
        let sh = &mut self.shared;
        sh.fs = rate;
        sh.tempo = bpm;
        let p = &self.patch;
        let a = &p.a;
        sh.cc = [0.0; 128];
        sh.cc[7] = 1.0;
        sh.cc[10] = 0.5;
        sh.bend = 0.0;
        sh.chanpress = 0.0;
        sh.level = f(10.0f64.powf(f(f(a[0] * f(2.4000000953674316)) - f(1.2000000476837158))));
        sh.transpose = py_int(f(f(a[5] - 0.5) * 48.0));
        let fine = py_int(f(f(a[6] - 0.5) * 200.0));
        sh.finetr = f(fine as f64 * 0.01 + sh.transpose as f64);
        sh.bendrange = py_int(f(a[8] * 12.0)) as f64;
        sh.velcurve = fmax64(f(a[4] * 5.0), 0.0);
        let g = f(f(a[1] * a[1]) * a[1]);
        sh.glidet = if g >= 0.0001 { g } else { 9.999999747378752e-05 };
        sh.glidemode = py_int(a[2]);
        sh.has_ptab = [false; 128];
        sh.has_lr = [false; 128];
        sh.held = [0; 128];
        sh.slides = [HostSlide::default(); 128];
        sh.rng = 2222;
        sh.lastnote = -1;
        sh.age = 0;
        let poly = py_int(a[3]) + 1;
        sh.poly = if !(1..=32).contains(&poly) { 32 } else { poly };
        sh.mono = py_int(a[3]) == 0;
        sh.hostmax = 32;
        sh.rdetscale = 0.0;
        self.fx.init(a, rate, rate_change);
        self.pool = (0..VOICE_COUNT).map(|_| Voice::default()).collect();
        let sh = &self.shared;
        for v in &mut self.pool {
            v.init(sh);
        }
        let (gl, gr) = if rate_change { (self.target(0), self.target(1)) } else { (0.5, 0.5) };
        self.shared.gl = gl;
        self.shared.gr = gr;
    }

    fn rand(&mut self) -> f64 {
        self.shared.rng = self.shared.rng.wrapping_mul(0xbb38435).wrapping_add(0x3619636b);
        f(f(self.shared.rng as f64) * f(2.3283064365386963e-10))
    }

    // FUN_1800e9160
    pub fn target(&self, ch: i32) -> f64 {
        let sh = &self.shared;
        let f2 = f(f(sh.level * sh.cc[7]) * 0.5);
        let mut f1 = f(f(f(f(sh.cc[10] - 0.5) + sh.cc[10]) - 0.5) + f(0.5 + 0.5));
        f1 = clamp_d(f1, 0.0, 2.0);
        if ch == 0 {
            return if f1 > 1.0 { f(f2 * f(2.0 - f1)) } else { f2 };
        }
        if f1 < 1.0 { f(f2 * f1) } else { f2 }
    }
    pub fn nmax(&self) -> i32 {
        self.shared.poly.min(self.shared.hostmax).min(32)
    }

    // FUN_1800e93d0
    pub fn note_on(&mut self, key: i32, ivol: f64, fvol: f64, fpan: f64, pofs: f64) {
        let key = key.clamp(0, 127);
        let v7 = f(f(f((f(ivol * 10.0) + 1.0).ln()) * f(0.3284587264060974)) * 127.0);
        let vel7 = py_int(f(v7)).clamp(0, 127);
        let velf = f(vel7 as f64 * f(0.007874015718698502));
        {
            let sh = &mut self.shared;
            sh.ptab[key as usize] = f((f(100.0 * key as f64 - 6000.0 + pofs) * 0.01 - key as f64) + 60.0);
            sh.has_ptab[key as usize] = true;
            sh.note_pofs[key as usize] = pofs;
            sh.slides[key as usize] = HostSlide::default();
        }
        let t = (1.0 + clamp_d(fpan, -1.0, 1.0)) * 0.78539816339744831;
        self.shared.lrl[key as usize] = f(fvol * t.cos());
        self.shared.lrr[key as usize] = f(fvol * t.sin());
        self.shared.has_lr[key as usize] = true;
        self.shared.held[key as usize] = py_int(f(velf * 127.0));
        if velf == 0.0 {
            return;
        }
        let r = self.rand();
        let rd = f(f(f(r - 1.0) + f(r - 1.0)) * self.shared.rdetscale);
        let mut start = if self.shared.lastnote >= 0 { self.shared.lastnote as f64 } else { key as f64 };
        let vcur = if velf > 0.0 { f(velf.powf(self.shared.velcurve)) } else { 0.0 };
        if self.shared.mono {
            let glidemode = self.shared.glidemode;
            let glidet = self.shared.glidet;
            let fs = self.shared.fs;
            let v = &mut self.pool[0];
            if (glidemode == 1 || glidemode == 3) && (!v.alive || v.released) {
                start = key as f64;
            }
            let mut rate = f(12.0 / (fs * glidet));
            if glidemode == 2 || glidemode == 3 {
                let cur = if v.alive { v.glide } else { start };
                rate = f(f((key as f64 - cur).abs()) / (fs * glidet));
            }
            let was_free = !v.alive || v.released;
            v.key = key;
            v.rdet = rd;
            v.released = false;
            v.grate = rate;
            let age = self.shared.age;
            self.shared.age += 1;
            v.age = age;
            if was_free {
                v.vel = vcur;
                v.glide = start;
                if glidet < 0.001 {
                    v.glide = key as f64;
                }
                let vel = v.vel;
                v.start(key, vel, &self.patch, &self.shared);
            }
            self.shared.lastnote = key;
            return;
        }
        let n = self.nmax() as usize;
        let mut pick: Option<usize> = None;
        for i in 0..n {
            if !self.pool[i].alive {
                pick = Some(i);
                break;
            }
        }
        if pick.is_none() {
            let mut o_act: Option<usize> = None;
            let mut o_rel: Option<usize> = None;
            for i in 0..n {
                let v = &self.pool[i];
                let o = if v.released { &mut o_rel } else { &mut o_act };
                let cur = *o;
                if cur.is_none() || v.age < self.pool[cur.unwrap()].age {
                    *o = Some(i);
                }
            }
            let mut oa = o_act.unwrap_or(0);
            let mut or = o_rel.unwrap_or(0);
            if o_act.is_none() {
                oa = 0;
            }
            if o_rel.is_none() {
                or = 0;
            }
            pick = Some(if self.pool[or].released { or } else { oa });
        }
        let i = pick.unwrap();
        let age = self.shared.age;
        self.shared.age += 1;
        let glidet = self.shared.glidet;
        let glidemode = self.shared.glidemode;
        let fs = self.shared.fs;
        let v = &mut self.pool[i];
        v.age = age;
        v.key = key;
        v.rdet = rd;
        v.vel = vcur;
        v.glide = start;
        v.released = false;
        if glidet < 0.001 {
            v.glide = key as f64;
        }
        if glidemode == 0 || glidemode == 1 {
            v.grate = f(12.0 / (fs * glidet));
        } else {
            v.grate = f(f((key as f64 - v.glide).abs()) / (fs * glidet));
        }
        let vel = v.vel;
        v.start(key, vel, &self.patch, &self.shared);
        self.shared.lastnote = key;
    }

    // FUN_1800e9430
    pub fn note_off(&mut self, key: i32) {
        if !(0..=127).contains(&key) {
            return;
        }
        self.shared.held[key as usize] = 0;
        if self.shared.mono {
            let mut best = -1;
            let mut bd = 128;
            for k in 0..128 {
                let h = self.shared.held[k];
                if h != 0 && k as i32 != key && (key - k as i32).abs() < bd {
                    bd = (key - k as i32).abs();
                    best = k as i32;
                }
            }
            let glidet = self.shared.glidet;
            let fs = self.shared.fs;
            for v in &mut self.pool {
                if v.alive && v.key == key {
                    if best >= 0 {
                        let age = self.shared.age;
                        self.shared.age += 1;
                        v.age = age;
                        v.key = best;
                        v.grate = f(12.0 / (fs * glidet));
                        self.shared.lastnote = best;
                    } else {
                        v.released = true;
                        v.release(&self.patch);
                    }
                }
            }
            return;
        }
        for v in &mut self.pool {
            if v.alive && v.key == key && !v.released {
                v.released = true;
                v.release(&self.patch);
            }
        }
    }

    pub fn set_levels(&mut self, key: i32, fvol: f64, fpan: f64) {
        if !(0..=127).contains(&key) || !self.shared.has_lr[key as usize] {
            return;
        }
        let t = (1.0 + clamp_d(fpan, -1.0, 1.0)) * 0.78539816339744831;
        self.shared.lrl[key as usize] = f(fvol * t.cos());
        self.shared.lrr[key as usize] = f(fvol * t.sin());
    }

    pub fn slide_to(&mut self, to: f64, samples: f32) {
        for k in 0..128 {
            if self.shared.held[k] != 0 && self.shared.has_ptab[k] {
                let target = (to - (100.0 * k as f64 - 6000.0 + self.shared.note_pofs[k])) as f32;
                self.shared.slides[k].start(target, samples);
            }
        }
    }

    pub fn render(&mut self, l: &mut [f32], r: &mut [f32], n: usize) {
        l[..n].fill(0.0);
        r[..n].fill(0.0);
        for k in 0..128 {
            if self.shared.slides[k].moving() {
                let c = self.shared.slides[k].advance_first(n as f32);
                self.shared.ptab[k] = f((f(100.0 * k as f64 - 6000.0 + self.shared.note_pofs[k] + c as f64) * 0.01 - k as f64) + 60.0);
            }
        }
        let Synth { patch, shared, pool, .. } = self;
        for v in pool.iter_mut() {
            v.render(patch, shared, l, r, n);
        }
        self.fx.process(l, r, n);
        let tl = self.target(0);
        let tr = self.target(1);
        for i in 0..n {
            l[i] = self.shared.gl as f32 * l[i];
            r[i] = r[i] * self.shared.gr as f32;
            self.shared.gl = f((tl - self.shared.gl) * 0.005 + self.shared.gl);
            self.shared.gr = f((tr - self.shared.gr) * 0.005 + self.shared.gr);
        }
    }

    pub fn idle(&self) -> bool {
        !self.pool.iter().any(|v| v.alive)
    }

    // global knob i (A[i]) changed by an automation clip
    pub fn live_global(&mut self, i: usize) {
        let a = self.patch.a;
        let sh = &mut self.shared;
        match i {
            0 => sh.level = f(10.0f64.powf(f(f(a[0] * f(2.4000000953674316)) - f(1.2000000476837158)))),
            1 => {
                let g = f(f(a[1] * a[1]) * a[1]);
                sh.glidet = if g >= 0.0001 { g } else { 9.999999747378752e-05 };
            }
            4 => sh.velcurve = fmax64(f(a[4] * 5.0), 0.0),
            5 | 6 => {
                sh.transpose = py_int(f(f(a[5] - 0.5) * 48.0));
                let fine = py_int(f(f(a[6] - 0.5) * 200.0));
                sh.finetr = f(fine as f64 * 0.01 + sh.transpose as f64);
            }
            7 => self.fx.od.set(a[7]),
            8 => sh.bendrange = py_int(f(a[8] * 12.0)) as f64,
            _ => {
                if (13..=16).contains(&i) {
                    self.fx.ch.set(a[13], a[14], a[15], a[16], false);
                } else if (17..=22).contains(&i) {
                    self.fx.dl.set(a[17], a[18], a[19], a[20], a[21], a[22]);
                } else if (23..=26).contains(&i) {
                    self.fx.rv.set_live(a[23], a[24], a[25], a[26]);
                } else if (27..=35).contains(&i) {
                    self.fx.eq.set(&a[27..35], a[35]);
                }
            }
        }
    }
}

/// port of the C++ `target` helper use in `Synth::init` (kept private there)
#[allow(dead_code)]
fn _unused() {}
