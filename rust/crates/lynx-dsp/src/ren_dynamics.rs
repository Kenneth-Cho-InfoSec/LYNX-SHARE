//! Port of `src/core/RenDynamics.h`.
//!
//! Round 190mm (sub-round dyn): LYNX's models of two more members of the Renaissance dynamics
//! family - the one-knob vocal compressor (Renaissance Vox role) and the split / wide-band
//! de-esser (Renaissance DeEsser role). Clean-room: the structure was read from the references'
//! DSP, written here in our own words; every constant below was fitted on our own demo-mode
//! probes of the references. Header-only and self-contained.
//!
//! Shared by both: a linked peak detector, the gain computer in linear gain, its minimum over a
//! look-ahead window (a power of two >= 1 ms), a slow follower s of that gain, the output gain
//! y = the deeper of gain and follower, released with a coefficient read from two tables (the
//! release shape by 2s - y, a speed-up by s), two boxcars (27 / 38 samples at the 64-sample
//! window) over y in fixed point, the audio delayed by the window.

// ---- constants (fitted) ----
pub const VOX_ALL_PASS: [f64; 3] = [0.6303, 0.3583, 0.1607]; // the detector's three first-order all-pass coefficients
pub const VOX_CEILING: f64 = 0.99; // the make-up: a full-scale peak comes out at this level
pub const VOX_FOLLOW_FALL_MS: f64 = 249.545;
pub const VOX_FOLLOW_RISE_MS: f64 = 501.479; // the slow follower s
pub const VOX_RELEASE_MS: f64 = 443.998; // the release shape's longest time (2s - y = 0)
pub const VOX_SHAPE_POW: f64 = 4.0; // shape: time · (1 - u)^pow (kept as read)
pub const VOX_FAST_MS: [f64; 3] = [0.5, 31.864, 152.273]; // the speed-up table's corner times
pub const REN_TABLE_FAST_MS: [f64; 3] = [0.5, 30.0, 150.0]; // the speed-up corners as read
pub const VOX_BOX_SHARE: f64 = 0.422; // the first boxcar's share of the window

pub fn coef_ms(ms: f64, sr: f64) -> f64 {
    if ms <= 0.0 { 0.0 } else { (-1000.0 / (ms * sr)).exp() }
}

pub fn window_for(sr: f64) -> usize {
    let mut w = 1usize;
    let target = (sr / 1000.0) as usize;
    while w < target {
        w *= 2;
    }
    w.max(2)
}

/// the two 256-entry release tables (index = the value · 255, rounded)
#[derive(Clone, Debug)]
pub struct ReleaseTables {
    pub shape: [f32; Self::SIZE],
    pub speed: [f32; Self::SIZE],
}

impl Default for ReleaseTables {
    fn default() -> Self {
        Self { shape: [0.0; Self::SIZE], speed: [0.0; Self::SIZE] }
    }
}

impl ReleaseTables {
    pub const SIZE: usize = 256;

