//! Port of Harmor's image synthesis core (`src/core/Harmor.cpp` §2076–2736,
//! REA_rodada75): the stored image object (`parse_image`), the plane sampler
//! (`Image::column` / `column1` with loop crossfade and interpolation curves),
//! pixel/gain laws, loop setup, the per-column pitch track, the formant shift,
//! and the record's position state (`ImagePos`).
//!
//! Resynthesis-mode images are detected (sample path) but their analysis lives
//! in `HarmorResynth` and is not ported yet; see `PORTING.md`.

use crate::harmor_engine::{f32d, rndi, LN2};

/// Bank size of the additive engine (positions 0…519).
pub const BANK_SIZE: usize = 520;

// ---------------------------------------------------------------------------------------------------------------
// The image object stored after a part's 26 shaping curves (FUN_00793300, read path)

#[derive(Debug, Clone, Default, PartialEq)]
pub struct ImageData {
    pub usable: bool,
    /// resynthesis mode (object mode 1): no planes stored, sample path follows the header
    pub resynth: bool,
    pub path: String,
    /// why an image tail is not used (fallback report)
    pub why: String,
    pub cols: i32,
    pub rows: i32,
    pub stride: i32,
    pub loop_mode: i32,
    pub f100: f32,
    pub e8: f64,
    pub f0: f64,
    pub f8: f64,
    /// planes 0 and 1 (`cols × stride`, padding zero)
    pub gain: Vec<f32>,
    pub freq: Vec<f32>,
}

pub fn parse_image(t: &[u8]) -> ImageData {
    let mut im = ImageData::default();
    if t.len() < 4 + 0x2c {
        return im;
    }
    let i32_at = |o: usize| i32::from_le_bytes(t[o..o + 4].try_into().unwrap());
    let mut i = 0usize;
    let mut ok = true;
    let mut rd_i32 = |i: &mut usize, ok: &mut bool| -> i32 {
        if *i + 4 > t.len() {
            *ok = false;
            return 0;
        }
        let v = i32::from_le_bytes(t[*i..*i + 4].try_into().unwrap());
        *i += 4;
        v
    };
    if rd_i32(&mut i, &mut ok) >= 1 {
        im.why = "image object version not supported".to_string();
        return im;
    }
    let mode = rd_i32(&mut i, &mut ok);
    im.loop_mode = rd_i32(&mut i, &mut ok);
    im.f100 = f32::from_le_bytes(t[i..i + 4.min(t.len() - i)].try_into().unwrap_or([0; 4]));
    if i + 4 <= t.len() { i += 4 } else { ok = false; }
    let rd_f64 = |i: &mut usize, ok: &mut bool| -> f64 {
        if *i + 8 > t.len() {
            *ok = false;
            return 0.0;
        }
        let v = f64::from_le_bytes(t[*i..*i + 8].try_into().unwrap());
        *i += 8;
        v
    };
    im.e8 = rd_f64(&mut i, &mut ok);
    im.f0 = rd_f64(&mut i, &mut ok);
    im.f8 = rd_f64(&mut i, &mut ok);
    im.cols = rd_i32(&mut i, &mut ok);
    im.rows = rd_i32(&mut i, &mut ok);
    if mode != 0 {
        // resynthesis: its path follows the 0x2c header (one length byte,
        // 0xff → a 32-bit length, then the bytes; trailing controls trimmed)
        im.why = "resynthesis-mode image (not modelled: the part plays its timbres)".to_string();
        if ok && t.len() > 48 {
            let mut o = 48usize;
            let mut len = t[o] as usize;
            o += 1;
            if len == 0xff && o + 4 <= t.len() {
                len = (t[o] as usize)
                    | ((t[o + 1] as usize) << 8)
                    | ((t[o + 2] as usize) << 16)
                    | ((t[o + 3] as usize) << 24);
                o += 4;
            }
            if o + len <= t.len() {
                let mut bytes = &t[o..o + len];
                while !bytes.is_empty() && *bytes.last().unwrap() < 0x20 {
                    bytes = &bytes[..bytes.len() - 1];
                }
                im.path = String::from_utf8_lossy(bytes).into_owned();
            }
        }
        im.resynth = true;
        return im;
    }
    if ok && (im.cols == 0 || im.rows == 0) {
        return im; // (an empty image object: every part without an image stores one)
    }
    if !ok || im.cols < 0 || im.rows < 0 || im.rows > 4096 || (im.cols as i64) * (im.rows as i64) > 64 * 1024 * 1024 {
        im.why = "image data unreadable".to_string();
        return im;
    }
    im.stride = (im.rows + 7) & !7;
    for pl in 0..3 {
        let n = rd_i32(&mut i, &mut ok);
        if n <= 0 {
            continue;
        }
        let need = im.cols as usize * im.rows as usize * 4;
        if i + need > t.len() {
            ok = false;
            break;
        }
        let mut a = vec![0.0f32; im.cols as usize * im.stride as usize];
        for c in 0..im.cols as usize {
            let src = i + c * im.rows as usize * 4;
            for r in 0..im.rows as usize {
                a[c * im.stride as usize + r] =
                    f32::from_le_bytes(t[src + 4 * r..src + 4 * r + 4].try_into().unwrap());
            }
        }
        i += need;
        if pl == 0 {
            im.gain = a;
        } else if pl == 1 {
            im.freq = a;
        }
    }
    if !ok {
        im.why = "image data unreadable".to_string();
        return im;
    }
    if im.gain.is_empty() && im.freq.is_empty() {
        return im; // (no planes: nothing to play, like a part without image)
    }
    im.usable = true;
    im
}

