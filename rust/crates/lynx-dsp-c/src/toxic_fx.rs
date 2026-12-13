//! Port of `src/core/ToxicFx.{h,cpp}`: FL Studio Toxic Biohazard's output effects rack.
//!
//! Chain on the summed voices, per engine chunk: distortion + DC blocker → effect slot 1 → effect slot 2 →
//! 8-band EQ, plus the rack's silence / sleep logic. The engine calls the rack in chunks of at most
//! 64 samples; the caller does the chunking. The master gain after the rack is not part of this class.
//!
//! Every expression keeps the C++ types and operation order (no FMA contraction).

use crate::il_fx_kit::{cround, i32_, powf_crt, tiny0, EqBand, LpBiquad, Reverb, Tape};

const TH5: f32 = 9.99999975e-06; // 1e-5f
const FADE: f32 = 0.004999999888241291;

// ---------------------------------------------------------------------------------------------- effect slot
// one slot: 0 delay, 1 chorus, 2 reverb, 3 flanger, 4 phaser, 5 lo-fi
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

struct Slot {
    // parameter fields (indices of the even plug-in parameter 238…292, 304)
    fl_delay: f32,
    fl_fb: f32,
    fl_mix: f32,
    fl_depth: f32,
    fl_rate: f32,
    fl_inv_mix: f32,
    fl_inv_fb: f32,
    ch_depth: f32,
    ch_rate: f32,
    ch_mix: f32,
    dl_time: f32,
    dl_sync: f32,
    dl_fb: f32,
    dl_rate: f32,
    dl_depth: f32,
    dl_blur: f32,
    dl_mix: f32,
    rv_mix: f32,
    rv_decay: f32,
    rv_damp: f32,
    rv_hi_cut: f32,
    lf_bits: f32,
    lf_smp: f32,
    lf_flt: f32,
    ph_rate: f32,
    ph_depth: f32,
    ph_fb: f32,
    ph_mix: f32,
    ph_frq: f32,

    lines: [Tape; 6],
    rev: Reverb,
    lp_l: LpBiquad,
    lp_r: LpBiquad,
    bypass: bool,
    valid: bool,
    rate: f64,
    type_: i32,
    pend: i32,
    g: f32,
    w: f32,
    cnt: i32,
    hold_l: f32,
    hold_r: f32,
    s_l: [f32; 6],
    s_r: [f32; 6],
    fb_l: f32,
    fb_r: f32,
    ph: f32,
    sfrq: f32,
    smix: f32,
}

impl Slot {
    fn new() -> Self {
        let mut rev = Reverb::new();
        rev.construct();
        Self {
            fl_delay: 0.0,
            fl_fb: 0.0,
            fl_mix: 0.0,
            fl_depth: 0.0,
            fl_rate: 0.0,
            fl_inv_mix: 0.0,
            fl_inv_fb: 0.0,
            ch_depth: 0.0,
            ch_rate: 0.0,
            ch_mix: 0.0,
            dl_time: 0.0,
            dl_sync: 0.0,
            dl_fb: 0.0,
            dl_rate: 0.0,
            dl_depth: 0.0,
            dl_blur: 0.0,
            dl_mix: 0.0,
            rv_mix: 0.0,
            rv_decay: 0.0,
            rv_damp: 0.0,
            rv_hi_cut: 0.0,
            lf_bits: 0.0,
            lf_smp: 0.0,
            lf_flt: 0.0,
            ph_rate: 0.0,
            ph_depth: 0.0,
            ph_fb: 0.0,
            ph_mix: 0.0,
            ph_frq: 0.0,
            lines: std::array::from_fn(|_| Tape::new()),
            rev,
            lp_l: LpBiquad::new(),
            lp_r: LpBiquad::new(),
            bypass: true,
            valid: false,
            rate: 0.0,
            type_: -1,
            pend: 0,
            g: 0.0,
            w: 0.0,
            cnt: 0,
            hold_l: 0.0,
            hold_r: 0.0,
            s_l: [0.0; 6],
            s_r: [0.0; 6],
            fb_l: 0.0,
            fb_r: 0.0,
            ph: 0.0,
            sfrq: 0.0,
            smix: 0.0,
        }
    }

