//! PoiZone's effects (§5 of REA_rodada44): the 12 kHz shelves, the tape line (chorus and delay), the chorus,
//! the delay and the 16-step gate. Port of the anonymous-namespace structs of `src/core/PoiZone.cpp`.

use super::{clampf, fl, fmax, fmax64, fmin, fmin64, i32_, powf32};

const TINY: f32 = 9.99999972e-10;

// --------------------------------------------------------------------------------------------- 12 kHz shelf (§5.1)
#[derive(Clone)]
pub struct Shelf {
    pub fs: f32,
    pub gain: f32,
    pub f: f32,
    pub bw: f32,
    pub c: [f32; 5],
    pub st: [f32; 4],
    pub dirty: bool,
}

impl Default for Shelf {
    fn default() -> Self {
        Self { fs: 44100.0, gain: 5.0, f: 12000.0, bw: 0.99, c: [0.0; 5], st: [0.0; 4], dirty: true }
    }
}

impl Shelf {
    pub fn set_rate(&mut self, r: f32) {
        self.dirty = self.dirty || r != self.fs;
        self.fs = r;
        if !self.dirty {
            return;
        }
        self.dirty = false;
        let a = powf32(10.0, self.gain * 0.0500000007);
        let mut w = ((self.f as f64 * 6.2831849999999996) / self.fs as f64) as f32;
        w = fmax(fmin(w, 3.0), 0.0);
        let sn = (w as f64).sin() as f32;
        let sh = (((self.bw as f64 * 0.34657359999999998) * w as f64) / sn as f64).sinh();
        let t = (sh + sh) as f32;
        let sq = a.sqrt() * t;
        let cs = (w as f64).cos() as f32;
        let beta = sn * sq;
        let am = a - 1.0;
        let ap = a + 1.0;
        let x4 = am * cs;
        let x2 = ap * cs;
        let x3 = x4 + ap;
        let x5 = ap - x4;
        let b0 = (beta + x3) * a;
        let b2 = (x3 - beta) * a;
        let a0 = x5 + beta;
        let b1 = ((x2 + am) * a) * -2.0;
        let mut a1 = am - x2;
        a1 = a1 + a1;
        let a2 = x5 - beta;
        let inv = 1.0 / a0;
        self.c[0] = fl(inv * b0);
        self.c[1] = fl(inv * b1);
        self.c[2] = fl(inv * b2);
        self.c[3] = fl(inv * a1);
        self.c[4] = fl(inv * a2);
    }
    pub fn reset(&mut self) {
        self.st = [0.0; 4];
    }
    pub fn tick(&mut self, x: f32) -> f32 {
        let x = fl(x);
        let x1 = self.st[0];
        let x2 = self.st[1];
        let y1 = self.st[2];
        let y2 = self.st[3];
        let mut yv = (((x1 * self.c[1]) + (x * self.c[0])) + (self.c[2] * x2) - (y1 * self.c[3])) - (self.c[4] * y2);
        yv = fl(yv);
        self.st[0] = x;
        self.st[1] = x1;
        self.st[2] = yv;
        self.st[3] = y1;
        yv
    }
}

// ------------------------------------------------------------------------- tape-delay low/high-pass biquads (§5.3)
#[derive(Clone)]
pub struct Biq {
    pub hp: bool,
    pub f: f32,
    pub q: f32,
    pub fs: f32,
    pub b: f32,
    pub a1: f32,
    pub a2: f32,
    pub x2: f32,
    pub x1: f32,
    pub y2: f32,
    pub y1: f32,
}