fn expm1f(x: f32) -> f32 {
    (x as f64).exp_m1() as f32
}

/// numpy pairwise summation at n = 9, as the pitch-track smoothing uses it
/// (first 8 lanes only, the 9th is dropped at this size).
fn pairwise_sum9(a: &[f64; 9]) -> f64 {
    if a.len() < 8 {
        return a.iter().sum();
    }
    let r: [f64; 8] = a[..8].try_into().unwrap();
    ((r[0] + r[1]) + (r[2] + r[3])) + ((r[4] + r[5]) + (r[6] + r[7]))
}

// ---------------------------------------------------------------------------------------------------------------
// The working image (gain/frequency planes read along a time position)

#[derive(Debug, Clone, PartialEq)]
pub struct Image {
    pub cols: i32,
    pub rows: i32,
    pub stride: i32,
    pub lm: i32,
    pub k5c: i32,
    pub k90: i32,
    pub k94: i32,
    pub gain: Vec<f32>,
    pub freq: Vec<f32>,
    // resynthesis: the analysed sample's planes
    pub resynth: bool,
    pub phase: Vec<f32>,
    pub adv: Vec<f32>,
    pub ms_col: f64,
    pub k148: f64,
    pub s80: f64,
    pub has_gain: bool,
    pub has_freq: bool,
    pub s60: f64,
    pub s68: f64,
    pub s70: f64,
    pub s88: f64,
    pub s78: f64,
    pub a0: f32,
    pub k30: f32,
    pub k34: f32,
    pub k38: f32,
    pub k174: f32,
    pub sm_thr: f32,
    pub sm_coef: f32,
    pub gmix: f32,
    pub fmix: f32,
    pub toff: f64,
    pub speed: f64,
    pub interp_gain: i32,
    pub interp_freq: i32,
    pub fmode: i32,
    /// per-column fundamental position (pitch track), empty = all 0
    pub t48: Vec<f32>,
    pub has_t78: bool,
    /// formant mutation positions
    pub t78: [f32; BANK_SIZE],
    /// image freq local mask
    pub fmask: [f32; BANK_SIZE],
    pub fmask_st: i32,
    pub fmask_n: i32,
}

impl Default for Image {
    fn default() -> Self {
        Self {
            cols: 0,
            rows: 0,
            stride: 0,
            lm: 0,
            k5c: 0,
            k90: 0,
            k94: 0,
            gain: Vec::new(),
            freq: Vec::new(),
            resynth: false,
            phase: Vec::new(),
            adv: Vec::new(),
            ms_col: 100.0,
            k148: 0.0,
            s80: f64::MAX,
            has_gain: false,
            has_freq: false,
            s60: 0.0,
            s68: 0.0,
            s70: 0.0,
            s88: 0.0,
            s78: f64::MAX,
            a0: 0.0,
            k30: 0.0,
            k34: 0.0,
            k38: 1.0,
            k174: 0.0,
            sm_thr: 0.0,
            sm_coef: 0.0,
            gmix: 1.0,
            fmix: 0.0,
            toff: 0.0,
            speed: 0.0,
            interp_gain: 0,
            interp_freq: 0,
            fmode: 0,
            t48: Vec::new(),
            has_t78: false,
            t78: [0.0; BANK_SIZE],
            fmask: [0.0; BANK_SIZE],
            fmask_st: 0,
            fmask_n: 0,
        }
    }
}

impl Image {
    pub fn pix2amp_k() -> f32 {
        (256.0f64.ln() / 255.0) as f32
    }

    /// (256^(pix/255) − 1) / 255 for one column (FUN_007981f0).
    pub fn pix2amp(&self, col: &[f32], out: &mut [f32]) {
        let k = Self::pix2amp_k();
        for i in 0..self.stride as usize {
            out[i] = expm1f(col[i] * k) * 0.003921568859368563f32;
        }
    }