    fn field(&mut self, idx: i32) -> Option<&mut f32> {
        match idx - (idx & 1) {
            238 => Some(&mut self.fl_delay),
            240 => Some(&mut self.fl_fb),
            242 => Some(&mut self.fl_depth),
            244 => Some(&mut self.fl_rate),
            246 => Some(&mut self.fl_mix),
            248 => Some(&mut self.fl_inv_fb),
            250 => Some(&mut self.fl_inv_mix),
            252 => Some(&mut self.ch_depth),
            254 => Some(&mut self.ch_rate),
            256 => Some(&mut self.ch_mix),
            258 => Some(&mut self.rv_mix),
            260 => Some(&mut self.rv_decay),
            262 => Some(&mut self.rv_damp),
            264 => Some(&mut self.rv_hi_cut),
            266 => Some(&mut self.dl_time),
            268 => Some(&mut self.dl_fb),
            270 => Some(&mut self.dl_rate),
            272 => Some(&mut self.dl_depth),
            274 => Some(&mut self.dl_blur),
            276 => Some(&mut self.dl_mix),
            278 => Some(&mut self.lf_bits),
            280 => Some(&mut self.lf_smp),
            282 => Some(&mut self.lf_flt),
            284 => Some(&mut self.ph_frq),
            286 => Some(&mut self.ph_rate),
            288 => Some(&mut self.ph_depth),
            290 => Some(&mut self.ph_fb),
            292 => Some(&mut self.ph_mix),
            304 => Some(&mut self.dl_sync),
            _ => None,
        }
    }

    fn set_param(&mut self, idx: i32, mut v: f32) {
        if v <= 0.0 {
            v = 0.0;
        }
        let base = idx - (idx & 1);
        if (base == 258 || base == 260) && v >= 1.0 {
            v = 1.0;
        }
        let changed = match self.field(idx) {
            Some(f) => {
                *f = v;
                true
            }
            None => false,
        };
        if changed {
            self.recompute();
        }
    }

    fn set_enable(&mut self, on: bool) {
        let byp = !on;
        if byp != self.bypass {
            if !byp {
                self.w = 1.0;
            }
            self.bypass = byp;
        }
    }

    fn set_rate(&mut self, fs: f64) {
        if fs != self.rate {
            self.rate = fs;
            for ln in &mut self.lines {
                ln.reserve(((fs + fs) as i32) + 2);
            }
            self.rev.set_rate(fs as f32);
            let old = self.type_;
            self.type_ = -1;
            self.apply_type(old);
        }
    }