impl Biq {
    pub fn new(high_pass: bool) -> Self {
        let mut b = Self {
            hp: high_pass,
            f: 0.0,
            q: 0.0,
            fs: 0.0,
            b: 0.0,
            a1: 0.0,
            a2: 0.0,
            x2: 0.0,
            x1: 0.0,
            y2: 0.0,
            y1: 0.0,
        };
        b.set(100.0, 1.0, 44100.0);
        b
    }
    pub fn set(&mut self, nf: f32, nq: f32, nfs: f32) {
        if nf == self.f && nq == self.q && nfs == self.fs {
            return;
        }
        self.f = nf;
        self.q = nq;
        self.fs = nfs;
        let w = ((self.f as f64 * 6.2831853071795862) / self.fs as f64) as f32;
        let sn = (w as f64).sin() as f32;
        let cs = (w as f64).cos() as f32;
        let r = 1.0 / (sn + self.q);
        let bb = if self.hp { (cs + 1.0) / ((sn / self.q) + 2.0) } else { (1.0 - cs) / ((sn / self.q) + 2.0) };
        let aa1 = (cs * r) * (self.q * -2.0);
        let aa2 = (self.q - sn) * r;
        self.b = fl(bb);
        self.a1 = fl(aa1);
        self.a2 = fl(aa2);
    }
    pub fn reset(&mut self) {
        self.x2 = 0.0;
        self.x1 = 0.0;
        self.y2 = 0.0;
        self.y1 = 0.0;
    }
    pub fn tick(&mut self, x: f32) -> f32 {
        let x = fl(x);
        let mut yv;
        if self.hp {
            yv = ((((x - (self.x1 + self.x1)) + self.x2) * self.b) - (self.y1 * self.a1)) - (self.a2 * self.y2);
        } else {
            yv = (((((self.x1 + self.x1) + x) + self.x2) * self.b) - (self.y1 * self.a1)) - (self.a2 * self.y2);
        }
        yv = fl(yv);
        self.x2 = self.x1;
        self.y2 = self.y1;
        self.x1 = x;
        self.y1 = yv;
        yv
    }
}

// ----------------------------------------------------------------------------------------- tape line (§5.2)
#[derive(Clone, Default)]
pub struct TapeBuf {
    pub f: Vec<f32>,
    pub d: Vec<f64>,
    pub cnt: i32,
    pub ri: i32,
}

impl TapeBuf {
    pub fn alloc(&mut self, n: i32) {
        self.f = vec![0.0; n as usize + 256];
        self.d = vec![0.0; n as usize + 256];
    }
    pub fn clear(&mut self) {
        self.f.fill(0.0);
        self.d.fill(0.0);
        self.cnt = 0;
        self.ri = 0;
    }
    /// the read side of `Tape::tick`: the interpolated sample at `wpos` (0 when no entry covers it)
    fn read_voice(&mut self, wpos: f64) -> f32 {
        while self.cnt != 0 {
            if self.ri >= self.cnt + 1 {
                break;
            }
            let i = self.ri as usize;
            let pos = self.d[i + 10];
            if wpos > pos {
                self.ri += 1;
                continue;
            }
            let p0 = self.d[i + 9] as f32;
            let p1 = pos as f32;
            let mut fr = 0.0f64;
            if p0 < p1 {
                fr = (wpos - p0 as f64) / (p1 - p0) as f64;
            }
            let df = self.f[i + 10] - self.f[i + 9];
            let mut v = (df as f64 * fr + self.f[i + 9] as f64) as f32;
            if !(v >= TINY || v <= -TINY) {
                v = 0.0;
            }
            return v;
        }
        0.0
    }
}

#[derive(Clone)]
pub struct Tape {
    pub size: i32,
    pub lp: Biq,
    pub hp: Biq,
    pub b1: TapeBuf,
    pub b2: TapeBuf,
    pub w_is_b1: bool,
    pub phase0: f64,
    pub min_spd: f64,
    pub ph: f64,
    pub inc: f64,
    pub tgt48: f64,
    pub spd: f64,
    pub wpos: f64,
    pub lvl: f32,
    pub fb: f32,
    pub tgt_lvl: f32,
    pub depth: f32,
    pub lp_on: bool,
    pub hp_on: bool,
}

impl Default for Tape {
    fn default() -> Self {
        Self {
            size: 4,
            lp: Biq::new(false),
            hp: Biq::new(true),
            b1: TapeBuf::default(),
            b2: TapeBuf::default(),
            w_is_b1: true,
            phase0: 0.0,
            min_spd: 0.25,
            ph: 0.0,
            inc: 0.0,
            tgt48: 0.0,
            spd: 0.0,
            wpos: 0.0,
            lvl: 0.0,
            fb: 0.0,
            tgt_lvl: 0.0,
            depth: 0.0,
            lp_on: false,
            hp_on: false,
        }
    }
}