    /// FUN_00798400
    pub fn colidx(&self, i: i64) -> i32 {
        if self.k5c < 1 {
            return i.clamp(0, (self.cols - 1) as i64) as i32;
        }
        if i < 0 {
            if self.k5c < 2 {
                return 0;
            }
            let mut i = i;
            while i < 0 {
                i += self.k94 as i64;
            }
            return i as i32;
        }
        let mut i = i;
        while i >= self.k90 as i64 {
            i -= self.k94 as i64;
        }
        i as i32
    }

    /// Plane at position `pos`, `cnt` entries, with the loop crossfade (FUN_00797bd0).
    pub fn column(&self, a: &[f32], pos: f64, interp: i32, cnt: usize, out: &mut [f32]) {
        self.column1(a, pos, interp, cnt, out);
        if pos <= self.s78 {
            return;
        }
        let t = ((pos - self.s78) * self.a0 as f64) as f32;
        let mut sec = vec![0.0f32; cnt];
        self.column1(a, pos - self.s70, interp, cnt, &mut sec);
        for j in 0..cnt {
            out[j] = (sec[j] - out[j]) * t + out[j];
        }
    }

    pub fn column1(&self, a: &[f32], pos: f64, interp: i32, cnt: usize, out: &mut [f32]) {
        let fi = pos.floor();
        let i = fi as i64;
        let mut t = (pos - fi) as f32;
        let stride = self.stride as usize;
        let c1 = self.colidx(i) as usize * stride;
        if interp < 1 {
            out[..cnt].copy_from_slice(&a[c1..c1 + cnt]);
            return;
        }
        if interp == 4 {
            let p0 = self.colidx(i - 1) as usize * stride;
            let p2 = self.colidx(i + 1) as usize * stride;
            let p3 = self.colidx(i + 2) as usize * stride;
            for j in 0..cnt {
                let mut x = (a[c1 + j] - a[p2 + j]) * 1.5f32 + (a[p3 + j] - a[p0 + j]) * 0.5;
                x = x * t + a[p0 + j];
                x = x - a[p3 + j] * 0.5;
                x = x + a[p2 + j];
                x = x + a[p2 + j];
                x = x - a[c1 + j] * 2.5;
                x = x * t + (a[p2 + j] - a[p0 + j]) * 0.5;
                out[j] = x * t + a[c1 + j];
            }
            return;
        }
        if interp == 1 {
            if t > 0.5 {
                let mut u = 2.0f32 - t * 2.0;
                u = (u * u) * u;
                t = (1.0 - ((u * u) * u) as f64 * 0.5) as f32;
            } else {
                let mut u = t * 2.0;
                u = (u * u) * u;
                t = (((u * u) * u) as f64 * 0.5) as f32;
            }
        } else if interp == 2 {
            if t > 0.5 {
                let u = 2.0f32 - t * 2.0;
                t = (1.0 - (u * u) as f64 * 0.5) as f32;
            } else {
                let u = t * 2.0;
                t = ((u * u) as f64 * 0.5) as f32;
            }
        } else if interp == 5 {
            let mut u = 1.0f32 - t;
            u = (u * u) * u;
            t = 1.0 - u * u;
        } else if interp != 3 {
            let u = (t * t) * t;
            t = u * u;
        }
        let c2 = self.colidx(i + 1) as usize * stride;
        let w1 = 1.0f32 - t;
        for j in 0..cnt {
            out[j] = a[c1 + j] * w1 + a[c2 + j] * t;
        }
    }

    /// Gain plane at `pos` → partial levels (FUN_00798110 + FUN_00797570 + FUN_00798130).
    pub fn amp(&self, pos: f64, cnt: usize, out: &mut [f32]) {
        self.column(&self.gain, pos, self.interp_gain, cnt, out);
        if self.k34 == 0.0 {
            let k = self.k30;
            for j in 0..cnt {
                out[j] = (out[j] * k).max(0.0);
            }
            return;
        }
        let k = self.k34;
        for j in 0..cnt {
            out[j] = expm1f((out[j] * self.k30).max(0.0)) * k;
        }
    }

    pub fn set_gain_scale(&mut self, x: f64) {
        if x == 0.0 {
            self.k30 = (self.k38 as f64 * 0.0011300795218523825) as f32;
            self.k34 = 0.0;
        } else {
            self.k30 = ((x + 1.0).ln() * 0.00392156862745098) as f32;
            self.k34 = (1.0 / x) as f32;
            let fv = (((170.0f32 * self.k30) as f64).exp() - 1.0) * self.k34 as f64;
            self.k34 = ((self.k38 as f64 * 0.192113518714905) / (x * fv)) as f32;
        }
    }