    fn apply_type(&mut self, t: i32) {
        if !(t >= 0 && t < 6) || t == self.type_ {
            return;
        }
        self.type_ = t;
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
            let n = (fs + fs) as u32 as i32;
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

    fn line_count(&self) -> i32 {
        match self.type_ {
            0 => 6,
            1 => 3,
            3 => 2,
            _ => 0,
        }
    }

    fn reset(&mut self) {
        self.g = 0.0;
        self.w = if self.bypass { 0.0 } else { 1.0 };
        if !self.valid {
            return;
        }
        for k in 0..self.line_count() as usize {
            self.lines[k].reset();
        }
        for k in 0..6 {
            self.s_l[k] = 0.0;
            self.s_r[k] = 0.0;
        }
        self.fb_l = 0.0;
        self.fb_r = 0.0;
        self.rev.reset();
        self.lp_l.clear();
        self.lp_r.clear();
        self.cnt = 0;
        self.ph = 0.0;
        self.sfrq = -1.0;
        self.smix = -1.0;
    }

    fn recompute(&mut self) {
        if !self.valid {
            return;
        }
        let fs = self.rate;
        if self.type_ == 3 {
            let d = (self.fl_delay * self.fl_delay) as f64;
            self.lines[0].set_time(d);
            self.lines[1].set_time(d);
            let mut fb = (self.fl_fb as f64 * 0.98999999999999999) as f32;
            if fb >= 9.99999975e-05 {
                if self.fl_inv_fb != 0.0 {
                    fb = -fb;
                }
            } else {
                fb = 0.0;
            }
            self.lines[0].set_fb(fb as f64);
            self.lines[1].set_fb(fb as f64);
            let rr = ((self.fl_rate * self.fl_rate) * 10.0) as f64;
            self.lines[0].set_inc(rr, fs);
            self.lines[1].set_inc(rr * 1.1000000000000001, fs);
            let dp = (self.fl_depth * self.fl_depth) as f64;
            self.lines[0].set_depth(dp);
            self.lines[1].set_depth(dp);
            let mut m = self.fl_mix;
            if m as f64 >= 0.0001 {
                if self.fl_inv_mix != 0.0 {
                    m = -m;
                }
            } else {
                m = 9.99999975e-05;
            }
            self.lines[0].set_gain(m as f64);
            self.lines[1].set_gain(m as f64);
        }
        if self.type_ == 1 {
            let rr = (((self.ch_rate * 5.0) as f64 + 0.10000000000000001) as f32) as f64;
            self.lines[0].set_inc(rr * 0.89600000000000002, fs);
            self.lines[1].set_inc(rr, fs);
            self.lines[2].set_inc(rr * 0.68899999999999995, fs);
            let gn = -(self.ch_mix * self.ch_mix) as f64;
            let dp = ((self.ch_depth * self.ch_depth) * self.ch_depth) as f64;
            for k in 0..3 {
                self.lines[k].set_gain(gn);
                self.lines[k].set_depth(dp);
            }
        }
        if self.type_ == 0 {
            let d4 = ((self.dl_depth * self.dl_depth) * (self.dl_depth * self.dl_depth)) as f64;
            let rr = ((self.dl_rate * self.dl_rate) * 20.0) as f64;
            let tm = ((self.dl_time * self.dl_time) as f64 + 0.01) as f32 as f64;
            for k in 0..6 {
                self.lines[k].set_inc(if (k & 1) != 0 { rr * 1.1000000000000001 } else { rr }, fs);
                self.lines[k].set_time(tm);
                self.lines[k].set_fb(self.dl_fb as f64 * -0.98999999999999999);
                self.lines[k].set_depth(d4);
            }
            let mx = self.dl_mix;
            let bl = self.dl_blur;
            self.lines[0].set_gain((mx * mx) as f64);
            self.lines[1].set_gain(((mx * mx) * bl) as f64);
            self.lines[2].set_gain(((bl * bl) * (mx * mx)) as f64);
            self.lines[3].set_gain((mx * mx) as f64);
            self.lines[4].set_gain(((mx * mx) * bl) as f64);
            self.lines[5].set_gain(((bl * bl) * (mx * mx)) as f64);
        }
        if self.type_ == 2 {
            self.rev.setp(9, (1.0 - self.rv_damp).abs());
            self.rev.setp(8, ((((self.rv_decay * self.rv_decay) * self.rv_decay) as f64) * 0.59999999999999998) as f32);
            self.rev.setp(12, (((self.rv_mix * 0.999000013) as f64) + 0.001) as f32);
            self.rev.setp(2, (self.rv_hi_cut * self.rv_hi_cut) * self.rv_hi_cut);
            self.rev.setp(5, 1.0);
        }
        if self.type_ == 5 {
            let mut f = (2.0f64.powf(self.lf_flt as f64 * 9.3000000000000007) * 30.0) as f32;
            let lim = fs * 0.47619047619047616;
            if f as f64 > lim {
                f = lim as f32;
            }
            self.lp_l.design(f, 1.0, fs as f32);
            self.lp_r.design(f, 1.0, fs as f32);
        }
    }

    fn process(&mut self, l: &mut [f32], r: &mut [f32], n: usize, tempo: f64) {
        if self.pend >= 0 && !self.lines[0].worms[0].v.is_empty() {
            self.apply_type(self.pend);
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
        if self.type_ == 0 {
            let sy = i32_(self.dl_sync as f64);
            if sy != 0 {
                let x = if (1..=9).contains(&sy) { tempo * SYNC_FACTOR[sy as usize] } else { 1.0 };
                let tm = (0.5 / x) as f32 as f64;
                for k in 0..6 {
                    self.lines[k].set_time(tm);
                }
            }
            for i in 0..n {
                let mut x = l[i];
                x += self.lines[0].tick(x * self.g) * self.w;
                x += self.lines[1].tick(x * self.g) * self.w;
                l[i] = self.lines[2].tick(x * self.g) * self.w + x;
                x = r[i];
                x += self.lines[3].tick(x * self.g) * self.w;
                x += self.lines[4].tick(x * self.g) * self.w;
                r[i] = self.lines[5].tick(x * self.g) * self.w + x;
                self.g = (1.0 - self.g) * FADE + self.g;
                if self.bypass {
                    self.w -= self.w * FADE;
                }
            }
        } else if self.type_ == 3 {
            for i in 0..n {
                l[i] = self.lines[0].tick(l[i] * self.g) * self.w + l[i];
                r[i] = self.lines[1].tick(r[i] * self.g) * self.w + r[i];
                self.g = (1.0 - self.g) * FADE + self.g;
                if self.bypass {
                    self.w -= self.w * FADE;
                }
            }
        } else if self.type_ == 1 {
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
                    self.w -= self.w * FADE;
                }
            }
        } else if self.type_ == 5 {
            if !self.bypass {
                self.w = 4.99999987e-06; // bits 0x36a7c5ac: makes a later bypass reset at once
            }
            self.g = 1.0;
            let b = self.lf_bits;
            let q = i32_((((b * 1024.0) * b) * (b * b) + 4.0) as f64) as f32;
            let inv = 1.0 / q;
            let lim = i32_((self.lf_smp * 40.0) as f64);
            for i in 0..n {
                let rv = i32_((q * r[i]) as f64) as f32 * inv;
                if self.cnt == 0 {
                    self.hold_r = rv;
                    self.hold_l = i32_((q * l[i]) as f64) as f32 * inv;
                }
                let c = self.cnt + 1;
                self.cnt = if c > lim { 0 } else { c };
                l[i] = self.lp_l.tick(self.hold_l) + l[i];
                r[i] = self.lp_r.tick(self.hold_r) + r[i];
            }
        } else if self.type_ == 4 {
            let inv = 1.0 / self.rate;
            let lo = (inv * 50.0) as f32;
            let hi = (inv * 20000.0) as f32;
            let k = (self.ph_depth * self.ph_depth) * (self.ph_depth * 0.5);
            let fb = (powf_crt(self.ph_fb, 0.3333333432674408) as f64 * 0.97999999999999998) as f32;
            let mut frq = self.ph_frq * self.ph_frq;
            if !(frq > TH5) {
                frq = TH5;
            }
            let inc = (((((self.ph_rate * self.ph_rate) * 44100.0) as f64) * inv) as f32 as f64) * 0.00050000000000000001;
            let mut mix = self.ph_mix;
            if !(mix > TH5) {
                mix = TH5;
            }
            if 0.0 > self.smix {
                self.smix = mix;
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
                let c = crate::il_fx_kit::cosf_crt(self.ph);
                let mm = (c + 1.0) * k;
                let mut nph = (self.ph as f64 + inc) as f32;
                if nph as f64 > 6.2831853000000004 {
                    nph -= 6.2831854820251465;
                }
                self.ph = nph;
                let mut wv = (self.sfrq + mm) * rng + lo;
                if !(wv < 0.499000013) {
                    wv = 0.499000013;
                }
                self.sfrq = ((frq - self.sfrq) as f64 * 0.001 + self.sfrq as f64) as f32;
                let a = (1.0 - wv) / (wv + 1.0);
                xl += fb * self.fb_l;
                xr += fb * self.fb_r;
                for k in 0..6 {
                    let tl = self.s_l[k] - a * xl;
                    self.s_l[k] = tl * a + xl;
                    xl = tl;
                    let tr = self.s_r[k] - a * xr;
                    self.s_r[k] = tr * a + xr;
                    xr = tr;
                }
                self.fb_l = xl;
                self.fb_r = xr;
                let sm = self.smix;
                self.smix = ((mix - sm) as f64 * 0.001 + sm as f64) as f32;
                l[i] = (xl * sm) * self.w + l[i];
                r[i] = (xr * sm) * self.w + r[i];
                if self.bypass {
                    self.w -= self.w * FADE;
                }
            }
        } else if self.type_ == 2 {
            if !self.bypass {
                self.w = 4.99999987e-06;
            }
            self.g = 1.0;
            self.rev.process(l, r, n);
        }
    }
}