    pub fn build(&mut self, sr: f64, release_ms: f64, shape_pow: f64, fast_ms: &[f64; 3]) {
        let size = Self::SIZE;
        let floor_v = 10.0f64.ln() / sr;
        let mut sh = [0.0f64; Self::SIZE];
        let mut sp = [0.0f64; Self::SIZE];
        for i in 0..size {
            let v = floor_v.max((1.0 - i as f64 / size as f64).powf(shape_pow));
            sh[i] = coef_ms(v * release_ms, sr);
        }
        let i_hi = ((0.5f64).sqrt() * (size - 1) as f64 + 0.5).floor() as usize;
        let i_mid = (((size - 1) as f64) * 0.5 + 0.5).floor() as usize;
        let i_lo = (((size - 1) as f64) * 0.25 + 0.5).floor() as usize;
        let k = 1.0 / 10.0f64.ln();
        let c_mid = coef_ms(k * fast_ms[1], sr) / sh[i_mid];
        let c_lo = coef_ms(k * fast_ms[2], sr) / sh[i_lo];
        let c_top = coef_ms(k * fast_ms[0], sr) / sh[i_hi];
        let mut i = size - 1;
        loop {
            sp[i] = c_mid * (c_top / c_mid).powf((i - i_hi + 1) as f64 / (size - i_hi) as f64);
            if i == i_hi {
                break;
            }
            i -= 1;
        }
        if i_hi > 0 {
            let mut i = i_hi - 1;
            loop {
                sp[i] = c_lo * (c_mid / c_lo).powf((i - i_mid + 1) as f64 / (i_hi - i_mid) as f64);
                if i <= i_mid {
                    break;
                }
                i -= 1;
            }
        }
        if i_mid > 0 {
            let mut i = i_mid - 1;
            loop {
                sp[i] = c_lo.powf((i - i_lo + 1) as f64 / (i_mid - i_lo) as f64);
                if i <= i_lo {
                    break;
                }
                i -= 1;
            }
        }
        if i_lo > 0 {
            for v in sp.iter_mut().take(i_lo) {
                *v = 1.0;
            }
        }
        for i in 0..size {
            self.shape[i] = sh[i] as f32;
            self.speed[i] = sp[i] as f32;
        }
    }

    pub fn at(u: f64) -> usize {
        ((u * (Self::SIZE - 1) as f64 + 0.5) as i32).clamp(0, Self::SIZE as i32 - 1) as usize
    }

    pub fn coef(&self, s: f64, y: f64) -> f64 {
        self.speed[Self::at(s)] as f64 * self.shape[Self::at(2.0 * s - y)] as f64
    }
}

/// The smoothing chain after the gain computer: window minimum, follower, release, boxcars. Feed
/// one gain per sample, get the smoothed gain (the audio is delayed by window() samples).
#[derive(Clone, Debug)]
pub struct GainChain {
    win: usize,
    box_a: usize,
    box_b: usize,
    tables: ReleaseTables,
    c_fall: f64,
    c_rise: f64,
    s: f64,
    y: f64,
    k: f64,
    qv: [f64; CAP],
    qi: [i32; CAP],
    qh: i32,
    qt: i32,
    n0: i32,
    b1: [i64; CAP],
    b2: [i64; CAP],
    sum1: i64,
    sum2: i64,
    p1: usize,
    p2: usize,
}

const CAP: usize = 512;
const FIX: f64 = 1073741824.0; // 2^30

impl Default for GainChain {
    fn default() -> Self {
        Self {
            win: 64,
            box_a: 27,
            box_b: 38,
            tables: ReleaseTables::default(),
            c_fall: 0.0,
            c_rise: 0.0,
            s: 1.0,
            y: 1.0,
            k: 0.0,
            qv: [0.0; CAP],
            qi: [0; CAP],
            qh: 0,
            qt: 0,
            n0: 0,
            b1: [0; CAP],
            b2: [0; CAP],
            sum1: 0,
            sum2: 0,
            p1: 0,
            p2: 0,
        }
    }
}

impl GainChain {
    pub fn prepare(&mut self, sr: f64, release_ms: f64, shape_pow: f64, fast_ms: &[f64; 3], fall_ms: f64, rise_ms: f64) {
        self.win = window_for(sr);
        self.box_a = (self.win as f64 * VOX_BOX_SHARE + 0.5).floor() as usize;
        self.box_b = self.win - self.box_a + 1;
        self.tables.build(sr, release_ms, shape_pow, fast_ms);
        self.c_fall = coef_ms(fall_ms, sr);
        self.c_rise = coef_ms(rise_ms, sr);
        self.reset();
    }

    pub fn reset(&mut self) {
        self.qh = 0;
        self.qt = 0;
        self.n0 = 0;
        self.s = 1.0;
        self.y = 1.0;
        self.k = 0.0;
        let one = FIX as i64;
        self.b1.fill(one);
        self.b2.fill(one * self.box_a as i64);
        self.sum1 = one * self.box_a as i64;
        self.sum2 = one * self.box_a as i64 * self.box_b as i64;
        self.p1 = 0;
        self.p2 = 0;
    }

