//! Toxic Biohazard's output effects rack. Port of `src/core/ToxicFx.cpp`: distortion + DC blocker, two effect
//! slots (delay / chorus / reverb / flanger / phaser / lo-fi), the 8-band EQ and the rack's sleep logic.

use crate::il_fx_kit::{cosf_crt, cround, i32_, powf_crt, tiny0, EqBand, LpBiquad, Reverb, Tape};

const TH5: f32 = 9.99999975e-06;
const FADE: f32 = 0.004999999888241291;

const SYNC_FACTOR: [f64; 10] = [
    0.0,
    0.066666666666666666,
    0.033333333333333333,
    0.022222222222222223,
    0.016666666666666666,
    0.0083333333333333332,
    0.0055555555555555558,
    0.0041666666666666666,
    0.0020833333333333333,
    0.0010416666666666667,
];

// field indices of the even plug-in parameters 238…292, 304
const FL_DELAY: usize = 0;
const FL_FB: usize = 1;
const FL_MIX: usize = 2;
const FL_DEPTH: usize = 3;
const FL_RATE: usize = 4;
const FL_INV_MIX: usize = 5;
const FL_INV_FB: usize = 6;
const CH_DEPTH: usize = 7;
const CH_RATE: usize = 8;
const CH_MIX: usize = 9;
const RV_MIX: usize = 10;
const RV_DECAY: usize = 11;
const RV_DAMP: usize = 12;
const RV_HI_CUT: usize = 13;
const DL_TIME: usize = 14;
const DL_SYNC: usize = 27;
const DL_FB: usize = 15;
const DL_RATE: usize = 16;
const DL_DEPTH: usize = 17;
const DL_BLUR: usize = 18;
const DL_MIX: usize = 19;
const LF_BITS: usize = 20;
const LF_SMP: usize = 21;
const LF_FLT: usize = 22;
const PH_RATE: usize = 23;
const PH_DEPTH: usize = 24;
const PH_FB: usize = 25;
const PH_MIX: usize = 26;
const PH_FRQ: usize = 28;
const FIELD_COUNT: usize = 29;

fn field_index(idx: i32) -> Option<usize> {
    let even = idx - (idx & 1);
    Some(match even {
        238 => FL_DELAY,
        240 => FL_FB,
        242 => FL_DEPTH,
        244 => FL_RATE,
        246 => FL_MIX,
        248 => FL_INV_FB,
        250 => FL_INV_MIX,
        252 => CH_DEPTH,
        254 => CH_RATE,
        256 => CH_MIX,
        258 => RV_MIX,
        260 => RV_DECAY,
        262 => RV_DAMP,
        264 => RV_HI_CUT,
        266 => DL_TIME,
        268 => DL_FB,
        270 => DL_RATE,
        272 => DL_DEPTH,
        274 => DL_BLUR,
        276 => DL_MIX,
        278 => LF_BITS,
        280 => LF_SMP,
        282 => LF_FLT,
        284 => PH_FRQ,
        286 => PH_RATE,
        288 => PH_DEPTH,
        290 => PH_FB,
        292 => PH_MIX,
        304 => DL_SYNC,
        _ => return None,
    })
}

pub struct Slot {
    pub fields: [f32; FIELD_COUNT],
    pub lines: [Tape; 6],
    pub rev: Reverb,
    pub lp_l: LpBiquad,
    pub lp_r: LpBiquad,
    pub bypass: bool,
    pub valid: bool,
    pub rate: f64,
    pub typ: i32,
    pub pend: i32,
    pub g: f32,
    pub w: f32,
    pub cnt: i32,
    pub hold_l: f32,
    pub hold_r: f32,
    pub sl: [f32; 6],
    pub sr: [f32; 6],
    pub fbl: f32,
    pub fbr: f32,
    pub ph: f32,
    pub sfrq: f32,
    pub smix: f32,
}

