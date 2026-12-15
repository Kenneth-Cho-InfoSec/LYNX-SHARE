//! Port of `src/core/ChorusFx.{h,cpp}`.
//!
//! FL Studio's chorus family as LYNX mixer effects: Fruity Chorus, Hyper Chorus and Vintage
//! Chorus. The engines run in the SSE modes the plug-ins set (flush-to-zero +
//! denormals-are-zero, and round toward zero for the Hyper Chorus's parameter changes), so the
//! output matches the C++ bit for bit on x86-64.
//!
//! The FL import glue is ported as its pure parts: `chorus_from_fl` returns the
//! chorus kind and slot parameters for an FL plugin name and saved state (the
//! `EffectSlot` construction itself belongs with the engine crate's song model),
//! and `number_chorus_instances` numbers Hyper/Vintage instance states over a
//! minimal slot view mirroring the song's mixer chains.

use std::any::Any;
use std::sync::OnceLock;

use lynx_dsp::effects::{Effect, EffectInfo, EffectParamInfo, EffectParams};

/// the song's ticks per quarter note (`BandFormat.h`)
pub const PPQ: i32 = 960;

fn i32_at(d: &[u8], o: usize) -> i32 {
    i32::from_le_bytes([d[o], d[o + 1], d[o + 2], d[o + 3]])
}

fn norm(raw: i32, lo: i32, hi: i32) -> f32 {
    (((raw - lo) as f32) / ((hi - lo) as f32)).clamp(0.0, 1.0)
}

fn raw_from(v01: f32, lo: i32, hi: i32) -> i32 {
    lo + ((v01.clamp(0.0, 1.0) as f64) * (hi - lo) as f64).round() as i32
}

/// FL's control value: (raw - min) * (1 / (max - min)) in double, clamped, as float
fn fl_value(raw: i32, lo: i32, hi: i32) -> f32 {
    (((raw - lo) as f64) * (1.0 / (hi - lo) as f64)).clamp(0.0, 1.0) as f32
}

fn trunc_i(v: f64) -> i32 {
    v as i32
}

use crate::sse_mode::{sqrt_f, CsrMode};

// ================================================================================= Fruity Chorus

pub mod fruitychorusfx {
    use super::*;

    pub const PARAMS: usize = 12;
    pub type State = [i32; PARAMS];
    pub const DEFAULTS: State = [512, 2250, 341, 1500, 2500, 3500, 23, 0, 0, 0, 2500, 0];
    pub const RAW_MAX: State = [1024, 5000, 1024, 5000, 5000, 5000, 1024, 1024, 1024, 100, 5000, 1024];

    const LINE_SIZE: usize = 4096;
    const LINE_MASK: usize = LINE_SIZE - 1;

    /// the four LFO tables: parabola, its cube, the three-partial sine, its cube; 0..32766
    struct Tables {
        t: [[i32; 4096]; 4],
    }

    fn tables() -> &'static Tables {
        static TABLES: OnceLock<Tables> = OnceLock::new();
        TABLES.get_or_init(|| {
            let mut t = [[0i32; 4096]; 4];
            let value = |v: f32| trunc_i(((v + 1.0) * 16383.0) as f64);
            let norm3 = 3.0 / (2.0f64.sqrt() * 2.0 + 1.0);
            for i in 0..4096 {
                let f = (i as f64 / 2048.0) as f32;
                let p = if 1.0f64 > f as f64 { (f * 4.0) * (1.0 - f) } else { ((f - 1.0) * -4.0) * (2.0 - f) };
                t[0][i] = value(p);
                t[1][i] = value((p * p) * p);
                let fd = f as f64;
                let s = (fd * 3.1415).sin()
                    + ((fd * 9.4245).sin() + (fd * 6.283).sin()) * 0.3333333333333333;
                let sf = (s * norm3) as f32;
                t[2][i] = value(sf);
                t[3][i] = value((sf * sf) * sf);
            }
            Tables { t }
        })
    }

    #[derive(Clone, Debug)]
    pub struct Engine {
        raw: State,
        x: [f32; PARAMS],
        fs: i32,
        phase: [u32; 3],
        inc: [u32; 3],
        wave: [i32; 3],
        stereo: i32,
        delay: i32,
        depth: i32,
        lp_line: bool,
        wet_only: bool,
        a: f32,
        b: f32,
        st: [f32; 2],
        prev: [f32; 2],
        line: [Vec<f32>; 2],
        w: usize,
    }

    impl Default for Engine {
        fn default() -> Self {
            Self {
                raw: DEFAULTS,
                x: [0.0; PARAMS],
                fs: 44100,
                phase: [0; 3],
                inc: [0; 3],
                wave: [0; 3],
                stereo: 0,
                delay: 0,
                depth: 0,
                lp_line: false,
                wet_only: false,
                a: 0.0,
                b: 0.0,
                st: [0.0; 2],
                prev: [0.0; 2],
                line: [vec![0.0; LINE_SIZE], vec![0.0; LINE_SIZE]],
                w: 0,
            }
        }
    }

    impl Engine {
        pub fn new() -> Self {
            let mut e = Self::default();
            e.load(&DEFAULTS);
            e.reset(0, 0, 0);
            e
        }

        pub fn set_rate(&mut self, sample_rate: i32) {
            self.fs = sample_rate.max(1);
        }

        fn cutoff(&mut self) {
            let note = 127.0 * self.x[10] as f64;
            let mut f = (2.0f64.powf((note - 69.0) / 12.0) * 440.0) as f32 as f64;
            if self.fs as f64 / 4.1 < f {
                f = self.fs as f64 / 4.1;
            }
            let om = (f / self.fs as f64) * 6.283184;
            self.a = ((1.0 - om.sin()) / om.cos()) as f32;
            self.b = ((1.0 - self.a) as f64 * 0.5) as f32;
        }

        fn set(&mut self, k: usize, r: i32) {
            self.raw[k] = r;
            let v = fl_value(r, 0, RAW_MAX[k]);
            self.x[k] = v;
            match k {
                0 => self.delay = trunc_i((v as f64 * 29.95 + 0.05) * self.fs as f64 * 4.096),
                1 => self.depth = trunc_i(((v * 5.0) * self.fs as f32) as f64 * 4.096 / 64.0),
                2 => self.stereo = trunc_i((v * 4096.0) as f64 * 0.5) - 1,
                3 | 4 | 5 => {
                    self.inc[k - 3] = trunc_i((((v * v) * 83886080.0) / self.fs as f32) as f64) as u32
                }
                6 | 7 | 8 => self.wave[k - 6] = trunc_i((v * 3.0) as f64).clamp(0, 3),
                9 => self.lp_line = 0.25 < v as f64,
                10 => self.cutoff(),
                11 => self.wet_only = 0.25 < v as f64,
                _ => {}
            }
        }

        pub fn set_param(&mut self, index: i32, raw: i32) {
            if (0..PARAMS as i32).contains(&index) {
                self.set(index as usize, raw);
            }
        }

        pub fn load(&mut self, s: &State) {
            for (i, raw) in s.iter().enumerate() {
                self.set(i, *raw);
            }
        }

        pub fn reset(&mut self, p1: u32, p2: u32, p3: u32) {
            self.st = [0.0; 2];
            self.prev = [0.0; 2];
            self.line[0].fill(0.0);
            self.line[1].fill(0.0);
            self.w = 0;
            self.phase = [p1, p2, p3];
        }

        pub fn param(&self, index: usize) -> i32 {
            self.raw[index]
        }

        /// interleaved stereo; `input` may equal the output
        pub fn render(&mut self, input: &[f32], output: &mut [f32], n: usize) {
            let _mode = CsrMode::new(0x8040);
            let tab = tables();
            for i in 0..n {
                let xin = [
                    (input[2 * i] as f64 * 0.7) as f32,
                    (input[2 * i + 1] as f64 * 0.7) as f32,
                ];
                let mut off = [[0u32; 2]; 3];
                for v in 0..3 {
                    let t = &tab.t[self.wave[v] as usize];
                    let j = ((self.phase[v] >> 12) & 0xfff) as usize;
                    let ll = t[j] as u32;
                    let lr = t[((j as u32).wrapping_add(self.stereo as u32) & 0xfff) as usize] as u32;
                    off[v][0] = (ll * self.depth as u32) >> 9;
                    off[v][1] = (lr * self.depth as u32) >> 9;
                }
                for v in 0..3 {
                    self.phase[v] = self.phase[v].wrapping_add(self.inc[v]);
                }
                for c in 0..2 {
                    self.st[c] = self.b * (xin[c] + self.prev[c]) + self.a * self.st[c];
                    self.prev[c] = xin[c];
                    self.line[c][self.w] = if self.lp_line { self.st[c] } else { xin[c] - self.st[c] };
                }
                let base = ((self.w * 4096) as i32 - self.delay) as u32;
                let mut sum = [0.0f32; 2];
                for c in 0..2 {
                    let l = &self.line[c];
                    let mut acc = 0.0f32;
                    for v in 0..3 {
                        let u = base.wrapping_sub(off[v][c]);
                        let j = ((u >> 12) & 0xfff) as usize;
                        let fr = (u & 0xfff) as f64;
                        let dlt = l[(j + 1) & 0xfff] - l[j];
                        let val = (l[j] as f64 + (dlt as f64 * fr) * 0.000244140625) as f32;
                        acc = if v == 0 { val } else { acc + val };
                    }
                    sum[c] = acc;
                }
                self.w = (self.w + 1) & LINE_MASK;
                for c in 0..2 {
                    let o = (sum[c] as f64 * 0.6) as f32;
                    output[2 * i + c] = if self.wet_only { o } else { o + xin[c] };
                }
            }
            for s in self.st.iter_mut() {
                if (*s as f64).abs() < 1e-11 {
                    *s = 0.0;
                }
            }
        }
    }

    pub fn parse(state: &[u8]) -> Option<State> {
        if state.len() < 4 + 4 * PARAMS || i32_at(state, 0) > 1 {
            return None;
        }
        let mut s = [0i32; PARAMS];
        for (i, v) in s.iter_mut().enumerate() {
            *v = i32_at(state, 4 + 4 * i);
        }
        Some(s)
    }

    pub fn to_params(s: &State, p: &mut [f32]) {
        for i in 0..PARAMS {
            p[i] = norm(s[i], 0, RAW_MAX[i]);
        }
    }

    pub fn from_params(p: &[f32]) -> State {
        let mut s = [0i32; PARAMS];
        for (i, v) in s.iter_mut().enumerate() {
            *v = raw_from(p[i], 0, RAW_MAX[i]);
        }
        s
    }

    pub fn param_name(param: usize) -> &'static str {
        const NAMES: [&str; PARAMS] = [
            "Delay", "Depth", "Stereo", "LFO 1 freq", "LFO 2 freq", "LFO 3 freq", "LFO 1 wave",
            "LFO 2 wave", "LFO 3 wave", "Cross type", "Cross cutoff", "Wet only",
        ];
        NAMES.get(param).copied().unwrap_or("")
    }

    pub fn param_text(param: usize, value01: f32) -> String {
        let p = param.min(PARAMS - 1);
        let raw = raw_from(value01, 0, RAW_MAX[p]);
        let x = raw as f64 / RAW_MAX[p] as f64;
        match p {
            0 => format!("{:.2} ms", x * 29.95 + 0.05),
            1 => format!("{:.2} ms", x * 5.0 * 4.096 / 64.0 * 32766.0 / 512.0),
            3 | 4 | 5 => format!("{:.3} Hz", x * x * 5.0),
            6 | 7 | 8 => {
                const WAVES: [&str; 4] = ["parabola", "sharp", "sine", "sharp sine"];
                WAVES[((x * 3.0) as i32).clamp(0, 3) as usize].into()
            }
            9 => if x > 0.25 { "low" } else { "high" }.into(),
            10 => format!("{:.0} Hz", 440.0 * 2.0f64.powf((127.0 * x - 69.0) / 12.0)),
            11 => if x > 0.25 { "on" } else { "off" }.into(),
            _ => format!("{}%", (100.0 * x).round() as i32),
        }
    }

    pub struct FruityChorusEffect {
        engine: Engine,
        buf: [f32; 1024],
    }

    impl Default for FruityChorusEffect {
        fn default() -> Self {
            Self { engine: Engine::default(), buf: [0.0; 1024] }
        }
    }

    impl Effect for FruityChorusEffect {
        fn prepare(&mut self, sample_rate: f64) {
            self.engine.set_rate(sample_rate.round() as i32);
            let raw = self.engine.raw;
            self.engine.load(&raw);
        }
        fn reset(&mut self) {
            self.engine.reset(0, 0, 0);
        }
        fn process(&mut self, left: &mut [f32], right: &mut [f32], n: usize, params: &EffectParams, _bpm: f64) {
            let s = from_params(params);
            for i in 0..PARAMS {
                if s[i] != self.engine.param(i) {
                    self.engine.set_param(i as i32, s[i]);
                }
            }
            let mut o = 0;
            while o < n {
                let m = 512.min(n - o);
                for i in 0..m {
                    self.buf[2 * i] = left[o + i];
                    self.buf[2 * i + 1] = right[o + i];
                }
                let buf = self.buf;
                self.engine.render(&buf, &mut self.buf, m);
                for i in 0..m {
                    left[o + i] = self.buf[2 * i];
                    right[o + i] = self.buf[2 * i + 1];
                }
                o += m;
            }
        }
        fn as_any(&self) -> &dyn Any {
            self
        }
        fn as_any_mut(&mut self) -> &mut dyn Any {
            self
        }
    }

    pub fn make() -> Box<dyn Effect> {
        let mut e = FruityChorusEffect::default();
        e.engine = Engine::new();
        Box::new(e)
    }

    pub fn info() -> EffectInfo {
        EffectInfo {
            name: "Fruity Chorus",
            params: (0..PARAMS)
                .map(|k| EffectParamInfo { name: param_name(k), default_value: norm(DEFAULTS[k], 0, RAW_MAX[k]) })
                .collect(),
        }
    }
}

// ================================================================================== Hyper Chorus