    pub fn window(&self) -> usize {
        self.win
    }

    /// g: the curve gain this sample (<= 1); post: a factor applied after the release (the gate)
    pub fn next(&mut self, g: f64, post: f64) -> f64 {
        // the minimum over the last `win` gains (monotonic queue)
        while self.qt != self.qh && self.qv[((self.qt - 1) & (CAP as i32 - 1)) as usize] >= g {
            self.qt -= 1;
        }
        self.qv[(self.qt & (CAP as i32 - 1)) as usize] = g;
        self.qi[(self.qt & (CAP as i32 - 1)) as usize] = self.n0;
        self.qt += 1;
        if self.qi[(self.qh & (CAP as i32 - 1)) as usize] <= self.n0 - self.win as i32 {
            self.qh += 1;
        }
        if self.qh >= CAP as i32 {
            self.qh -= CAP as i32;
            self.qt -= CAP as i32;
        }
        self.n0 += 1;
        if self.n0 >= (1 << 30) {
            let mut j = self.qh;
            while j != self.qt {
                self.qi[(j & (CAP as i32 - 1)) as usize] -= 1 << 29;
                j += 1;
            }
            self.n0 -= 1 << 29;
        }
        let mut m = self.qv[(self.qh & (CAP as i32 - 1)) as usize];
        self.s = (self.s - m) * (if m < self.s { self.c_fall } else { self.c_rise }) + m;
        m = m.min(self.s);
        if self.y <= m {
            m += (self.y - m) * self.k;
        }
        self.y = m;
        self.k = self.tables.coef(self.s, self.y);
        // two boxcars (exact running sums in fixed point)
        let gi = ((post * self.y).clamp(0.0, 4.0) * FIX).round() as i64;
        self.sum1 += gi - self.b1[self.p1];
        self.b1[self.p1] = gi;
        self.p1 += 1;
        if self.p1 == self.box_a {
            self.p1 = 0;
        }
        self.sum2 += self.sum1 - self.b2[self.p2];
        self.b2[self.p2] = self.sum1;
        self.p2 += 1;
        if self.p2 == self.box_b {
            self.p2 = 0;
        }
        self.sum2 as f64 / (self.box_a as f64 * self.box_b as f64 * FIX)
    }

    pub fn gain(&self) -> f64 {
        self.y
    }
}

// ---- the one-knob vocal compressor (Renaissance Vox role)
#[derive(Clone, Copy, Debug)]
pub struct VoxSettings {
    pub compression_db: f64, // -36 … 0: the threshold; the make-up follows it
    pub gate_db: f64,        // -80 = off … 0
    pub gate_release_ms: f64,
    pub gain_db: f64, // -36 … 0
}

impl Default for VoxSettings {
    fn default() -> Self {
        Self { compression_db: 0.0, gate_db: -80.0, gate_release_ms: 130.0, gain_db: 0.0 }
    }
}

/// the fitted constants as one set (the lab's fitting driver varies them)
#[derive(Clone, Copy, Debug)]
pub struct VoxFit {
    pub all_pass: [f64; 3],
    pub ceiling: f64,
    pub release_ms: f64,
    pub shape_pow: f64,
    pub fast_ms: [f64; 3],
    pub fall_ms: f64,
    pub rise_ms: f64,
}

impl Default for VoxFit {
    fn default() -> Self {
        Self {
            all_pass: VOX_ALL_PASS,
            ceiling: VOX_CEILING,
            release_ms: VOX_RELEASE_MS,
            shape_pow: VOX_SHAPE_POW,
            fast_ms: VOX_FAST_MS,
            fall_ms: VOX_FOLLOW_FALL_MS,
            rise_ms: VOX_FOLLOW_RISE_MS,
        }
    }
}

#[derive(Clone, Debug)]
pub struct Vox {
    sr: f64,
    win: usize,
    fit: VoxFit,
    chain: GainChain,
    apx: [[f64; 3]; 2],
    apy: [[f64; 3]; 2],
    env: f64,
    dl: [f32; CAP],
    dr: [f32; CAP],
    dp: usize,
    last: f32,
}