    /// Loop points (FUN_00798450); the +0x100 per-column gain table is not modelled.
    pub fn loop_setup(&mut self, d: &ImageData, why: &mut String) -> bool {
        let mut e8 = d.e8;
        let mut f0 = d.f0;
        let mut f8 = d.f8;
        let cols = self.cols as f64;
        let (mut a60, mut a68);
        if e8 >= 0.0 {
            e8 = e8.clamp(0.0, cols - 1.0);
            a60 = e8;
        } else {
            a60 = 0.0;
            f8 = 0.0;
        }
        if f0 >= 0.0 {
            f0 = f0.clamp(e8 + 1.0, cols);
            a68 = f0;
        } else {
            a68 = cols;
        }
        let mut a70 = a68 - a60;
        self.k5c = 0;
        self.lm = d.loop_mode;
        if self.lm == 0 {
            a60 = 0.0;
            a68 = cols;
        } else if self.lm == 1 {
            if f8 > 0.0 {
                if e8 >= 0.0 {
                    // loop crossfade: the loop shortened by the fade, a second read faded in
                    a70 = (a70 * (1.0 - f8)).max(5.960464477539063e-08);
                    self.s80 = a60;
                    self.s78 = a60 + a70;
                    self.a0 = (1.0 / (a68 - self.s78)) as f32;
                    a60 = a68 - a70;
                }
            } else {
                let i5 = rndi(a60).clamp(0, self.cols as i64 - 1);
                let l2 = rndi(a68).clamp(i5 + 1, self.cols as i64);
                a60 = i5 as f64;
                a68 = l2 as f64;
                a70 = l2 as f64 - i5 as f64;
                self.k5c = (if a70 == cols { 1 } else { 0 }) + 1;
            }
        } else if self.lm == 2 {
            self.s88 = a68;
            a70 *= 2.0;
            a68 = a60 + a70;
            self.k5c = if a70 == cols { 2 } else { 0 };
        }
        let i5 = rndi(a60).clamp(0, self.cols as i64 - 1);
        let l2 = rndi(a68).max(i5 + 1);
        self.k90 = l2 as i32;
        self.k94 = (l2 - i5) as i32;
        self.s60 = a60;
        self.s68 = a68;
        self.s70 = a70;
        if d.f100 > 0.0 {
            *why = "image per-column gain table (not modelled: the part plays its timbres)".to_string();
            return false;
        }
        true
    }

    pub fn hpos(p: f32, k: i32) -> f64 {
        (((p + 1.0f32) * (k as f32)) - 1.0f32) as f64
    }