pub mod hyperchorusfx {
    use super::*;

    pub const PARAMS: usize = 11;
    pub type State = [i32; PARAMS];
    pub const DEFAULTS: State = [400, 500, 400, 400, 300, 300, 0, 22000, 120, 500, 100];
    pub const RAW_MIN: State = [0, 0, 0, 0, 0, 0, 0, 7140, 120, 0, 0];
    pub const RAW_MAX: State = [1000, 1000, 1000, 1000, 1000, 1000, 1, 22000, 10900, 1000, 1000];

    fn bits_f(u: u32) -> f32 {
        f32::from_bits(u)
    }

    // -- the engine's math library -----------------------------------------------------------

    fn crt_sin(x: f64) -> f64 {
        let ax = x.abs();
        let mut k = ax * 0.3183098861837907;
        k += 6755399441055744.0;
        let parity = k.to_bits() << 63;
        let n = k - 6755399441055744.0;
        let p1 = n * 3.141592502593994;
        let p2 = n * 1.5099578831723193e-07;
        let p3 = n * 1.078060505991553e-14;
        let p4 = n * 6.564007085747001e-22;
        let mut r = ax - p1;
        r -= p2;
        r -= p3;
        r -= p4;
        let r2 = r * r;
        r = f64::from_bits(r.to_bits() ^ parity);
        let mut q = -7.373344533110665e-13 * r2 + 1.6048095404959637e-10;
        q = q * r2 + -2.505188027386288e-08;
        q = q * r2 + 2.7557316600552628e-06;
        q = q * r2 + -0.00019841269825056256;
        q = q * r2 + 0.008333333333285542;
        q = q * r2 + -0.16666666666666186;
        let t = (r2 * q) * r;
        f64::from_bits((r + t).to_bits() ^ (x.to_bits() & 0x8000_0000_0000_0000))
    }

    fn crt_sin_cos(x: f64) -> (f64, f64) {
        let ax = x.abs();
        if ax < 7.450580596923828e-09 {
            return (x, 1.0 - (ax * ax) * 0.5);
        }
        (crt_sin(x), crt_sin(ax + 1.5707963267948966))
    }

    /// 2^(j/64), correctly rounded
    const EXP2_TABLE: [u64; 64] = [
        0x3ff0000000000000, 0x3ff02c9a3e778061, 0x3ff059b0d3158574, 0x3ff0874518759bc8,
        0x3ff0b5586cf9890f, 0x3ff0e3ec32d3d1a2, 0x3ff11301d0125b51, 0x3ff1429aaea92de0,
        0x3ff172b83c7d517b, 0x3ff1a35beb6fcb75, 0x3ff1d4873168b9aa, 0x3ff2063b88628cd6,
        0x3ff2387a6e756238, 0x3ff26b4565e27cdd, 0x3ff29e9df51fdee1, 0x3ff2d285a6e4030b,
        0x3ff306fe0a31b715, 0x3ff33c08b26416ff, 0x3ff371a7373aa9cb, 0x3ff3a7db34e59ff7,
        0x3ff3dea64c123422, 0x3ff4160a21f72e2a, 0x3ff44e086061892d, 0x3ff486a2b5c13cd0,
        0x3ff4bfdad5362a27, 0x3ff4f9b2769d2ca7, 0x3ff5342b569d4f82, 0x3ff56f4736b527da,
        0x3ff5ab07dd485429, 0x3ff5e76f15ad2148, 0x3ff6247eb03a5585, 0x3ff6623882552225,
        0x3ff6a09e667f3bcd, 0x3ff6dfb23c651a2f, 0x3ff71f75e8ec5f74, 0x3ff75feb564267c9,
        0x3ff7a11473eb0187, 0x3ff7e2f336cf4e62, 0x3ff82589994cce13, 0x3ff868d99b4492ed,
        0x3ff8ace5422aa0db, 0x3ff8f1ae99157736, 0x3ff93737b0cdc5e5, 0x3ff97d829fde4e50,
        0x3ff9c49182a3f090, 0x3ffa0c667b5de565, 0x3ffa5503b23e255d, 0x3ffa9e6b5579fdbf,
        0x3ffae89f995ad3ad, 0x3ffb33a2b84f15fb, 0x3ffb7f76f2fb5e47, 0x3ffbcc1e904bc1d2,
        0x3ffc199bdd85529c, 0x3ffc67f12e57d14b, 0x3ffcb720dcef9069, 0x3ffd072d4a07897c,
        0x3ffd5818dcfba487, 0x3ffda9e603db3285, 0x3ffdfc97337b9b5f, 0x3ffe502ee78b3ff6,
        0x3ffea4afa2a490da, 0x3ffefa1bee615a27, 0x3fff50765b6e4540, 0x3fffa7c1819e90d8,
    ];

    /// double -> int32 in the current rounding mode (the library's cvtpd2dq)
    #[cfg(target_arch = "x86_64")]
    fn round_current(v: f64) -> i32 {
        use std::arch::x86_64::*;
        unsafe { _mm_cvtsd_si32(_mm_set_sd(v)) }
    }

    #[cfg(not(target_arch = "x86_64"))]
    fn round_current(v: f64) -> i32 {
        v.round_ties_even() as i32
    }

    /// powf(2, e) for 0 <= e < 128
    fn crt_pow2f(e: f32) -> f32 {
        let t = e as f64 * 0.6931471805599453;
        let n = round_current(t * 92.33248261689366);
        let r = t - n as f64 * 0.010830424696249145;
        let q = (r * r) * ((r * 0.16666666666666666) + 0.5) + r;
        let tt = f64::from_bits(EXP2_TABLE[(n & 63) as usize]);
        let v = q * tt + tt;
        f64::from_bits(v.to_bits().wrapping_add(((n >> 6) as i64 as u64) << 52)) as f32
    }

    /// per voice of a chorus core: delay range (ms), modulation rate range (Hz), modulation amount
    /// range, movement speed range (Hz); the first core's four voices, then the ArachnaChor core's
    const VOICE_TABLE: [[f32; 8]; 8] = [
        [2.0, 6.0, 1.5, 2.47, 20.0, 80.0, 0.33, 3.56],
        [3.5, 8.25, 1.57, 3.41, 20.0, 80.0, 0.29, 2.66],
        [6.5, 10.0, 0.38, 3.64, 20.0, 80.0, 0.26, 3.78],
        [5.0, 12.8, 1.29, 3.68, 20.0, 80.0, 0.14, 2.98],
        [7.1, 16.6, 3.41, 5.03, 20.0, 80.0, 0.44, 5.06],
        [9.1, 15.1, 2.47, 5.37, 20.0, 80.0, 0.66, 8.08],
        [8.3, 16.8, 3.01, 6.02, 20.0, 80.0, 0.93, 6.02],
        [9.6, 17.7, 3.3, 6.5, 20.0, 80.0, 0.41, 10.22],
    ];

    fn voice_gain() -> f32 {
        bits_f(0x3FB50BF3)
    }

    fn rand_step(s: u32) -> u32 {
        s.wrapping_mul(214013).wrapping_add(2531011)
    }

    #[derive(Clone)]
    struct Core {
        o: [f32; 8], // voice outputs: left voices 0..3, right voices 4..7
        d: [f32; 4],
        fb: [f32; 4],
        amt: [f32; 4],
        ph_m: [f32; 4],
        inc_m: [f32; 4],
        phd: [f32; 4],
        ph_v: [f32; 4],
        inc_v: [f32; 4],
        mv: [f32; 4],
        line: Vec<f32>,
        w: u16,
        fs: f64,
        first: usize,
    }

    impl Core {
        fn new() -> Self {
            Self {
                o: [0.0; 8],
                d: [0.0; 4],
                fb: [0.0; 4],
                amt: [0.0; 4],
                ph_m: [0.0; 4],
                inc_m: [0.0; 4],
                phd: [0.0; 4],
                ph_v: [0.0; 4],
                inc_v: [0.0; 4],
                mv: [0.0; 4],
                line: vec![0.0; 8 * 65536],
                w: 0,
                fs: 44100.0,
                first: 0,
            }
        }

        fn set(&mut self, k: i32, x: f32) {
            for l in 0..4 {
                let t = &VOICE_TABLE[self.first + l];
                match k {
                    0 => self.d[l] = (((t[1] - t[0]) * x + t[0]) * 0.001) * self.fs as f32,
                    1 => self.fb[l] = x * 0.7,
                    2 => self.inc_m[l] = ((t[3] - t[2]) * x + t[2]) / self.fs as f32,
                    3 => {
                        let v = (t[5] - t[4]) * x + t[4];
                        self.amt[l] = (v * v) * bits_f(0x3851B717); // 5e-5
                    }
                    4 => self.mv[l] = x * bits_f(0x3EFF7CEE), // 0.499
                    5 => self.inc_v[l] = ((t[7] - t[6]) * x + t[6]) / self.fs as f32,
                    10 => self.phd[l] = ((x * x) * x) * 0.25,
                    _ => {}
                }
            }
        }

        fn shape(t: f32) -> f32 {
            let a = if t < 1.0 { t } else { 1.0 };
            let b = (if t > 1.0 { t } else { 1.0 }) - 1.0;
            (a - a * a) - (b - b * b)
        }

        fn frac(v: f32) -> f32 {
            v - (v as i32) as f32
        }

        fn tap(s: &[f32], w: u16, delay: f32) -> f32 {
            let i = w.wrapping_sub((delay as i32) as u16);
            let y0 = s[i as usize];
            let y1 = s[i.wrapping_sub(1) as usize];
            let y2 = s[i.wrapping_sub(2) as usize];
            let y3 = s[i.wrapping_sub(3) as usize];
            let c = (y2 - y0) * 0.5;
            let e = (y3 - y1) * 0.5;
            let a = y1 - y2;
            let b = a + c;
            let dd = e + (b + a);
            let f = delay - (delay as i32) as f32;
            ((((f * dd) - (dd + b)) * f) + c) * f + y1
        }

        fn process(&mut self, in_l: f32, in_r: f32) {
            let mut dl = [0.0f32; 4];
            let mut dr = [0.0f32; 4];
            let mut m = [0.0f32; 4];
            for l in 0..4 {
                let pr = Self::frac(self.ph_m[l] + self.phd[l]);
                m[l] = ((Self::shape(self.ph_v[l] + self.ph_v[l]) * 4.0) * self.mv[l]) + 0.5;
                let da = self.d[l] * self.amt[l];
                dl[l] = ((Self::shape(self.ph_m[l] + self.ph_m[l]) * 4.0) * da) + self.d[l];
                dr[l] = ((Self::shape(pr + pr) * 4.0) * da) + self.d[l];
            }
            for l in 0..4 {
                self.line[l * 65536 + self.w as usize] =
                    (sqrt_f(1.0 - m[l]) * voice_gain()) * in_l + self.fb[l] * self.o[l];
            }
            for l in 0..4 {
                self.o[l] = Self::tap(&self.line[l * 65536..(l + 1) * 65536], self.w, dl[l]);
            }
            for l in 0..4 {
                self.line[(4 + l) * 65536 + self.w as usize] =
                    (sqrt_f(m[l]) * voice_gain()) * in_r + self.o[4 + l] * self.fb[l];
            }
            for l in 0..4 {
                self.o[4 + l] = Self::tap(&self.line[(4 + l) * 65536..(5 + l) * 65536], self.w, dr[l]);
            }
            self.w = self.w.wrapping_add(1);
            for l in 0..4 {
                self.ph_m[l] = Self::frac(self.inc_m[l] + self.ph_m[l]);
                self.ph_v[l] = Self::frac(self.inc_v[l] + self.ph_v[l]);
            }
        }

        fn clear(&mut self) {
            self.o = [0.0; 8];
            self.w = 0;
            self.line.fill(0.0);
        }
    }

    /// RBJ low-/high-pass with alpha = sin w; designed in double, stored as float in the current mode
    fn design(high_pass: bool, f: f64, fs: f64, c: &mut [f32; 5]) {
        let om = (f * 6.283185307179586) * (1.0 / fs);
        let (s, cc) = crt_sin_cos(om);
        let inv = 1.0 / (s + 1.0);
        let h = if high_pass { (cc + 1.0) * 0.5 } else { (1.0 - cc) * 0.5 };
        let m = if high_pass { -(cc + 1.0) } else { 1.0 - cc };
        c[0] = (inv * h) as f32;
        c[1] = (inv * m) as f32;
        c[2] = (inv * h) as f32;
        c[3] = -(inv * (cc * -2.0)) as f32;
        c[4] = -(inv * (1.0 - s)) as f32;
    }

    #[derive(Clone)]
    struct Biquad {
        c: [f32; 5],
        y1: [f32; 2],
        y2: [f32; 2],
        x1: [f32; 2],
        x2: [f32; 2],
    }

    impl Biquad {
        fn new() -> Self {
            Self { c: [0.0; 5], y1: [0.0; 2], y2: [0.0; 2], x1: [0.0; 2], x2: [0.0; 2] }
        }
        fn run(&mut self, ch: usize, x: f32) -> f32 {
            let y = ((self.c[3] * self.y1[ch] + self.c[4] * self.y2[ch]) + self.c[2] * self.x2[ch])
                + (self.c[1] * self.x1[ch] + self.c[0] * x);
            self.x2[ch] = self.x1[ch];
            self.x1[ch] = x;
            self.y2[ch] = self.y1[ch];
            self.y1[ch] = y;
            y
        }
        fn clear(&mut self) {
            for ch in 0..2 {
                self.y1[ch] = 0.0;
                self.y2[ch] = 0.0;
                self.x1[ch] = 0.0;
                self.x2[ch] = 0.0;
            }
        }
    }

    struct Pending {
        id: i32,
        cur: f32,
        target: f32,
    }

    struct Impl {
        core: [Core; 2],
        value: [f32; PARAMS],
        pending: Vec<Pending>,
        smooth: f32,
        arachna: bool,
        fs: f64,
        fade: i32,
        fade_len: i32,
        fade_step: f32,
        dry: f32,
        wet: f32,
        lp: Biquad,
        hp: Biquad,
    }