impl Default for Vox {
    fn default() -> Self {
        Self::new()
    }
}

impl Vox {
    pub fn new() -> Self {
        Self {
            sr: 48000.0,
            win: 64,
            fit: VoxFit::default(),
            chain: GainChain::default(),
            apx: [[0.0; 3]; 2],
            apy: [[0.0; 3]; 2],
            env: 0.0,
            dl: [0.0; CAP],
            dr: [0.0; CAP],
            dp: 0,
            last: 0.0,
        }
    }

    pub fn prepare_with(&mut self, sample_rate: f64, f: VoxFit) {
        self.sr = sample_rate;
        self.fit = f;
        self.chain.prepare(self.sr, f.release_ms, f.shape_pow, &f.fast_ms, f.fall_ms, f.rise_ms);
        self.win = self.chain.window();
        self.reset();
    }

    pub fn prepare(&mut self, sample_rate: f64) {
        self.prepare_with(sample_rate, VoxFit::default());
    }

    pub fn reset(&mut self) {
        self.chain.reset();
        self.apx = [[0.0; 3]; 2];
        self.apy = [[0.0; 3]; 2];
        self.env = 0.0;
        self.dl.fill(0.0);
        self.dr.fill(0.0);
        self.dp = 0;
        self.last = 0.0;
    }

    pub fn latency(&self) -> usize {
        self.win
    }

    pub fn reduction_db(&self) -> f32 {
        self.last
    }

    pub fn process(&mut self, l: &mut [f32], r: &mut [f32], n: usize, st: &VoxSettings) {
        let t = 10.0f64.powf(st.compression_db.clamp(-36.0, 0.0) / 20.0);
        let gate = st.gate_db > -79.95;
        let gate_k = if gate { 10.0f64.powf(-st.gate_db.clamp(-80.0, 0.0) / 20.0) } else { 0.0 };
        let g_c = coef_ms(st.gate_release_ms.clamp(10.0, 250.0), self.sr);
        let makeup = self.fit.ceiling * 10.0f64.powf(st.gain_db.clamp(-36.0, 0.0) / 20.0) / t;
        let mut min_g = 1.0f64;
        for i in 0..n {
            let mut p = 0.0f64;
            let input = [l[i], r[i]];
            for ch in 0..2 {
                let v = input[ch] as f64;
                let mut m = v.abs();
                for k in 0..3 {
                    let yv = (v - self.apy[ch][k]) * self.fit.all_pass[k] + self.apx[ch][k];
                    self.apx[ch][k] = v;
                    self.apy[ch][k] = yv;
                    m = m.max(yv.abs());
                }
                p = p.max(m);
            }
            self.env = if self.env < p { p } else { p + (self.env - p) * g_c };
            let g = t / (p * (1.0 - t) + t);
            let post = if gate { (1.0f64).min(self.env * gate_k) } else { 1.0 };
            let gain = self.chain.next(g, post);
            min_g = min_g.min(gain);
            let xl = self.dl[self.dp];
            let xr = self.dr[self.dp];
            self.dl[self.dp] = l[i];
            self.dr[self.dp] = r[i];
            self.dp += 1;
            if self.dp == self.win {
                self.dp = 0;
            }
            l[i] = (xl as f64 * gain * makeup) as f32;
            r[i] = (xr as f64 * gain * makeup) as f32;
        }
        self.last = if min_g < 1.0 { (-20.0 * min_g.max(1e-9).log10()) as f32 } else { 0.0 };
    }
}

// ---- the split / wide-band de-esser (Renaissance DeEsser role)
pub const ESS_FOLLOW_FALL_MS: f64 = 15.045;
pub const ESS_FOLLOW_RISE_MS: f64 = 30.027; // its slow follower (fitted)
pub const ESS_RELEASE_MS: f64 = 480.486; // its release shape's longest time (fitted)
pub const ESS_DETECTOR_SHARE: f64 = 0.6001; // the sibilance detector's high-pass: this share of Freq