    /// Per-column fundamental position: FUN_00795090 per column, then the
    /// clean-up and the 9-tap Hann smoothing of FUN_00795720.
    pub fn pitch_track(&mut self) {
        let (cols, rows, stride) = (self.cols, self.rows, self.stride as usize);
        if cols <= 0 || rows <= 0 || self.gain.is_empty() || self.freq.is_empty() {
            return;
        }
        const W6: [f32; 6] = [1.0, 0.5, 0.3333333432674408, 0.25, 0.20000000298023224, 0.1666666716337204];
        let k40 = ((rows + 1) as f32) / 512.0;
        let mut t = vec![0.0f32; cols as usize];
        let mut run = vec![0.0f32; rows as usize];
        let mut amp = vec![0.0f32; stride];
        let mut x = vec![0.0f32; rows as usize];
        let mut q = vec![0.0f32; rows as usize];
        let mut q2 = vec![0.0f32; rows as usize];
        for c in 0..cols {
            self.pix2amp(&self.gain[c as usize * stride..], &mut amp);
            let fp = &self.freq[c as usize * stride..c as usize * stride + rows as usize];
            for i in 0..rows as usize {
                x[i] = ((i as f32) + fp[i]).max(0.0) + 1.0;
                let mut v = amp[i] / (x[i] * x[i]);
                v = v * v;
                v *= 0.25;
                v = v + run[i] * 0.75;
                q[i] = v;
            }
            run = q.clone();
            let l = rndi((k40 * 64.0) as f64).min(rows as i64 - 3);
            let (mut best, mut j) = (2i32, 2i32);
            let mut bs = f32::MIN;
            if l > 1 {
                for jj in 2..=l {
                    let mut sc = 0.0f32;
                    for k in 1..=6 {
                        let mut idx = rndi(Self::hpos((jj as f32) + fp[jj as usize], k));
                        idx = idx.clamp(0, rows as i64 - 1);
                        sc = sc + (q[idx as usize] * W6[(k - 1) as usize]).sqrt();
                    }
                    if bs < sc {
                        bs = sc;
                        best = jj as i32;
                    }
                }
                j = (l + 1) as i32;
            }
            let fa = amp[best as usize];
            if best < 3 || amp[(best - 1).max(0) as usize] * ((j + 1) as f32) <= fa * (j as f32) {
                if best < rows && (best as usize + 1) < amp.len() && fa * ((j + 2) as f32) < amp[best as usize + 1] * ((j + 1) as f32) {
                    best += 1;
                }
            } else {
                best -= 1;
            }
            for i in 0..rows as usize {
                let v = amp[i] / x[i];
                q2[i] = v * v;
            }
            let (mut s1, mut s2) = (0.0f32, 0.0f32);
            let kk = rndi((k40 * 50.0) as f64);
            if kk > 1 {
                for k in 2..=kk {
                    let mut i1 = rndi(Self::hpos((best as f32) + fp[best as usize], k as i32));
                    if i1 < 0 {
                        i1 = 0;
                    }
                    if i1 >= (rows >> 1) as i64 {
                        break;
                    }
                    s1 += q2[i1 as usize];
                    let f15 = ((best + 2) as f32) + fp[(best + 2).min(rows - 1) as usize];
                    let mut i2 = rndi(Self::hpos(f15, k as i32));
                    if i2 < 0 {
                        i2 = 0;
                    }
                    if i2 >= (rows >> 1) as i64 {
                        break;
                    }
                    s2 += q2[(i2 + 2) as usize];
                }
            }
            t[c as usize] = if s2 * 3.0 <= s1 { (best as f32) + fp[best as usize] } else { 10000.0 };
        }
        for v in &mut t {
            *v = v.max(0.0);
        }
        let mut c = 2;
        while c < cols - 2 {
            let mut sm = 0.0;
            for u in c - 2..=c + 2 {
                sm += t[u as usize] as f64;
            }
            let s = sm as f32;
            if s < 10000.0 {
                let mean = (s as f64 * 0.2) as f32;
                if (t[c as usize] as f64 - mean as f64).abs() >= 2.0 {
                    t[c as usize] = mean;
                    c += 2; // (the C++ loop skips ahead after a replacement)
                }
            }
            c += 1;
        }
        for c in 0..cols {
            if t[c as usize] >= 10000.0 {
                let mut j = c;
                while j < cols - 1 && t[(j + 1) as usize] >= 10000.0 {
                    j += 1;
                }
                let mut lft = if c > 0 { t[(c - 1) as usize] } else { -1.0 };
                let mut rgt = if j < cols - 1 { t[(j + 1) as usize] } else { -1.0 };
                if lft >= 0.0 {
                    if rgt < 0.0 {
                        rgt = lft;
                    }
                } else {
                    if rgt < 0.0 {
                        rgt = 0.0;
                    }
                    lft = rgt;
                }
                let h = (j - c + 1) >> 1;
                for u in c..c + h {
                    t[u as usize] = lft;
                }
                for u in c + h..=j {
                    t[u as usize] = rgt;
                }
            }
        }
        let mut win = [0.0f32; 9];
        let mut wd = [0.0f64; 9];
        for i in 0..9 {
            win[i] = (0.5 - (6.283185307179586 / 8.0 * i as f64).cos() * 0.5) as f32;
            wd[i] = win[i] as f64;
        }
        let g = (1.0 / (pairwise_sum9(&wd) as f32) as f64) as f32;
        let pad: Vec<f32> = (0..cols + 8)
            .map(|i| t[(i - 4).clamp(0, cols - 1) as usize])
            .collect();
        self.t48 = vec![0.0; cols as usize];
        for c in 0..cols as usize {
            let mut acc = 0.0;
            for u in 0..9 {
                acc += pad[c + u] as f64 * win[8 - u] as f64;
            }
            self.t48[c] = (acc as f32) * g;
        }
    }

    /// Formant shift of the gain column `a` by `x` cents (FUN_00888720).
    pub fn formant(&self, a: &mut [f32], pos: f64, x: f64) {
        let n = self.stride as usize;
        if n == 0 || a.len() < n {
            return;
        }
        let mut f0 = 0.0f32;
        if !self.t48.is_empty() {
            let fi = pos.floor();
            let tt = (pos - fi) as f32;
            let v0 = self.t48[self.colidx(fi as i64) as usize];
            let v1 = self.t48[self.colidx(fi as i64 + 1) as usize];
            f0 = v0 + tt * (v1 - v0);
        }
        if !(f0 > 2.0) {
            f0 = 2.0;
        }
        let fac = (x * -0.0008333333333333334 * LN2).exp() as f32;
        let c = (1.0 - (-4.6051701859880918f64 / ((f0 * 3.0f32) as f64)).exp()) as f32;
        // envelope (n + 1), going down then up
        let mut env = vec![0.0f32; n + 1];
        let mut y = 0.0f32;
        for k in (0..n).rev() {
            let v = a[k];
            if y <= v {
                y = v;
            }
            y = y + (v - y) * c;
            env[k] = y;
        }
        y = 0.0;
        for k in 0..n {
            let v = env[k];
            if y <= v {
                y = v;
            }
            y = y + (v - y) * c;
            env[k] = y;
        }
        for k in 0..n {
            env[k] = env[k].max(1.52587890625e-05);
        }
        env[n] = env[n - 1];
        let r = rndi(f0 as f64).min(n as i64 - 1) as usize;
        for k in 0..r {
            env[k] = env[r];
        }
        let fine: Vec<f32> = (0..n).map(|k| a[k] / env[k]).collect();
        let hi = (n - 1) as f32;
        let mut outp = vec![0.0f32; n];
        for k in 0..n {
            let p = if self.has_t78 {
                self.t78[k] * fac + -1.0
            } else {
                ((fac as f64 - 1.0) + fac as f64 * k as f64) as f32
            };
            let p = p.clamp(0.0, hi);
            let ki = p as usize;
            let fr = p - ki as f32;
            let (e0, e1) = (env[ki], env[ki + 1]);
            outp[k] = (e0 + (e1 - e0) * fr) * fine[k];
        }
        if self.fmix == 1.0 {
            a[..n].copy_from_slice(&outp);
        } else {
            for k in 0..n {
                a[k] = (outp[k] - a[k]) * self.fmix + a[k];
            }
        }
    }
}