    impl Impl {
        fn new(instance: i32) -> Self {
            let mut core = [Core::new(), Core::new()];
            core[1].first = 4;
            let mut s: u32 = 1;
            for _ in 0..16 * instance.max(0) {
                s = rand_step(s);
            }
            let mut next = || {
                s = rand_step(s);
                let f = ((s >> 16) & 0x7fff) as i32 as f64 * 3.051850947599719e-05;
                (f as f32).clamp(0.0, 1.0)
            };
            for c in core.iter_mut() {
                for p in c.ph_m.iter_mut() {
                    *p = next();
                }
                for p in c.ph_v.iter_mut() {
                    *p = next();
                }
            }
            Self {
                core,
                value: [0.4, 0.5, 0.4, 0.4, 0.3, 0.3, 0.0, 1.0, 0.0, 0.5, 0.1],
                pending: Vec::with_capacity(32),
                smooth: 1.0,
                arachna: false,
                fs: 44100.0,
                fade: 0,
                fade_len: 441,
                fade_step: 0.0,
                dry: 1.0,
                wet: 0.0,
                lp: Biquad::new(),
                hp: Biquad::new(),
            }
        }

        fn apply(&mut self, k: i32, x: f32) {
            match k {
                6 => self.arachna = x >= 0.5,
                7 => design(false, (crt_pow2f(bits_f(0x409E4102) * x) * 714.0) as f64, self.fs, &mut self.lp.c),
                8 => design(true, (crt_pow2f(bits_f(0x40D02A30) * x) * 12.0) as f64, self.fs, &mut self.hp.c),
                9 => {
                    let g;
                    if x >= 0.5 {
                        let t = 1.0 - (((x - 0.5) + x) - 0.5);
                        g = 1.0 - (t * t) * 0.5;
                    } else {
                        g = ((x + x) * (x + x)) * 0.5;
                    }
                    self.wet = sqrt_f(g);
                    self.dry = sqrt_f(1.0 - g);
                }
                _ => {
                    self.core[0].set(k, x);
                    self.core[1].set(k, x);
                }
            }
        }

        fn set_rate(&mut self, rate: f64) {
            self.fs = rate as f32 as f64;
            self.fade_len = (self.fs * 0.01) as i32;
            self.fade_step = 1.0 / self.fade_len as f32;
            self.core[0].fs = self.fs;
            self.core[1].fs = self.fs;
            self.smooth = (1.0 - 0.09999999999999998f64.powf(1.0 / (self.fs * 0.05))) as f32;
        }

        fn set_param(&mut self, k: i32, x: f32) {
            self.value[k as usize] = x;
            for p in self.pending.iter_mut() {
                if p.id == k {
                    p.target = x;
                    return;
                }
            }
            self.pending.push(Pending { id: k, cur: self.value[k as usize], target: x });
        }

        fn hp_fade(&mut self, ch: usize, x: f32) -> f32 {
            let y = self.hp.run(ch, x);
            let f = self.fade as f32 * self.fade_step;
            x * (1.0 - f) + y * f
        }

        fn render(&mut self, input: &[f32], output: &mut [f32], n: usize) {
            let _mode = CsrMode::new(0xE040);
            for i in 0..n {
                let mut j = self.pending.len() as i32 - 1;
                while j >= 0 {
                    let idx = j as usize;
                    let diff = self.pending[idx].target - self.pending[idx].cur;
                    if diff.abs() >= bits_f(0x38D1B717) {
                        // 1e-4
                        self.pending[idx].cur = diff * self.smooth + self.pending[idx].cur;
                        let (id, cur) = (self.pending[idx].id, self.pending[idx].cur);
                        self.apply(id, cur);
                    } else {
                        let (id, target) = (self.pending[idx].id, self.pending[idx].target);
                        self.apply(id, target);
                        self.pending.remove(idx);
                    }
                    j -= 1;
                }
                let in_l = input[2 * i];
                let in_r = input[2 * i + 1];
                self.core[0].process(in_l, in_r);
                let a = self.core[0].o;
                let mut s_l = ((a[0] + a[1]) + a[2]) + a[3];
                let mut s_r = ((a[4] + a[5]) + a[6]) + a[7];
                if self.arachna {
                    self.core[1].process(in_l, in_r);
                    let b = self.core[1].o;
                    s_r = (((s_r + b[7]) + b[6]) + (b[5] + b[4])) * bits_f(0x3E8FF594);
                    s_l = (((s_l + b[3]) + b[2]) + (b[1] + b[0])) * bits_f(0x3E8FF594);
                } else {
                    s_r *= bits_f(0x3F0FF594);
                    s_l *= bits_f(0x3F0FF594);
                }
                let mut y_l = self.lp.run(0, s_l);
                let mut y_r = self.lp.run(1, s_r);
                if self.value[8] == 0.0 {
                    if self.fade > 0 {
                        y_l = self.hp_fade(0, y_l);
                        y_r = self.hp_fade(1, y_r);
                        self.fade -= 1;
                    }
                } else if self.fade < self.fade_len {
                    y_l = self.hp_fade(0, y_l);
                    y_r = self.hp_fade(1, y_r);
                    self.fade += 1;
                } else {
                    y_l = self.hp.run(0, y_l);
                    y_r = self.hp.run(1, y_r);
                }
                output[2 * i] = in_l * self.dry + y_l * self.wet;
                output[2 * i + 1] = in_r * self.dry + y_r * self.wet;
            }
        }
    }

    pub struct Engine {
        d: Impl,
    }

    impl Engine {
        /// `instance`: FL draws each instance's 16 LFO start phases from the C runtime's rand()
        pub fn new(instance: i32) -> Self {
            Self { d: Impl::new(instance) }
        }
        pub fn set_rate(&mut self, sample_rate: f64) {
            self.d.set_rate(sample_rate);
        }
        pub fn set_param(&mut self, index: i32, value: f32) {
            if (0..PARAMS as i32).contains(&index) {
                self.d.set_param(index, value);
            }
        }
        pub fn param(&self, index: usize) -> f32 {
            self.d.value[index]
        }
        pub fn reset(&mut self) {
            self.d.lp.clear();
            self.d.hp.clear();
            self.d.fade = 0;
            self.d.core[0].clear();
        }
        pub fn render(&mut self, input: &[f32], output: &mut [f32], n: usize) {
            self.d.render(input, output, n);
        }
    }

    pub fn rand_state(calls: i32) -> u32 {
        let mut s: u32 = 1;
        for _ in 0..calls {
            s = rand_step(s);
        }
        s
    }

    pub fn parse(state: &[u8]) -> Option<State> {
        if state.len() < 4 + 4 * PARAMS || i32_at(state, 0) >= 3 {
            return None;
        }
        let mut s = [0i32; PARAMS];
        for (i, v) in s.iter_mut().enumerate() {
            *v = i32_at(state, 4 + 4 * i);
        }
        Some(s)
    }

    pub fn to_params(s: &State, p: &mut [f32]) {
        for i in 0..PARAMS {
            p[i] = norm(s[i], RAW_MIN[i], RAW_MAX[i]);
        }
    }

    pub fn from_params(p: &[f32]) -> State {
        let mut s = [0i32; PARAMS];
        for (i, v) in s.iter_mut().enumerate() {
            *v = raw_from(p[i], RAW_MIN[i], RAW_MAX[i]);
        }
        s
    }

    pub fn param_name(param: usize) -> &'static str {
        const NAMES: [&str; PARAMS] = [
            "Delay", "Feedback", "Mod rate", "Mod amount", "Movement", "Movement speed",
            "ArachnaChor mode", "Low pass", "High pass", "Dry/wet", "LFO phase difference",
        ];
        NAMES.get(param).copied().unwrap_or("")
    }

    pub fn param_text(param: usize, value01: f32) -> String {
        let p = param.min(PARAMS - 1);
        let raw = raw_from(value01, RAW_MIN[p], RAW_MAX[p]);
        let x = (raw - RAW_MIN[p]) as f64 / (RAW_MAX[p] - RAW_MIN[p]) as f64;
        match p {
            6 => if x >= 0.5 { "on" } else { "off" }.into(),
            7 => format!("{:.0} Hz", 714.0 * 2.0f64.powf(4.9454355 * x)),
            8 => {
                if x == 0.0 {
                    "off".into()
                } else {
                    format!("{:.0} Hz", 12.0 * 2.0f64.powf(6.50515 * x))
                }
            }
            9 => format!("{:.1}% wet", x * 100.0),
            _ => format!("{:.1}", x * 100.0),
        }
    }

    pub struct HyperChorusEffect {
        engine: Engine,
        started: bool,
        buf: [f32; 1024],
    }

    impl HyperChorusEffect {
        pub fn new(instance: i32) -> Self {
            Self { engine: Engine::new(instance), started: false, buf: [0.0; 1024] }
        }
    }

    impl Effect for HyperChorusEffect {
        fn prepare(&mut self, sample_rate: f64) {
            self.engine.set_rate(sample_rate);
            for i in 0..PARAMS {
                let v = self.engine.param(i);
                self.engine.set_param(i as i32, v);
            }
        }
        fn reset(&mut self) {
            self.engine.reset();
        }
        fn process(&mut self, left: &mut [f32], right: &mut [f32], n: usize, params: &EffectParams, _bpm: f64) {
            let s = from_params(params);
            for i in 0..PARAMS {
                let v = fl_value(s[i], RAW_MIN[i], RAW_MAX[i]);
                if v != self.engine.param(i) || !self.started {
                    self.engine.set_param(i as i32, v);
                }
            }
            self.started = true;
            let mut o = 0;
            while o < n {
                let m = 512.min(n - o);
                for i in 0..m {
                    self.buf[2 * i] = left[o + i];
                    self.buf[2 * i + 1] = right[o + i];
                }
                let buf = self.buf;
                self.engine.render(&buf, &mut self.buf, m);
                for i in 0..m {
                    left[o + i] = self.buf[2 * i];
                    right[o + i] = self.buf[2 * i + 1];
                }
                o += m;
            }
        }
        fn as_any(&self) -> &dyn Any {
            self
        }
        fn as_any_mut(&mut self) -> &mut dyn Any {
            self
        }
    }

    pub fn make(instance: i32) -> Box<dyn Effect> {
        Box::new(HyperChorusEffect::new(instance))
    }

    pub fn instance_of(slot_state: &[u8]) -> i32 {
        if slot_state.len() == 4 { i32_at(slot_state, 0).clamp(0, 1 << 20) } else { 0 }
    }

    pub fn instance_state(instance: i32) -> Vec<u8> {
        instance.to_le_bytes().to_vec()
    }

    pub fn info() -> EffectInfo {
        EffectInfo {
            name: "Hyper Chorus",
            params: (0..PARAMS)
                .map(|k| EffectParamInfo {
                    name: param_name(k),
                    default_value: norm(DEFAULTS[k], RAW_MIN[k], RAW_MAX[k]),
                })
                .collect(),
        }
    }
}

// ================================================================================= Vintage Chorus

pub mod vintagechorusfx {
    use super::*;

    pub const PARAMS: usize = 17;
    pub type State = [i32; PARAMS];
    pub const DEFAULTS: State = [0, 0, 49152, 0, 3000, 60, 3000, 3000, 0, 0, 0, 3000, 0, 3000, 0, 0, 0];
    pub const RAW_MIN: State = [0, 0, 1, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0];
    pub const RAW_MAX: State = [2, 1, 245760, 1, 6000, 6000, 6000, 6000, 1, 1, 6000, 6000, 6000, 6000, 1, 1, 6000];

    /// the engine's library runs its FMA variant on processors that have FMA
    fn fma_d(a: f64, b: f64, c: f64) -> f64 {
        a.mul_add(b, c)
    }

    /// the library's sinf for |x| < 2^24
    fn lib_sinf(xf: f32) -> f32 {
        let x = xf as f64;
        let ax = x.abs();
        if !(ax > 0.7853981633974483) {
            if ax < 0.0078125 {
                if ax < 0.0001220703125 {
                    return xf;
                }
                let x3 = (x * x) * x;
                return fma_d(-x3, 0.16666666666666666, x) as f32;
            }
            let x2 = x * x;
            let mut p = fma_d(x2, 2.7557319223985893e-06, -0.0001984126984126984);
            p = fma_d(p, x2, 0.008333333333333333);
            p = fma_d(p, x2, -0.16666666666666666);
            return fma_d(p, x * x2, x) as f32;
        }
        let n = fma_d(ax, 0.6366197723675814, 0.5) as i32;
        let nd = n as f64;
        let r = fma_d(-nd, 1.5707963267341256, ax) - nd * 6.077100506506192e-11;
        let r2 = r * r;
        let y;
        if n & 1 != 0 {
            let c = fma_d(r2, -0.5, 1.0);
            let mut p = fma_d(r2, -2.755731922398589e-07, 2.4801587301587298e-05);
            p = fma_d(p, r2, -0.0013888888888888887);
            p = fma_d(p, r2, 0.041666666666666664);
            y = fma_d(p, r2 * r2, c);
        } else {
            let mut p = fma_d(r2, 2.7557319223985893e-06, -0.0001984126984126984);
            p = fma_d(p, r2, 0.008333333333333333);
            p = fma_d(p, r2, -0.16666666666666666);
            y = fma_d(p, r * r2, r);
        }
        let negate = ((n & 3) >= 2) != x.is_sign_negative();
        (if negate { -y } else { y }) as f32
    }

    const PIF: f32 = 3.14159274;

    fn hex_f(u: u32) -> f32 {
        f32::from_bits(u)
    }

    const LINE_SIZE: usize = 32768;
    const LINE_MASK: i32 = LINE_SIZE as i32 - 1;

    #[derive(Clone)]
    struct Biquad5 {
        c: [f32; 5], // feed-forward x, x1, x2; feedback y1, y2 (already negated)
        x1: [f32; 2],
        x2: [f32; 2],
        y1: [f32; 2],
        y2: [f32; 2],
    }