#[derive(Clone, Copy, Debug)]
pub struct EssSettings {
    pub threshold_db: f64,
    pub range_db: f64,
    pub freq_hz: f64,
    pub q: f64,
    pub band_pass: bool,
    pub wide_band: bool,
    // the reference's hidden values (its state carries them): the absolute / relative corner, the
    // curve, the two envelopes' times
    pub relative_db: f64,
    pub curve: f64,
    pub low_attack_ms: f64,
    pub low_release_ms: f64,
    pub hi_attack_ms: f64,
    pub hi_release_ms: f64,
}

impl Default for EssSettings {
    fn default() -> Self {
        Self {
            threshold_db: -40.0,
            range_db: -16.0,
            freq_hz: 5506.0,
            q: 0.42,
            band_pass: false,
            wide_band: false,
            relative_db: -12.0,
            curve: 0.0,
            low_attack_ms: 24.9,
            low_release_ms: 248.7,
            hi_attack_ms: 0.5,
            hi_release_ms: 1.0,
        }
    }
}

#[derive(Clone, Copy, Debug)]
pub struct EssFit {
    pub fall_ms: f64,
    pub rise_ms: f64,
    pub release_ms: f64,
    pub shape_pow: f64,
    pub fast_ms: [f64; 3],
    pub detector_share: f64,
}

impl Default for EssFit {
    fn default() -> Self {
        Self {
            fall_ms: ESS_FOLLOW_FALL_MS,
            rise_ms: ESS_FOLLOW_RISE_MS,
            release_ms: ESS_RELEASE_MS,
            shape_pow: VOX_SHAPE_POW,
            fast_ms: REN_TABLE_FAST_MS,
            detector_share: ESS_DETECTOR_SHARE,
        }
    }
}

#[derive(Clone, Copy, Debug, Default)]
pub struct Biquad2 {
    pub b0: f64,
    pub b1: f64,
    pub b2: f64,
    pub a1: f64,
    pub a2: f64,
}

impl Biquad2 {
    pub fn new() -> Self {
        Self { b0: 1.0, b1: 0.0, b2: 0.0, a1: 0.0, a2: 0.0 }
    }

    /// z: x1, x2, y1, y2
    pub fn run(&self, x: f64, z: &mut [f64; 4]) -> f64 {
        let y = self.b0 * x + self.b1 * z[0] + self.b2 * z[1] - self.a1 * z[2] - self.a2 * z[3];
        z[1] = z[0];
        z[0] = x;
        z[3] = z[2];
        z[2] = y;
        y
    }
}

#[derive(Clone, Debug)]
pub struct DeEsser {
    sr: f64,
    win: usize,
    fit: EssFit,
    chain: GainChain,
    sec: Biquad2,
    ap: Biquad2,
    det: Biquad2,
    designed: bool,
    d_band: bool,
    d_freq: f64,
    d_q: f64,
    z: [[[f64; 4]; 5]; 2],
    e1: f64,
    e2: f64,
    d_lo: [f64; CAP * 2],
    d_hi: [f64; CAP * 2],
    dp: usize,
    last: f32,
}

impl Default for DeEsser {
    fn default() -> Self {
        Self::new()
    }
}

impl DeEsser {
    pub fn new() -> Self {
        Self {
            sr: 48000.0,
            win: 64,
            fit: EssFit::default(),
            chain: GainChain::default(),
            sec: Biquad2::new(),
            ap: Biquad2::new(),
            det: Biquad2::new(),
            designed: false,
            d_band: false,
            d_freq: 0.0,
            d_q: 0.0,
            z: [[[0.0; 4]; 5]; 2],
            e1: 0.0,
            e2: 0.0,
            d_lo: [0.0; CAP * 2],
            d_hi: [0.0; CAP * 2],
            dp: 0,
            last: 0.0,
        }
    }

    pub fn prepare_with(&mut self, sample_rate: f64, f: EssFit) {
        self.sr = sample_rate;
        self.fit = f;
        self.chain.prepare(self.sr, f.release_ms, f.shape_pow, &f.fast_ms, f.fall_ms, f.rise_ms);
        self.win = self.chain.window();
        self.designed = false;
        self.reset();
    }