impl Default for Slot {
    fn default() -> Self {
        let mut rev = Reverb::default();
        rev.construct();
        Self {
            fields: [0.0; FIELD_COUNT],
            lines: std::array::from_fn(|_| Tape::default()),
            rev,
            lp_l: LpBiquad::default(),
            lp_r: LpBiquad::default(),
            bypass: true,
            valid: false,
            rate: 0.0,
            typ: -1,
            pend: 0,
            g: 0.0,
            w: 0.0,
            cnt: 0,
            hold_l: 0.0,
            hold_r: 0.0,
            sl: [0.0; 6],
            sr: [0.0; 6],
            fbl: 0.0,
            fbr: 0.0,
            ph: 0.0,
            sfrq: 0.0,
            smix: 0.0,
        }
    }
}

impl Slot {
    pub fn set_param(&mut self, idx: i32, mut v: f32) {
        if v <= 0.0 {
            v = 0.0;
        }
        let Some(k) = field_index(idx) else { return };
        if (k == RV_MIX || k == RV_DECAY) && v >= 1.0 {
            v = 1.0;
        }
        self.fields[k] = v;
        self.recompute();
    }
    pub fn set_enable(&mut self, on: bool) {
        let byp = !on;
        if byp != self.bypass {
            if !byp {
                self.w = 1.0;
            }
            self.bypass = byp;
        }
    }
    pub fn set_rate(&mut self, fs: f64) {
        if fs != self.rate {
            self.rate = fs;
            for ln in &mut self.lines {
                ln.reserve(fs as i32 + fs as i32 + 2);
            }
            self.rev.set_rate(fs as f32);
            let old = self.typ;
            self.typ = -1;
            self.apply_type(old);
        }
    }
    pub fn apply_type(&mut self, t: i32) {
        if !(0..6).contains(&t) || t == self.typ {
            return;
        }
        self.typ = t;
        self.valid = false;
        let fs = self.rate;
        if t == 3 {
            let n = i32_(fs * 0.012);
            self.lines[0].init(n, 0.0);
            self.lines[1].init(n, 0.0);
        }
        if t == 1 {
            let b = i32_(fs * 0.02) as f64;
            self.lines[0].init(cround(b * 1.1) as i32, 0.0);
            self.lines[1].init(cround(b * 0.854) as i32, 0.467);
            self.lines[2].init(cround(b) as i32, 0.778);
        }
        if t == 0 {
            let n = ((fs + fs) as u32) as i32;
            let dn = n as f64;
            self.lines[0].init(n, 0.0);
            self.lines[1].init(cround(dn * 0.63) as i32, 0.27);
            self.lines[2].init(cround(dn * 0.41) as i32, 0.4);
            self.lines[3].init(n, 0.3);
            self.lines[4].init(cround(dn * 0.76) as i32, 0.62);
            self.lines[5].init(cround(dn * 0.54) as i32, 0.87);
        }
        self.valid = true;
        self.reset();
        self.recompute();
    }
    pub fn line_count(&self) -> i32 {
        match self.typ {
            0 => 6,
            1 => 3,
            3 => 2,
            _ => 0,
        }
    }
    pub fn reset(&mut self) {
        self.g = 0.0;
        self.w = if self.bypass { 0.0 } else { 1.0 };
        if !self.valid {
            return;
        }
        for k in 0..self.line_count() as usize {
            self.lines[k].reset();
        }
        self.sl = [0.0; 6];
        self.sr = [0.0; 6];
        self.fbl = 0.0;
        self.fbr = 0.0;
        self.rev.reset();
        self.lp_l.clear();
        self.lp_r.clear();
        self.cnt = 0;
        self.ph = 0.0;
        self.sfrq = -1.0;
        self.smix = -1.0;
    }
    pub fn recompute(&mut self) {
        if !self.valid {
            return;
        }
        let fs = self.rate;
        let fv = self.fields;
        if self.typ == 3 {
            let d = (fv[FL_DELAY] * fv[FL_DELAY]) as f64;
            self.lines[0].set_time(d);
            self.lines[1].set_time(d);
            let mut fb = (fv[FL_FB] as f64 * 0.98999999999999999) as f32;
            if fb >= 9.99999975e-05 {
                if fv[FL_INV_FB] != 0.0 {
                    fb = -fb;
                }
            } else {
                fb = 0.0;
            }
            self.lines[0].set_fb(fb as f64);
            self.lines[1].set_fb(fb as f64);
            let rr = ((fv[FL_RATE] * fv[FL_RATE]) * 10.0) as f64;
            self.lines[0].set_inc(rr, fs);
            self.lines[1].set_inc(rr * 1.1000000000000001, fs);
            let dp = (fv[FL_DEPTH] * fv[FL_DEPTH]) as f64;
            self.lines[0].set_depth(dp);
            self.lines[1].set_depth(dp);
            let mut m = fv[FL_MIX];
            if m as f64 >= 0.0001 {
                if fv[FL_INV_MIX] != 0.0 {
                    m = -m;
                }
            } else {
                m = 9.99999975e-05;
            }
            self.lines[0].set_gain(m as f64);
            self.lines[1].set_gain(m as f64);
        }
        if self.typ == 1 {
            let rr = ((fv[CH_RATE] as f64 * 5.0 + 0.1) as f32) as f64;
            self.lines[0].set_inc(rr * 0.89600000000000002, fs);
            self.lines[1].set_inc(rr, fs);
            self.lines[2].set_inc(rr * 0.68899999999999995, fs);
            let gn = -(fv[CH_MIX] * fv[CH_MIX]) as f64;
            let dp = ((fv[CH_DEPTH] * fv[CH_DEPTH]) * fv[CH_DEPTH]) as f64;
            for k in 0..3 {
                self.lines[k].set_gain(gn);
                self.lines[k].set_depth(dp);
            }
        }
        if self.typ == 0 {
            let d4 = ((fv[DL_DEPTH] * fv[DL_DEPTH]) * (fv[DL_DEPTH] * fv[DL_DEPTH])) as f64;
            let rr = ((fv[DL_RATE] * fv[DL_RATE]) * 20.0) as f64;
            let tm = ((fv[DL_TIME] * fv[DL_TIME]) + 0.01) as f64;
            for k in 0..6 {
                self.lines[k].set_inc(if k & 1 != 0 { rr * 1.1000000000000001 } else { rr }, fs);
                self.lines[k].set_time(tm);
                self.lines[k].set_fb((fv[DL_FB] as f64) * -0.98999999999999999);
                self.lines[k].set_depth(d4);
            }
            let mx = fv[DL_MIX];
            let bl = fv[DL_BLUR];
            self.lines[0].set_gain((mx * mx) as f64);
            self.lines[1].set_gain(((mx * mx) * bl) as f64);
            self.lines[2].set_gain(((bl * bl) * (mx * mx)) as f64);
            self.lines[3].set_gain((mx * mx) as f64);
            self.lines[4].set_gain(((mx * mx) * bl) as f64);
            self.lines[5].set_gain(((bl * bl) * (mx * mx)) as f64);
        }
        if self.typ == 2 {
            self.rev.setp(9, (1.0 - fv[RV_DAMP]).abs());
            self.rev.setp(8, (((fv[RV_DECAY] * fv[RV_DECAY]) * fv[RV_DECAY]) as f64 * 0.59999999999999998) as f32);
            self.rev.setp(12, ((fv[RV_MIX] * 0.999000013) as f64 + 0.001) as f32);
            self.rev.setp(2, (fv[RV_HI_CUT] * fv[RV_HI_CUT]) * fv[RV_HI_CUT]);
            self.rev.setp(5, 1.0);
        }
        if self.typ == 5 {
            let mut f = (2.0f64.powf(fv[LF_FLT] as f64 * 9.3000000000000007) * 30.0) as f32;
            let lim = fs * 0.47619047619047616;
            if f as f64 > lim {
                f = lim as f32;
            }
            self.lp_l.design(f, 1.0, fs as f32);
            self.lp_r.design(f, 1.0, fs as f32);
        }
    }
    pub fn process(&mut self, l: &mut [f32], r: &mut [f32], n: usize, tempo: f64) {
        if self.pend >= 0 && !self.lines[0].worms[0].v.is_empty() {
            let p = self.pend;
            self.apply_type(p);
            self.pend = -1;
        }
        if !self.valid {
            return;
        }
        if self.bypass {
            if self.w == 0.0 {
                return;
            }
            if self.w < TH5 {
                self.reset();
                return;
            }
        }
        let fv = self.fields;
        if self.typ == 0 {
            let sy = i32_(fv[DL_SYNC] as f64);
            if sy != 0 {
                let x = if (1..=9).contains(&sy) { tempo * SYNC_FACTOR[sy as usize] } else { 1.0 };
                let tm = (0.5 / x) as f32 as f64;
                for k in 0..6 {
                    self.lines[k].set_time(tm);
                }
            }
            for i in 0..n {
                let mut x = l[i];
                let g = self.g;
                x = x + self.lines[0].tick(x * g) * self.w;
                x = x + self.lines[1].tick(x * g) * self.w;
                l[i] = self.lines[2].tick(x * g) * self.w + x;
                x = r[i];
                x = x + self.lines[3].tick(x * g) * self.w;
                x = x + self.lines[4].tick(x * g) * self.w;
                r[i] = self.lines[5].tick(x * g) * self.w + x;
                self.g = (1.0 - self.g) * FADE + self.g;
                if self.bypass {
                    self.w = self.w - self.w * FADE;
                }
            }
        } else if self.typ == 3 {
            for i in 0..n {
                let g = self.g;
                l[i] = self.lines[0].tick(l[i] * g) * self.w + l[i];
                r[i] = self.lines[1].tick(r[i] * g) * self.w + r[i];
                self.g = (1.0 - self.g) * FADE + self.g;
                if self.bypass {
                    self.w = self.w - self.w * FADE;
                }
            }
        } else if self.typ == 1 {
            for i in 0..n {
                let g0 = self.g;
                let x = (r[i] + l[i]) * g0;
                self.g = (1.0 - g0) * FADE + g0;
                let y1 = self.lines[0].tick(x);
                let y3 = self.lines[2].tick(x);
                let y2 = self.lines[1].tick(x);
                l[i] = (y2 + y1) * self.w + l[i];
                r[i] = (y2 + y3) * self.w + r[i];
                if self.bypass {
                    self.w = self.w - self.w * FADE;
                }
            }
        } else if self.typ == 5 {
            if !self.bypass {
                self.w = 4.99999987e-06;
            }
            self.g = 1.0;
            let b = fv[LF_BITS];
            let q = i32_((((b * 1024.0) * b) * (b * b) + 4.0) as f64) as f32;
            let inv = 1.0 / q;
            let lim = i32_((fv[LF_SMP] * 40.0) as f64);
            for i in 0..n {
                let rv = (i32_((q * r[i]) as f64) as f32) * inv;
                if self.cnt == 0 {
                    self.hold_r = rv;
                    self.hold_l = (i32_((q * l[i]) as f64) as f32) * inv;
                }
                let c = self.cnt + 1;
                self.cnt = if c > lim { 0 } else { c };
                l[i] = self.lp_l.tick(self.hold_l) + l[i];
                r[i] = self.lp_r.tick(self.hold_r) + r[i];
            }
        } else if self.typ == 4 {
            let inv = 1.0 / self.rate;
            let lo = (inv * 50.0) as f32;
            let hi = (inv * 20000.0) as f32;
            let kk = (fv[PH_DEPTH] * fv[PH_DEPTH]) * (fv[PH_DEPTH] * 0.5);
            let fbv = (powf_crt(fv[PH_FB], 0.3333333432674408) as f64 * 0.97999999999999998) as f32;
            let mut frq = fv[PH_FRQ] * fv[PH_FRQ];
            if !(frq > TH5) {
                frq = TH5;
            }
            let inc = ((((fv[PH_RATE] * fv[PH_RATE]) * 44100.0) as f64) * inv) as f32 as f64 * 0.00050000000000000001;
            let mut mixv = fv[PH_MIX];
            if !(mixv > TH5) {
                mixv = TH5;
            }
            if 0.0 > self.smix {
                self.smix = mixv;
            }
            if 0.0 > self.sfrq {
                self.sfrq = frq;
            }
            let rng = hi - lo;
            for i in 0..n {
                let g0 = self.g;
                let mut xl = g0 * l[i] - 9.99999997e-07;
                let mut xr = g0 * r[i] - 9.99999997e-07;
                self.g = (1.0 - g0) * FADE + g0;
                let c = cosf_crt(self.ph);
                let mm = (c + 1.0) * kk;
                let mut nph = (self.ph as f64 + inc) as f32;
                if nph as f64 > 6.2831853000000004 {
                    nph = nph - 6.2831854820251465;
                }
                self.ph = nph;
                let mut wv = (self.sfrq + mm) * rng + lo;
                if !(wv < 0.499000013) {
                    wv = 0.499000013;
                }
                self.sfrq = ((frq - self.sfrq) as f64 * 0.001 + self.sfrq as f64) as f32;
                let a = (1.0 - wv) / (wv + 1.0);
                xl = xl + fbv * self.fbl;
                xr = xr + fbv * self.fbr;
                for k in 0..6 {
                    let tl = self.sl[k] - a * xl;
                    self.sl[k] = tl * a + xl;
                    xl = tl;
                    let tr = self.sr[k] - a * xr;
                    self.sr[k] = tr * a + xr;
                    xr = tr;
                }
                self.fbl = xl;
                self.fbr = xr;
                let sm = self.smix;
                self.smix = ((mixv - sm) as f64 * 0.001 + sm as f64) as f32;
                l[i] = (xl * sm) * self.w + l[i];
                r[i] = (xr * sm) * self.w + r[i];
                if self.bypass {
                    self.w = self.w - self.w * FADE;
                }
            }
        } else if self.typ == 2 {
            if !self.bypass {
                self.w = 4.99999987e-06;
            }
            self.g = 1.0;
            self.rev.process(l, r, n);
        }
    }
}

