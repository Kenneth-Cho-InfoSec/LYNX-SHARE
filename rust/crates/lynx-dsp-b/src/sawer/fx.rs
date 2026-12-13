//! Sawer's effects: the tape lines (chorus/delay), the phaser, the plate reverb and the DC guard.
//! Port of the anonymous-namespace structs of `src/core/Sawer.cpp` (§3.9), shared with PoiZone where noted.

use super::{clampf, cosf_crt, fl, i32_, lcg, minss, powf32, sincosf32, u01, TINY_F};

// --------------------------------------------------------------------------------------------- biquad (§3.9)
#[derive(Clone, Copy)]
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
        let mut b = Self { hp: high_pass, f: 0.0, q: 0.0, fs: 0.0, b: 0.0, a1: 0.0, a2: 0.0, x2: 0.0, x1: 0.0, y2: 0.0, y1: 0.0 };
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
        let (sn, cs) = sincosf32(w);
        let r = 1.0f32 / (sn + self.q);
        let bb = if self.hp { (cs + 1.0f32) / ((sn / self.q) + 2.0f32) } else { (1.0f32 - cs) / ((sn / self.q) + 2.0f32) };
        let aa1 = (cs * r) * (self.q * -2.0f32);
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
    pub fn tick(&mut self, x_in: f32) -> f32 {
        let x = fl(x_in);
        let yv = if self.hp {
            ((((x - (self.x1 + self.x1)) + self.x2) * self.b) - (self.y1 * self.a1)) - (self.a2 * self.y2)
        } else {
            (((((self.x1 + self.x1) + x) + self.x2) * self.b) - (self.y1 * self.a1)) - (self.a2 * self.y2)
        };
        let yv = fl(yv);
        self.x2 = self.x1;
        self.y2 = self.y1;
        self.x1 = x;
        self.y1 = yv;
        yv
    }
}

// --------------------------------------------------------------------------------------------------- tape line
#[derive(Clone, Default)]
pub struct TapeBuf {
    pub f: Vec<f32>,
    pub d: Vec<f64>,
    pub cnt: i32,
    pub ri: i32,
}

impl TapeBuf {
    pub fn alloc(&mut self, n: i32) {
        self.f = vec![0.0f32; (n as usize) + 256];
        self.d = vec![0.0f64; (n as usize) + 256];
    }
    pub fn clear(&mut self) {
        self.f.iter_mut().for_each(|x| *x = 0.0);
        self.d.iter_mut().for_each(|x| *x = 0.0);
        self.cnt = 0;
        self.ri = 0;
    }
}

pub struct Tape {
    pub size: i32,
    pub lp: Biq,
    pub hp: Biq,
    pub b1: TapeBuf,
    pub b2: TapeBuf,
    pub swapped: bool, // W is b1 (R is b2) until the first wrap swap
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
            swapped: false,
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
    fn w_r(&mut self) -> (&mut TapeBuf, &mut TapeBuf) {
        if self.swapped {
            (&mut self.b2, &mut self.b1)
        } else {
            (&mut self.b1, &mut self.b2)
        }
    }
    fn w(&mut self) -> &mut TapeBuf {
        if self.swapped {
            &mut self.b2
        } else {
            &mut self.b1
        }
    }
    fn r(&mut self) -> &mut TapeBuf {
        if self.swapped {
            &mut self.b1
        } else {
            &mut self.b2
        }
    }