    pub fn prepare(&mut self, sample_rate: f64) {
        self.prepare_with(sample_rate, EssFit::default());
    }

    pub fn reset(&mut self) {
        self.chain.reset();
        self.z = [[[0.0; 4]; 5]; 2];
        self.e1 = 0.0;
        self.e2 = 0.0;
        self.d_lo.fill(0.0);
        self.d_hi.fill(0.0);
        self.dp = 0;
        self.last = 0.0;
    }

    pub fn latency(&self) -> usize {
        self.win
    }

    pub fn reduction_db(&self) -> f32 {
        self.last
    }

    pub fn process(&mut self, l: &mut [f32], r: &mut [f32], n: usize, st: &EssSettings) {
        if !self.designed || st.freq_hz != self.d_freq || st.q != self.d_q || st.band_pass != self.d_band {
            self.design(st);
        }
        let u = st.threshold_db.max(st.relative_db);
        let c_abs = 10.0f64.powf(u / 20.0);
        let c_rel = 10.0f64.powf((st.threshold_db - u) / 20.0);
        let floor_g = 10.0f64.powf(st.range_db.min(0.0) / 20.0);
        let k = st.curve.trunc();
        let a1u = coef_ms(st.low_attack_ms, self.sr);
        let a1d = coef_ms(st.low_release_ms, self.sr);
        let a2u = coef_ms(st.hi_attack_ms, self.sr);
        let a2d = coef_ms(st.hi_release_ms, self.sr);
        let mut min_g = 1.0f64;
        for i in 0..n {
            let x = [l[i] as f64, r[i] as f64];
            let mut lo = [0.0f64; 2];
            let mut hi = [0.0f64; 2];
            let mut v_lo = 0.0f64;
            for ch in 0..2 {
                // the crossover: low = the section squared, high = its all-pass minus the low (in phase)
                let s1 = self.sec.run(x[ch], &mut self.z[ch][0]);
                lo[ch] = self.sec.run(s1, &mut self.z[ch][1]);
                hi[ch] = self.ap.run(x[ch], &mut self.z[ch][2]) - lo[ch];
                v_lo = v_lo.max(lo[ch].abs());
            }
            // the sibilance detector on the mid of the high bands
            let mid = 0.5 * (hi[0] + hi[1]);
            let d1 = self.det.run(mid, &mut self.z[0][3]);
            let v_hi = self.det.run(d1, &mut self.z[0][4]).abs();
            self.e1 = (self.e1 - v_lo) * (if self.e1 < v_lo { a1u } else { a1d }) + v_lo;
            self.e2 = (self.e2 - v_hi) * (if self.e2 < v_hi { a2u } else { a2d }) + v_hi;
            let a = (self.e1 + c_abs).min(2.0) * c_rel;
            let b = a.max(self.e2 * (1.0 - a * k) + a * k);
            let g = (a / b).max(floor_g);
            let gain = self.chain.next(g, 1.0);
            min_g = min_g.min(gain);
            for ch in 0..2 {
                let o_lo = self.d_lo[self.dp * 2 + ch];
                let o_hi = self.d_hi[self.dp * 2 + ch];
                self.d_lo[self.dp * 2 + ch] = if st.wide_band { 0.0 } else { lo[ch] };
                self.d_hi[self.dp * 2 + ch] = if st.wide_band { x[ch] } else { hi[ch] };
                let o = (o_lo + gain * o_hi) as f32;
                if ch == 1 {
                    r[i] = o;
                } else {
                    l[i] = o;
                }
            }
            self.dp += 1;
            if self.dp == self.win {
                self.dp = 0;
            }
        }
        self.last = if min_g < 1.0 { (-20.0 * min_g.max(1e-9).log10()) as f32 } else { 0.0 };
    }