    impl Biquad5 {
        fn new() -> Self {
            Self { c: [0.0; 5], x1: [0.0; 2], x2: [0.0; 2], y1: [0.0; 2], y2: [0.0; 2] }
        }
        fn run(&mut self, ch: usize, x: f32) -> f32 {
            let y = (((self.c[1] * self.x1[ch] + self.c[0] * x) + self.c[2] * self.x2[ch])
                + self.c[3] * self.y1[ch])
                + self.c[4] * self.y2[ch];
            self.x2[ch] = self.x1[ch];
            self.x1[ch] = x;
            self.y2[ch] = self.y1[ch];
            self.y1[ch] = y;
            y
        }
        fn clear(&mut self) {
            for ch in 0..2 {
                self.x1[ch] = 0.0;
                self.x2[ch] = 0.0;
                self.y1[ch] = 0.0;
                self.y2[ch] = 0.0;
            }
        }
    }

    #[derive(Clone)]
    struct OnePole {
        b0: f32,
        b1: f32,
        a1: f32,
        pi_over_fs: f32,
        x1: [f32; 2],
        y1: [f32; 2],
    }

    impl OnePole {
        fn new() -> Self {
            Self { b0: 0.0, b1: 0.0, a1: 0.0, pi_over_fs: 0.0, x1: [0.0; 2], y1: [0.0; 2] }
        }
        fn run(&mut self, ch: usize, x: f32) -> f32 {
            let y = (self.b1 * self.x1[ch] + self.b0 * x) + self.a1 * self.y1[ch];
            self.x1[ch] = x;
            self.y1[ch] = y;
            y
        }
        fn high_pass(&mut self, f: f32) {
            let t = ((f * self.pi_over_fs) as f64).tan() as f32;
            self.b0 = 1.0 / (t + 1.0);
            self.b1 = -self.b0;
            self.a1 = -(t - 1.0) / (t + 1.0);
        }
        fn low_pass(&mut self, f: f32) {
            let t = ((self.pi_over_fs * f) as f64).tan() as f32;
            self.b0 = t / (t + 1.0);
            self.b1 = self.b0;
            self.a1 = -(t - 1.0) / (t + 1.0);
        }
        fn clear(&mut self) {
            self.x1 = [0.0; 2];
            self.y1 = [0.0; 2];
        }
    }

    struct Impl {
        value: [f32; PARAMS],
        mode: i32,
        fs: f64,
        // the chorus core
        mono: bool,
        sync: bool,
        started: bool,
        gate: bool,
        start_phase: f32,
        inc: f32,
        phase: f32,
        phase_diff: f32,
        d1: f32,
        d2: f32,
        dd: f32,
        period: f64,
        last_ppq: f64,
        wave: i32,
        line: [Vec<f32>; 2],
        w: [i32; 2],
        pre: OnePole,
        post: OnePole,
        bq1: Biquad5,
        bq2: Biquad5,
        noise_f: Biquad5,
        fb: f32,
        out: [f32; 2],
        seed: [u32; 2],
        hiss: f32,
        fs_f: f32,
        inv_fs: f32,
        k: f32,
        noise_count: i32,
        gate_thr: f32,
        gate_gain: f32,
        gate_decay: f32,
        gate_hold: i32,
        gate_count: i32,
        gain_t: f32,
        polarity: f32,
        mix_t: f32,
        mix_s: f32,
        gain_s: f32,
        gain_s2: f32,
        dl: f32,
        dr: f32,
        noise_c: [[f32; 5]; 2],
    }

    impl Impl {
        fn new(instance: i32) -> Self {
            let mut s = Self {
                value: [0.0, 0.0, 0.5, 0.0, 0.5, 0.1, 0.5, 0.5, 0.0, 0.0, 0.0, 0.5, 0.0, 0.5, 0.0, 0.0, 0.0],
                mode: 5,
                fs: 44100.0,
                mono: false,
                sync: false,
                started: false,
                gate: false,
                start_phase: 0.0,
                inc: 0.0,
                phase: 0.0,
                phase_diff: 0.5,
                d1: 0.0,
                d2: 0.0,
                dd: 0.0,
                period: 0.0,
                last_ppq: -1.0,
                wave: 0,
                line: [vec![0.0; LINE_SIZE], vec![0.0; LINE_SIZE]],
                w: [0; 2],
                pre: OnePole::new(),
                post: OnePole::new(),
                bq1: Biquad5::new(),
                bq2: Biquad5::new(),
                noise_f: Biquad5::new(),
                fb: 0.0,
                out: [0.0; 2],
                seed: [0; 2],
                hiss: 0.0,
                fs_f: 44100.0,
                inv_fs: 0.0,
                k: 0.0,
                noise_count: 16,
                gate_thr: 0.0025,
                gate_gain: 1.0,
                gate_decay: 0.0,
                gate_hold: 440,
                gate_count: 440,
                gain_t: 1.0,
                polarity: 1.0,
                mix_t: 0.5,
                mix_s: 0.0,
                gain_s: 0.0,
                gain_s2: 0.0,
                dl: 0.01,
                dr: 0.01,
                noise_c: [[0.0; 5]; 2],
            };
            let g = 333784u32.wrapping_add(0xb66au32.wrapping_mul(instance.max(0) as u32));
            s.seed = [g, g.wrapping_add(0x1099e)];
            s.gate_decay = 0.1f64.powf(0.00015117157373598967) as f32;
            s.rate_setup(44100.0);
            for _ in 0..2 {
                for i in 0..PARAMS {
                    let v = s.value[i];
                    s.set(i, v);
                }
            }
            s
        }

        fn rate_setup(&mut self, rate: f64) {
            self.k = (1.0 - 0.09999999999999998f64.powf(1.0 / (rate * 0.05))) as f32;
            self.noise_count = 16;
            self.fs_f = rate as f32;
            self.inv_fs = 1.0 / self.fs_f;
            self.pre.pi_over_fs = ((1.0 / self.fs_f as f64) as f32) * PIF;
            self.post.pi_over_fs = self.pre.pi_over_fs;
            self.pre.high_pass(50.0);
            self.post.low_pass(7000.0);
            let om = (43982.2969f32 / self.fs_f) as f64;
            let s = (om.sin() as f32) / 1.41400003;
            let c = om.cos() as f32;
            let inv = 1.0 / (s + 1.0);
            let h = ((1.0 - c) * 0.5) * inv;
            self.bq1.c = [h, (1.0 - c) * inv, h, -(c * -2.0) * inv, -(1.0 - s) * inv];
            self.bq2.c = self.bq1.c;
        }

        fn set_rate(&mut self, rate: f64) {
            self.fs = rate as f32 as f64;
            self.rate_setup(self.fs);
            for i in 0..PARAMS {
                let v = self.value[i];
                self.set(i, v);
            }
        }

        fn wet_high_pass(&mut self, f: f32) {
            self.pre.high_pass(f);
        }

        fn set(&mut self, i: usize, x: f32) {
            self.value[i] = x;
            match i {
                0 | 1 => {
                    self.mode = ((self.value[0] * 3.0) * 0.999899983) as i32;
                    if self.mode == 0 || self.mode == 1 {
                        if 0.5 <= self.value[1] {
                            self.inc = 8.0 / self.fs_f;
                            self.wave = 1;
                            self.phase_diff = hex_f(0x3cea61da);
                            self.d1 = hex_f(0x3b3ac711);
                            self.d2 = hex_f(0x3b5cdb38);
                            self.dd = hex_f(0x3a08509c);
                        } else {
                            self.inc = (if self.mode == 0 { 0.4 } else { 0.6 }) / self.fs_f;
                            self.wave = 0;
                            self.phase_diff = 0.5;
                            self.d1 = hex_f(0x3a8d8ec9);
                            self.d2 = hex_f(0x3bab606b);
                            self.dd = hex_f(0x3b87fcb9);
                        }
                        self.mix_t = 0.5;
                        self.polarity = 1.0;
                        self.fb = 0.0;
                        self.wet_high_pass(0.5);
                        self.sync = false;
                        self.started = false;
                    } else if self.mode == 2 {
                        for j in 2..PARAMS {
                            let v = self.value[j];
                            self.set(j, v);
                        }
                    }
                }
                2 | 15 => {
                    if self.mode == 2 {
                        let v = self.value[2];
                        self.started = false;
                        self.sync = 0.5 <= self.value[15];
                        self.inc = ((v * v) * 10.0) / self.fs_f;
                        let e = 2.0f64.powf(((1.0 - v) * 7.0) as f64);
                        let t = ((e - 1.0) * 1.0078740119934082) as f32;
                        self.period = ((((t * 48.0) * 6143.0) / 6144.0 + 1.10000002) as i32) as f64
                            / 48.0
                            * 0.25;
                        if self.sync {
                            self.started = false;
                        }
                    }
                }
                3 => {
                    if self.mode == 2 {
                        self.wave = if 0.5 <= x { 1 } else { 0 };
                    }
                }
                4 => {
                    if self.mode == 2 {
                        self.phase_diff = x;
                    }
                }
                5 => {
                    if self.mode == 2 {
                        self.d1 = (x * 9.80000019 + 0.200000003) * 0.00100000005;
                        self.dd = self.d2 - self.d1;
                    }
                }
                6 => {
                    if self.mode == 2 {
                        self.d2 = (x * 9.80000019 + 0.200000003) * 0.00100000005;
                        self.dd = self.d2 - self.d1;
                    }
                }
                7 => {
                    if self.mode == 2 {
                        self.mix_t = x;
                    }
                }
                8 => self.mono = 0.5 <= x,
                9 => {
                    if self.mode == 2 {
                        self.polarity = if x < 0.5 { 1.0 } else { -1.0 };
                    }
                }
                10 => {
                    if self.mode == 2 {
                        self.fb = x * 0.629999995;
                    }
                }
                11 => {
                    if self.mode == 2 {
                        self.wet_high_pass((x * x) * 160.0 + 10.0);
                    }
                }
                12 => self.gain_t = 10.0f64.powf(((x * 12.0) / 20.0) as f64) as f32,
                13 => {
                    if x == 0.0 {
                        self.hiss = 0.0;
                        self.gate_thr = 0.0;
                    } else {
                        self.hiss = 10.0f64.powf(((x * 50.0 - 90.0) / 20.0) as f64) as f32 * 0.200000003;
                        self.gate_thr = self.hiss * 8.0;
                    }
                }
                14 => self.gate = 0.5 <= x,
                16 => self.start_phase = x,
                _ => {}
            }
        }

        fn tri(p: f32) -> f32 {
            if p < 0.25 {
                return (p + p) + 0.5;
            }
            if p < 0.75 {
                return (1.5 - p) - p;
            }
            (p - 0.75) + (p - 0.75)
        }

        fn tap(&self, ch: usize, delay: f32) -> f32 {
            let s = &self.line[ch];
            let pos = delay * self.fs_f;
            let n = pos as i32;
            let u = self.w[ch] - n;
            let y0 = s[(u & LINE_MASK) as usize];
            let y1 = s[((u - 1) & LINE_MASK) as usize];
            let y2 = s[((u - 2) & LINE_MASK) as usize];
            let y3 = s[((u - 3) & LINE_MASK) as usize];
            let f = pos - n as f32;
            let c = (y2 - y0) * 0.5;
            let a = y1 - y2;
            let b = a + c;
            let d = (y3 - y1) * 0.5 + (b + a);
            ((((d * f) - (d + b)) * f) + c) * f + y1
        }

        fn sample(&mut self, l: &mut f32, r: &mut f32, tempo: f64, ppq: f64) {
            if self.mono {
                let v = (*l + *r) * 0.5;
                *l = v;
                *r = v;
            }
            if self.last_ppq < 0.0 && 0.0 <= ppq {
                self.started = true;
            }
            self.last_ppq = ppq;
            if self.sync {
                if self.started && 0.0 <= ppq {
                    let f = (ppq / self.period) as f32 + self.start_phase;
                    self.phase = f - (f as i32) as f32;
                }
                self.inc = ((tempo / 60.0) / self.period) as f32 * self.inv_fs;
            }
            let p = self.phase;
            let pr = (p + self.phase_diff) - ((p + self.phase_diff) as i32) as f32;
            let (lfo_l, lfo_r);
            if self.wave == 1 {
                lfo_l = lib_sinf(p * 6.28318548) * 0.5 + 0.5;
                lfo_r = lib_sinf(pr * 6.28318548) * 0.5 + 0.5;
            } else {
                lfo_l = Self::tri(p);
                lfo_r = Self::tri(pr);
            }
            self.dl = ((self.dd * lfo_l + self.d1) - self.dl) * self.k + self.dl;
            self.dr = ((self.dd * lfo_r + self.d1) - self.dr) * self.k + self.dr;
            let x_l = self.fb * self.out[0] + *l;
            let x_r = self.fb * self.out[1] + *r;
            self.phase = (p + self.inc) - ((p + self.inc) as i32) as f32;
            let mut y_l = self.pre.run(0, x_l);
            let mut y_r = self.pre.run(1, x_r);
            y_l = self.bq2.run(0, self.bq1.run(0, y_l));
            y_r = self.bq2.run(1, self.bq1.run(1, y_r));
            self.line[0][self.w[0] as usize] = y_l;
            self.w[0] = (self.w[0] + 1) & LINE_MASK;
            let mut o_l = self.tap(0, self.dl);
            self.line[1][self.w[1] as usize] = y_r;
            self.w[1] = (self.w[1] + 1) & LINE_MASK;
            self.out[0] = o_l;
            let mut o_r = self.tap(1, self.dr);
            self.out[1] = o_r;
            if self.hiss > 0.0 {
                self.noise_count += 1;
                self.seed[0] = self.seed[0].wrapping_mul(0x0BB38435).wrapping_add(0x3619636B);
                self.seed[1] = self.seed[1].wrapping_mul(0x0BB38435).wrapping_add(0x3619636B);
                let n_l = (self.seed[0] as i32) as f32 * 4.65661287e-10;
                let n_r = (self.seed[1] as i32) as f32 * 4.65661287e-10;
                if self.noise_count >= 16 {
                    self.noise_count = 0;
                    let om = (40840.7070f32 / self.fs_f) as f64;
                    let s2 = om.sin() as f32 + om.sin() as f32;
                    let c2 = om.cos() as f32 * -2.0;
                    let g = [(lfo_l + lfo_l) + 1.0, (lfo_r + lfo_r) + 1.0];
                    for ch in 0..2 {
                        let q = s2 / g[ch];
                        let pp = s2 * g[ch];
                        let inv = 1.0 / (q + 1.0);
                        self.noise_c[ch] = [
                            (pp + 1.0) * inv,
                            c2 * inv,
                            (1.0 - pp) * inv,
                            -c2 * inv,
                            -(1.0 - q) * inv,
                        ];
                    }
                }
                let mut nf = [0.0f32; 2];
                for ch in 0..2 {
                    self.noise_f.c = self.noise_c[ch];
                    nf[ch] = self.noise_f.run(ch, if ch == 0 { n_l } else { n_r });
                }
                o_l = o_l + self.hiss * nf[0];
                o_r = o_r + self.hiss * nf[1];
            }
            let p_l = self.post.run(0, o_l);
            let p_r = self.post.run(1, o_r);
            let m = (self.mix_t - self.mix_s) * self.k + self.mix_s;
            self.mix_s = m;
            let dry_arg = 1.0 - m;
            let g = (self.gain_t - self.gain_s) * self.k + self.gain_s;
            self.gain_s = g;
            self.gain_s2 = (self.gain_t - self.gain_s2) * self.k + self.gain_s2;
            let dry = sqrt_f(dry_arg);
            let wet = sqrt_f(m);
            let mut s_l = ((p_l * wet) * self.polarity) + *l * dry;
            let mut s_r = ((p_r * wet) * self.polarity) + *r * dry;
            if self.gate {
                let cnt;
                if s_l.abs() >= self.gate_thr || s_r.abs() >= self.gate_thr {
                    cnt = self.gate_hold;
                    self.gate_count = cnt;
                    self.gate_gain = 1.0;
                } else {
                    cnt = self.gate_count;
                }
                if cnt > 0 {
                    self.gate_count = cnt - 1;
                } else {
                    self.gate_gain *= self.gate_decay;
                }
                s_l = self.gate_gain * s_l;
                s_r = self.gate_gain * s_r;
            }
            *l = s_l * g;
            *r = s_r * g;
        }