    pub fn init(&mut self, sz: i32, p0: f64) {
        self.size = sz.max(4);
        self.b1.alloc(self.size);
        self.b2.alloc(self.size);
        self.swapped = false;
        self.lp = Biq::new(false);
        self.hp = Biq::new(true);
        self.phase0 = p0;
        self.min_spd = 1.0 / self.size as f64;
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
    pub fn set_time(&mut self, x_in: f64) {
        let x = fmin64(fmax64(x_in, 0.0), 0.98999999999999999);
        let mut dd = 1.0 / self.size as f64;
        dd = dd + dd;
        self.tgt48 = 1.0 / ((x * (1.0 - dd) + dd) * self.size as f64);
    }
    pub fn set_lfo(&mut self, r: f64, fs: f64) {
        self.inc = fmax64(r, 0.0) / fs;
    }
    pub fn set_depth(&mut self, v: f64) {
        self.depth = (fmax64(fmin64(v, 1.0), 0.0)) as f32;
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
        self.w().clear();
        self.r().clear();
        self.lp.reset();
        self.hp.reset();
    }
    pub fn tick(&mut self, x_in: f32) -> f32 {
        let x = fl(x_in);
        let t = self.ph;
        let tri = if t >= 0.5 { 1.0 - (((t - 0.5) + t) - 0.5) } else { t + t };
        let nph = t + self.inc;
        let mut m = 3.0 - (tri + tri);
        m = m * tri;
        m = m * ((self.depth as f64) * tri);
        m = fmax64(m + 1.0, 1.0);
        self.ph = nph;
        if nph >= 1.0 {
            self.ph = nph - i32_(nph) as f64;
        }
        let mut v = 0.0f32;
        {
            let wpos = self.wpos;
            let r = self.r();
            while r.cnt != 0 {
                if r.ri >= r.cnt + 1 {
                    break;
                }
                let i = r.ri as usize;
                let pos = r.d[i + 10];
                if wpos > pos {
                    r.ri += 1;
                    continue;
                }
                let p0 = r.d[i + 9] as f32;
                let p1 = pos as f32;
                let mut fr = 0.0f64;
                if p0 < p1 {
                    fr = (wpos - p0 as f64) / ((p1 - p0) as f64);
                }
                let df = r.f[i + 10] - r.f[i + 9];
                v = (df as f64 * fr + r.f[i + 9] as f64) as f32;
                if !(v >= TINY_F || v <= -TINY_F) {
                    v = 0.0;
                }
                break;
            }
        }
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
            let wpos = self.wpos;
            let (w, r) = self.w_r();
            let c = r.cnt as usize;
            w.f[9] = r.f[9 + c];
            w.d[9] = r.d[9 + c] - 1.0;
            w.f[8] = r.f[8 + c];
            w.d[8] = r.d[8 + c] - 1.0;
            w.f[7] = r.f[7 + c];
            w.d[7] = r.d[7 + c] - 1.0;
            w.f[10 + w.cnt as usize] = wv;
            w.d[10 + w.cnt as usize] = wpos;
            w.ri = 0;
            self.swapped = !self.swapped;
            self.wpos = self.wpos - 1.0;
            self.w().cnt = 0;
        }
        {
            let wpos = self.wpos;
            let w = self.w();
            w.f[10 + w.cnt as usize] = wv;
            w.d[10 + w.cnt as usize] = wpos;
            w.cnt += 1;
        }
        self.lvl = fl(((self.tgt_lvl - self.lvl) as f64 * 0.01 + self.lvl as f64) as f32);
        self.spd = (self.tgt48 - self.spd) * 0.0050000000000000001 + self.spd;
        ret
    }
}

#[inline]
pub fn fmin64(a: f64, b: f64) -> f64 {
    if a < b {
        a
    } else {
        b
    }
}
#[inline]
pub fn fmax64(a: f64, b: f64) -> f64 {
    if b < a {
        a
    } else {
        b
    }
}
// ----------------------------------------------------------------------------------------------------- chorus
pub struct Chorus {
    pub on: bool,
    pub rate: f32,
    pub depth: f32,
    pub wet: f32,
    pub fs: f64,
    pub has_lines: bool,
    pub lines: [Tape; 3],
}

impl Default for Chorus {
    fn default() -> Self {
        Self {
            on: false,
            rate: 0.0,
            depth: 0.0,
            wet: -0.0,
            fs: 0.0,
            has_lines: false,
            lines: std::array::from_fn(|_| Tape::default()),
        }
    }
}