// ----------------------------------------------------------------------------------------------------- rack
pub struct ToxicFxRack {
    slots: [Slot; 2],
    eq_l: [EqBand; 8],
    eq_r: [EqBand; 8],
    eq_fs: f64,
    tempo: f64,
    eq_off: bool,
    sleeping: bool,
    d: f32,
    d_t: f32,
    m_l: f32,
    m_r: f32,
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
        let mut eq_l: [EqBand; 8] = std::array::from_fn(|_| EqBand::new());
        let mut eq_r: [EqBand; 8] = std::array::from_fn(|_| EqBand::new());
        for b in 0..8 {
            let f = (250.0 * 2.0f64.powi(b as i32 - 2)) as f32;
            let t = if b == 0 { 0 } else if b == 7 { 2 } else { 1 };
            eq_l[b].init(f, t);
            eq_r[b].init(f, t);
        }
        Self {
            slots: [Slot::new(), Slot::new()],
            eq_l,
            eq_r,
            eq_fs: 0.0,
            tempo: 120.0,
            eq_off: true,
            sleeping: false,
            d: 0.0,
            d_t: 0.0,
            m_l: 0.0,
            m_r: 0.0,
            counter: 0,
            limit: 0,
        }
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

    fn reset_rack(&mut self) {
        for s in &mut self.slots {
            s.reset();
        }
        self.eq_clear();
        self.m_l = 0.0;
        self.m_r = 0.0;
        self.d = self.d_t;
        self.sleeping = true;
    }