        fn settle(&mut self) {
            for l in self.line.iter_mut() {
                l.fill(0.0);
            }
            self.w = [0; 2];
            self.pre.clear();
            self.post.clear();
            self.bq1.clear();
            self.bq2.clear();
            self.noise_f.clear();
            self.out = [0.0; 2];
            self.mix_s = self.mix_t;
            self.gain_s = self.gain_t;
            self.gain_s2 = self.gain_t;
            let p = self.phase;
            let pr = (p + self.phase_diff) - ((p + self.phase_diff) as i32) as f32;
            let lfo = |v: f32, wave: i32| if wave == 1 { lib_sinf(v * 6.28318548) * 0.5 + 0.5 } else { Self::tri(v) };
            self.dl = self.dd * lfo(p, self.wave) + self.d1;
            self.dr = self.dd * lfo(pr, self.wave) + self.d1;
            self.gate_gain = 1.0;
            self.gate_count = self.gate_hold;
        }
    }

    pub struct Engine {
        d: Impl,
    }

    impl Engine {
        /// `instance`: the hiss generator's seeds advance per engine instance created in the process
        pub fn new(instance: i32) -> Self {
            Self { d: Impl::new(instance) }
        }
        pub fn set_rate(&mut self, sample_rate: f64) {
            self.d.set_rate(sample_rate);
        }
        pub fn set_param(&mut self, index: i32, value: f32) {
            if (0..PARAMS as i32).contains(&index) {
                self.d.set(index as usize, value);
            }
        }
        pub fn param(&self, index: usize) -> f32 {
            self.d.value[index]
        }
        /// the state a long-running instance reaches
        pub fn settle(&mut self) {
            self.d.settle();
        }
        pub fn render(&mut self, input: &[f32], output: &mut [f32], n: usize, tempo: f64, ppq: f64, playing: bool) {
            let _mode = CsrMode::new(0x8040);
            let step = if playing { tempo / 60.0 / self.d.fs_f as f64 } else { 0.0 };
            let mut pos = if playing { ppq } else { -1.0 };
            for i in 0..n {
                let mut l = input[2 * i];
                let mut r = input[2 * i + 1];
                self.d.sample(&mut l, &mut r, tempo, pos);
                output[2 * i] = l;
                output[2 * i + 1] = r;
                pos += step;
            }
        }
    }

    pub fn parse(state: &[u8]) -> Option<State> {
        if state.len() < 4 + 4 * PARAMS || i32_at(state, 0) >= 2 {
            return None;
        }
        let mut s = [0i32; PARAMS];
        for (i, v) in s.iter_mut().enumerate() {
            *v = i32_at(state, 4 + 4 * i);
        }
        Some(s)
    }

    pub fn to_params(s: &State, p: &mut [f32]) {
        for i in 0..PARAMS {
            p[i] = norm(s[i], RAW_MIN[i], RAW_MAX[i]);
        }
    }

    pub fn from_params(p: &[f32]) -> State {
        let mut s = [0i32; PARAMS];
        for (i, v) in s.iter_mut().enumerate() {
            *v = raw_from(p[i], RAW_MIN[i], RAW_MAX[i]);
        }
        s
    }

    pub fn param_name(param: usize) -> &'static str {
        const NAMES: [&str; PARAMS] = [
            "Mode", "Link Chorus 1&2", "LFO speed", "LFO wave", "LFO L/R phase", "Delay time 1",
            "Delay time 2", "Wet/dry mix", "Mono input", "Wet polarity", "Feedback", "Wet HP freq",
            "Gain", "Hiss", "Noise gate", "LFO sync", "LFO start phase",
        ];
        NAMES.get(param).copied().unwrap_or("")
    }

    pub fn param_text(param: usize, value01: f32) -> String {
        let p = param.min(PARAMS - 1);
        let raw = raw_from(value01, RAW_MIN[p], RAW_MAX[p]);
        let x = (raw - RAW_MIN[p]) as f64 / (RAW_MAX[p] - RAW_MIN[p]) as f64;
        match p {
            0 => {
                const MODES: [&str; 3] = ["Chorus 1", "Chorus 2", "custom"];
                MODES[((x * 3.0 * 0.9999) as i32).clamp(0, 2) as usize].into()
            }
            1 | 8 | 14 | 15 => if x >= 0.5 { "on" } else { "off" }.into(),
            2 => format!("{:.2} Hz", x * x * 10.0),
            3 => if x >= 0.5 { "sine" } else { "triangle" }.into(),
            5 | 6 => format!("{:.2} ms", x * 9.8 + 0.2),
            7 => format!("{:.0}% wet", x * 100.0),
            9 => if x >= 0.5 { "inverted" } else { "normal" }.into(),
            11 => format!("{:.0} Hz", x * x * 160.0 + 10.0),
            12 => format!("{:.1} dB", x * 12.0),
            13 => {
                if x == 0.0 {
                    "off".into()
                } else {
                    format!("{:.1} dB", x * 50.0 - 90.0)
                }
            }
            _ => format!("{:.2}", x),
        }
    }

    pub struct VintageChorusEffect {
        engine: Engine,
        started: bool,
        song_ticks: f64,
        rate: f64,
        buf: [f32; 1024],
    }

    impl VintageChorusEffect {
        pub fn new(instance: i32) -> Self {
            Self { engine: Engine::new(instance), started: false, song_ticks: -1.0, rate: 44100.0, buf: [0.0; 1024] }
        }
    }

    impl Effect for VintageChorusEffect {
        fn prepare(&mut self, sample_rate: f64) {
            self.rate = sample_rate;
            self.engine.set_rate(sample_rate);
            self.engine.settle();
        }
        fn reset(&mut self) {
            self.engine.settle();
        }
        fn set_song_position(&mut self, ticks: f64) {
            self.song_ticks = ticks;
        }
        fn process(&mut self, left: &mut [f32], right: &mut [f32], n: usize, params: &EffectParams, bpm: f64) {
            let s = from_params(params);
            let mut changed = false;
            for i in 0..PARAMS {
                let v = fl_value(s[i], RAW_MIN[i], RAW_MAX[i]);
                if v != self.engine.param(i) || !self.started {
                    self.engine.set_param(i as i32, v);
                    changed = true;
                }
            }
            if !self.started && changed {
                self.engine.settle();
            }
            self.started = true;
            let beats = self.song_ticks / PPQ as f64;
            let mut o = 0;
            while o < n {
                let m = 512.min(n - o);
                for i in 0..m {
                    self.buf[2 * i] = left[o + i];
                    self.buf[2 * i + 1] = right[o + i];
                }
                let buf = self.buf;
                let ppq = beats + o as f64 * bpm / 60.0 / self.rate;
                self.engine.render(&buf, &mut self.buf, m, bpm, ppq, self.song_ticks >= 0.0);
                for i in 0..m {
                    left[o + i] = self.buf[2 * i];
                    right[o + i] = self.buf[2 * i + 1];
                }
                o += m;
            }
        }
        fn as_any(&self) -> &dyn Any {
            self
        }
        fn as_any_mut(&mut self) -> &mut dyn Any {
            self
        }
    }

    pub fn make(instance: i32) -> Box<dyn Effect> {
        Box::new(VintageChorusEffect::new(instance))
    }

    pub fn info() -> EffectInfo {
        EffectInfo {
            name: "Vintage Chorus",
            params: (0..PARAMS)
                .map(|k| EffectParamInfo {
                    name: param_name(k),
                    default_value: norm(DEFAULTS[k], RAW_MIN[k], RAW_MAX[k]),
                })
                .collect(),
        }
    }
}

// =========================================================================================== FL import

/// the number of FL controls each exact chorus maps one to one onto its parameters (0 for others)
pub fn chorus_controls(plugin_name: &str) -> i32 {
    match plugin_name {
        "Fruity Chorus" => fruitychorusfx::PARAMS as i32,
        "Hyper Chorus" => hyperchorusfx::PARAMS as i32,
        "Vintage Chorus" => vintagechorusfx::PARAMS as i32,
        _ => 0,
    }
}

/// Which exact chorus an FL plugin name, or a slot in a numbered chain, is.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum ChorusKind {
    Fruity,
    Hyper,
    Vintage,
    /// Any other effect: `chorus_from_fl` never returns it; the numbering
    /// walk only recurses through such a slot's branches.
    #[default]
    Other,
}

/// The exact chorus effect for an FL plugin name and saved state (C++
/// `chorusFromFl`): the kind with its slot parameters, or `None` for other
/// plugins and for states that cannot be read. The caller drops the
/// parameters into its slot (the C++ builds the `EffectSlot` itself).
pub fn chorus_from_fl(plugin_name: &str, state: &[u8]) -> Option<(ChorusKind, Vec<f32>)> {
    match plugin_name {
        "Fruity Chorus" => {
            let s = fruitychorusfx::parse(state)?;
            let mut p = vec![0.0f32; fruitychorusfx::PARAMS];
            fruitychorusfx::to_params(&s, &mut p);
            Some((ChorusKind::Fruity, p))
        }
        "Hyper Chorus" => {
            let s = hyperchorusfx::parse(state)?;
            let mut p = vec![0.0f32; hyperchorusfx::PARAMS];
            hyperchorusfx::to_params(&s, &mut p);
            Some((ChorusKind::Hyper, p))
        }
        "Vintage Chorus" => {
            let s = vintagechorusfx::parse(state)?;
            let mut p = vec![0.0f32; vintagechorusfx::PARAMS];
            vintagechorusfx::to_params(&s, &mut p);
            Some((ChorusKind::Vintage, p))
        }
        _ => None,
    }
}

/// The minimal slot view `number_chorus_instances` walks: a chorus kind (or
/// `Other`), the slot state, and the branch chains within the slot.
#[derive(Clone, Debug, Default)]
pub struct ChorusSlotView {
    pub kind: ChorusKind,
    pub state: Vec<u8>,
    pub branches: Vec<Vec<ChorusSlotView>>,
}