impl Chorus {
    pub fn set_rate(&mut self, r: f64) {
        self.fs = r;
        let d = r * 0.019999999552965164;
        self.lines[0].init(((d * 1.1000000000000001) as i64) as i32, 0.0);
        self.lines[1].init(((d * 0.85399999999999998) as i64) as i32, 0.46700000000000003);
        self.lines[2].init((d as i64) as i32, 0.77800000000000002);
        self.has_lines = true;
        let w = self.wet;
        self.set_wet(-w);
        let rate = self.rate;
        self.set_rate_param(rate);
        for t in self.lines.iter_mut() {
            t.set_depth(1.0);
        }
        self.reset();
    }
    pub fn reset(&mut self) {
        if self.has_lines {
            for t in self.lines.iter_mut() {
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
        let d = ((v * v) * v) as f64;
        if self.has_lines {
            for t in self.lines.iter_mut() {
                t.set_depth(d);
            }
        }
    }
    pub fn set_wet(&mut self, v: f32) {
        self.wet = -v;
        if self.has_lines {
            for t in self.lines.iter_mut() {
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

// ------------------------------------------------------------------------------------------------------ delay
pub struct Delay {
    pub on: bool,
    pub has_lines: bool,
    pub t_l: f32,
    pub t_r: f32,
    pub fbp: f32,
    pub modu: f32,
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
            t_l: 0.5,
            t_r: 0.5,
            fbp: 0.0,
            modu: 0.0,
            wet: 0.0,
            lpf: 1000.0,
            hpf: 10.0,
            tempo: 120.0,
            fs: 0.0,
            lines: std::array::from_fn(|_| Tape::default()),
        }
    }
}

impl Delay {
    pub fn set_rate(&mut self, r: f64) {
        self.fs = r;
        self.lines[0].init(((r + r) as i64) as i32, 0.0);
        self.lines[1].init(((r + r) as i64) as i32, 0.69999999999999996);
        self.has_lines = true;
        self.lines[0].set_lfo(1.0, r);
        self.lines[1].set_lfo(0.876, r);
        let wet = self.wet;
        self.set_wet(wet);
        let modu = self.modu;
        self.set_mod(modu);
        let fbp = self.fbp;
        self.set_fb(fbp);
        let (tl, tr) = (self.t_l, self.t_r);
        self.set_time(0, tl);
        self.set_time(1, tr);
        for t in self.lines.iter_mut() {
            t.lp_on = true;
            t.lp.reset();
            t.hp_on = true;
            t.hp.reset();
        }
        let (lpf, hpf) = (self.lpf, self.hpf);
        for t in self.lines.iter_mut() {
            t.set_lp(lpf, r);
            t.set_hp(hpf, r);
        }
        self.reset();
    }
    pub fn reset(&mut self) {
        if self.has_lines {
            for t in self.lines.iter_mut() {
                t.reset();
            }
        }
    }
    pub fn set_time(&mut self, ch: usize, v: f32) {
        if ch == 0 {
            self.t_l = v;
        } else {
            self.t_r = v;
        }
        if self.has_lines {
            let mut x = 2.0 / ((0.26666666666666666 / ((i32_(v as f64 * 7.0)) as f64 + 1.0)) * self.tempo);
            x = fmin64(fmax64(x, 0.0), 1.0);
            self.lines[ch].set_time(x);
        }
    }
    pub fn set_fb(&mut self, v: f32) {
        self.fbp = v;
        if self.has_lines {
            for t in self.lines.iter_mut() {
                t.fb = (v as f64 * 0.83999999999999997) as f32;
            }
        }
    }
    pub fn set_mod(&mut self, v: f32) {
        self.modu = v;
        if self.has_lines {
            let d = (((v * v) * 0.01) as f64) as f32 as f64;
            for t in self.lines.iter_mut() {
                t.set_depth(d);
            }
        }
    }
    pub fn set_wet(&mut self, v: f32) {
        self.wet = v;
        if self.has_lines {
            for t in self.lines.iter_mut() {
                t.tgt_lvl = v * v;
            }
        }
    }
    pub fn set_hpf(&mut self, v: f32) {
        self.hpf = powf32(2.0, v * 10.0) * 10.0;
        if self.has_lines {
            let (h, fs) = (self.hpf, self.fs);
            for t in self.lines.iter_mut() {
                t.set_hp(h, fs);
            }
        }
    }
    pub fn set_lpf(&mut self, v: f32) {
        self.lpf = powf32(2.0, v * 6.5999999) * 200.0;
        if self.has_lines {
            let (h, fs) = (self.lpf, self.fs);
            for t in self.lines.iter_mut() {
                t.set_lp(h, fs);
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

// ----------------------------------------------------------------------------------------------------- phaser
pub struct Phaser {
    pub rate: f32,
    pub depth: f32,
    pub fb: f32,
    pub mix: f32,
    pub centre: f32,
    pub on: bool,
    pub z_l: [f32; 6],
    pub z_r: [f32; 6],
    pub fb_l: f32,
    pub fb_r: f32,
    pub phase: f32,
    pub centre_s: f32,
    pub mix_s: f32,
    pub ramp: f32,
    pub fs: f64,
}

impl Default for Phaser {
    fn default() -> Self {
        Self {
            rate: 0.0,
            depth: 0.0,
            fb: 0.0,
            mix: 0.0,
            centre: 0.0,
            on: false,
            z_l: [0.0; 6],
            z_r: [0.0; 6],
            fb_l: 0.0,
            fb_r: 0.0,
            phase: 0.0,
            centre_s: -1.0,
            mix_s: -1.0,
            ramp: 0.0,
            fs: 44100.0,
        }
    }
}

impl Phaser {
    pub fn reset(&mut self) {
        self.ramp = 0.0;
        self.z_l = [0.0; 6];
        self.z_r = [0.0; 6];
        self.fb_l = 0.0;
        self.fb_r = 0.0;
        self.phase = 0.0;
        self.centre_s = -1.0;
        self.mix_s = -1.0;
    }
    pub fn run(&mut self, l: &mut [f32], r: &mut [f32], n: usize) {
        if !self.on {
            return;
        }
        let inv = 1.0f64 / self.fs;
        let hi = (inv * 20000.0) as f32;
        let lo = (inv * 50.0) as f32;
        let amt = (self.depth * self.depth) * (self.depth * 0.5f32);
        let g = (powf32(self.fb, 0.333333343) as f64 * 0.97999999999999998) as f32;
        let mix_t = if self.mix < 9.99999975e-06f32 { 9.99999975e-06f32 } else { self.mix };
        let cen_t = {
            let c = self.centre * self.centre;
            if c < 9.99999975e-06f32 { 9.99999975e-06f32 } else { c }
        };
        let inc = ((((self.rate * self.rate) * 44100.0f32) as f64 * inv) as f32 as f64) * 0.00050000000000000001;
        if self.mix_s < 0.0 {
            self.mix_s = mix_t;
        }
        if self.centre_s < 0.0 {
            self.centre_s = cen_t;
        }
        let span = hi - lo;
        for i in 0..n {
            let rr = self.ramp;
            let mut in_l = rr * l[i] - 9.99999997e-07f32;
            let mut in_r = rr * r[i] - 9.99999997e-07f32;
            self.ramp = ((1.0f32 - rr) as f64 * 0.01 + rr as f64) as f32;
            let sn = cosf_crt(self.phase);
            let m = (sn + 1.0f32) * amt;
            let ph = (self.phase as f64 + inc) as f32;
            self.phase = ph;
            if ph as f64 > 6.2831853000000004 {
                self.phase = ph - 6.28318548f32;
            }
            let c = self.centre_s;
            let x0 = (c + m) * span + lo;
            let x = if x0 < 0.499000013f32 { x0 } else { 0.499000013f32 };
            let a = (1.0f32 - x) / (x + 1.0f32);
            self.centre_s = ((cen_t - c) as f64 * 0.001 + c as f64) as f32;
            in_l = in_l + g * self.fb_l;
            in_r = in_r + g * self.fb_r;
            let chain = |z: &mut [f32; 6], mut inp: f32| -> f32 {
                for k in 0..6 {
                    let t = z[k] - a * inp;
                    z[k] = t * a + inp;
                    inp = t;
                }
                inp
            };
            let o_l = chain(&mut self.z_l, in_l);
            let o_r = chain(&mut self.z_r, in_r);
            self.fb_l = o_l;
            self.fb_r = o_r;
            let ms = self.mix_s;
            self.mix_s = (mix_t - ms) * 0.00100000005f32 + ms;
            l[i] = ms * o_l + l[i];
            r[i] = ms * o_r + r[i];
        }
    }
}
// ----------------------------------------------------------------------------------------------------- reverb
pub struct Reverb {
    pub fs: f64,
    pub mem: Vec<f32>,
    pub base: [usize; 14],
    pub l: [i32; 12],
    pub p: [i32; 12],
    pub pre_len: i32,
    pub pre_p: i32,
    pub er_size: i32,
    pub er_p: i32,
    pub stored_size: i32,
    pub taps: [i32; 14],
    pub er_l: [i32; 8],
    pub er_r: [i32; 8],
    pub er_gl: [f32; 8],
    pub er_gr: [f32; 8],
    pub in_level: i32,
    pub low_cut: i32,
    pub high_cut: i32,
    pub predelay_ms: i32,
    pub size: i32,
    pub diffusion: i32,
    pub bass_mul: i32,
    pub xover: i32,
    pub decay: i32,
    pub damping: i32,
    pub dry: i32,
    pub er: i32,
    pub wet: i32,
    pub width: i32,
    pub mute_in: bool,
    pub mute_dry: bool,
    pub mute_er: bool,
    pub mute_wet: bool,
    pub dirty: bool,
    pub g_in: f32,
    pub c_lc: f32,
    pub c_hc: f32,
    pub c_d1: f32,
    pub c_d2: f32,
    pub c_t1: f32,
    pub c_t2: f32,
    pub g: f32,
    pub c_shelf: f32,
    pub c_xover: f32,
    pub c_damp: f32,
    pub g_dry: f32,
    pub g_er: f32,
    pub g_wet: f32,
    pub wet_now: f32,
    pub s_hc: f32,
    pub s_lc_y: f32,
    pub s_lc_x: f32,
    pub s_ax: f32,
    pub s_ay: f32,
    pub s_bx: f32,
    pub s_by: f32,
    pub s_damp_a: f32,
    pub s_damp_b: f32,
}

fn bits_f(b: u32) -> f32 {
    f32::from_bits(b)
}

impl Reverb {
    pub fn new() -> Self {
        const DEF: [u32; 18] = [
            0x3f5b83f4, 0x3c99e459, 0x3e25ed09, 0, 0x3efd6a05, 0x3f800000, 0x3e924925, 0x3e76474b, 0x3d901495, 0x3e25ed09,
            0x3f5b83f4, 0x3f463b97, 0x3f128bdc, 0x3f000000, 0, 0, 0, 0,
        ];
        let mut rv = Self {
            fs: 44100.0,
            mem: Vec::new(),
            base: [0; 14],
            l: [0; 12],
            p: [0; 12],
            pre_len: 1,
            pre_p: 0,
            er_size: 1,
            er_p: 0,
            stored_size: 0,
            taps: [0; 14],
            er_l: [0; 8],
            er_r: [0; 8],
            er_gl: [0.0; 8],
            er_gr: [0.0; 8],
            in_level: 0,
            low_cut: 75,
            high_cut: 40,
            predelay_ms: 0,
            size: 50,
            diffusion: 100,
            bass_mul: 10,
            xover: 500,
            decay: 15,
            damping: 40,
            dry: 0,
            er: 0,
            wet: 0,
            width: 100,
            mute_in: false,
            mute_dry: false,
            mute_er: false,
            mute_wet: false,
            dirty: true,
            g_in: 1.0,
            c_lc: 0.0,
            c_hc: 1.0,
            c_d1: 0.0,
            c_d2: 0.0,
            c_t1: 0.0,
            c_t2: 0.0,
            g: 0.0,
            c_shelf: 0.0,
            c_xover: 0.0,
            c_damp: 1.0,
            g_dry: 0.0,
            g_er: 0.0,
            g_wet: 0.0,
            wet_now: -1000.0,
            s_hc: 0.0,
            s_lc_y: 0.0,
            s_lc_x: 0.0,
            s_ax: 0.0,
            s_ay: 0.0,
            s_bx: 0.0,
            s_by: 0.0,
            s_damp_a: 0.0,
            s_damp_b: 0.0,
        };
        for k in 0..18 {
            rv.set_param(k, bits_f(DEF[k as usize]));
        }
        rv.allocate(44100.0);
        rv
    }
    fn fl0(x: f32) -> i32 {
        (x as f64).floor() as i32
    }
    pub fn set_param(&mut self, id: i32, v: f32) {
        self.dirty = true;
        match id {
            0 => self.in_level = Self::fl0(v * 421.0 - 360.5),
            1 => self.low_cut = Self::fl0(v * 2981.0 + 19.5),
            2 => self.high_cut = Self::fl0(v * 216.0 + 5.5),
            3 => self.predelay_ms = Self::fl0(v * 250.0 + 0.5),
            4 => self.size = Self::fl0(v * 99.0 + 1.5),
            5 => self.diffusion = Self::fl0(v * 100.0 + 0.5),
            6 => self.bass_mul = Self::fl0(v * 28.0 + 2.5),
            7 => self.xover = Self::fl0(v * 1975.0 + 25.5),
            8 => self.decay = Self::fl0(v * 199.0 + 1.5),
            9 => self.damping = Self::fl0(v * 216.0 + 5.5),
            10 => self.dry = Self::fl0(v * 421.0 - 360.5),
            11 => self.er = Self::fl0(v * 421.0 - 360.5),
            12 => self.wet = Self::fl0(v * 421.0 - 360.5),
            13 => self.width = Self::fl0(v * 200.0 + 0.5),
            14 => self.mute_in = Self::fl0(v + 0.5) != 0,
            15 => self.mute_dry = Self::fl0(v + 0.5) != 0,
            16 => self.mute_er = Self::fl0(v + 0.5) != 0,
            17 => self.mute_wet = Self::fl0(v + 0.5) != 0,
            _ => {}
        }
    }
    pub fn allocate(&mut self, rate: f64) {
        self.fs = rate;
        let f = rate as i32;
        let mut total: usize = 0;
        for k in 0..12 {
            self.base[k] = total;
            self.l[k] = (f * LINE_N[k]) / 20000;
            total += self.l[k] as usize;
            self.p[k] = 0;
        }
        self.base[12] = total;
        self.pre_len = (f * 250) / 1000;
        total += self.pre_len as usize;
        self.base[13] = total;
        let mut u = (rate * 13950.0 / 44100.0) as u32;
        let mut bits = 0i32;
        if (u as i32) > 0 {
            while u != 0 {
                bits += 1;
                u >>= 1;
            }
        }
        self.er_size = 1 << (bits + 1);
        total += self.er_size as usize;
        self.mem = vec![0.0f32; total];
        self.pre_p = 0;
        self.er_p = 0;
    }
    pub fn reset(&mut self) {
        self.mem.iter_mut().for_each(|x| *x = bits_f(0x0da24260));
        self.s_hc = 0.0;
        self.s_lc_y = 0.0;
        self.s_lc_x = 0.0;
        self.s_ax = 0.0;
        self.s_ay = 0.0;
        self.s_bx = 0.0;
        self.s_by = 0.0;
        self.s_damp_a = 0.0;
        self.s_damp_b = 0.0;
        self.wet_now = -1000.0;
    }
    fn pow_f(a: f32, b: f32) -> f32 {
        powf32(a, b)
    }
    pub fn coefficients(&mut self) {
        let fs_f = self.fs as f32;
        let level = |v: i32| -> f32 {
            if v < -360 {
                0.0
            } else {
                powf32(10.0, v as f32 / 200.0)
            }
        };
        self.g_in = level(self.in_level);
        if self.mute_in {
            self.g_in = 0.0;
        }
        if self.low_cut as f32 > 19.0 {
            let mut x = fs_f * 0.5;
            x = if x < self.low_cut as f32 { x } else { self.low_cut as f32 };
            x = x * 3.1415927410125732;
            x = x / fs_f;
            let t = (x as f64).tan() as f32;
            self.c_lc = (t - 1.0) / (t + 1.0);
        } else {
            self.c_lc = 0.0;
        }
        let cut_law = |v: i32, fs_f: f32| -> f32 {
            if 221.0f32 > v as f32 {
                let x = ((v as f32 * 628.318542) / fs_f) as f64;
                let c = cosf_crt(x as f32) as f64;
                let a = 2.0 - c;
                let mut r = a * a;
                r = r - 1.0;
                let sq = r.sqrt();
                (1.0 - (a - sq)) as f32
            } else {
                1.0
            }
        };
        self.c_hc = cut_law(self.high_cut, fs_f);
        let fi = fs_f as i32;
        let mut len = (fi * self.predelay_ms) / 1000;
        if len < 1 {
            len = 1;
        }
        self.pre_len = len;
        self.pre_p %= len;
        let rr = ((self.size + 15) * fi) / 115;
        for k in 0..12 {
            let mut nn = (rr * LINE_N[k]) / 20000;
            if nn < 1 {
                nn = 1;
            }
            self.l[k] = nn;
            self.p[k] %= nn;
        }
        for k in 0..14 {
            self.taps[k] = (rr * TAP_N[k]) / 20000;
        }
        let e = (((self.size + 3) * fi) / 103) as f32;
        for k in 0..8 {
            let mut a = ER_LN[k] as f32;
            a = a * 1.5;
            a = a * e;
            a = a / 44100.0;
            let mut b = ER_RN[k] as f32;
            b = b * 1.5;
            b = b * e;
            b = b / 44100.0;
            self.er_l[k] = a as i32;
            self.er_r[k] = b as i32;
            let mut x = 0.0f32;
            if k == 0 {
                x = if self.er_l[0] < self.er_r[0] { self.er_l[0] as f32 } else { self.er_r[0] as f32 };
            }
            let gl = x * 0.5;
            self.er_gl[k] = gl / self.er_l[k] as f32;
            let gr = x * 0.36000001430511475;
            self.er_gr[k] = gr / self.er_r[k] as f32;
        }
        if self.size != self.stored_size {
            self.stored_size = self.size;
            for k in 0..12 {
                let start = self.base[k];
                let n = self.l[k] as usize;
                for i in 0..n {
                    self.mem[start + i] = 0.0;
                }
            }
            let start = self.base[13];
            let n = self.er_size as usize;
            for i in 0..n {
                self.mem[start + i] = 0.0;
            }
        }
        let diff = self.diffusion as f32 / 100.0;
        let logv = (0.0010000000474974513f32 as f64).ln() as f32;
        let half = |a: usize, b: usize, l: &[i32; 12], fs_f: f32| -> f32 {
            let mut x = (l[a] + l[b]) as f32;
            x = x * 0.5;
            x / fs_f
        };
        if diff == 0.0 {
            self.c_d1 = 0.0;
            self.c_d2 = 0.0;
            self.c_t1 = 0.0;
            self.c_t2 = 0.0;
        } else {
            let l = self.l;
            let x = half(0, 1, &l, fs_f) * logv;
            self.c_d1 = (x as f64 / (diff as f64 * 0.07000000029802322)).exp() as f32;
            let x = logv * half(2, 3, &l, fs_f);
            self.c_d2 = (x as f64 / (diff as f64 * 0.10999999940395355)).exp() as f32;
            let x = logv * half(4, 8, &l, fs_f);
            self.c_t1 = (x as f64 / (diff as f64 * 0.3499999940395355)).exp() as f32;
            let x = logv * half(6, 10, &l, fs_f);
            self.c_t2 = (x as f64 / (diff as f64 * 0.5099999904632568)).exp() as f32;
        }
        let sum = (self.l[9] + self.l[7] + self.l[5] + self.l[11]) as f32;
        let d10 = self.decay as f32 / 10.0;
        let mut t = sum / fs_f;
        t = t * logv;
        self.g = powf32(((t / d10) as f64).exp() as f32, 0.25);
        let mut b = self.bass_mul as f32 * d10;
        b = b / 10.0;
        let ratio = powf32(((t / b) as f64).exp() as f32, 0.25) / self.g;
        let m = if 1.0f32 < ratio { 1.0 } else { ratio };
        let sh = ratio - 1.0;
        self.c_shelf = sh * 0.5;
        let mut xo = self.xover as f32 * 3.1415927410125732;
        xo = xo / fs_f;
        let tx = (xo as f64).tan() as f32;
        self.c_xover = (tx - m) / (m + tx);
        self.c_damp = cut_law(self.damping, fs_f);
        self.g_dry = level(self.dry);
        if self.mute_dry {
            self.g_dry = 0.0;
        }
        self.g_er = level(self.er) * 0.5;
        if self.mute_er {
            self.g_er = 0.0;
        }
        self.g_wet = level(self.wet) * 0.300000012;
        if self.mute_wet {
            self.g_wet = 0.0;
        }
        self.dirty = false;
    }
    fn allpass(&mut self, k: usize, x: f32, c_read: f32, c_write: f32) -> f32 {
        let start = self.base[k];
        let p = self.p[k] as usize;
        let v = self.mem[start + p] - c_read * x;
        self.mem[start + p] = c_write * v + x;
        let mut np = self.p[k] - 1;
        if np < 0 {
            np = self.l[k] - 1;
        }
        self.p[k] = np;
        v
    }
    fn tap(&self, k: usize, at: i32) -> f32 {
        let n = self.l[k];
        let idx = if at < n { at } else { at - n };
        self.mem[self.base[k] + idx as usize]
    }
    pub fn process(&mut self, left: &mut [f32], right: &mut [f32], n: usize) {
        if self.dirty {
            self.coefficients();
        }
        let t1 = 1.0f32 - self.g;
        let mut w_a = t1 * 0.6000000238418579f32;
        w_a = w_a + self.g;
        let mut w_b = t1 * 0.25f32;
        w_b = w_b + self.g;
        let mut w_c = t1 * 0.699999988079071f32;
        w_c = w_c + self.g;
        let mut w_d = t1 * 0.20000000298023224f32;
        w_d = w_d + self.g;
        let mut w_e = t1 * 0.5f32;
        w_e = w_e + self.g;
        let wdt = self.width as f32 * 0.009999999776482582f32;
        let mut er_ls = 0.0f32;
        let mut er_rs = 0.0f32;
        let erb_start = self.base[13];
        let mask = (self.er_size - 1) as usize;
        for i in 0..n {
            let a = self.g_in * left[i];
            let b = self.g_in * right[i];
            let mut m = b + a;
            m = m * 0.5;
            m = m + 1.0000000031710769e-30f32;
            m = (m - self.s_hc) * self.c_hc + self.s_hc;
            self.s_hc = m;
            let lc = (m - self.s_lc_y) * self.c_lc + self.s_lc_x;
            self.s_lc_x = m;
            self.s_lc_y = lc;
            if self.c_lc != 0.0 {
                m = (m - lc) * 0.5;
                m = m + 1.0000000031710769e-30f32;
            }
            if self.g_er != 0.0 {
                let rd = |t: i32, mem: &[f32], erb_start: usize, er_p: i32, mask: usize| -> f32 {
                    mem[erb_start + (((t + er_p) as usize) & mask)]
                };
                let (er_p, er_l, er_r, er_gl, er_gr, mem) = (self.er_p, self.er_l, self.er_r, self.er_gl, self.er_gr, &self.mem);
                let mut x = rd(er_l[0], mem, erb_start, er_p, mask) * er_gl[0];
                x = x + rd(er_l[1], mem, erb_start, er_p, mask) * er_gl[1];
                x = x - rd(er_l[2], mem, erb_start, er_p, mask) * er_gl[2];
                er_ls = rd(er_l[3], mem, erb_start, er_p, mask) * er_gl[3] + x;
                er_ls = er_ls + rd(er_l[4], mem, erb_start, er_p, mask) * er_gl[4];
                er_ls = er_ls + rd(er_l[5], mem, erb_start, er_p, mask) * er_gl[5];
                er_ls = er_ls + rd(er_l[6], mem, erb_start, er_p, mask) * er_gl[6];
                er_rs = rd(er_r[0], mem, erb_start, er_p, mask) * er_gr[0];
                er_rs = er_rs - rd(er_r[1], mem, erb_start, er_p, mask) * er_gr[1];
                er_rs = er_rs + rd(er_r[2], mem, erb_start, er_p, mask) * er_gr[2];
                er_rs = er_rs + rd(er_r[3], mem, erb_start, er_p, mask) * er_gr[3];
                er_rs = er_rs - rd(er_r[4], mem, erb_start, er_p, mask) * er_gr[4];
                er_rs = er_rs + rd(er_r[5], mem, erb_start, er_p, mask) * er_gr[5];
                er_rs = er_rs + rd(er_r[6], mem, erb_start, er_p, mask) * er_gr[6];
                er_rs = er_rs - rd(er_r[7], mem, erb_start, er_p, mask) * er_gr[7];
            }
            let v1 = self.allpass(0, m, self.c_d1, self.c_d1);
            let v2 = self.allpass(1, v1, self.c_d2, self.c_d1);
            self.mem[erb_start + self.er_p as usize] = v1;
            self.er_p -= 1;
            if self.er_p < 0 {
                self.er_p = self.er_size - 1;
            }
            let v3 = self.allpass(2, v2, self.c_d1, self.c_d1);
            let v4 = self.allpass(3, v3, self.c_d2, self.c_d1);
            let pre_start = self.base[12];
            let mut x = self.mem[pre_start + self.pre_p as usize];
            self.mem[pre_start + self.pre_p as usize] = v4;
            self.pre_p -= 1;
            if self.pre_p < 0 {
                self.pre_p = self.pre_len - 1;
            }
            x = x + 9.999999682655225e-21f32;
            let mut s = self.mem[self.base[11] + self.p[11] as usize] * self.g;
            let mut sh = (s - self.s_ay) * self.c_xover + self.s_ax;
            self.s_ax = s;
            self.s_ay = sh;
            let mut u = (sh + s) * self.c_shelf + s;
            u = u + x;
            u = (u - self.s_damp_a) * self.c_damp + self.s_damp_a;
            self.s_damp_a = u;
            let a1 = self.allpass(4, u, self.c_t1, self.c_t1);
            let p5 = self.p[5] as usize;
            let mut y = self.mem[self.base[5] + p5];
            self.mem[self.base[5] + p5] = a1;
            self.p[5] -= 1;
            if self.p[5] < 0 {
                self.p[5] = self.l[5] - 1;
            }
            y = y * self.g;
            let a2 = self.allpass(6, y, self.c_t2, self.c_t2);
            self.mem[self.base[7] + self.p[7] as usize] = a2;
            self.p[7] -= 1;
            if self.p[7] < 0 {
                self.p[7] = self.l[7] - 1;
            }
            s = self.mem[self.base[7] + self.p[7] as usize] * self.g;
            sh = (s - self.s_by) * self.c_xover + self.s_bx;
            self.s_by = sh;
            self.s_bx = s;
            u = (sh + s) * self.c_shelf + s;
            u = u + x;
            u = (u - self.s_damp_b) * self.c_damp + self.s_damp_b;
            self.s_damp_b = u;
            let b1v = self.allpass(8, u, self.c_t1, self.c_t1);
            let p9 = self.p[9] as usize;
            y = self.mem[self.base[9] + p9];
            self.mem[self.base[9] + p9] = b1v;
            self.p[9] -= 1;
            if self.p[9] < 0 {
                self.p[9] = self.l[9] - 1;
            }
            y = y * self.g;
            let b2v = self.allpass(10, y, self.c_t2, self.c_t2);
            self.mem[self.base[11] + self.p[11] as usize] = b2v;
            self.p[11] -= 1;
            if self.p[11] < 0 {
                self.p[11] = self.l[11] - 1;
            }
            let mut o_l = self.tap(9, self.taps[0] + self.p[9]);
            o_l = o_l - w_b * self.tap(9, self.taps[1] + self.p[9]);
            o_l = o_l - w_c * self.tap(10, self.taps[2] + self.p[10]);
            o_l = o_l - w_d * self.tap(11, self.taps[3] + self.p[11]);
            o_l = o_l + w_a * self.tap(5, self.taps[4] + self.p[5]);
            o_l = o_l + self.tap(6, self.taps[5] + self.p[6]);
            o_l = o_l + w_e * self.tap(7, self.taps[6] + self.p[7]);
            let mut o_r = w_b * self.tap(5, self.taps[8] + self.p[5]);
            o_r = o_r + self.tap(5, self.taps[7] + self.p[5]);
            o_r = o_r - w_c * self.tap(6, self.taps[9] + self.p[6]);
            o_r = o_r - w_d * self.tap(7, self.taps[10] + self.p[7]);
            o_r = o_r - w_a * self.tap(9, self.taps[11] + self.p[9]);
            o_r = o_r + self.tap(10, self.taps[12] + self.p[10]);
            o_r = o_r + w_e * self.tap(11, self.taps[13] + self.p[11]);
            let w = (self.g_wet - self.wet_now) * 0.0010000000474974513f32 + self.wet_now;
            self.wet_now = w;
            let mut wl = w * o_l;
            wl = wl + self.g_er * er_ls;
            let mut wr = w * o_r;
            wr = wr + self.g_er * er_rs;
            let sum2 = wr + wl;
            let mut d = wl - wr;
            d = d * wdt;
            let r2 = sum2 - d;
            let mut l2 = d + sum2;
            l2 = l2 + a * self.g_dry;
            let mut rr = b * self.g_dry;
            rr = rr + r2;
            left[i] = l2;
            right[i] = rr;
        }
    }
}

pub const LINE_N: [i32; 12] = [142, 107, 379, 277, 672, 4453, 1800, 3720, 908, 4217, 2656, 3163];
pub const TAP_N: [i32; 14] = [266, 2974, 1913, 2496, 1690, 187, 1566, 353, 3627, 1728, 3173, 1811, 335, 621];
pub const ER_LN: [i32; 8] = [1102, 2904, 3784, 4873, 5878, 7470, 9062, 9263];
pub const ER_RN: [i32; 8] = [837, 1423, 2865, 3938, 5278, 5978, 7532, 9263];

// -------------------------------------------------------------------------------------------------- DC guard
#[derive(Clone, Copy, Default)]
pub struct DcFilter {
    pub f: f32,
    pub q: f32,
    pub fs: f32,
    pub b: f32,
    pub a1: f32,
    pub a2: f32,
    pub x1: f32,
    pub x2: f32,
    pub y1: f32,
    pub y2: f32,
}

impl DcFilter {
    pub fn set(&mut self, nf: f32, nq: f32, nfs: f32) {
        if nf == self.f && nq == self.q && nfs == self.fs {
            return;
        }
        self.f = nf;
        self.q = nq;
        self.fs = nfs;
        let w = ((nf as f64 * 6.2831853071795862) / nfs as f64) as f32;
        let (sn, cs) = sincosf32(w);
        let r = 1.0f32 / (sn + nq);
        self.b = fl((cs + 1.0f32) / ((sn / nq) + 2.0f32));
        self.a1 = fl((cs * r) * (nq * -2.0f32));
        self.a2 = fl((nq - sn) * r);
    }
    pub fn reset(&mut self) {
        self.x1 = 0.0;
        self.x2 = 0.0;
        self.y1 = 0.0;
        self.y2 = 0.0;
    }
    pub fn tick(&mut self, x_in: f32) -> f32 {
        let x = fl(x_in);
        let mut yv = ((((x - (self.x1 + self.x1)) + self.x2) * self.b) - (self.y1 * self.a1)) - (self.a2 * self.y2);
        yv = fl(yv);
        self.x2 = self.x1;
        self.y2 = self.y1;
        self.x1 = x;
        self.y1 = yv;
        yv
    }
}