// ---------------------------------------------------------------------------------------------------------------
// Position state of a record (accumulator, position, smoothed time offset)

#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct ImagePos {
    pub acc: f64,
    pub pos: f64,
    pub off: f64,
    pub ended: bool,
    // resynthesis: previous position, speed, transient offset
    pub prev_d: f64,
    pub vel: f64,
    pub scrub: f32,
}

impl ImagePos {
    pub fn new() -> Self {
        Self { vel: 1.0, ..Self::default() }
    }

    pub fn step(&mut self, im: &Image, a27: f64, a28: f64, first: bool, k15c: f32, k10e0: f32) {
        // vel defaults to 1 in the C++ struct even for a default-constructed state used
        // without resynthesis; keep the field as constructed by the caller.
        let mut diff = (self.off - im.toff) as f32;
        if diff != 0.0 {
            if diff.abs() <= 0.5 || im.lm < 1 {
                self.off = if diff.abs() > im.sm_thr {
                    im.toff
                } else {
                    im.toff + (diff * im.sm_coef) as f64
                };
            } else {
                self.off -= if diff > 0.0 { 1.0 } else { -1.0 };
                diff = (self.off - im.toff) as f32;
                if diff.abs() > im.sm_thr {
                    self.off = im.toff;
                } else {
                    let v = im.toff + (diff * im.sm_coef) as f64;
                    self.off = v - v.trunc(); // Delphi Frac
                }
            }
        }
        let mut d = (self.off + a27 * 2.0) * im.cols as f64 + self.acc;
        if im.resynth {
            self.vel = if first { 1.0 } else { (d - self.prev_d) * k15c as f64 };
            self.prev_d = d;
        }
        self.ended = im.lm == 0 && im.s68 <= d;
        if im.resynth {
            d += self.scrub as f64;
        }
        let mut p = d;
        if im.lm == 0 {
            p = if d < 0.0 { 0.0 } else { d.min(im.cols as f64) };
        } else if im.lm == 1 {
            if d >= 0.0 {
                if d > im.s60 {
                    if im.k5c < 1 {
                        let x = d - im.s60;
                        p = im.s60 + (x - (x / im.s70).trunc() * im.s70);
                    } else {
                        let e = im.s60 + im.s70;
                        if e < d {
                            p = e + ((d - e) - ((d - e) / im.s70).trunc() * im.s70);
                        }
                    }
                }
            } else {
                p = 0.0;
                if im.k5c > 1 {
                    p = d - (d / im.s70).floor() * im.s70;
                }
            }
        } else {
            if d >= 0.0 {
                if d > im.s88 {
                    let x = d - im.s60;
                    p = im.s60 + (x - (x / im.s70).trunc() * im.s70);
                    if p > im.s88 {
                        p = im.s88 * 2.0 - p;
                    }
                }
            } else {
                p = 0.0;
                if im.k5c > 1 {
                    p = d - (d / im.s70).floor() * im.s70;
                }
            }
        }
        self.pos = p;
        self.acc += im.speed * a28;
        if im.resynth && self.scrub != 0.0 {
            // the transient offset decays by the speed (clamped to 1e-4…4) × plugin +0x10e0 per block
            let av = (self.vel.abs() as f32).abs();
            let mut f = 9.999999747378752e-05f32;
            if f <= av {
                f = if av <= 4.0 { av } else { 4.0 };
            }
            f *= k10e0;
            if self.scrub.abs() <= f {
                f = self.scrub.abs();
            }
            self.scrub -= (if self.scrub > 0.0 { 1.0 } else { -1.0 }) * f;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn put_i32(b: &mut Vec<u8>, v: i32) {
        b.extend_from_slice(&v.to_le_bytes());
    }
    fn put_f32(b: &mut Vec<u8>, v: f32) {
        b.extend_from_slice(&v.to_le_bytes());
    }
    fn put_f64(b: &mut Vec<u8>, v: f64) {
        b.extend_from_slice(&v.to_le_bytes());
    }

    /// mode-0 image object: cols×rows gain plane of `gain`, freq plane of `freq` (None = count 0)
    fn image_bytes(cols: i32, rows: i32, gain: &[f32], freq: Option<&[f32]>, loop_mode: i32, e8: f64, f0: f64, f8: f64) -> Vec<u8> {
        let mut b = Vec::new();
        put_i32(&mut b, 0);
        put_i32(&mut b, 0);
        put_i32(&mut b, loop_mode);
        put_f32(&mut b, 0.0);
        put_f64(&mut b, e8);
        put_f64(&mut b, f0);
        put_f64(&mut b, f8);
        put_i32(&mut b, cols);
        put_i32(&mut b, rows);
        put_i32(&mut b, if gain.is_empty() { 0 } else { 1 });
        for v in gain {
            put_f32(&mut b, *v);
        }
        put_i32(&mut b, if freq.is_some() { 1 } else { 0 });
        if let Some(f) = freq {
            for v in f {
                put_f32(&mut b, *v);
            }
        }
        put_i32(&mut b, 0);
        b
    }

    fn img4() -> Image {
        let mut im = Image::default();
        im.cols = 4;
        im.rows = 1;
        im.stride = 8;
        im.gain = vec![
            0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, // col 0
            10.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, // col 1
            20.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, // col 2
            30.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, // col 3
        ];
        im
    }

    #[test]
    fn parse_image_planes_stride_and_rejects() {
        let b = image_bytes(2, 3, &[1.0, 2.0, 3.0, 4.0, 5.0, 6.0], Some(&[0.5; 6]), 1, -1.0, -1.0, 0.0);
        let im = parse_image(&b);
        assert!(im.usable);
        assert_eq!(im.stride, 8);
        assert_eq!(im.loop_mode, 1);
        assert_eq!(&im.gain[0..3], &[1.0, 2.0, 3.0]);
        assert!(im.gain[3..8].iter().all(|&v| v == 0.0)); // padding zeroed
        assert_eq!(im.gain[8], 4.0);
        assert_eq!(im.freq.len(), 16);
        assert!(!parse_image(&b[..20]).usable);
        // rows > 4096
        let big = image_bytes(1, 4097, &[0.0; 4097], None, 0, -1.0, -1.0, 0.0);
        let im2 = parse_image(&big);
        assert!(!im2.usable && im2.why == "image data unreadable");
        // empty image object
        let empty = image_bytes(0, 0, &[], None, 0, -1.0, -1.0, 0.0);
        let im3 = parse_image(&empty);
        assert!(!im3.usable && im3.why.is_empty());
        // truncated plane data
        let mut tr = image_bytes(2, 3, &[1.0; 6], None, 0, -1.0, -1.0, 0.0);
        tr.truncate(tr.len() - 10);
        assert!(!parse_image(&tr).usable);
    }

    #[test]
    fn parse_image_resynth_path_and_version() {
        let mut b = Vec::new();
        put_i32(&mut b, 0);
        put_i32(&mut b, 1); // mode 1 = resynthesis
        put_i32(&mut b, 0);
        put_f32(&mut b, 0.0);
        put_f64(&mut b, -1.0);
        put_f64(&mut b, -1.0);
        put_f64(&mut b, 0.0);
        put_i32(&mut b, 0);
        put_i32(&mut b, 0);
        assert_eq!(b.len(), 48);
        b.push(5);
        b.extend_from_slice(b"a.wav\x01"); // trailing control trimmed
        let im = parse_image(&b);
        assert!(im.resynth);
        assert_eq!(im.path, "a.wav");
        // version >= 1 rejected
        let mut v = image_bytes(1, 1, &[1.0], None, 0, -1.0, -1.0, 0.0);
        v[0] = 1;
        let im2 = parse_image(&v);
        assert!(!im2.usable && im2.why == "image object version not supported");
    }

    #[test]
    fn column_interp_goldens() {
        let im = img4();
        let mut out = [0.0f32; 1];
        im.column1(&im.gain.clone(), 1.5, 0, 1, &mut out);
        assert_eq!(out[0], 10.0); // nearest (interp < 1 copies col 1)
        im.column1(&im.gain.clone(), 1.5, 3, 1, &mut out);
        assert_eq!(out[0], 15.0); // linear
        im.column1(&im.gain.clone(), 1.25, 1, 1, &mut out);
        assert!((out[0] - 10.009765625).abs() < 1e-9, "{}", out[0]); // interp 1 at .25: t=1/1024 -> 10+10/1024
        im.column1(&im.gain.clone(), 1.25, 2, 1, &mut out);
        assert!((out[0] - 11.25).abs() < 1e-9, "{}", out[0]); // interp 2: t=.125 -> 10+10*.125
        im.column1(&im.gain.clone(), 1.5, 5, 1, &mut out);
        assert!((out[0] - 19.84375).abs() < 1e-9, "{}", out[0]); // interp5 t=.984375 -> 10+9.84375
        im.column1(&im.gain.clone(), 1.5, 6, 1, &mut out);
        assert!((out[0] - 10.15625).abs() < 1e-9, "{}", out[0]); // default: t=(.5^3)^2=.015625
        im.column1(&im.gain.clone(), 1.5, 4, 1, &mut out);
        assert!((out[0] - 15.0).abs() < 1e-9, "{}", out[0]); // Catmull-Rom on linear columns
        // clamp mode colidx
        assert_eq!(im.colidx(-3), 0);
        assert_eq!(im.colidx(99), 3);
        let _ = f32d(1.0);
    }

    #[test]
    fn pix2amp_and_gain_scale() {
        let mut im = Image::default();
        im.stride = 3;
        let mut out = [0.0f32; 3];
        im.pix2amp(&[0.0, 127.5, 255.0], &mut out);
        assert_eq!(out[0], 0.0);
        assert!((out[2] - 1.0).abs() < 1e-6, "{}", out[2]);
        assert!(out[1] > 0.05 && out[1] < 0.08, "{}", out[1]);
        im.set_gain_scale(0.0);
        assert_eq!(im.k34, 0.0);
        assert!((im.k30 - 0.0011300795218523825).abs() < 1e-11);
        im.k38 = 2.0;
        im.set_gain_scale(0.0);
        assert!((im.k30 - 0.002260159043704765).abs() < 1e-11);
        im.set_gain_scale(100.0);
        assert!(im.k30 > 0.01 && im.k34 > 0.0);
    }

    #[test]
    fn loop_setup_modes() {
        let mut im = Image::default();
        im.cols = 10;
        let d0 = ImageData { loop_mode: 0, e8: 2.0, f0: 8.0, f8: 0.0, ..Default::default() };
        let mut why = String::new();
        assert!(im.loop_setup(&d0, &mut why));
        assert_eq!(im.s60, 0.0);
        assert_eq!(im.s68, 10.0);
        assert_eq!(im.s70, 6.0); // bug-compatible: a70 kept from before the lm==0 reset
        assert_eq!(im.k90, 10);
        assert_eq!(im.k94, 10);
        let d2 = ImageData { loop_mode: 2, e8: 2.0, f0: 8.0, f8: 0.0, ..Default::default() };
        assert!(im.loop_setup(&d2, &mut why));
        assert_eq!(im.s88, 8.0);
        assert_eq!(im.s70, 12.0);
        assert_eq!(im.s68, 14.0);
        // per-column gain table rejected after setup
        let d3 = ImageData { loop_mode: 0, f100: 1.0, ..Default::default() };
        assert!(!im.loop_setup(&d3, &mut why));
        assert!(why.contains("per-column gain"));
    }

    #[test]
    fn image_pos_modes() {
        let mut im = Image::default();
        im.cols = 4;
        im.lm = 0;
        im.s68 = 4.0;
        let mut p = ImagePos::new();
        p.step(&im, 0.25, 0.0, false, 1.0, 0.0); // d = 0.5*4 = 2
        assert_eq!(p.pos, 2.0);
        assert!(!p.ended);
        p.step(&im, 1.0, 0.0, false, 1.0, 0.0); // d = 8 -> clamp 4, ended
        assert_eq!(p.pos, 4.0);
        assert!(p.ended);
        // loop mode 1, k5c=0: wrap inside [s60, s60+s70)
        im.lm = 1;
        im.s60 = 1.0;
        im.s70 = 2.0;
        im.k5c = 0;
        let mut p2 = ImagePos::new();
        p2.acc = 5.0;
        p2.step(&im, 0.0, 0.0, false, 1.0, 0.0); // d=5, x=4 -> p=1
        assert_eq!(p2.pos, 1.0);
        let _ = f32d(0.5);
    }

    #[test]
    fn pitch_track_constant_plane() {
        let mut im = Image::default();
        im.cols = 4;
        im.rows = 16;
        im.stride = 16;
        im.gain = vec![200.0f32; 4 * 16];
        im.freq = vec![0.0f32; 4 * 16];
        im.pitch_track();
        assert_eq!(im.t48.len(), 4);
        assert!(im.t48.iter().all(|v| v.is_finite()));
        // flat spectrum: smoothed track stays in a sane fundamental range
        assert!(im.t48.iter().all(|&v| (0.0..=16.0).contains(&v)), "{:?}", im.t48);
    }

    #[test]
    fn formant_zero_shift_is_identity() {
        let mut im = Image::default();
        im.stride = 8;
        im.fmix = 1.0;
        let orig = [0.0f32, 0.1, 0.5, 1.0, 0.4, 0.2, 0.05, 0.02];
        let mut a = orig;
        im.formant(&mut a, 0.0, 0.0);
        for k in 0..8 {
            assert!((a[k] - orig[k]).abs() < 1e-5, "{k}: {} vs {}", a[k], orig[k]);
        }
    }
}