impl Tape {
    fn r(&self) -> &TapeBuf {
        if self.w_is_b1 { &self.b2 } else { &self.b1 }
    }
    fn w(&mut self) -> &mut TapeBuf {
        if self.w_is_b1 { &mut self.b1 } else { &mut self.b2 }
    }

    pub fn init(&mut self, sz: i32, p0: f64) {
        self.size = sz.max(4);
        let size = self.size;
        self.b1.alloc(size);
        self.b2.alloc(size);
        self.w_is_b1 = true;
        self.lp = Biq::new(false);
        self.hp = Biq::new(true);
        self.phase0 = p0;
        self.min_spd = 1.0 / size as f64;
        self.set_time(0.5);
        self.tgt_lvl = 1.0;
        self.fb = 0.0;
        self.set_lfo(0.0, 44100.0);
        self.lp.set(1000.0, 1.0, 44100.0);
        self.hp.set(1000.0, 1.0, 44100.0);
        self.depth = 0.0;
        self.lp_on = false;
        self.hp_on = false;
        self.reset();
    }
    pub fn set_time(&mut self, x: f64) {
        let x = fmax64(fmin64(x, 0.98999999999999999), 0.0);
        let mut dd = 1.0 / self.size as f64;
        dd = dd + dd;
        self.tgt48 = 1.0 / ((x * (1.0 - dd) + dd) * self.size as f64);
    }
    pub fn set_lfo(&mut self, r: f64, fs: f64) {
        self.inc = fmax64(r, 0.0) / fs;
    }
    pub fn set_depth(&mut self, v: f64) {
        self.depth = fmax64(fmin64(v, 1.0), 0.0) as f32;
    }
    pub fn set_lp(&mut self, mut fr: f32, fs: f64) {
        if fr <= 10.0 {
            fr = 10.0;
        }
        if fs * 0.47619049781574513 < fr as f64 {
            fr = (fs * 0.47619049781574513) as f32;
        }
        self.lp.set(fr, 1.0, fs as f32);
    }
    pub fn set_hp(&mut self, mut fr: f32, fs: f64) {
        if fr <= 10.0 {
            fr = 10.0;
        }
        if fs * 0.47619049781574513 < fr as f64 {
            fr = (fs * 0.47619049781574513) as f32;
        }
        self.hp.set(fr, 1.0, fs as f32);
    }
    pub fn reset(&mut self) {
        self.wpos = self.phase0;
        self.spd = self.tgt48;
        self.lvl = 0.0;
        self.ph = 0.0;
        self.b1.clear();
        self.b2.clear();
        self.lp.reset();
        self.hp.reset();
    }
    pub fn tick(&mut self, x: f32) -> f32 {
        let x = fl(x);
        let t = self.ph;
        let tri = if t >= 0.5 { 1.0 - (((t - 0.5) + t) - 0.5) } else { t + t };
        let nph = t + self.inc;
        let mut m = 3.0 - (tri + tri);
        m = m * tri;
        m = m * (self.depth as f64 * tri);
        m = fmax64(m + 1.0, 1.0);
        self.ph = nph;
        if nph >= 1.0 {
            self.ph = nph - i32_(nph) as f64;
        }
        let wpos = self.wpos;
        let mut v = if self.w_is_b1 { self.b2.read_voice(wpos) } else { self.b1.read_voice(wpos) };
        if self.lp_on {
            v = self.lp.tick(v);
        }
        if self.hp_on {
            v = self.hp.tick(v);
        }
        let mut sp = m * self.spd;
        let ret = v * self.lvl;
        let wv = (v * self.fb) + x;
        sp = fmin64(sp, 0.20000000000000001);
        sp = fmax64(sp, self.min_spd);
        self.wpos = sp + self.wpos;
        if self.wpos >= 1.0 {
            let c = self.r().cnt as usize;
            let (rf9, rd9, rf8, rd8, rf7, rd7) = {
                let r = self.r();
                (r.f[9 + c], r.d[9 + c], r.f[8 + c], r.d[8 + c], r.f[7 + c], r.d[7 + c])
            };
            let cnt = self.w().cnt as usize;
            let wpos = self.wpos;
            {
                let w = self.w();
                w.f[9] = rf9;
                w.d[9] = rd9 - 1.0;
                w.f[8] = rf8;
                w.d[8] = rd8 - 1.0;
                w.f[7] = rf7;
                w.d[7] = rd7 - 1.0;
                w.f[10 + cnt] = wv;
                w.d[10 + cnt] = wpos;
                w.ri = 0;
            }
            self.w_is_b1 = !self.w_is_b1;
            self.wpos = self.wpos - 1.0;
            self.w().cnt = 0;
        }
        let cnt = self.w().cnt as usize;
        {
            let wpos = self.wpos;
            let w = self.w();
            w.f[10 + cnt] = wv;
            w.d[10 + cnt] = wpos;
            w.cnt += 1;
        }
        self.lvl = fl(((self.tgt_lvl - self.lvl) as f64 * 0.01 + self.lvl as f64) as f32);
        self.spd = (self.tgt48 - self.spd) * 0.0050000000000000001 + self.spd;
        ret
    }
}