pub struct ToxicFxRack {
    slots: [Slot; 2],
    eq_l: [EqBand; 8],
    eq_r: [EqBand; 8],
    eq_fs: f64,
    tempo: f64,
    eq_off: bool,
    sleeping: bool,
    d: f32,
    dt: f32,
    ml: f32,
    mr: f32,
    counter: i32,
    limit: i32,
}

impl Default for ToxicFxRack {
    fn default() -> Self {
        Self::new()
    }
}

impl ToxicFxRack {
    pub fn new() -> Self {
        let mut s = Self {
            slots: [Slot::default(), Slot::default()],
            eq_l: std::array::from_fn(|_| EqBand::default()),
            eq_r: std::array::from_fn(|_| EqBand::default()),
            eq_fs: 0.0,
            tempo: 120.0,
            eq_off: true,
            sleeping: false,
            d: 0.0,
            dt: 0.0,
            ml: 0.0,
            mr: 0.0,
            counter: 0,
            limit: 0,
        };
        for b in 0..8 {
            let fq = (250.0 * 2.0f64.powf(b as f64 - 2.0)) as f32;
            let t = if b == 0 { 0 } else if b == 7 { 2 } else { 1 };
            s.eq_l[b].init(fq, t);
            s.eq_r[b].init(fq, t);
        }
        s
    }
    fn eq_clear(&mut self) {
        for b in 0..8 {
            self.eq_l[b].clear();
            self.eq_r[b].clear();
        }
    }
    fn rate_only(&mut self, fs: f64) {
        self.limit = i32_(fs * 2.1000000000000001);
        for s in &mut self.slots {
            s.set_rate(fs);
        }
        self.eq_fs = fs;
        for b in 0..8 {
            self.eq_l[b].design(self.eq_fs as f32);
            self.eq_r[b].design(self.eq_fs as f32);
        }
        self.eq_clear();
    }
    pub fn reset(&mut self) {
        for s in &mut self.slots {
            s.reset();
        }
        self.eq_clear();
        self.ml = 0.0;
        self.mr = 0.0;
        self.d = self.dt;
        self.sleeping = true;
    }
    /// a fresh rack, as after construction
    pub fn fresh() -> Self {
        Self::new()
    }
    pub fn set_sample_rate(&mut self, fs: f64) {
        self.rate_only(fs);
        self.reset();
    }
    pub fn set_tempo(&mut self, bpm: f64) {
        self.tempo = bpm;
    }
    pub fn set_param(&mut self, idx: i32, v: f32) {
        if idx == 1 {
            self.dt = (v * v) * 20.0;
        } else if idx == 227 {
            self.eq_off = v == 0.0;
            self.eq_clear();
        } else if (228..=235).contains(&idx) {
            let b = (idx - 228) as usize;
            let x = v as f64;
            let y = ((x - 0.5) + x) - 0.5;
            let mut gq = y * y;
            if y < 0.0 {
                gq = -gq;
            }
            let gn = (gq * 18.0) as f32;
            self.eq_l[b].set_gain(gn);
            let fs = self.eq_fs as f32;
            self.eq_l[b].design(fs);
            self.eq_r[b].set_gain(gn);
            self.eq_r[b].design(fs);
        } else if idx == 236 || idx == 237 {
            self.slots[(idx - 236) as usize].set_enable(v != 0.0);
        } else if ((238..=293).contains(&idx)) || idx == 304 || idx == 305 {
            let slot = (idx & 1) as usize;
            self.slots[slot].set_param(idx, v);
        } else if idx == 314 || idx == 315 {
            self.slots[(idx - 314) as usize].pend = i32_(v as f64);
        }
    }
    pub fn process(&mut self, l: &mut [f32], r: &mut [f32], n: usize) {
        let mut loud = false;
        for i in 0..n {
            // FUN_180038550: distortion + DC blocker
            let xl = l[i];
            let xr = r[i];
            if xl > TH5 || xr > TH5 || xl < -TH5 || xr < -TH5 {
                loud = true;
            }
            self.d = ((self.dt - self.d) as f64 * 0.01 + self.d as f64) as f32;
            let mut yl = xl;
            let mut yr = xr;
            if self.d as f64 >= 0.001 || self.dt as f64 >= 0.001 {
                let mut gq = 1.0 - self.d * 0.0625;
                gq = gq * gq;
                gq = gq * gq;
                gq = gq * gq;
                let gain = (gq as f64 * 0.69999999999999996 + 0.29999999999999999) as f32;
                yl = if xl >= 0.0 {
                    1.0 - powf_crt(10.0, -(self.d * xl)) * (1.0 - xl)
                } else {
                    powf_crt(10.0, self.d * xl) * (xl + 1.0) - 1.0
                };
                yl = yl * gain;
                yr = if xr >= 0.0 {
                    1.0 - powf_crt(10.0, -(self.d * xr)) * (1.0 - xr)
                } else {
                    powf_crt(10.0, self.d * xr) * (xr + 1.0) - 1.0
                };
                yr = yr * gain;
            } else {
                self.d = 0.0;
                self.dt = 0.0;
            }
            self.ml = tiny0((yl - self.ml) * 0.003 + self.ml);
            self.mr = tiny0((yr - self.mr) * 0.003 + self.mr);
            l[i] = yl - self.ml;
            r[i] = yr - self.mr;
        }
        let mut skip = false;
        if loud {
            self.counter = 0;
            self.sleeping = false;
        } else if self.sleeping {
            skip = true;
        }
        if !skip {
            let tempo = self.tempo;
            for s in &mut self.slots {
                s.process(l, r, n, tempo);
            }
            if !self.eq_off {
                for b in 0..8 {
                    for i in 0..n {
                        l[i] = self.eq_l[b].tick(l[i]);
                        r[i] = self.eq_r[b].tick(r[i]);
                    }
                }
            }
        }
        for i in 0..n {
            if l[i] > TH5 || r[i] > TH5 || l[i] < -TH5 || r[i] < -TH5 {
                self.counter = 0;
                break;
            }
            if self.counter == 0 {
                self.counter = 1;
            }
        }
        if self.counter != 0 {
            self.counter += n as i32;
        }
        if !loud && self.counter > self.limit && !self.sleeping {
            self.reset();
        }
    }
    pub fn active(&self) -> bool {
        !(self.sleeping && self.ml == 0.0 && self.mr == 0.0)
    }
}

/// the plug-in's own CRT powf (shared with the voice engine)
#[allow(dead_code)]
pub fn toxic_powf(x: f32, y: f32) -> f32 {
    powf_crt(x, y)
}