/// Numbers the Hyper Chorus and Vintage Chorus slots in mixer order
/// (C++ `numberChorusInstances`): each chain, then its branches depth-first;
/// Hyper and Vintage count separately, both through
/// `hyperchorusfx::instance_state`; other slots keep their state.
pub fn number_chorus_instances(chains: &mut [Vec<ChorusSlotView>]) {
    fn walk(chain: &mut [ChorusSlotView], next_hyper: &mut i32, next_vintage: &mut i32) {
        for fx in chain {
            match fx.kind {
                ChorusKind::Hyper => {
                    fx.state = hyperchorusfx::instance_state(*next_hyper);
                    *next_hyper += 1;
                }
                ChorusKind::Vintage => {
                    fx.state = hyperchorusfx::instance_state(*next_vintage);
                    *next_vintage += 1;
                }
                _ => {}
            }
            for branch in &mut fx.branches {
                walk(branch, next_hyper, next_vintage);
            }
        }
    }
    let (mut next_hyper, mut next_vintage) = (0, 0);
    for chain in chains {
        walk(chain, &mut next_hyper, &mut next_vintage);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    // Golden vectors from the C++ oracle (`src/core/ChorusFx.cpp` linked into a small harness);
    // floats compare by bit pattern.
    pub const FRUITY_1: [u32; 128] = [0xbf1f49f5, 0xbf000000, 0x3ec71c72, 0x3e4ccccd, 0x3d9f49f5, 0xbe4ccccd, 0xbe6eeeef, 0x3f000000, 0xbf0b60b6, 0x3dcccccd, 0x3eeeeeef, 0xbe99999a, 0x3e1f49f5, 0x3ecccccd, 0xbe1f49f5, 0x00000000, 0xbeeeeeef, 0xbecccccd, 0x3f0b60b6, 0x3e99999a, 0x3e6eeeef, 0xbdcccccd, 0xbd9f49f5, 0xbf000000, 0xbec71c72, 0x3e4ccccd, 0x3f1f49f5, 0xbe4ccccd, 0x3e9f49f5, 0x3f000000, 0x00000000, 0x3dcccccd, 0xbe9f49f5, 0xbe99999a, 0xbf1f49f5, 0x3ecccccd, 0x3ec71c72, 0x00000000, 0x3d9f49f5, 0xbecccccd, 0xbe6eeeef, 0x3e99999a, 0xbf0b60b6, 0xbdcccccd, 0x3eeeeeef, 0xbf000000, 0x3e1f49f5, 0x3e4ccccd, 0xbe1f49f5, 0xbe4ccccd, 0xbeeeeeef, 0x3f000000, 0x3f0b60b6, 0x3dcccccd, 0x3e6eeeef, 0xbe99999a, 0xbd9f49f5, 0x3ecccccd, 0xbec71c72, 0x00000000, 0x3f1f49f5, 0xbecccccd, 0x3e9f49f5, 0x3e99999a, 0x00000000, 0xbdcccccd, 0xbe9f49f5, 0xbf000000, 0xbf1f49f5, 0x3e4ccccd, 0x3ec71c72, 0xbe4ccccd, 0x3d9f49f5, 0x3f000000, 0xbe6eeeef, 0x3dcccccd, 0xbf0b60b6, 0xbe99999a, 0x3eeeeeef, 0x3ecccccd, 0x3e1f49f5, 0x00000000, 0xbe1f49f5, 0xbecccccd, 0xbeeeeeef, 0x3e99999a, 0x3f0b60b6, 0xbdcccccd, 0x3e6eeeef, 0xbf000000, 0xbd9f49f5, 0x3e4ccccd, 0xbec71c72, 0xbe4ccccd, 0x3f1f49f5, 0x3f000000, 0x3e9f49f5, 0x3dcccccd, 0x00000000, 0xbe99999a, 0xbe9f49f5, 0x3ecccccd, 0xbf1f49f5, 0x00000000, 0x3ec71c72, 0xbecccccd, 0x3d9f49f5, 0x3e99999a, 0xbe6eeeef, 0xbdcccccd, 0xbf0b60b6, 0xbf000000, 0x3eeeeeef, 0x3e4ccccd, 0x3e1f49f5, 0xbe4ccccd, 0xbe1f49f5, 0x3f000000, 0xbeeeeeef, 0x3dcccccd, 0x3f0b60b6, 0xbe99999a, 0x3e6eeeef, 0x3ecccccd, 0xbd9f49f5, 0x00000000, 0xbec71c72, 0xbecccccd, ];
    pub const FRUITY_2: [u32; 128] = [0x00000000, 0x00000000, 0x00000000, 0x00000000, 0x00000000, 0x00000000, 0x00000000, 0x00000000, 0x00000000, 0x00000000, 0x00000000, 0x00000000, 0x00000000, 0x00000000, 0x00000000, 0x00000000, 0x00000000, 0x00000000, 0x00000000, 0x00000000, 0x00000000, 0x00000000, 0x00000000, 0x00000000, 0x00000000, 0x00000000, 0x00000000, 0x00000000, 0x00000000, 0x00000000, 0x00000000, 0x00000000, 0x00000000, 0x00000000, 0x00000000, 0x00000000, 0x00000000, 0x00000000, 0x00000000, 0x00000000, 0x00000000, 0x00000000, 0x00000000, 0x00000000, 0x00000000, 0x00000000, 0x00000000, 0x00000000, 0x00000000, 0x00000000, 0x00000000, 0x00000000, 0x00000000, 0x00000000, 0x00000000, 0x00000000, 0x00000000, 0x00000000, 0x00000000, 0x00000000, 0x00000000, 0x00000000, 0x00000000, 0x00000000, 0x00000000, 0x00000000, 0x00000000, 0x00000000, 0x00000000, 0x00000000, 0x00000000, 0x00000000, 0x00000000, 0x00000000, 0x00000000, 0x00000000, 0x00000000, 0x00000000, 0x00000000, 0x00000000, 0x00000000, 0x00000000, 0x00000000, 0x00000000, 0x00000000, 0x00000000, 0x00000000, 0x00000000, 0x00000000, 0x00000000, 0x00000000, 0x00000000, 0x00000000, 0x00000000, 0x00000000, 0x00000000, 0x00000000, 0x00000000, 0x00000000, 0x00000000, 0x00000000, 0x00000000, 0x00000000, 0x00000000, 0x00000000, 0x00000000, 0x00000000, 0x00000000, 0x00000000, 0x00000000, 0x00000000, 0x00000000, 0x00000000, 0x00000000, 0x00000000, 0x00000000, 0x00000000, 0x00000000, 0x00000000, 0x00000000, 0x00000000, 0x00000000, 0x00000000, 0x00000000, 0x00000000, 0x00000000, 0x00000000, 0x00000000, ];
    pub const HYPER_1: [u32; 256] = [0xbf20e7f4, 0xbf014cad, 0x3ec921f2, 0x3e4ee116, 0x3da0e7f4, 0xbe4ee116, 0xbe715bef, 0x3f014cad, 0xbf0ccaf6, 0x3dcee116, 0x3ef15bef, 0xbe9b28d0, 0x3e20e7f4, 0x3ecee116, 0xbe20e7f4, 0x00000000, 0xbef15bef, 0xbecee116, 0x3f0ccaf6, 0x3e9b28d0, 0x3e715bef, 0xbdcee116, 0xbda0e7f4, 0xbf014cad, 0xbec921f2, 0x3e4ee116, 0x3f20e7f4, 0xbe4ee116, 0x3ea0e7f4, 0x3f014cad, 0x00000000, 0x3dcee116, 0xbea0e7f4, 0xbe9b28d0, 0xbf20e7f4, 0x3ecee116, 0x3ec921f2, 0x00000000, 0x3da0e7f4, 0xbecee116, 0xbe715bef, 0x3e9b28d0, 0xbf0ccaf6, 0xbdcee116, 0x3ef15bef, 0xbf014cad, 0x3e20e7f4, 0x3e4ee116, 0xbe20e7f4, 0xbe4ee116, 0xbef15bef, 0x3f014cad, 0x3f0ccaf6, 0x3dcee116, 0x3e715bef, 0xbe9b28d0, 0xbda0e7f4, 0x3ecee116, 0xbec921f2, 0x00000000, 0x3f20e7f4, 0xbecee116, 0x3ea0e7f4, 0x3e9b28d0, 0x00000000, 0xbdcee116, 0xbea0e7f4, 0xbf014cad, 0xbf20e7f4, 0x3e4ee116, 0x3ec921f2, 0xbe4ee116, 0x3da0e7f4, 0x3f014cad, 0xbe715bef, 0x3dcee116, 0xbf0ccaf6, 0xbe9b28d0, 0x3ef15bef, 0x3ecee116, 0x3e20e7f4, 0x00000000, 0xbe20e7f4, 0xbecee116, 0xbef15bef, 0x3e9b28d0, 0x3f0ccaf6, 0xbdcee116, 0x3e715bef, 0xbf014cad, 0xbda0e7f4, 0x3e4ee116, 0xbec921f2, 0xbe4ee116, 0x3f20e7f4, 0x3f014cad, 0x3ea0e7f4, 0x3dcee116, 0x00000000, 0xbe9b28d0, 0xbea0e7f4, 0x3ecee116, 0xbf20e7f4, 0x00000000, 0x3ec921f2, 0xbecee116, 0x3da0e7f4, 0x3e9b28d0, 0xbe715bef, 0xbdcee116, 0xbf0ccaf6, 0xbf014cad, 0x3ef15bef, 0x3e4ee116, 0x3e20e7f4, 0xbe4ee116, 0xbe20e7f4, 0x3f014cad, 0xbef15bef, 0x3dcee116, 0x3f0ccaf6, 0xbe9b28d0, 0x3e715bef, 0x3ecee116, 0xbda0e7f4, 0x00000000, 0xbec921f2, 0xbecee116, 0x3f20e7f4, 0x3e9b28d0, 0x3ea0e7f4, 0xbdcee116, 0x00000000, 0xbf014cad, 0xbea0e7f4, 0x3e4ee116, 0xbf20e7f4, 0xbe4ee116, 0x3ec921f2, 0x3f014cad, 0x3da0e7f4, 0x3dcee116, 0xbe715bef, 0xbe9b28d0, 0xbf0ccaf6, 0x3ecee116, 0x3ef15bef, 0x00000000, 0x3e20e7f4, 0xbecee116, 0xbe20e7f4, 0x3e9b28d0, 0xbef15bef, 0xbdcee116, 0x3f0ccaf6, 0xbf014cad, 0x3e715bef, 0x3e4ee116, 0xbda0e7f4, 0xbe4ee116, 0xbec921f2, 0x3f014cad, 0x3f20e7f4, 0x3dcee116, 0x3ea0e7f4, 0xbe9b28d0, 0x00000000, 0x3ecee116, 0xbea0e7f4, 0x00000000, 0xbf20e7f4, 0xbecee116, 0x3ec921f2, 0x3e9b28d0, 0x3da0e7f4, 0xbdcee116, 0xbe715bef, 0xbf014cad, 0xbf0ccaf6, 0x3e4ee116, 0x3ef15bef, 0xbe4ee116, 0x3e20e7f4, 0x3f014cad, 0xbe20e7f4, 0x3dcee116, 0xbef15bef, 0xbe9b28d0, 0x3f0ccaf6, 0x3ecee116, 0x3e715bef, 0x00000000, 0xbda0e7f4, 0xbecee116, 0xbec921f2, 0x3e9b28d0, 0x3f20e7f4, 0xbdcee116, 0x3ea0e7f4, 0xbf014cad, 0x00000000, 0x3e4ee116, 0xbea0e7f4, 0xbe4ee116, 0xbf20e7f4, 0x3f014cad, 0x3ec921f2, 0x3dcee116, 0x3da0e7f4, 0xbe9b28d0, 0xbe715bef, 0x3ecee116, 0xbf0ccaf6, 0x00000000, 0x3ef15bef, 0xbecee116, 0x3e20e7f4, 0x3e9b28d0, 0xbe20e7f4, 0xbdcee116, 0xbef15bef, 0xbf014cad, 0x3f0ccaf6, 0x3e4ee116, 0x3e715bef, 0xbe4ee116, 0xbda0e7f4, 0x3f014cad, 0xbec921f2, 0x3dcee116, 0x3f20e7f4, 0xbe9b28d0, 0x3ea0e7f4, 0x3ecee116, 0x00000000, 0x00000000, 0xbea0e7f4, 0xbecee116, 0xbf20e7f4, 0x3e9b28d0, 0x3ec921f2, 0xbdcee116, 0x3da0e7f4, 0xbf014cad, 0xbe715bef, 0x3e4ee116, 0xbf0ccaf6, 0xbe4ee116, 0x3ef15bef, 0x3f014cad, 0x3e20e7f4, 0x3dcee116, 0xbe20e7f4, 0xbe9b28d0, 0xbef15bef, 0x3ecee116, ];
    pub const HYPER_2: [u32; 256] = [0x3e6144ba, 0x00000000, 0x3dc11657, 0xbe2580dd, 0xbd00b98f, 0x3df8414b, 0xbe20e7f3, 0xbd2580dd, 0x3e80b98f, 0xbe4ee114, 0x3e00b98f, 0x3da580dd, 0x00000000, 0xbda580dd, 0xbe00b98f, 0x3e4ee114, 0xbe80b98f, 0x3d2580dd, 0x3e20e7f3, 0xbdf8414b, 0x3d00b98f, 0x3e2580dd, 0xbdc11657, 0x00000000, 0xbe6144ba, 0xbe2580dd, 0x3e411657, 0x3df8414b, 0x3d80b98f, 0xbd2580dd, 0xbd80b98f, 0xbe4ee114, 0xbe411657, 0x3da580dd, 0x3e6144ba, 0xbda580dd, 0x3dc11657, 0x3e4ee114, 0xbd00b98f, 0x3d2580dd, 0xbe20e7f3, 0xbdf8414b, 0x3e80b98f, 0x3e2580dd, 0x3e00b98f, 0x00000000, 0x00000000, 0xbe2580dd, 0xbe00b98f, 0x3df8414b, 0xbe80b98f, 0xbd2580dd, 0x3e20e7f3, 0xbe4ee114, 0x3d00b98f, 0x3da580dd, 0xbdc11657, 0xbda580dd, 0xbe6144ba, 0x3e4ee114, 0x3e411657, 0x3d2580dd, 0x3d80b98f, 0xbdf8414b, 0xbd80b98f, 0x3e2580dd, 0xbe411657, 0x00000000, 0x3e6144ba, 0xbe2580dd, 0x3dc11657, 0x3df8414b, 0xbd00b98f, 0xbd2580dd, 0xbe20e7f3, 0xbe4ee114, 0x3e80b98f, 0x3da580dd, 0x3e00b98f, 0xbda580dd, 0x00000000, 0x3e4ee114, 0xbe00b98f, 0x3d2580dd, 0xbe80b98f, 0xbdf8414b, 0x3e20e7f3, 0x3e2580dd, 0x3d00b98f, 0x00000000, 0xbdc11657, 0xbe2580dd, 0xbe6144ba, 0x3df8414b, 0x3e411657, 0xbd2580dd, 0x3d80b98f, 0xbe4ee114, 0xbd80b98f, 0x3da580dd, 0xbe411657, 0xbda580dd, 0x3e6144ba, 0x3e4ee114, 0x3dc11657, 0x3d2580dd, 0xbd00b98f, 0xbdf8414b, 0xbe20e7f3, 0x3e2580dd, 0x3e80b98f, 0x00000000, 0x3e00b98f, 0xbe2580dd, 0x00000000, 0x3df8414b, 0xbe00b98f, 0xbd2580dd, 0xbe80b98f, 0xbe4ee114, 0x3e20e7f3, 0x3da580dd, 0x3d00b98f, 0xbda580dd, 0xbdc11657, 0x3e4ee114, 0xbe6144ba, 0x3d2580dd, 0x3e411657, 0xbdf8414b, 0x3d80b98f, 0x3e2580dd, 0xbd80b98f, 0x00000000, 0xbe411657, 0xbe2580dd, 0x3e6144ba, 0x3df8414b, 0x3dc11657, 0xbd2580dd, 0xbd00b98f, 0xbe4ee114, 0xbe20e7f3, 0x3da580dd, 0x3e80b98f, 0xbda580dd, 0x3e00b98f, 0x3e4ee114, 0x00000000, 0x3d2580dd, 0xbe00b98f, 0xbdf8414b, 0xbe80b98f, 0x3e2580dd, 0x3e20e7f3, 0x00000000, 0x3d00b98f, 0xbe2580dd, 0xbdc11657, 0x3df8414b, 0xbe6144ba, 0xbd2580dd, 0x3e411657, 0xbe4ee114, 0x3d80b98f, 0x3da580dd, 0xbd80b98f, 0xbda580dd, 0xbe411657, 0x3e4ee114, 0x3e6144ba, 0x3d2580dd, 0x3dc11657, 0xbdf8414b, 0xbd00b98f, 0x3e2580dd, 0xbe20e7f3, 0x00000000, 0x3e80b98f, 0xbe2580dd, 0x3e00b98f, 0x3df8414b, 0x00000000, 0xbd2580dd, 0xbe00b98f, 0xbe4ee114, 0xbe80b98f, 0x3da580dd, 0x3e20e7f3, 0xbda580dd, 0x3d00b98f, 0x3e4ee114, 0xbdc11657, 0x3d2580dd, 0xbe6144ba, 0xbdf8414b, 0x3e411657, 0x3e2580dd, 0x3d80b98f, 0x00000000, 0xbd80b98f, 0xbe2580dd, 0xbe411657, 0x3df8414b, 0x3e6144ba, 0xbd2580dd, 0x3dc11657, 0xbe4ee114, 0xbd00b98f, 0x3da580dd, 0xbe20e7f3, 0xbda580dd, 0x3e80b98f, 0x3e4ee114, 0x3e00b98f, 0x3d2580dd, 0x00000000, 0xbdf8414b, 0xbe00b98f, 0x3e2580dd, 0xbe80b98f, 0x00000000, 0x3e20e7f3, 0xbe2580dd, 0x3d00b98f, 0x3df8414b, 0xbdc11657, 0xbd2580dd, 0xbe6144ba, 0xbe4ee114, 0x3e411657, 0x3da580dd, 0x3d80b98f, 0xbda580dd, 0xbd80b98f, 0x3e4ee114, 0xbe411657, 0x3d2580dd, 0x3e6144ba, 0xbdf8414b, 0x3dc11657, 0x3e2580dd, 0xbd00b98f, 0x00000000, 0xbe20e7f3, 0xbe2580dd, 0x3e80d5b0, 0x3df8414b, 0x3dfe8a3e, 0xbd2580dd, 0xbc88e5de, 0xbe4ee114, 0xbe22fbba, 0x3da580dd, 0xbe8d3245, 0xbda580dd, ];
    pub const HYPER_3: [u32; 128] = [0xbe715bef, 0x3f014cad, 0xbf0ccaf6, 0x3dcee116, 0x3ef15bef, 0xbe9b28d0, 0x3e20e7f4, 0x3ecee116, 0xbe20e7f4, 0x00000000, 0xbef15bef, 0xbecee116, 0x3f0ccaf6, 0x3e9b28d0, 0x3e715bef, 0xbdcee116, 0xbda0e7f4, 0xbf014cad, 0xbec921f2, 0x3e4ee116, 0x3f20e7f4, 0xbe4ee116, 0x3ea0e7f4, 0x3f014cad, 0x00000000, 0x3dcee116, 0xbea0e7f4, 0xbe9b28d0, 0xbf20e7f4, 0x3ecee116, 0x3ec921f2, 0x00000000, 0x3da0e7f4, 0xbecee116, 0xbe715bef, 0x3e9b28d0, 0xbf0ccaf6, 0xbdcee116, 0x3ef15bef, 0xbf014cad, 0x3e20e7f4, 0x3e4ee116, 0xbe20e7f4, 0xbe4ee116, 0xbef15bef, 0x3f014cad, 0x3f0ccaf6, 0x3dcee116, 0x3e715bef, 0xbe9b28d0, 0xbda0e7f4, 0x3ecee116, 0xbec921f2, 0x00000000, 0x3f20e7f4, 0xbecee116, 0x3ea0e7f4, 0x3e9b28d0, 0x00000000, 0xbdcee116, 0xbea0e7f4, 0xbf014cad, 0xbf20e7f4, 0x3e4ee116, 0x3ec921f2, 0xbe4ee116, 0x3da0e7f4, 0x3f014cad, 0xbe715bef, 0x3dcee116, 0xbf0ccaf6, 0xbe9b28d0, 0x3ef15bef, 0x3ecee116, 0x3e20e7f4, 0x00000000, 0xbe20e7f4, 0xbecee116, 0xbef15bef, 0x3e9b28d0, 0x3f0ccaf6, 0xbdcee116, 0x3e715bef, 0xbf014cad, 0xbda0e7f4, 0x3e4ee116, 0xbec921f2, 0xbe4ee116, 0x3f20e7f4, 0x3f014cad, 0x3ea0e7f4, 0x3dcee116, 0x00000000, 0xbe9b28d0, 0xbea0e7f4, 0x3ecee116, 0xbf20e7f4, 0x00000000, 0x3ec921f2, 0xbecee116, 0x3da0e7f4, 0x3e9b28d0, 0xbe715bef, 0xbdcee116, 0xbf0ccaf6, 0xbf014cad, 0x3ef15bef, 0x3e4ee116, 0x3e20e7f4, 0xbe4ee116, 0xbe20e7f4, 0x3f014cad, 0xbef15bef, 0x3dcee116, 0x3f0ccaf6, 0xbe9b28d0, 0x3e715bef, 0x3ecee116, 0xbda0e7f4, 0x00000000, 0xbec921f2, 0xbecee116, 0x3f20e7f4, 0x3e9b28d0, 0x3ea0e7f4, 0xbdcee116, 0x00000000, 0xbf014cad, ];
    pub const VINTAGE_1: [u32; 256] = [0xbf20e9b7, 0xbf014e04, 0x3ec9224d, 0x3e4ed617, 0x3da12860, 0xbe4ed893, 0xbe71392d, 0x3f0152c0, 0xbf0cca56, 0x3dcee6fd, 0x3ef14b10, 0xbe9b354f, 0x3e20c2dc, 0x3eced456, 0xbe20e905, 0x378b975a, 0xbef15585, 0xbeced66b, 0x3f0cc8bb, 0x3e9b2a68, 0x3e71569c, 0xbdceecaf, 0xbda0ca36, 0xbf014e09, 0xbec91e35, 0x3e4ee57b, 0x3f20e521, 0xbe4ed998, 0x3ea0e4a6, 0x3f014a39, 0x38ae77ae, 0x3dcef3d1, 0xbea0d2a1, 0xbe9b1d48, 0xbf20dcda, 0x3ecee3d3, 0x3ec92ad9, 0xb8832ff8, 0x3da0c412, 0xbeceee03, 0xbe71836e, 0x3e9b2464, 0xbf0cd02d, 0xbdcedc81, 0x3ef160ca, 0xbf014faa, 0x3e20dc33, 0x3e4ed860, 0xbe20fc31, 0xbe4ee098, 0xbef151c1, 0x3f0149a0, 0x3f0cd3ed, 0x3dceb11b, 0x3e715b93, 0xbe9b2c96, 0xbda11b39, 0x3ecee615, 0xbec92ba5, 0xb822d323, 0x3f20e5c6, 0xbecee2cb, 0x3ea0ec71, 0x3e9b2e51, 0x38e0a24c, 0xbdced15d, 0xbea0d312, 0xbf0147e8, 0xbf20dfd8, 0x3e4ee78e, 0x3ec91fe1, 0xbe4eea06, 0x3da0d15a, 0x3f014ca1, 0xbe715f9d, 0x3dcec202, 0xbf0cceed, 0xbe9b37d9, 0x3ef15015, 0x3ecedeef, 0x3e20e3d1, 0x37f816e8, 0xbe20dcbc, 0xbecee8c3, 0xbef15616, 0x3e9b2010, 0x3f0cceb7, 0xbdcede1f, 0x3e71659f, 0xbf014997, 0xbda0f7b7, 0x3e4f00d5, 0xbec92783, 0xbe4ead16, 0x3f20ea16, 0x3f0154f2, 0x3ea0eb51, 0x3dcec359, 0xb7cafb6d, 0xbe9b4210, 0xbea0ea13, 0x3ecec197, 0xbf20e819, 0xb907986c, 0x3ec92407, 0xbecedfdc, 0x3da0f19f, 0x3e9b2be1, 0xbe7172f5, 0xbdcedc07, 0xbf0cd3a2, 0xbf014b8e, 0x3ef14efd, 0x3e4eddf0, 0x3e20e74a, 0xbe4ef5b3, 0xbe20d812, 0x3f01446b, 0xbef1601b, 0x3dcea344, 0x3f0cc8e7, 0xbe9b2ba9, 0x3e716965, 0x3ecef1e8, 0xbda0b32b, 0x394bc745, 0xbec91776, 0xbeced328, 0x3f20e635, 0x3e9b272b, 0x3ea0e60b, 0xbdcef332, 0x38b5bdfd, 0xbf014b89, 0xbea0e2fc, 0x3e4ede0a, 0xbf20edbf, 0xbe4f02e9, 0x3ec91339, 0x3f014210, 0x3da0bdc1, 0x3dcecd1e, 0xbe7171a0, 0xbe9b1a2e, 0xbf0ccdd4, 0x3eceeb27, 0x3ef162ea, 0x37bfb638, 0x3e21042d, 0xbeced2f0, 0xbe20d492, 0x3e9b3150, 0xbef15808, 0xbdcf1972, 0x3f0cce09, 0xbf0153a1, 0x3e716b8d, 0x3e4eee8f, 0xbda0c12a, 0xbe4eba5d, 0xbec91812, 0x3f015480, 0x3f20ebc1, 0x3dcedf55, 0x3ea0f0b0, 0xbe9b348a, 0xb7d542be, 0x3eced10c, 0xbea0f433, 0xb88dc549, 0xbf20e7fb, 0xbeced351, 0x3ec926ae, 0x3e9b4042, 0x3da0eec1, 0xbdced220, 0xbe7157fd, 0xbf015202, 0xbf0ccc8f, 0x3e4ece4e, 0x3ef14e5d, 0xbe4efb28, 0x3e20cd73, 0x3f0144b5, 0xbe20dda4, 0x3dcecd0d, 0xbef14f60, 0xbe9b190b, 0x3f0cc985, 0x3ecef5ca, 0x3e7136c5, 0x37bc1cf0, 0xbda130d6, 0xbeceee35, 0xbec923d0, 0x3e9b21c6, 0x3f20f008, 0xbdcedb06, 0x3ea0f317, 0xbf0149a3, 0xb82610e8, 0x3e4efd2d, 0xbea0ed1a, 0xbe4ecd18, 0xbf20e805, 0x3f014e99, 0x3ec92be5, 0x3dcf0f28, 0x3da11964, 0xbe9b1712, 0xbe715c00, 0x3eceed22, 0xbf0cc971, 0x38733b89, 0x3ef16654, 0xbeced9c1, 0x3e20e8c4, 0x3e9b2860, 0xbe20eb3f, 0xbdcee65f, 0xbef15ec5, 0xbf01496d, 0x3f0cc7e3, 0x3e4edd72, 0x3e714f7c, 0xbe4f00f1, 0xbda0f694, 0x3f014998, 0xbec91eec, 0x3dcf0ff8, 0x3f20e5e3, 0xbe9b1c46, 0x3ea0e132, 0x3eceea5c, 0x3734ebfb, 0x370938b0, 0xbea0e633, 0xbecee37e, 0xbf20e7fe, 0x3e9b33e2, 0x3ec92a15, 0xbdcea5aa, 0x3da0f65b, 0xbf0149a8, 0xbe717e45, 0x3e4eee2a, 0xbf0cd08b, 0xbe4ecf24, 0x3ef16e7d, 0x3f0149a2, 0x3e210d0e, 0x3dce9996, 0xbe20f7d7, 0xbe9b2b3c, 0xbef16ea9, 0x3ecef188, ];
    pub const VINTAGE_2: [u32; 256] = [0x3f0cfddb, 0xb8fc8167, 0x3e7203d7, 0xbecf7646, 0xbda15517, 0x3e9bb625, 0xbeca239d, 0xbdd0152e, 0x3f21e69b, 0xbf0224bc, 0x3ea20a9f, 0x3e507213, 0xb8d7ebf0, 0xbe50b7a2, 0xbea28cf9, 0x3f029c67, 0xbf22bdcb, 0x3dd12888, 0x3ecbb1f9, 0xbe9d2922, 0x3da3184a, 0x3ed1ba15, 0xbe75598e, 0xb891e994, 0xbf0ef703, 0xbed27223, 0x3efab311, 0x3e9e23d0, 0x3e4a9a15, 0xbdc2e7c8, 0xbda5a44d, 0xbef898ff, 0xbec1764b, 0x3e8cafa8, 0x3f26b20b, 0xbdcd0af6, 0x3e9c9073, 0x3f2166d6, 0xbc49291e, 0x3e33aa48, 0xbea2ee2f, 0xbea24b8d, 0x3f3839f8, 0x3ea998d2, 0x3eb5559c, 0xbdff6c65, 0xbb6899a9, 0xbf09ef77, 0xbea7dd28, 0x3e5e6786, 0xbf26a557, 0xbe23d82f, 0x3ebdd0b7, 0xbf08ba25, 0x3b3d6371, 0x3e711adf, 0xbeaaf5f2, 0xbe1ccf26, 0xbf27324a, 0x3f1c119c, 0x3ec7af64, 0x3e60d9ea, 0x3cb13ce6, 0xbe442d89, 0xbea2c66c, 0x3f030663, 0xbf134a7b, 0x3c877ef3, 0x3f1f652d, 0xbefaf56d, 0x3eccbfe2, 0x3e4774bd, 0x3dafec58, 0xbe71474e, 0xbe912114, 0xbf22c4a2, 0x3f421462, 0x3e127883, 0x3ed7ea74, 0xbe713bc9, 0x3d9096c2, 0x3f0c694b, 0xbe9c3cd8, 0x3e205b62, 0xbf2b7c39, 0xbe7456eb, 0x3ed13404, 0x3f095f66, 0x3da794ae, 0x3e02a924, 0xbe914aeb, 0xbea43697, 0xbf29666d, 0x3eb6bfee, 0x3ecfc7f2, 0xbe22e3fc, 0x3da4e4ad, 0xbf26c4e8, 0xbe8a0377, 0x3da1f716, 0xbf25a0eb, 0xbea9bf62, 0x3ed97d7a, 0x3ee9fc9e, 0x3e2795a8, 0x3d96170f, 0xbd06ba9c, 0xbea01c9f, 0xbe84e181, 0x3ef3d098, 0x3f5846b8, 0x3d9b350a, 0x3eef7575, 0xbea633f7, 0x3dd2f318, 0x3ee87c27, 0xbe76ec4a, 0x3c0d0f72, 0xbf19fb5c, 0xbef9c6e6, 0x3ee4a9ee, 0x3e38f457, 0x3d9adead, 0xbea75bd5, 0xbe8481d4, 0x3ecf2a1d, 0xbf17f536, 0xbc856606, 0x3ef0d1da, 0xbed4e7fd, 0x3dae21cf, 0x3ec8e3f8, 0xbe8815c3, 0x3b3a5fa6, 0xbf192867, 0xbecaae5c, 0x3ef90a38, 0x3ecccf21, 0x3dcf3add, 0xbba1cf0d, 0xbe7ec335, 0xbed51f95, 0xbf025f97, 0x3eb03caa, 0x3f3e5781, 0xbe1b2662, 0x3f02b832, 0x3f06f0b2, 0x3e36b95b, 0x3bd22326, 0xbe564c05, 0xbef0fb5e, 0xbf147e6e, 0x3e9e50d5, 0x3f06dafc, 0xbdc7269c, 0x3e208fe4, 0xbefc55a9, 0xbe71c5b1, 0x3ea80c61, 0xbf1c9105, 0xbd964c52, 0x3f031ec6, 0xbef7cf55, 0x3e2cfd7d, 0x3ea61bfa, 0xbe5cf69b, 0xbdb71864, 0xbf1bc800, 0x3f2fad49, 0x3f019edc, 0x3e42f172, 0x3e2c2e67, 0xbeb06a46, 0xbe50a951, 0x3eb1b623, 0xbf19138e, 0xbe113551, 0x3f07a11e, 0xbf153cac, 0x3e8e2b94, 0x3e6c945a, 0x3da1a339, 0xbe2da0ea, 0xbe2b372f, 0xbf1146d8, 0xbf03f72f, 0x3e8453e0, 0x3f11763f, 0xbe1ff860, 0x3e476952, 0x3f29b350, 0xbe25ca76, 0x3e7bb35d, 0xbf0b819f, 0xbe4e1ab3, 0x3f0a5490, 0x3f09a04d, 0x3e28c829, 0xbb3701f9, 0xbe368a15, 0xbf0ba9d1, 0xbf08a939, 0x3e47c0c0, 0x3f10179b, 0xbe82190f, 0x3e2a8b49, 0xbf2c9502, 0xbe417a46, 0x3e27a4c1, 0xbf09022f, 0xbe7394e8, 0x3f13918a, 0x3f19762d, 0x3e34cd89, 0x3e3937b6, 0xbe239a99, 0xbe73e71d, 0xbecc63b4, 0x3f16f195, 0xbf1a328c, 0x3e0f1d04, 0x3f229ae1, 0xbeb95711, 0x3e89868c, 0x3eafdec2, 0xbe0bd0c5, 0xbe549e9f, 0xbf032a4f, 0xbf3749b2, 0x3f221f1f, 0x3daaf429, 0x3e728cd8, 0xbeaed8a8, 0xbe2f6322, 0x3f01ab9f, 0xbf0b470f, 0x3dcf5325, 0x3f1faa73, 0xbe9f61c9, 0x3e817b5b, 0x3f06dfec, 0xbe1d91b4, 0x3dd46fc2, 0xbf0d0dff, 0xbea4eb42, 0x3f1cc1ed, 0x3ef9b999, 0x3e8386b5, 0xbc9bd1c3, 0xbe122589, 0xbf12aee1, 0xbf0ba8bc, 0x3e0afca8, 0xbf5d8ae9, 0xbec20524, ];
    pub const FRUITY_PARAMS: [u32; 12] = [0x3f000000, 0x3ee66666, 0x3eaa8000, 0x3e99999a, 0x3f000000, 0x3f333333, 0x3cb80000, 0x00000000, 0x00000000, 0x00000000, 0x3f000000, 0x00000000, ];

    fn bits(v: &[f32]) -> Vec<u32> {
        v.iter().map(|x| x.to_bits()).collect()
    }
    fn ramp(n: usize, off: usize) -> Vec<f32> {
        let mut io = vec![0.0f32; 2 * n];
        for i in 0..n {
            io[2 * i] = (((off + i) * 13 % 17) as i32 - 8) as f32 / 9.0;
            io[2 * i + 1] = (((off + i) * 7 % 11) as i32 - 5) as f32 / 7.0;
        }
        io
    }
    fn norm64(raw: i32, lo: i32, hi: i32) -> f32 {
        ((raw - lo) as f64 / (hi - lo) as f64) as f32
    }

    #[test]
    fn fruity_chorus_matches_the_cpp() {
        let mut e = fruitychorusfx::Engine::new();
        e.set_rate(44100);
        let mut io = ramp(64, 0);
        e.render(&io.clone(), &mut io, 64);
        assert_eq!(bits(&io), FRUITY_1);
        for (k, v) in [(0, 900), (1, 4000), (2, 800), (3, 2222), (6, 700), (9, 60), (10, 4000), (11, 900)] {
            e.set_param(k, v);
        }
        let mut io = ramp(64, 64);
        e.render(&io.clone(), &mut io, 64);
        assert_eq!(bits(&io), FRUITY_2);
    }

    #[test]
    fn hyper_chorus_matches_the_cpp() {
        let mut e = hyperchorusfx::Engine::new(0);
        e.set_rate(44100.0);
        for i in 0..hyperchorusfx::PARAMS {
            e.set_param(i as i32, norm64(hyperchorusfx::DEFAULTS[i], hyperchorusfx::RAW_MIN[i], hyperchorusfx::RAW_MAX[i]));
        }
        let mut io = ramp(128, 0);
        e.render(&io.clone(), &mut io, 128);
        assert_eq!(bits(&io), HYPER_1);
        for (k, v) in [(0, 0.9), (2, 0.8), (3, 0.7), (6, 1.0), (7, 0.5), (8, 0.6), (9, 0.8), (10, 0.4)] {
            e.set_param(k, v);
        }
        let mut io = ramp(128, 128);
        e.render(&io.clone(), &mut io, 128);
        let a = bits(&io);
        if a != HYPER_2 {
            let i = a.iter().zip(HYPER_2.iter()).position(|(x, y)| x != y).unwrap();
            panic!("first diff at {i}: {:08x} vs {:08x} (subnormal {} {})", a[i], HYPER_2[i], f32::from_bits(a[i]).is_subnormal(), f32::from_bits(HYPER_2[i]).is_subnormal());
        }
        assert_eq!(hyperchorusfx::rand_state(20), 0x953cdbe5);
        assert_eq!(hyperchorusfx::rand_state(4), 0xe7847115);
        let mut e1 = hyperchorusfx::Engine::new(1);
        e1.set_rate(48000.0);
        for i in 0..hyperchorusfx::PARAMS {
            e1.set_param(i as i32, 0.5);
        }
        let mut io = ramp(64, 3);
        e1.render(&io.clone(), &mut io, 64);
        assert_eq!(bits(&io), HYPER_3);
    }

    #[test]
    fn vintage_chorus_matches_the_cpp() {
        let mut e = vintagechorusfx::Engine::new(0);
        e.set_rate(44100.0);
        for i in 0..vintagechorusfx::PARAMS {
            e.set_param(i as i32, norm64(vintagechorusfx::DEFAULTS[i], vintagechorusfx::RAW_MIN[i], vintagechorusfx::RAW_MAX[i]));
        }
        e.settle();
        let mut io = ramp(128, 0);
        e.render(&io.clone(), &mut io, 128, 120.0, 0.0, true);
        assert_eq!(bits(&io), VINTAGE_1);
        for (k, v) in [(0, 1.0), (2, 0.6), (3, 1.0), (4, 0.8), (5, 0.7), (6, 0.4), (7, 0.9), (9, 1.0), (10, 0.6), (11, 0.4), (12, 0.7), (13, 0.5), (14, 1.0)] {
            e.set_param(k, v);
        }
        let mut io = ramp(128, 128);
        e.render(&io.clone(), &mut io, 128, 100.0, 4.0, true);
        assert_eq!(bits(&io), VINTAGE_2);
    }

    #[test]
    fn frontends_match_the_cpp() {
        let mut p = [0.0f32; 12];
        fruitychorusfx::to_params(&fruitychorusfx::DEFAULTS, &mut p);
        assert_eq!(bits(&p), FRUITY_PARAMS);
        assert_eq!(fruitychorusfx::from_params(&p), fruitychorusfx::DEFAULTS);
        assert_eq!(chorus_controls("Fruity Chorus"), 12);
        assert_eq!(chorus_controls("Hyper Chorus"), 11);
        assert_eq!(chorus_controls("Vintage Chorus"), 17);
        assert_eq!(chorus_controls("Other"), 0);
        assert_eq!(fruitychorusfx::param_text(1, 0.5), "10.24 ms");
        assert_eq!(hyperchorusfx::param_text(8, 0.0), "off");
        assert_eq!(vintagechorusfx::param_text(0, 0.9), "custom");
        assert_eq!(vintagechorusfx::param_text(13, 0.5), "-65.0 dB");
    }

    fn fl_state(version: i32, raw: &[i32]) -> Vec<u8> {
        let mut v = version.to_le_bytes().to_vec();
        for r in raw {
            v.extend_from_slice(&r.to_le_bytes());
        }
        v
    }

    // ChorusFx.cpp's FL import: exact chorus for name + saved state.
    #[test]
    fn chorus_from_fl_import() {
        let (kind, p) = chorus_from_fl("Fruity Chorus", &fl_state(1, &fruitychorusfx::DEFAULTS)).unwrap();
        assert_eq!(kind, ChorusKind::Fruity);
        assert_eq!(bits(&p), FRUITY_PARAMS);

        let (kind, p) = chorus_from_fl("Hyper Chorus", &fl_state(1, &hyperchorusfx::DEFAULTS)).unwrap();
        assert_eq!(kind, ChorusKind::Hyper);
        assert_eq!(p.len(), hyperchorusfx::PARAMS);
        assert!((p[0] - 0.4).abs() < 1e-7); // delay 400 of 0…1000
        assert_eq!(p[7], 1.0); // low-pass 22000 at its top

        let (kind, p) = chorus_from_fl("Vintage Chorus", &fl_state(1, &vintagechorusfx::DEFAULTS)).unwrap();
        assert_eq!(kind, ChorusKind::Vintage);
        assert_eq!(p.len(), vintagechorusfx::PARAMS);
        assert_eq!(vintagechorusfx::from_params(&p), vintagechorusfx::DEFAULTS);

        // unreadable states and other plugins import as nothing
        assert!(chorus_from_fl("Fruity Chorus", &fl_state(2, &fruitychorusfx::DEFAULTS)).is_none());
        assert!(chorus_from_fl("Hyper Chorus", &fl_state(3, &hyperchorusfx::DEFAULTS)).is_none());
        assert!(chorus_from_fl("Vintage Chorus", &fl_state(2, &vintagechorusfx::DEFAULTS)).is_none());
        assert!(chorus_from_fl("Fruity Chorus", &[1, 0]).is_none());
        assert!(chorus_from_fl("fruity chorus", &fl_state(1, &fruitychorusfx::DEFAULTS)).is_none());
        assert!(chorus_from_fl("Other", &fl_state(1, &fruitychorusfx::DEFAULTS)).is_none());
    }

    #[test]
    fn number_chorus_instances_walk() {
        let slot = |kind: ChorusKind, branches: Vec<Vec<ChorusSlotView>>| ChorusSlotView {
            kind,
            state: vec![0xEE],
            branches,
        };
        let mut chains = vec![
            vec![
                slot(ChorusKind::Hyper, vec![]),
                slot(ChorusKind::Fruity, vec![]),
                slot(
                    ChorusKind::Vintage,
                    vec![vec![slot(ChorusKind::Hyper, vec![]), slot(ChorusKind::Vintage, vec![])]],
                ),
            ],
            vec![
                slot(ChorusKind::Vintage, vec![]),
                slot(ChorusKind::Other, vec![vec![slot(ChorusKind::Hyper, vec![])]]),
            ],
        ];
        number_chorus_instances(&mut chains);
        let inst = hyperchorusfx::instance_of;
        // Hyper and Vintage count separately, in walk order across tracks.
        assert_eq!(inst(&chains[0][0].state), 0);
        assert_eq!(chains[0][1].state, vec![0xEE]); // Fruity untouched
        assert_eq!(inst(&chains[0][2].state), 0); // first Vintage
        assert_eq!(inst(&chains[0][2].branches[0][0].state), 1); // branch Hyper
        assert_eq!(inst(&chains[0][2].branches[0][1].state), 1); // branch Vintage
        assert_eq!(inst(&chains[1][0].state), 2); // second track's Vintage
        assert_eq!(inst(&chains[1][1].branches[0][0].state), 2); // Hyper through Other
        assert_eq!(chains[0][0].state, hyperchorusfx::instance_state(0));
    }

}