// ------------------------------------------------------------------------------------------------- chorus (§5.4)
pub struct Chorus {
    pub on: bool,
    pub rate: f32,
    pub depth: f32,
    pub wet: f32, // wet kept negated, as the DLL does (§5.4)
    pub fs: f64,
    pub has_lines: bool,
    pub lines: [Tape; 3],
}

impl Default for Chorus {
    fn default() -> Self {
        Self { on: false, rate: 0.0, depth: 0.0, wet: -0.0, fs: 0.0, has_lines: false, lines: Default::default() }
    }
}

impl Chorus {
    pub fn set_rate(&mut self, r: f64) {
        self.fs = r;
        let d = r * 0.019999999552965164;
        self.lines[0].init((d * 1.1000000000000001) as i64 as i32, 0.0);
        self.lines[1].init((d * 0.85399999999999998) as i64 as i32, 0.46700000000000003);
        self.lines[2].init(d as i64 as i32, 0.77800000000000002);
        self.has_lines = true;
        self.set_wet(self.wet);
        self.set_rate_param(self.rate);
        for t in &mut self.lines {
            t.set_depth(1.0);
        }
        self.reset();
    }
    pub fn reset(&mut self) {
        if self.has_lines {
            for t in &mut self.lines {
                t.reset();
            }
        }
    }
    pub fn set_rate_param(&mut self, v: f32) {
        self.rate = v;
        let r = v as f64 * 5.0 + 0.10000000000000001;
        if self.has_lines {
            let fs = self.fs;
            self.lines[0].set_lfo(r * 0.89600000000000002, fs);
            self.lines[1].set_lfo(r, fs);
            self.lines[2].set_lfo(r * 0.68899999999999995, fs);
        }
    }
    pub fn set_depth(&mut self, v: f32) {
        self.depth = v;
        let mut d = v as f64;
        d = d * d * d;
        if self.has_lines {
            for t in &mut self.lines {
                t.set_depth(d);
            }
        }
    }
    pub fn set_wet(&mut self, v: f32) {
        self.wet = -v;
        if self.has_lines {
            for t in &mut self.lines {
                t.tgt_lvl = v as f64 as f32;
            }
        }
    }
    pub fn run(&mut self, l: &mut [f32], r: &mut [f32], n: usize) {
        if !self.on {
            return;
        }
        for i in 0..n {
            let m = r[i] + l[i];
            let d1 = self.lines[0].tick(m);
            let d3 = self.lines[2].tick(m);
            let d2 = self.lines[1].tick(m);
            l[i] = (d2 + d1) + l[i];
            r[i] = (d2 + d3) + r[i];
        }
    }
}

// -------------------------------------------------------------------------------------------------- delay (§5.3)
pub struct Delay {
    pub on: bool,
    pub has_lines: bool,
    pub tl: f32,
    pub tr: f32,
    pub fbp: f32,
    pub modv: f32,
    pub wet: f32,
    pub lpf: f32,
    pub hpf: f32,
    pub tempo: f64,
    pub fs: f64,
    pub lines: [Tape; 2],
}

impl Default for Delay {
    fn default() -> Self {
        Self {
            on: false,
            has_lines: false,
            tl: 0.5,
            tr: 0.5,
            fbp: 0.0,
            modv: 0.0,
            wet: 0.0,
            lpf: 1000.0,
            hpf: 10.0,
            tempo: 120.0,
            fs: 0.0,
            lines: Default::default(),
        }
    }
}