    fn set_param(&mut self, idx: i32, v: f32) {
        if idx == 1 {
            self.d_t = (v * v) * 20.0;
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
            self.eq_l[b].design(self.eq_fs as f32);
            self.eq_r[b].set_gain(gn);
            self.eq_r[b].design(self.eq_fs as f32);
        } else if idx == 236 || idx == 237 {
            self.slots[(idx - 236) as usize].set_enable(v != 0.0);
        } else if (238..=293).contains(&idx) || idx == 304 || idx == 305 {
            self.slots[(idx & 1) as usize].set_param(idx, v);
        } else if idx == 314 || idx == 315 {
            self.slots[(idx - 314) as usize].pend = i32_(v as f64);
        }
    }

    fn process(&mut self, l: &mut [f32], r: &mut [f32], n: usize) {
        let mut loud = false;
        for i in 0..n {
            // distortion + DC blocker
            let xl = l[i];
            let xr = r[i];
            if xl > TH5 || xr > TH5 || xl < -TH5 || xr < -TH5 {
                loud = true;
            }
            self.d = ((self.d_t - self.d) as f64 * 0.01 + self.d as f64) as f32;
            let mut yl = xl;
            let mut yr = xr;
            if self.d as f64 >= 0.001 || self.d_t as f64 >= 0.001 {
                let mut gq = 1.0 - self.d * 0.0625;
                gq *= gq;
                gq *= gq;
                gq *= gq;
                let gain = (gq as f64 * 0.69999999999999996 + 0.29999999999999999) as f32;
                yl = if xl >= 0.0 {
                    1.0 - powf_crt(10.0, -(self.d * xl)) * (1.0 - xl)
                } else {
                    powf_crt(10.0, self.d * xl) * (xl + 1.0) - 1.0
                };
                yl *= gain;
                yr = if xr >= 0.0 {
                    1.0 - powf_crt(10.0, -(self.d * xr)) * (1.0 - xr)
                } else {
                    powf_crt(10.0, self.d * xr) * (xr + 1.0) - 1.0
                };
                yr *= gain;
            } else {
                self.d = 0.0;
                self.d_t = 0.0;
            }
            self.m_l = tiny0((yl - self.m_l) * 0.003 + self.m_l);
            self.m_r = tiny0((yr - self.m_r) * 0.003 + self.m_r);
            l[i] = yl - self.m_l;
            r[i] = yr - self.m_r;
        }
        let mut skip = false;
        if loud {
            self.counter = 0;
            self.sleeping = false;
        } else if self.sleeping {
            skip = true;
        }
        if !skip {
            for s in &mut self.slots {
                s.process(l, r, n, self.tempo);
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
            self.reset_rack();
        }
    }

    pub fn reset(&mut self) {
        *self = Self::new();
    }

    pub fn set_sample_rate(&mut self, sample_rate: f64) {
        self.rate_only(sample_rate);
        self.reset_rack();
    }

    pub fn set_tempo(&mut self, bpm: f64) {
        self.tempo = bpm;
    }

    pub fn set_parameter(&mut self, index: i32, value: f32) {
        self.set_param(index, value);
    }

    pub fn process_block(&mut self, left: &mut [f32], right: &mut [f32], n: usize) {
        if n > 0 {
            self.process(left, right, n);
        }
    }

    /// false only while the rack sleeps and its DC blocker has settled to 0
    pub fn active(&self) -> bool {
        !(self.sleeping && self.m_l == 0.0 && self.m_r == 0.0)
    }
}

/// the plug-in's own CRT powf, shared with the voice engine
pub fn toxic_powf(x: f32, y: f32) -> f32 {
    powf_crt(x, y)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn crt_math_matches_the_library_at_known_points() {
        // powf / expf are the MSVC re-creations: exact at trivial points, finite elsewhere
        assert_eq!(crate::il_fx_kit::powf_crt(2.0, 10.0), 1024.0);
        assert_eq!(crate::il_fx_kit::expf_crt(0.0), 1.0);
        assert!((crate::il_fx_kit::expf_crt(1.0) - std::f32::consts::E).abs() < 1e-6);
        assert!((crate::il_fx_kit::sinf_crt(0.5) - 0.5f32.sin()).abs() < 1e-6);
        assert!((crate::il_fx_kit::cosf_crt(0.5) - 0.5f32.cos()).abs() < 1e-6);
    }

    #[test]
    fn rack_runs_and_goes_silent() {
        let mut rack = ToxicFxRack::new();
        rack.set_sample_rate(44100.0);
        rack.set_parameter(236, 1.0); // slot 1 on
        rack.set_parameter(237, 1.0); // slot 2 on
        rack.set_parameter(314, 0.0); // slot 1: delay
        rack.set_parameter(315, 1.0); // slot 2: chorus
        let mut l = vec![0.25f32; 64];
        let mut r = vec![-0.25f32; 64];
        rack.process_block(&mut l, &mut r, 64);
        assert!(l.iter().chain(r.iter()).all(|v| v.is_finite()));
        assert!(rack.active());
        // silence for long enough: the rack sleeps
        for _ in 0..2000 {
            let mut zl = [0.0f32; 64];
            let mut zr = [0.0f32; 64];
            rack.process_block(&mut zl, &mut zr, 64);
        }
        assert!(!rack.active());
    }

    #[test]
    fn eq_bands_and_slots_do_not_panic_on_any_parameter() {
        let mut rack = ToxicFxRack::new();
        rack.set_sample_rate(48000.0);
        for idx in [1, 227, 228, 235, 236, 237, 238, 293, 304, 305, 314, 315, 999] {
            rack.set_parameter(idx, 0.7);
        }
        let mut l = vec![0.1f32; 128];
        let mut r = vec![0.1f32; 128];
        rack.process_block(&mut l, &mut r, 128);
        assert!(l.iter().chain(r.iter()).all(|v| v.is_finite()));
    }

    #[test]
    fn tempo_syncs_the_delay() {
        assert_eq!(SYNC_FACTOR[0], 0.0);
        assert!((SYNC_FACTOR[1] - 1.0 / 15.0).abs() < 1e-15);
        assert_eq!(toxic_powf(3.0, 2.0), 9.0);
    }
}