    fn design(&mut self, st: &EssSettings) {
        self.designed = true;
        self.d_freq = st.freq_hz;
        self.d_q = st.q;
        self.d_band = st.band_pass;
        const PI: f64 = 3.14159265358979323846;
        let f = st.freq_hz.clamp(20.0, 0.45 * self.sr);
        let q = st.q.max(0.05);
        let t;
        let n0;
        let n1;
        if st.band_pass {
            // a notch section (its square is the band's complement)
            t = 2.0 * (PI * f / self.sr).tan();
            let w = (2.0 / t) * (2.0 / t);
            n0 = w + 1.0;
            n1 = 2.0 - 2.0 * w;
        } else {
            // a low-pass section
            t = (PI * f / self.sr).tan() * (2.0f64).sqrt();
            n0 = 1.0;
            n1 = 2.0;
        }
        let d19 = 2.0 / (q * t);
        let d18 = 4.0 / (t * t);
        let d17 = 1.0 / (d19 + 1.0 + d18);
        self.sec.b0 = n0 * d17;
        self.sec.b2 = n0 * d17;
        self.sec.b1 = n1 * d17;
        self.sec.a1 = (2.0 - 8.0 / (t * t)) * d17;
        self.sec.a2 = (1.0 - d19 + d18) * d17;
        self.ap.b0 = self.sec.a2;
        self.ap.b1 = self.sec.a1;
        self.ap.b2 = 1.0;
        self.ap.a1 = self.sec.a1;
        self.ap.a2 = self.sec.a2;
        // the detector: a second-order Butterworth high-pass at a share of Freq, run twice
        let fd = (st.freq_hz * self.fit.detector_share).clamp(20.0, 0.45 * self.sr);
        let kk = (PI * fd / self.sr).tan();
        let qq = (0.5f64).sqrt();
        let nrm = 1.0 / (1.0 + kk / qq + kk * kk);
        self.det.b0 = nrm;
        self.det.b1 = -2.0 * nrm;
        self.det.b2 = nrm;
        self.det.a1 = 2.0 * (kk * kk - 1.0) * nrm;
        self.det.a2 = (1.0 - kk / qq + kk * kk) * nrm;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn window_is_a_power_of_two_of_at_least_a_millisecond() {
        assert_eq!(window_for(48000.0), 64);
        assert_eq!(window_for(44100.0), 64);
        assert_eq!(window_for(96000.0), 128);
        assert_eq!(window_for(1000.0), 2);
        assert_eq!(window_for(100.0), 2);
    }

    #[test]
    fn release_tables_are_built() {
        let mut t = ReleaseTables::default();
        t.build(48000.0, VOX_RELEASE_MS, VOX_SHAPE_POW, &VOX_FAST_MS);
        assert!(t.shape.iter().all(|v| v.is_finite() && *v >= 0.0 && *v <= 1.0));
        assert!(t.speed.iter().all(|v| v.is_finite() && *v >= 0.0));
        // a longer shape index (smaller u) releases more slowly: higher coefficient
        assert!(t.shape[0] > t.shape[255]);
        let c = t.coef(0.9, 0.8);
        assert!(c.is_finite() && c >= 0.0 && c <= 1.0);
    }

    #[test]
    fn gain_chain_is_unity_in_steady_state() {
        let mut c = GainChain::default();
        c.prepare(48000.0, VOX_RELEASE_MS, VOX_SHAPE_POW, &VOX_FAST_MS, VOX_FOLLOW_FALL_MS, VOX_FOLLOW_RISE_MS);
        assert_eq!(c.window(), 64);
        let mut last = 0.0;
        for _ in 0..10000 {
            last = c.next(1.0, 1.0);
        }
        assert!((last - 1.0).abs() < 1e-6, "last = {last}");
        assert!((c.gain() - 1.0).abs() < 1e-9);
    }

    #[test]
    fn gain_chain_reduces_and_recovers() {
        let mut c = GainChain::default();
        c.prepare(48000.0, VOX_RELEASE_MS, VOX_SHAPE_POW, &VOX_FAST_MS, VOX_FOLLOW_FALL_MS, VOX_FOLLOW_RISE_MS);
        let mut low = 1.0f64;
        for _ in 0..2000 {
            low = low.min(c.next(0.25, 1.0));
        }
        assert!(low < 0.5, "low = {low}");
        for _ in 0..200000 {
            c.next(1.0, 1.0);
        }
        assert!(c.gain() > 0.99, "gain = {}", c.gain());
    }

    #[test]
    fn gain_chain_is_deterministic() {
        let run = || {
            let mut c = GainChain::default();
            c.prepare(44100.0, VOX_RELEASE_MS, VOX_SHAPE_POW, &VOX_FAST_MS, VOX_FOLLOW_FALL_MS, VOX_FOLLOW_RISE_MS);
            let mut out = Vec::new();
            for i in 0..1000 {
                out.push(c.next(if i % 100 < 20 { 0.3 } else { 1.0 }, 1.0));
            }
            out
        };
        assert_eq!(run(), run());
    }

    #[test]
    fn vox_delays_by_its_window_and_is_finite() {
        let mut v = Vox::new();
        v.prepare(48000.0);
        assert_eq!(v.latency(), 64);
        let n = 4000;
        let mut l: Vec<f32> = (0..n).map(|i| 0.5 * ((i as f32) * 0.05).sin()).collect();
        let mut r = l.clone();
        let st = VoxSettings::default();
        v.process(&mut l, &mut r, n, &st);
        assert!(l.iter().all(|x| x.is_finite()) && r.iter().all(|x| x.is_finite()));
        // the first `latency` samples come out silent (the delay line starts empty)
        assert!(l[..64].iter().all(|x| *x == 0.0));
        // with no compression and the default make-up, the delayed signal comes back
        assert!(l[64..2000].iter().any(|x| x.abs() > 0.1));
        assert_eq!(v.reduction_db(), 0.0);
    }

    #[test]
    fn vox_compresses_a_loud_signal() {
        let mut v = Vox::new();
        v.prepare(48000.0);
        let n = 20000;
        let mut l: Vec<f32> = (0..n).map(|i| 0.8 * ((i as f32) * 0.05).sin()).collect();
        let mut r = l.clone();
        let st = VoxSettings { compression_db: -24.0, ..Default::default() };
        v.process(&mut l, &mut r, n, &st);
        assert!(v.reduction_db() > 1.0, "reduction = {}", v.reduction_db());
    }

    #[test]
    fn de_esser_reduces_sibilance() {
        let mut d = DeEsser::new();
        d.prepare(48000.0);
        assert_eq!(d.latency(), 64);
        let n = 20000;
        // a strong high-frequency (sibilant) tone
        let mut l: Vec<f32> = (0..n).map(|i| 0.6 * ((i as f32) * 0.9).sin()).collect();
        let mut r = l.clone();
        let st = EssSettings { threshold_db: -40.0, ..Default::default() };
        d.process(&mut l, &mut r, n, &st);
        assert!(l.iter().all(|x| x.is_finite()));
        assert!(d.reduction_db() > 0.0, "reduction = {}", d.reduction_db());
    }

    #[test]
    fn de_esser_is_transparent_on_a_low_tone() {
        let mut d = DeEsser::new();
        d.prepare(48000.0);
        let n = 20000;
        let mut l: Vec<f32> = (0..n).map(|i| 0.2 * ((i as f32) * 0.02).sin()).collect();
        let mut r = l.clone();
        let st = EssSettings { threshold_db: -40.0, ..Default::default() };
        d.process(&mut l, &mut r, n, &st);
        assert!(d.reduction_db() < 1.0, "reduction = {}", d.reduction_db());
    }

    #[test]
    fn de_esser_wide_band_mode_is_finite() {
        let mut d = DeEsser::new();
        d.prepare(44100.0);
        let n = 5000;
        let mut l: Vec<f32> = (0..n).map(|i| 0.3 * ((i as f32) * 0.4).sin()).collect();
        let mut r = l.clone();
        let st = EssSettings { wide_band: true, band_pass: true, q: 1.2, freq_hz: 3000.0, ..Default::default() };
        d.process(&mut l, &mut r, n, &st);
        assert!(l.iter().all(|x| x.is_finite()));
    }
}