impl Delay {
    pub fn set_rate(&mut self, r: f64) {
        self.fs = r;
        self.lines[0].init((r + r) as i64 as i32, 0.0);
        self.lines[1].init((r + r) as i64 as i32, 0.69999999999999996);
        self.has_lines = true;
        self.lines[0].set_lfo(1.0, r);
        self.lines[1].set_lfo(0.876, r);
        self.set_wet(self.wet);
        self.set_mod(self.modv);
        self.set_fb(self.fbp);
        self.set_time(0, self.tl);
        self.set_time(1, self.tr);
        for t in &mut self.lines {
            t.lp_on = true;
            t.lp.reset();
            t.hp_on = true;
            t.hp.reset();
        }
        let (lpf, hpf) = (self.lpf, self.hpf);
        for t in &mut self.lines {
            t.set_lp(lpf, r);
            t.set_hp(hpf, r);
        }
        self.reset();
    }
    pub fn reset(&mut self) {
        if self.has_lines {
            for t in &mut self.lines {
                t.reset();
            }
        }
    }
    pub fn set_time(&mut self, ch: usize, v: f32) {
        if ch == 0 { self.tl = v } else { self.tr = v }
        if self.has_lines {
            let mut x = 2.0 / ((0.26666666666666666 / (i32_(v as f64 * 7.0) as f64 + 1.0)) * self.tempo);
            x = fmin64(fmax64(x, 0.0), 1.0);
            self.lines[ch].set_time(x);
        }
    }
    pub fn set_fb(&mut self, v: f32) {
        self.fbp = v;
        if self.has_lines {
            for t in &mut self.lines {
                t.fb = (v as f64 * 0.83999999999999997) as f32;
            }
        }
    }
    pub fn set_mod(&mut self, v: f32) {
        self.modv = v;
        if self.has_lines {
            for t in &mut self.lines {
                t.set_depth((((v * v) as f64) * 0.01) as f32 as f64);
            }
        }
    }
    pub fn set_wet(&mut self, v: f32) {
        self.wet = v;
        if self.has_lines {
            for t in &mut self.lines {
                t.tgt_lvl = v * v;
            }
        }
    }
    pub fn set_hpf(&mut self, v: f32) {
        self.hpf = powf32(2.0, v * 10.0) * 10.0;
        if self.has_lines {
            let (hpf, fs) = (self.hpf, self.fs);
            for t in &mut self.lines {
                t.set_hp(hpf, fs);
            }
        }
    }
    pub fn set_lpf(&mut self, v: f32) {
        self.lpf = powf32(2.0, v * 6.5999999) * 200.0;
        if self.has_lines {
            let (lpf, fs) = (self.lpf, self.fs);
            for t in &mut self.lines {
                t.set_lp(lpf, fs);
            }
        }
    }
    pub fn run(&mut self, l: &mut [f32], r: &mut [f32], n: usize) {
        if !self.on {
            return;
        }
        for i in 0..n {
            l[i] = self.lines[0].tick(l[i]) + l[i];
            r[i] = self.lines[1].tick(r[i]) + r[i];
        }
    }
}

// --------------------------------------------------------------------------------------------------- gate (§4.2)
pub struct Gate {
    pub mix: f32,
    pub smooth: f32,
    pub steps: [f32; 16],
    pub g: f32,
    pub div: f64,
    pub ph: f64,
    pub step: i32,
}

impl Default for Gate {
    fn default() -> Self {
        let mut g = Self { mix: 0.0, smooth: 0.0, steps: [1.0; 16], g: 0.0, div: 0.5, ph: 0.0, step: 0 };
        g.set_smooth(0.0);
        g.reset();
        g
    }
}

impl Gate {
    pub fn set_smooth(&mut self, v: f32) {
        let v = clampf(v, 0.0, 1.0);
        self.smooth = (((1.0 - v) * (1.0 - v)) * 0.00999999978) + 9.99999975e-05;
    }
    pub fn reset(&mut self) {
        self.ph = 0.0;
        self.step = 0;
        self.g = 1.0 - self.steps[0] * self.mix;
    }
}
