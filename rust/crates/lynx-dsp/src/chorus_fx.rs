//! Port of `src/core/ChorusFx.{h,cpp}`: FL Studio's chorus family as LYNX mixer effects,
//! exact engines rebuilt from the plugin's behaviour.
//!
//! The C++ import helpers (`chorusControls`, `chorusFromFl`, `numberChorusInstances`)
//! build `EffectSlot`s and need `Song.h`; per the crate layout they stay out of this
//! crate. Everything they would hand the engines - the state/parameter mapping, the
//! info tables and texts, the instance-state bytes and the engines themselves with
//! their `Effect` wrappers - is here. The engines process samples one at a time in
//! the C++'s own operation order (the reference runs them under FTZ/DAZ), so the
//! values below are the C++'s bit-exact results.


/// `Song.h`'s ticks per quarter note.
pub const SONG_PPQ: f64 = 960.0;

/// The SSE mode for the duration of a render: `bits` are or-ed into MXCSR (0x8040 =
/// flush-to-zero + denormals-are-zero, 0xE040 = the same with rounding toward zero),
/// exactly like the C++ `CsrMode`. On other targets it is a no-op.
struct CsrMode {
    #[cfg(any(target_arch = "x86", target_arch = "x86_64"))]
    saved: u32,
}

impl CsrMode {
    fn new(bits: u32) -> Self {
        #[cfg(any(target_arch = "x86", target_arch = "x86_64"))]
        {
            #[cfg(target_arch = "x86")]
            use core::arch::x86::{_mm_getcsr, _mm_setcsr};
            #[cfg(target_arch = "x86_64")]
            use core::arch::x86_64::{_mm_getcsr, _mm_setcsr};
            // SAFETY: only the calling thread's MXCSR is touched, and it is restored on drop.
            let saved = unsafe { _mm_getcsr() };
            unsafe { _mm_setcsr((saved & !0x6000u32) | bits) };
            Self { saved }
        }
        #[cfg(not(any(target_arch = "x86", target_arch = "x86_64")))]
        {
            let _ = bits;
            Self {}
        }
    }
}

#[cfg(any(target_arch = "x86", target_arch = "x86_64"))]
impl Drop for CsrMode {
    fn drop(&mut self) {
        #[cfg(target_arch = "x86")]
        use core::arch::x86::_mm_setcsr;
        #[cfg(target_arch = "x86_64")]
        use core::arch::x86_64::_mm_setcsr;
        // SAFETY: restores the mode saved by `new`.
        unsafe { _mm_setcsr(self.saved) };
    }
}

fn i32_at(d: &[u8], o: usize) -> i32 {
    i32::from_le_bytes([d[o], d[o + 1], d[o + 2], d[o + 3]])
}

fn norm(raw: i32, lo: i32, hi: i32) -> f32 {
    ((raw - lo) as f32 / (hi - lo) as f32).clamp(0.0, 1.0)
}

fn raw_from(v01: f32, lo: i32, hi: i32) -> i32 {
    lo + ((v01 as f64).clamp(0.0, 1.0) * (hi - lo) as f64).round() as i32
}

/// FL's control value: `(raw - min) * (1 / (max - min))` in double, clamped, as float.
fn fl_value(raw: i32, lo: i32, hi: i32) -> f32 {
    ((raw - lo) as f64 * (1.0 / (hi - lo) as f64)).clamp(0.0, 1.0) as f32
}

fn trunc_i(v: f64) -> i32 {
    v as i32
}

// ====================================================================================== Fruity

pub mod fruity {
    use super::{fl_value, i32_at, norm, raw_from, trunc_i};
    use crate::effects::{Effect, EffectInfo, EffectParamInfo, EffectParams};
    use std::any::Any;

    pub const PARAMS: usize = 12;
    pub type State = [i32; PARAMS]; // raw controls, all from 0
    pub const DEFAULTS: State = [512, 2250, 341, 1500, 2500, 3500, 23, 0, 0, 0, 2500, 0];
    pub const RAW_MAX: State = [1024, 5000, 1024, 5000, 5000, 5000, 1024, 1024, 1024, 100, 5000, 1024];

    pub const NAMES: [&str; PARAMS] = [
        "Delay", "Depth", "Stereo", "LFO 1 freq", "LFO 2 freq", "LFO 3 freq", "LFO 1 wave", "LFO 2 wave", "LFO 3 wave",
        "Cross type", "Cross cutoff", "Wet only",
    ];

    /// FL's saved state: i32 version (FL writes 1; a version above 1 is not read), then twelve
    /// i32 in control order.
    pub fn parse(state: &[u8]) -> Option<State> {
        if state.len() < 4 + 4 * PARAMS || i32_at(state, 0) > 1 {
            return None;
        }
        let mut s = [0i32; PARAMS];
        for i in 0..PARAMS {
            s[i] = i32_at(state, 4 + 4 * i);
        }
        Some(s)
    }

    pub fn to_params(s: &State) -> Vec<f32> {
        (0..PARAMS).map(|i| norm(s[i], 0, RAW_MAX[i])).collect()
    }

    pub fn to_params_into(s: &State, p: &mut [f32]) {
        for i in 0..PARAMS {
            p[i] = norm(s[i], 0, RAW_MAX[i]);
        }
    }

    pub fn from_params(p: &[f32]) -> State {
        let mut s = [0i32; PARAMS];
        for i in 0..PARAMS {
            s[i] = raw_from(p[i], 0, RAW_MAX[i]);
        }
        s
    }

    pub fn param_name(param: usize) -> &'static str {
        if param < PARAMS {
            NAMES[param]
        } else {
            ""
        }
    }

    pub fn param_text(param: usize, value01: f32) -> String {
        let p = param.min(PARAMS - 1);
        let raw = raw_from(value01, 0, RAW_MAX[p]);
        let x = raw as f64 / RAW_MAX[p] as f64;
        match p {
            0 => format!("{:.2} ms", x * 29.95 + 0.05),
            1 => format!("{:.2} ms", x * 5.0 * 4.096 / 64.0 * 32766.0 / 512.0),
            3 | 4 | 5 => format!("{:.3} Hz", x * x * 5.0),
            6 | 7 | 8 => ["parabola", "sharp", "sine", "sharp sine"][((x * 3.0) as i32).clamp(0, 3) as usize].to_string(),
            9 => if x > 0.25 { "low".to_string() } else { "high".to_string() },
            10 => format!("{:.0} Hz", 440.0 * (2.0f64).powf((127.0 * x - 69.0) / 12.0)),
            11 => if x > 0.25 { "on".to_string() } else { "off".to_string() },
            _ => format!("{}%", (100.0 * x).round() as i32),
        }
    }

    pub fn info() -> EffectInfo {
        EffectInfo {
            name: "Fruity Chorus",
            params: (0..PARAMS)
                .map(|k| EffectParamInfo { name: NAMES[k], default_value: norm(DEFAULTS[k], 0, RAW_MAX[k]) })
                .collect(),
        }
    }

    const LINE_SIZE: usize = 4096;
    const LINE_MASK: usize = LINE_SIZE - 1;

    /// The four LFO tables: parabola, its cube, the three-partial sine, its cube; 0...32766.
    fn tables() -> &'static [[[i32; 4096]; 4]; 1] {
        // `static OnceLock` equivalent: compile-time values can't hold the sine sums, so build
        // once per process in a leaked box.
        use std::sync::OnceLock;
        static T: OnceLock<Box<[[[i32; 4096]; 4]; 1]>> = OnceLock::new();
        T.get_or_init(|| {
            let mut t: [[[i32; 4096]; 4]; 1] = [[[0; 4096]; 4]; 1];
            let value = |v: f32| trunc_i((v as f64 + 1.0) * 16383.0);
            let norm3 = 3.0 / (2.0f64.sqrt() * 2.0 + 1.0);
            for i in 0..4096 {
                let f = (i as f64 / 2048.0) as f32;
                let p = if 1.0 > f as f64 {
                    (f * 4.0) * (1.0 - f)
                } else {
                    ((f - 1.0) * -4.0) * (2.0 - f)
                };
                t[0][0][i] = value(p);
                t[0][1][i] = value((p * p) * p);
                let fd = f as f64;
                let s = (fd * 3.1415).sin() + ((fd * 9.4245).sin() + (fd * 6.283).sin()) * 0.3333333333333333;
                let sf = (s * norm3) as f32;
                t[0][2][i] = value(sf);
                t[0][3][i] = value((sf * sf) * sf);
            }
            Box::new(t)
        })
    }

    /// The plugin object: FL's control changes (their sample-rate dependent values use the rate
    /// set when the control is set), the "enabled" reset and the render (interleaved stereo).
    pub struct Engine {
        tab: &'static [[[i32; 4096]; 4]; 1],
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
        line: [Box<[f32]>; 2],
        w: i32,
    }

    impl Default for Engine {
        fn default() -> Self {
            let mut e = Self {
                tab: tables(),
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
                line: [vec![0.0f32; LINE_SIZE].into_boxed_slice(), vec![0.0f32; LINE_SIZE].into_boxed_slice()],
                w: 0,
            };
            e.load(&DEFAULTS);
            e.reset(0, 0, 0);
            e
        }
    }

    impl Engine {
        pub fn new() -> Self {
            Self::default()
        }

        fn cutoff(&mut self) {
            let note = 127.0 * self.x[10] as f64;
            let mut f = ((2.0f64).powf((note - 69.0) / 12.0) * 440.0) as f32 as f64;
            if self.fs as f64 / 4.1 < f {
                f = self.fs as f64 / 4.1;
            }
            let om = (f / self.fs as f64) * 6.283184;
            self.a = ((1.0 - om.sin()) / om.cos()) as f32;
            self.b = ((1.0 - self.a as f64) * 0.5) as f32;
        }

        fn set(&mut self, k: usize, r: i32) {
            self.raw[k] = r;
            let v = fl_value(r, 0, RAW_MAX[k]);
            self.x[k] = v;
            match k {
                0 => self.delay = trunc_i((v as f64 * 29.95 + 0.05) * self.fs as f64 * 4.096),
                1 => self.depth = trunc_i((v * 5.0) as f64 * self.fs as f64 * 4.096 / 64.0),
                2 => self.stereo = trunc_i((v * 4096.0) as f64 * 0.5) - 1,
                3 | 4 | 5 => self.inc[k - 3] = trunc_i((((v * v) * 83886080.0) / self.fs as f32) as f64) as u32,
                6 | 7 | 8 => self.wave[k - 6] = trunc_i((v * 3.0) as f64).clamp(0, 3),
                9 => self.lp_line = 0.25 < v as f64,
                10 => self.cutoff(),
                11 => self.wet_only = 0.25 < v as f64,
                _ => {}
            }
        }

        pub fn set_rate(&mut self, sample_rate: i32) {
            self.fs = sample_rate.max(1);
        }

        pub fn set_param(&mut self, index: usize, raw: i32) {
            if index < PARAMS {
                self.set(index, raw);
            }
        }

        pub fn load(&mut self, s: &State) {
            for i in 0..PARAMS {
                self.set(i, s[i]);
            }
        }

        /// FL's "enabled" notification: filter states and delay lines cleared; LYNX takes the
        /// given start phases (FL draws them at random).
        pub fn reset(&mut self, phase1: u32, phase2: u32, phase3: u32) {
            self.st = [0.0; 2];
            self.prev = [0.0; 2];
            self.line[0].fill(0.0);
            self.line[1].fill(0.0);
            self.w = 0;
            self.phase = [phase1, phase2, phase3];
        }

        pub fn param(&self, index: usize) -> i32 {
            self.raw[index]
        }

        pub fn raw(&self) -> State {
            self.raw
        }

        /// `in` may equal `out` (in place).
        pub fn render(&mut self, input: &[f32], out: &mut [f32], n: usize) {
            let _mode = super::CsrMode::new(0x8040);
            for i in 0..n {
                let xin = [input[2 * i] as f64 * 0.7, input[2 * i + 1] as f64 * 0.7];
                let xin = [xin[0] as f32, xin[1] as f32];
                let mut off = [[0u32; 2]; 3];
                for v in 0..3 {
                    let t = &self.tab[0][self.wave[v] as usize];
                    let j = ((self.phase[v] >> 12) & 0xfff) as usize;
                    let l_l = t[j] as u32;
                    let l_r = t[(j as i32 + self.stereo) as u32 as usize & 0xfff] as u32;
                    off[v][0] = (l_l * self.depth as u32) >> 9;
                    off[v][1] = (l_r * self.depth as u32) >> 9;
                }
                for v in 0..3 {
                    self.phase[v] = self.phase[v].wrapping_add(self.inc[v]);
                }
                let base = (self.w as u32).wrapping_mul(4096).wrapping_sub(self.delay as u32);
                for c in 0..2 {
                    self.st[c] = self.b * (xin[c] + self.prev[c]) + self.a * self.st[c];
                    self.prev[c] = xin[c];
                    self.line[c][self.w as usize] = if self.lp_line { self.st[c] } else { xin[c] - self.st[c] };
                }
                let mut sum = [0f32; 2];
                for c in 0..2 {
                    let l = &self.line[c];
                    let mut acc = 0f32;
                    for v in 0..3 {
                        let u = base.wrapping_sub(off[v][c]);
                        let j = ((u >> 12) & 0xfff) as usize;
                        let fr = u & 0xfff;
                        let dlt = l[(j + 1) & 0xfff] - l[j];
                        let val = (l[j] as f64 + (dlt as f64 * fr as f64) * 0.000244140625) as f32;
                        acc = if v == 0 { val } else { acc + val };
                    }
                    sum[c] = acc;
                }
                self.w = (self.w + 1) & LINE_MASK as i32;
                for c in 0..2 {
                    let o = (sum[c] as f64 * 0.6) as f32;
                    out[2 * i + c] = if self.wet_only { o } else { o + xin[c] };
                }
            }
            for s in &mut self.st {
                if (*s as f64).abs() < 1e-11 {
                    *s = 0.0;
                }
            }
        }
    }

    struct FruityChorusEffect {
        engine: Engine,
        buf: [f32; 1024],
    }

    impl FruityChorusEffect {
        fn new() -> Self {
            Self { engine: Engine::new(), buf: [0.0; 1024] }
        }
    }

    impl Effect for FruityChorusEffect {
        fn prepare(&mut self, sample_rate: f64) {
            self.engine.set_rate(sample_rate.round() as i32);
            let raw = self.engine.raw();
            self.engine.load(&raw); // the rate-dependent values for this rate (as if FL had set it before the state)
        }

        fn reset(&mut self) {
            self.engine.reset(0, 0, 0);
        }

        fn process(&mut self, left: &mut [f32], right: &mut [f32], n: usize, params: &EffectParams, _bpm: f64) {
            let s = from_params_slice(params);
            for i in 0..PARAMS {
                if s[i] != self.engine.param(i) {
                    self.engine.set_param(i, s[i]);
                }
            }
            let mut o = 0;
            while o < n {
                let m = 512.min(n - o);
                for i in 0..m {
                    self.buf[2 * i] = left[o + i];
                    self.buf[2 * i + 1] = right[o + i];
                }
                let mut scratch = self.buf[..2 * m].to_vec();
                self.engine.render(&scratch.clone(), &mut scratch, m);
                self.buf[..2 * m].copy_from_slice(&scratch);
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

    fn from_params_slice(p: &EffectParams) -> State {
        let mut s = [0i32; PARAMS];
        for i in 0..PARAMS {
            s[i] = raw_from(p[i], 0, RAW_MAX[i]);
        }
        s
    }

    pub fn make() -> Box<dyn Effect> {
        Box::new(FruityChorusEffect::new())
    }
}

// ====================================================================================== Hyper

pub mod hyper {
    use super::{fl_value, i32_at, norm, raw_from};
    use crate::effects::{Effect, EffectInfo, EffectParamInfo, EffectParams};
    use std::any::Any;

    pub const PARAMS: usize = 11;
    pub type State = [i32; PARAMS]; // raw controls
    pub const DEFAULTS: State = [400, 500, 400, 400, 300, 300, 0, 22000, 120, 500, 100];
    pub const RAW_MIN: State = [0, 0, 0, 0, 0, 0, 0, 7140, 120, 0, 0];
    pub const RAW_MAX: State = [1000, 1000, 1000, 1000, 1000, 1000, 1, 22000, 10900, 1000, 1000];

    pub const NAMES: [&str; PARAMS] = [
        "Delay", "Feedback", "Mod rate", "Mod amount", "Movement", "Movement speed", "ArachnaChor mode", "Low pass",
        "High pass", "Dry/wet", "LFO phase difference",
    ];

    /// FL's saved state: i32 version (FL writes 2; 3 and above are not read), eleven i32 in
    /// control order, one i32 of the editor (no effect on the sound).
    pub fn parse(state: &[u8]) -> Option<State> {
        if state.len() < 4 + 4 * PARAMS || i32_at(state, 0) >= 3 {
            return None;
        }
        let mut s = [0i32; PARAMS];
        for i in 0..PARAMS {
            s[i] = i32_at(state, 4 + 4 * i);
        }
        Some(s)
    }

    pub fn to_params(s: &State) -> Vec<f32> {
        (0..PARAMS).map(|i| norm(s[i], RAW_MIN[i], RAW_MAX[i])).collect()
    }

    pub fn to_params_into(s: &State, p: &mut [f32]) {
        for i in 0..PARAMS {
            p[i] = norm(s[i], RAW_MIN[i], RAW_MAX[i]);
        }
    }

    pub fn from_params(p: &[f32]) -> State {
        let mut s = [0i32; PARAMS];
        for i in 0..PARAMS {
            s[i] = raw_from(p[i], RAW_MIN[i], RAW_MAX[i]);
        }
        s
    }

    fn from_params_slice(p: &EffectParams) -> State {
        let mut s = [0i32; PARAMS];
        for i in 0..PARAMS {
            s[i] = raw_from(p[i], RAW_MIN[i], RAW_MAX[i]);
        }
        s
    }

    pub fn param_name(param: usize) -> &'static str {
        if param < PARAMS {
            NAMES[param]
        } else {
            ""
        }
    }

    pub fn param_text(param: usize, value01: f32) -> String {
        let p = param.min(PARAMS - 1);
        let raw = raw_from(value01, RAW_MIN[p], RAW_MAX[p]);
        let x = (raw - RAW_MIN[p]) as f64 / (RAW_MAX[p] - RAW_MIN[p]) as f64;
        match p {
            6 => if x >= 0.5 { "on".to_string() } else { "off".to_string() },
            7 => format!("{:.0} Hz", 714.0 * (2.0f64).powf(4.9454355 * x)),
            8 => {
                if x == 0.0 {
                    "off".to_string()
                } else {
                    format!("{:.0} Hz", 12.0 * (2.0f64).powf(6.50515 * x))
                }
            }
            9 => format!("{:.1}% wet", x * 100.0),
            _ => format!("{:.1}", x * 100.0),
        }
    }

    pub fn info() -> EffectInfo {
        EffectInfo {
            name: "Hyper Chorus",
            params: (0..PARAMS)
                .map(|k| EffectParamInfo { name: NAMES[k], default_value: norm(DEFAULTS[k], RAW_MIN[k], RAW_MAX[k]) })
                .collect(),
        }
    }

    /// The C runtime's `rand()` state after `calls` calls from seed 1.
    pub fn rand_state(calls: i32) -> u32 {
        let mut s = 1u32;
        for _ in 0..calls {
            s = rand_step(s);
        }
        s
    }

    fn rand_step(s: u32) -> u32 {
        s.wrapping_mul(214013).wrapping_add(2531011)
    }

    /// 0 when the slot holds none (a state that is not exactly 4 bytes).
    pub fn instance_of(slot_state: &[u8]) -> i32 {
        if slot_state.len() == 4 {
            i32_at(slot_state, 0).clamp(0, 1 << 20)
        } else {
            0
        }
    }

    pub fn instance_state(instance: i32) -> Vec<u8> {
        instance.to_le_bytes().to_vec()
    }

    // the engine's math library: the vector sine (reduction by pi in four parts, odd polynomial
    // of degree 15; the cosine is the sine of |x| + pi/2) and powf for base 2
    fn bits_of(v: f64) -> u64 {
        v.to_bits()
    }

    fn from_bits(u: u64) -> f64 {
        f64::from_bits(u)
    }

    fn crt_sin(x: f64) -> f64 {
        let ax = x.abs();
        let mut k = ax * 0.3183098861837907;
        k += 6755399441055744.0;
        let parity = bits_of(k) << 63;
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
        r = from_bits(bits_of(r) ^ parity);
        let mut q = -7.373344533110665e-13 * r2 + 1.6048095404959637e-10;
        q = q * r2 + -2.505188027386288e-08;
        q = q * r2 + 2.7557316600552628e-06;
        q = q * r2 + -0.00019841269825056256;
        q = q * r2 + 0.008333333333285542;
        q = q * r2 + -0.16666666666666666;
        let t = (r2 * q) * r;
        from_bits(bits_of(r + t) ^ (bits_of(x) & 0x8000000000000000))
    }

    fn crt_sin_cos(x: f64) -> (f64, f64) {
        let ax = x.abs();
        if ax < 7.450580596923828e-09 {
            return (x, 1.0 - (ax * ax) * 0.5);
        }
        (crt_sin(x), crt_sin(ax + 1.5707963267948966))
    }

    const EXP2_TABLE: [f64; 64] = [
        1.0, 1.0108892860517, 1.02189714865412, 1.03302487902123,
        1.04427378242741, 1.05564517836056, 1.06714040067682, 1.07876079775712,
        1.09050773266526, 1.10238258330784, 1.11438674259589, 1.12652161860824,
        1.13878863475669, 1.15118922995298, 1.16372485877758, 1.17639699165028,
        1.18920711500272, 1.2021567314527, 1.21524735998047, 1.22848053610687,
        1.24185781207348, 1.25538075702469, 1.26905095719173, 1.28287001607878,
        1.29683955465101, 1.31096121152476, 1.32523664315974, 1.3396675240533,
        1.35425554693689, 1.36900242297459, 1.38390988196383, 1.39897967253831,
        1.4142135623731, 1.42961333839197, 1.44518080697705, 1.46091779418065,
        1.4768261459395, 1.49290772829126, 1.50916442759342, 1.52559815074454,
        1.54221082540794, 1.55900440023784, 1.57598084510789, 1.59314215134227,
        1.61049033194925, 1.62802742185735, 1.64575547815396, 1.66367658032674,
        1.68179283050743, 1.70010635371852, 1.71861929812248, 1.73733383527371,
        1.7562521603733, 1.77537649252652, 1.79470907500311, 1.8142521755004,
        1.83400808640934, 1.85397912508339, 1.8741676341103, 1.89457598158697,
        1.91520656139715, 1.93606179349229, 1.9571441241754, 1.97845602638795,
    ];    // the table above is written out in full by the port (see below)
    fn round_current(v: f64) -> i32 {
        // the C++ runs this conversion inside the render, under toward-zero rounding:
        // `_mm_cvtsd_si32` (cvtpd2dq) then rounds to nearest integer truncated toward zero
        v as i32
    }

    fn crt_pow2f(e: f32) -> f32 {
        let t = e as f64 * 0.6931471805599453;
        let n = round_current(t * 92.33248261689366);
        let r = t - n as f64 * 0.010830424696249145;
        let q = (r * r) * ((r * 0.16666666666666666) + 0.5) + r;
        let t = EXP2_TABLE[(n & 63) as usize];
        let v = q * t + t;
        from_bits(bits_of(v).wrapping_add(((n >> 6) as u64) << 52)) as f32
    }

    // per voice of a chorus core: delay range (ms), mod rate range (Hz), mod amount range,
    // movement speed range (Hz); the first core's four voices, then the ArachnaChor core's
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

    const VOICE_GAIN: f32 = 1.4144272;

    struct Core {
        o: [f32; 8],
        d: [f32; 4],
        fb: [f32; 4],
        amt: [f32; 4],
        ph_m: [f32; 4],
        inc_m: [f32; 4],
        phd: [f32; 4],
        ph_v: [f32; 4],
        inc_v: [f32; 4],
        mv: [f32; 4],
        line: Box<[f32]>,
        w: u16,
        fs: f64,
        first: usize,
    }

    impl Default for Core {
        fn default() -> Self {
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
                line: vec![0.0f32; 8 * 65536].into_boxed_slice(),
                w: 0,
                fs: 44100.0,
                first: 0,
            }
        }
    }

    impl Core {
        fn set(&mut self, k: usize, x: f32) {
            for l in 0..4 {
                let t = &VOICE_TABLE[self.first + l];
                match k {
                    0 => self.d[l] = (((t[1] - t[0]) * x + t[0]) * 0.001) * self.fs as f32,
                    1 => self.fb[l] = x * 0.7,
                    2 => self.inc_m[l] = ((t[3] - t[2]) * x + t[2]) / self.fs as f32,
                    3 => {
                        let v = (t[5] - t[4]) * x + t[4];
                        self.amt[l] = (v * v) * 5.0e-5f32;
                    }
                    4 => self.mv[l] = x * 0.499,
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
            v - v as i32 as f32
        }

        /// tap with the C++'s own index arithmetic (the base index `w - (u16)(int)delay`)
        fn tap(&self, s: &[f32], delay: f32) -> f32 {
            let base = self.w.wrapping_sub(delay as i32 as u16) as usize;
            let y0 = s[base];
            let y1 = s[(self.w.wrapping_sub(delay as i32 as u16).wrapping_sub(1)) as usize];
            let y2 = s[(self.w.wrapping_sub(delay as i32 as u16).wrapping_sub(2)) as usize];
            let y3 = s[(self.w.wrapping_sub(delay as i32 as u16).wrapping_sub(3)) as usize];
            let c = (y2 - y0) * 0.5;
            let e = (y3 - y1) * 0.5;
            let a = y1 - y2;
            let b = a + c;
            let dd = e + (b + a);
            let f = delay - delay as i32 as f32;
            ((((f * dd) - (dd + b)) * f) + c) * f + y1
        }

        fn process(&mut self, in_l: f32, in_r: f32) {
            let mut dl = [0f32; 4];
            let mut dr = [0f32; 4];
            let mut m = [0f32; 4];
            for l in 0..4 {
                let pr = Self::frac(self.ph_m[l] + self.phd[l]);
                m[l] = ((Self::shape(self.ph_v[l] + self.ph_v[l]) * 4.0) * self.mv[l]) + 0.5;
                let da = self.d[l] * self.amt[l];
                dl[l] = ((Self::shape(self.ph_m[l] + self.ph_m[l]) * 4.0) * da) + self.d[l];
                dr[l] = ((Self::shape(pr + pr) * 4.0) * da) + self.d[l];
            }
            for l in 0..4 {
                let idx = l * 65536 + self.w as usize;
                self.line[idx] = ((1.0 - m[l]).sqrt() * VOICE_GAIN) * in_l + self.fb[l] * self.o[l];
            }
            for l in 0..4 {
                let start = l * 65536;
                self.o[l] = self.tap(&self.line[start..start + 65536], dl[l]);
            }
            for l in 0..4 {
                let idx = (4 + l) * 65536 + self.w as usize;
                self.line[idx] = (((m[l]).sqrt() * VOICE_GAIN) * in_r) + self.o[4 + l] * self.fb[l];
            }
            for l in 0..4 {
                let start = (4 + l) * 65536;
                self.o[4 + l] = self.tap(&self.line[start..start + 65536], dr[l]);
            }
            self.w = self.w.wrapping_add(1);
            for l in 0..4 {
                self.ph_m[l] = Self::frac(self.inc_m[l] + self.ph_m[l]);
                self.ph_v[l] = Self::frac(self.inc_v[l] + self.ph_v[l]);
            }
        }

        fn clear(&mut self) {
            self.o.fill(0.0);
            self.w = 0;
            self.line.fill(0.0);
        }
    }

    // RBJ low-/high-pass with alpha = sin omega; designed in double, stored as float
    fn design(high_pass: bool, f: f64, fs: f64, c: &mut [f32; 5]) {
        let om = (f * 6.283185307179586) * (1.0 / fs);
        let (s, co) = crt_sin_cos(om);
        let inv = 1.0 / (s + 1.0);
        let h = if high_pass { (co + 1.0) * 0.5 } else { (1.0 - co) * 0.5 };
        let m = if high_pass { -(co + 1.0) } else { 1.0 - co };
        c[0] = (inv * h) as f32;
        c[1] = (inv * m) as f32;
        c[2] = (inv * h) as f32;
        c[3] = -(inv * (co * -2.0)) as f32;
        c[4] = -(inv * (1.0 - s)) as f32;
    }

    struct Biquad {
        c: [f32; 5],
        y1: [f32; 2],
        y2: [f32; 2],
        x1: [f32; 2],
        x2: [f32; 2],
    }

    impl Default for Biquad {
        fn default() -> Self {
            Self { c: [0.0; 5], y1: [0.0; 2], y2: [0.0; 2], x1: [0.0; 2], x2: [0.0; 2] }
        }
    }

    impl Biquad {
        fn run(&mut self, ch: usize, x: f32) -> f32 {
            let y = ((self.c[3] * self.y1[ch] + self.c[4] * self.y2[ch]) + self.c[2] * self.x2[ch]) + (self.c[1] * self.x1[ch] + self.c[0] * x);
            self.x2[ch] = self.x1[ch];
            self.x1[ch] = x;
            self.y2[ch] = self.y1[ch];
            self.y1[ch] = y;
            y
        }

        fn clear(&mut self) {
            self.y1 = [0.0; 2];
            self.y2 = [0.0; 2];
            self.x1 = [0.0; 2];
            self.x2 = [0.0; 2];
        }
    }

    /// The Hyper Chorus engine: values 0...1 = (raw - min) / (max - min).
    pub struct Engine {
        core: [Core; 2],
        value: [f32; PARAMS],
        pending: Vec<(usize, f32, f32)>, // id, cur, target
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

    impl Engine {
        pub fn new(instance: i32) -> Self {
            let mut core = [Core::default(), Core::default()];
            core[1].first = 4;
            let mut s = 1u32;
            for _ in 0..16 * instance.max(0) {
                s = rand_step(s);
            }
            {
                let mut draw = || {
                    s = rand_step(s);
                    (((s >> 16) & 0x7fff) as i32 as f64 * 3.051850947599719e-05) as f32
                };
                for c in &mut core {
                    for p in &mut c.ph_m {
                        *p = draw().clamp(0.0, 1.0);
                    }
                    for p in &mut c.ph_v {
                        *p = draw().clamp(0.0, 1.0);
                    }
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
                lp: Biquad::default(),
                hp: Biquad::default(),
            }
        }

        fn apply(&mut self, k: usize, x: f32) {
            match k {
                6 => self.arachna = x >= 0.5,
                7 => {
                    let f = (crt_pow2f(4.9454355 * x) * 714.0) as f64;
                    let mut c = self.lp.c;
                    design(false, f, self.fs, &mut c);
                    self.lp.c = c;
                }
                8 => {
                    let f = (crt_pow2f(6.50515 * x) * 12.0) as f64;
                    let mut c = self.hp.c;
                    design(true, f, self.fs, &mut c);
                    self.hp.c = c;
                }
                9 => {
                    let g = if x >= 0.5 {
                        let t = 1.0 - (((x - 0.5) + x) - 0.5);
                        1.0 - (t * t) * 0.5
                    } else {
                        ((x + x) * (x + x)) * 0.5
                    };
                    self.wet = g.sqrt();
                    self.dry = (1.0 - g).sqrt();
                }
                _ => {
                    self.core[0].set(k, x);
                    self.core[1].set(k, x);
                }
            }
        }

        pub fn set_rate(&mut self, rate: f64) {
            self.fs = rate as f32 as f64;
            self.fade_len = (self.fs * 0.01) as i32;
            self.fade_step = 1.0 / self.fade_len as f32;
            self.core[0].fs = self.fs;
            self.core[1].fs = self.fs;
            self.smooth = (1.0 - 0.09999999999999998f64.powf(1.0 / (self.fs * 0.05))) as f32;
        }

        pub fn set_param(&mut self, k: usize, x: f32) {
            self.value[k] = x;
            for p in &mut self.pending {
                if p.0 == k {
                    p.2 = x;
                    return;
                }
            }
            // FL's smoother starts from the value the control already holds: the pushed
            // entry's current is the (already updated) value - so a single setParam
            // glides from the new value itself (no movement) and only a second set
            // before the next sample moves it.
            self.pending.push((k, x, x));
        }

        pub fn param(&self, index: usize) -> f32 {
            self.value[index]
        }

        /// FL's "disabled" notification: filters, cross-fade and the first chorus core cleared.
        pub fn reset(&mut self) {
            self.lp.clear();
            self.hp.clear();
            self.fade = 0;
            self.core[0].clear();
        }


        fn hp_fade(&mut self, ch: usize, x: f32) -> f32 {
            let y = self.hp.run(ch, x);
            let f = self.fade as f32 * self.fade_step;
            x * (1.0 - f) + y * f
        }

        /// `in` may equal `out` (in place).
        pub fn render(&mut self, input: &[f32], out: &mut [f32], n: usize) {
            let _mode = super::CsrMode::new(0xE040);
            for i in 0..n {
                let mut j = self.pending.len() as i32 - 1;
                while j >= 0 {
                    let (id, cur, target) = self.pending[j as usize];
                    let diff = target - cur;
                    if diff.abs() >= 1.0e-4 {
                        let cur = diff * self.smooth + cur;
                        self.pending[j as usize].1 = cur;
                        self.apply(id, cur);
                    } else {
                        self.apply(id, target);
                        self.pending.remove(j as usize);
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
                    s_r = (((s_r + b[7]) + b[6]) + (b[5] + b[4])) * 0.28117048740386963f32;
                    s_l = (((s_l + b[3]) + b[2]) + (b[1] + b[0])) * 0.28117048740386963f32;
                } else {
                    s_r *= 0.5623409748077393f32;
                    s_l *= 0.5623409748077393f32;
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
                out[2 * i] = in_l * self.dry + y_l * self.wet;
                out[2 * i + 1] = in_r * self.dry + y_r * self.wet;
            }
        }
    }

    struct HyperChorusEffect {
        engine: Engine,
        started: bool,
        buf: [f32; 1024],
    }

    impl HyperChorusEffect {
        fn new(instance: i32) -> Self {
            Self { engine: Engine::new(instance), started: false, buf: [0.0; 1024] }
        }
    }

    impl Effect for HyperChorusEffect {
        fn prepare(&mut self, sample_rate: f64) {
            self.engine.set_rate(sample_rate);
            for i in 0..PARAMS {
                let v = self.engine.param(i);
                self.engine.set_param(i, v);
            }
        }

        fn reset(&mut self) {
            self.engine.reset();
        }

        fn process(&mut self, left: &mut [f32], right: &mut [f32], n: usize, params: &EffectParams, _bpm: f64) {
            let s = from_params_slice(params);
            for i in 0..PARAMS {
                let v = fl_value(s[i], RAW_MIN[i], RAW_MAX[i]);
                if v != self.engine.param(i) || !self.started {
                    self.engine.set_param(i, v);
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
                let mut scratch = self.buf[..2 * m].to_vec();
                self.engine.render(&scratch.clone(), &mut scratch, m);
                self.buf[..2 * m].copy_from_slice(&scratch);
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

    pub fn make_default() -> Box<dyn Effect> {
        make(0)
    }
}

// ====================================================================================== Vintage

pub mod vintage {
    use super::{fl_value, i32_at, norm, raw_from};
    use crate::effects::{Effect, EffectInfo, EffectParamInfo, EffectParams};
    use std::any::Any;

    pub const PARAMS: usize = 17;
    pub type State = [i32; PARAMS]; // raw controls
    pub const DEFAULTS: State = [0, 0, 49152, 0, 3000, 60, 3000, 3000, 0, 0, 0, 3000, 0, 3000, 0, 0, 0];
    pub const RAW_MIN: State = [0, 0, 1, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0];
    pub const RAW_MAX: State = [2, 1, 245760, 1, 6000, 6000, 6000, 6000, 1, 1, 6000, 6000, 6000, 6000, 1, 1, 6000];

    pub const NAMES: [&str; PARAMS] = [
        "Mode", "Link Chorus 1&2", "LFO speed", "LFO wave", "LFO L/R phase", "Delay time 1", "Delay time 2", "Wet/dry mix",
        "Mono input", "Wet polarity", "Feedback", "Wet HP freq", "Gain", "Hiss", "Noise gate", "LFO sync", "LFO start phase",
    ];

    /// FL's saved state: i32 version (FL writes 1; 2 and above are not read), seventeen i32 in
    /// control order.
    pub fn parse(state: &[u8]) -> Option<State> {
        if state.len() < 4 + 4 * PARAMS || i32_at(state, 0) >= 2 {
            return None;
        }
        let mut s = [0i32; PARAMS];
        for i in 0..PARAMS {
            s[i] = i32_at(state, 4 + 4 * i);
        }
        Some(s)
    }

    pub fn to_params(s: &State) -> Vec<f32> {
        (0..PARAMS).map(|i| norm(s[i], RAW_MIN[i], RAW_MAX[i])).collect()
    }

    pub fn to_params_into(s: &State, p: &mut [f32]) {
        for i in 0..PARAMS {
            p[i] = norm(s[i], RAW_MIN[i], RAW_MAX[i]);
        }
    }

    pub fn from_params(p: &[f32]) -> State {
        let mut s = [0i32; PARAMS];
        for i in 0..PARAMS {
            s[i] = raw_from(p[i], RAW_MIN[i], RAW_MAX[i]);
        }
        s
    }

    fn from_params_slice(p: &EffectParams) -> State {
        let mut s = [0i32; PARAMS];
        for i in 0..PARAMS {
            s[i] = raw_from(p[i], RAW_MIN[i], RAW_MAX[i]);
        }
        s
    }

    pub fn param_name(param: usize) -> &'static str {
        if param < PARAMS {
            NAMES[param]
        } else {
            ""
        }
    }

    pub fn param_text(param: usize, value01: f32) -> String {
        let p = param.min(PARAMS - 1);
        let raw = raw_from(value01, RAW_MIN[p], RAW_MAX[p]);
        let x = (raw - RAW_MIN[p]) as f64 / (RAW_MAX[p] - RAW_MIN[p]) as f64;
        match p {
            0 => ["Chorus 1", "Chorus 2", "custom"][((x * 3.0 * 0.9999) as i32).clamp(0, 2) as usize].to_string(),
            1 | 8 | 14 | 15 => if x >= 0.5 { "on".to_string() } else { "off".to_string() },
            2 => format!("{:.2} Hz", x * x * 10.0),
            3 => if x >= 0.5 { "sine".to_string() } else { "triangle".to_string() },
            5 | 6 => format!("{:.2} ms", x * 9.8 + 0.2),
            7 => format!("{:.0}% wet", x * 100.0),
            9 => if x >= 0.5 { "inverted".to_string() } else { "normal".to_string() },
            11 => format!("{:.0} Hz", x * x * 160.0 + 10.0),
            12 => format!("{:.1} dB", x * 12.0),
            13 => {
                if x == 0.0 {
                    "off".to_string()
                } else {
                    format!("{:.1} dB", x * 50.0 - 90.0)
                }
            }
            _ => format!("{:.2}", x),
        }
    }

    pub fn info() -> EffectInfo {
        EffectInfo {
            name: "Vintage Chorus",
            params: (0..PARAMS)
                .map(|k| EffectParamInfo { name: NAMES[k], default_value: norm(DEFAULTS[k], RAW_MIN[k], RAW_MAX[k]) })
                .collect(),
        }
    }

    // the library's sinf for |x| < 2^24: double evaluation, odd/even polynomials after a
    // reduction by pi/2, with fused multiply-adds
    fn lib_sinf(xf: f32) -> f32 {
        let x = xf as f64;
        let ax = x.abs();
        if !(ax > 0.7853981633974483) {
            if ax < 0.0078125 {
                if ax < 0.0001220703125 {
                    return xf;
                }
                let x3 = (x * x) * x;
                return x3.mul_add(-0.16666666666666666, x) as f32;
            }
            let x2 = x * x;
            let mut p = x2.mul_add(2.7557319223985893e-06, -0.0001984126984126984);
            p = p.mul_add(x2, 0.008333333333333333);
            p = p.mul_add(x2, -0.16666666666666666);
            return p.mul_add(x * x2, x) as f32;
        }
        let n = ax.mul_add(0.6366197723675814, 0.5) as i32;
        let nd = n as f64;
        let r = (-nd).mul_add(1.5707963267341256, ax) - nd * 6.077100506506192e-11;
        let r2 = r * r;
        let y = if n & 1 != 0 {
            let c = r2.mul_add(-0.5, 1.0);
            let mut p = r2.mul_add(-2.755731922398589e-07, 2.4801587301587298e-05);
            p = p.mul_add(r2, -0.0013888888888888887);
            p = p.mul_add(r2, 0.041666666666666664);
            p.mul_add(r2 * r2, c)
        } else {
            let mut p = r2.mul_add(2.7557319223985893e-06, -0.0001984126984126984);
            p = p.mul_add(r2, 0.008333333333333333);
            p = p.mul_add(r2, -0.16666666666666666);
            p.mul_add(r * r2, r)
        };
        let negate = ((n & 3) >= 2) != xf.is_sign_negative();
        (if negate { -y } else { y }) as f32
    }

    const PIF: f32 = 3.14159274;
    const LINE_SIZE: usize = 32768;
    const LINE_MASK: i32 = LINE_SIZE as i32 - 1;

    struct Biquad5 {
        c: [f32; 5], // feed-forward x, x1, x2; feedback y1, y2 (already negated)
        x1: [f32; 2],
        x2: [f32; 2],
        y1: [f32; 2],
        y2: [f32; 2],
    }

    impl Default for Biquad5 {
        fn default() -> Self {
            Self { c: [0.0; 5], x1: [0.0; 2], x2: [0.0; 2], y1: [0.0; 2], y2: [0.0; 2] }
        }
    }

    impl Biquad5 {
        fn run(&mut self, ch: usize, x: f32) -> f32 {
            let y = (((self.c[1] * self.x1[ch] + self.c[0] * x) + self.c[2] * self.x2[ch]) + self.c[3] * self.y1[ch]) + self.c[4] * self.y2[ch];
            self.x2[ch] = self.x1[ch];
            self.x1[ch] = x;
            self.y2[ch] = self.y1[ch];
            self.y1[ch] = y;
            y
        }

        fn clear(&mut self) {
            self.x1 = [0.0; 2];
            self.x2 = [0.0; 2];
            self.y1 = [0.0; 2];
            self.y2 = [0.0; 2];
        }
    }

    struct OnePole {
        b0: f32,
        b1: f32,
        a1: f32,
        pi_over_fs: f32,
        x1: [f32; 2],
        y1: [f32; 2],
    }

    impl Default for OnePole {
        fn default() -> Self {
            Self { b0: 0.0, b1: 0.0, a1: 0.0, pi_over_fs: 0.0, x1: [0.0; 2], y1: [0.0; 2] }
        }
    }

    impl OnePole {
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

    /// The Vintage Chorus engine: values 0...1 = (raw - min) / (max - min).
    pub struct Engine {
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
        line: [Box<[f32]>; 2],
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

    impl Engine {
        pub fn new(instance: i32) -> Self {
            let g = 333784u32.wrapping_add(0xb66ad * instance.max(0) as u32);
            let mut e = Self {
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
                line: [vec![0.0f32; LINE_SIZE].into_boxed_slice(), vec![0.0f32; LINE_SIZE].into_boxed_slice()],
                w: [0; 2],
                pre: OnePole::default(),
                post: OnePole::default(),
                bq1: Biquad5::default(),
                bq2: Biquad5::default(),
                noise_f: Biquad5::default(),
                fb: 0.0,
                out: [0.0; 2],
                seed: [g, g.wrapping_add(0x1099e)],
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
            e.gate_decay = 0.1f64.powf(0.00015117157373598967) as f32;
            e.rate_setup(44100.0);
            for _ in 0..2 {
                for i in 0..PARAMS {
                    let v = e.value[i];
                    e.set(i, v);
                }
            }
            e
        }

        pub fn new_default() -> Self {
            Self::new(0)
        }

        fn rate_setup(&mut self, rate: f64) {
            self.k = (1.0 - 0.09999999999999998f64.powf(1.0 / (rate * 0.05))) as f32;
            self.noise_count = 16;
            self.fs_f = rate as f32;
            self.inv_fs = 1.0 / self.fs_f;
            self.pre.pi_over_fs = (1.0 / self.fs_f as f64) as f32 * PIF;
            self.post.pi_over_fs = self.pre.pi_over_fs;
            self.pre.high_pass(50.0);
            self.post.low_pass(7000.0);
            let om = (43982.2969f64 / self.fs_f as f64) as f32 as f64;
            let s = (om.sin() as f32) / 1.41400003;
            let c = om.cos() as f32;
            let inv = 1.0 / (s + 1.0);
            let h = ((1.0 - c) * 0.5) * inv;
            self.bq1.c[0] = h;
            self.bq1.c[1] = (1.0 - c) * inv;
            self.bq1.c[2] = h;
            self.bq1.c[3] = -(c * -2.0) * inv;
            self.bq1.c[4] = -(1.0 - s) * inv;
            self.bq2.c = self.bq1.c;
        }

        pub fn set_rate(&mut self, rate: f64) {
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
                            self.phase_diff = 0.028611112385988235f32;
                            self.d1 = 0.002850000048056245f32;
                            self.d2 = 0.003370000049471855f32;
                            self.dd = 0.0005200000014156103f32;
                        } else {
                            self.inc = (if self.mode == 0 { 0.4 } else { 0.6 }) / self.fs_f;
                            self.wave = 0;
                            self.phase_diff = 0.5;
                            self.d1 = 0.00107999995816499f32;
                            self.d2 = 0.005229999776929617f32;
                            self.dd = 0.004149999935179949f32;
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
                        let e = (2.0f64).powf(((1.0f32 - v) * 7.0) as f64);
                        let t = ((e - 1.0) * 1.0078740119934082) as f32;
                        self.period = (((t * 48.0) * 6143.0) / 6144.0 + 1.10000002) as i32 as f64 / 48.0 * 0.25;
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
                12 => self.gain_t = (10.0f64).powf(((x * 12.0) / 20.0) as f64) as f32,
                13 => {
                    if x == 0.0 {
                        self.hiss = 0.0;
                        self.gate_thr = 0.0;
                    } else {
                        self.hiss = (10.0f64.powf(((x * 50.0 - 90.0) / 20.0) as f64) as f32) * 0.200000003;
                        self.gate_thr = self.hiss * 8.0;
                    }
                }
                14 => self.gate = 0.5 <= x,
                16 => self.start_phase = x,
                _ => {}
            }
        }

        pub fn set_param(&mut self, index: usize, value: f32) {
            if index < PARAMS {
                self.set(index, value);
            }
        }

        pub fn param(&self, index: usize) -> f32 {
            self.value[index]
        }


        fn tri(p: f32) -> f32 {
            if p < 0.25 {
                (p + p) + 0.5
            } else if p < 0.75 {
                (1.5 - p) - p
            } else {
                (p - 0.75) + (p - 0.75)
            }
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
                    self.phase = f - f as i32 as f32;
                }
                self.inc = (((tempo / 60.0) / self.period) as f32) * self.inv_fs;
            }
            let p = self.phase;
            let pr = (p + self.phase_diff) - (p + self.phase_diff) as i32 as f32;
            let (lfo_l, lfo_r) = if self.wave == 1 {
                (
                    lib_sinf(p * 6.28318548) * 0.5 + 0.5,
                    lib_sinf(pr * 6.28318548) * 0.5 + 0.5,
                )
            } else {
                (Self::tri(p), Self::tri(pr))
            };
            self.dl = ((self.dd * lfo_l + self.d1) - self.dl) * self.k + self.dl;
            self.dr = ((self.dd * lfo_r + self.d1) - self.dr) * self.k + self.dr;
            let xl = self.fb * self.out[0] + *l;
            let xr = self.fb * self.out[1] + *r;
            self.phase = (p + self.inc) - (p + self.inc) as i32 as f32;
            let mut yl = self.pre.run(0, xl);
            let mut yr = self.pre.run(1, xr);
            yl = self.bq2.run(0, self.bq1.run(0, yl));
            yr = self.bq2.run(1, self.bq1.run(1, yr));
            self.line[0][self.w[0] as usize] = yl;
            self.w[0] = (self.w[0] + 1) & LINE_MASK;
            let ol = self.tap(0, self.dl);
            self.line[1][self.w[1] as usize] = yr;
            self.w[1] = (self.w[1] + 1) & LINE_MASK;
            self.out[0] = ol;
            let mut orr = self.tap(1, self.dr);
            self.out[1] = orr;
            let mut ol = ol;
            if self.hiss > 0.0 {
                self.noise_count += 1;
                self.seed[0] = self.seed[0].wrapping_mul(0x0BB38435).wrapping_add(0x3619636B);
                self.seed[1] = self.seed[1].wrapping_mul(0x0BB38435).wrapping_add(0x3619636B);
                let nl = self.seed[0] as i32 as f32 * 4.65661287e-10;
                let nr = self.seed[1] as i32 as f32 * 4.65661287e-10;
                if self.noise_count >= 16 {
                    self.noise_count = 0;
                    let om = (40840.7070f64 / self.fs_f as f64) as f32 as f64;
                    let s2 = (om.sin() as f32) + (om.sin() as f32);
                    let c2 = (om.cos() as f32) * -2.0;
                    let g = [(lfo_l + lfo_l) + 1.0, (lfo_r + lfo_r) + 1.0];
                    for ch in 0..2 {
                        let qq = s2 / g[ch];
                        let pp = s2 * g[ch];
                        let inv = 1.0 / (qq + 1.0);
                        self.noise_c[ch][0] = (pp + 1.0) * inv;
                        self.noise_c[ch][1] = c2 * inv;
                        self.noise_c[ch][2] = (1.0 - pp) * inv;
                        self.noise_c[ch][3] = -c2 * inv;
                        self.noise_c[ch][4] = -(1.0 - qq) * inv;
                    }
                }
                let mut nf = [0f32; 2];
                for ch in 0..2 {
                    self.noise_f.c = self.noise_c[ch];
                    nf[ch] = self.noise_f.run(ch, if ch == 0 { nl } else { nr });
                }
                ol += self.hiss * nf[0];
                orr += self.hiss * nf[1];
            }
            let pl = self.post.run(0, ol);
            let prr = self.post.run(1, orr);
            let m = (self.mix_t - self.mix_s) * self.k + self.mix_s;
            self.mix_s = m;
            let dry_arg = 1.0 - m;
            let g = (self.gain_t - self.gain_s) * self.k + self.gain_s;
            self.gain_s = g;
            self.gain_s2 = (self.gain_t - self.gain_s2) * self.k + self.gain_s2;
            let dry = dry_arg.sqrt();
            let wet = m.sqrt();
            let mut sl = ((pl * wet) * self.polarity) + *l * dry;
            let mut sr = ((prr * wet) * self.polarity) + *r * dry;
            if self.gate {
                let cnt = if sl.abs() >= self.gate_thr || sr.abs() >= self.gate_thr {
                    self.gate_count = self.gate_hold;
                    self.gate_hold
                } else {
                    self.gate_count
                };
                if cnt > 0 {
                    self.gate_count = cnt - 1;
                } else {
                    self.gate_gain *= self.gate_decay;
                }
                sl = self.gate_gain * sl;
                sr = self.gate_gain * sr;
            }
            *l = sl * g;
            *r = sr * g;
        }

        /// the state a long-running instance reaches: smoothed values at their targets,
        /// delay lines and filters cleared
        pub fn settle(&mut self) {
            for l in &mut self.line {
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
            let pr = (p + self.phase_diff) - (p + self.phase_diff) as i32 as f32;
            self.dl = self.dd * (if self.wave == 1 { lib_sinf(p * 6.28318548) * 0.5 + 0.5 } else { Self::tri(p) }) + self.d1;
            self.dr = self.dd * (if self.wave == 1 { lib_sinf(pr * 6.28318548) * 0.5 + 0.5 } else { Self::tri(pr) }) + self.d1;
            self.gate_gain = 1.0;
            self.gate_count = self.gate_hold;
        }

        /// `in` may equal `out` (in place; ppq: song position in beats, negative = stopped).
        pub fn render(&mut self, input: &[f32], out: &mut [f32], n: usize, tempo: f64, ppq: f64, playing: bool) {
            let _mode = super::CsrMode::new(0x8040);
            let step = if playing { tempo / 60.0 / self.fs_f as f64 } else { 0.0 };
            let mut pos = if playing { ppq } else { -1.0 };
            for i in 0..n {
                let mut l = input[2 * i];
                let mut r = input[2 * i + 1];
                self.sample(&mut l, &mut r, tempo, pos);
                out[2 * i] = l;
                out[2 * i + 1] = r;
                pos += step;
            }
        }
    }

    struct VintageChorusEffect {
        engine: Engine,
        started: bool,
        song_ticks: f64,
        rate: f64,
        buf: [f32; 1024],
    }

    impl VintageChorusEffect {
        fn new(instance: i32) -> Self {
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
            let s = from_params_slice(params);
            let mut changed = false;
            for i in 0..PARAMS {
                let v = fl_value(s[i], RAW_MIN[i], RAW_MAX[i]);
                if v != self.engine.param(i) || !self.started {
                    self.engine.set_param(i, v);
                    changed = true;
                }
            }
            if !self.started && changed {
                self.engine.settle();
            }
            self.started = true;
            let beats = self.song_ticks / super::SONG_PPQ;
            let mut o = 0;
            while o < n {
                let m = 512.min(n - o);
                for i in 0..m {
                    self.buf[2 * i] = left[o + i];
                    self.buf[2 * i + 1] = right[o + i];
                }
                let mut scratch = self.buf[..2 * m].to_vec();
                self.engine.render(&scratch.clone(), &mut scratch, m, bpm, beats + o as f64 * bpm / 60.0 / self.rate, self.song_ticks >= 0.0);
                self.buf[..2 * m].copy_from_slice(&scratch);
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

    pub fn make_default() -> Box<dyn Effect> {
        make(0)
    }
}

// ====================================================================== FL import names

/// the number of FL controls the exact chorus for `plugin_name` maps one to one onto its
/// parameters (0 for other plugins): the name half of `chorusControls` (`ChorusFx.h`).
/// Keeping the slot itself (`chorusFromFl`) needs `Song.h` and stays out of this crate.
pub fn chorus_controls(plugin_name: &str) -> usize {
    match plugin_name {
        "Fruity Chorus" => fruity::PARAMS,
        "Hyper Chorus" => hyper::PARAMS,
        "Vintage Chorus" => vintage::PARAMS,
        _ => 0,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::effects::EffectParams;

    /// the C++ test's lock-in tolerance: `|a - b| <= x87Tolerance * max(1, |b|)` with
    /// `x87Tolerance = 2e-7` on this platform
    fn close(a: f32, b: f32) -> bool {
        (a - b).abs() <= 2.0e-7 * b.abs().max(1.0)
    }


    fn ints(v: &[i32]) -> Vec<u8> {
        let mut b = Vec::new();
        for x in v {
            b.extend_from_slice(&x.to_le_bytes());
        }
        b
    }

    /// the test signal of `TEST (chorus_family_engines)` (44.1 kHz, 4096 frames)
    fn signal() -> (Vec<f32>, Vec<f32>) {
        let mut l = vec![0f32; 4096];
        let mut r = vec![0f32; 4096];
        for n in 0..4096 {
            l[n] = (((n * 37) % 200) as i32 - 100) as f32 / 60.0 * 0.5;
            r[n] = (((n * 53) % 170) as i32 - 85) as f32 / 50.0 * 0.5;
        }
        (l, r)
    }

    #[test]
    fn fruity_chorus_goldens() {
        // goldens from the installation's DLLs (44.1 kHz, blocks of 512)
        let long_gold: [(i32, f32, f32); 5] = [
            (100, 0.0, -0.3850000202655792),
            (1000, -0.6181581020355225, 0.2707735002040863),
            (2047, -0.01424609124660492, 0.24228274822235107),
            (3000, -1.1650776863098145, -0.1809898018836975),
            (4095, -0.012790083885192871, 0.060571759939193726),
        ];
        for (st, gold) in [
            (
                [1, 512, 2250, 341, 1500, 2500, 3500, 23, 0, 0, 0, 2500, 0],
                long_gold,
            ),
            (
                [1, 700, 4000, 900, 4000, 3000, 2000, 400, 700, 1000, 30, 4999, 0],
                [
                    (100, 0.0f32, -0.3850000202655792f32),
                    (1000, -0.5833333134651184, 0.36345374584198),
                    (2047, -0.0336097776889801, -0.3360772430896759),
                    (3000, -0.40196430683135986, -0.5073210597038269),
                    (4095, -0.1176539734005928, 0.444706529378891),
                ],
            ),
            (
                [1, 36, 469, 1004, 2832, 293, 3500, 0, 428, 0, 0, 3887, 1024],
                [
                    (100, 0.2975943684577942, 0.3747217655181885),
                    (1000, -0.39463338255882263, 0.18099871277809143),
                    (2047, 0.3894335627555847, 0.35111793875694275),
                    (3000, -0.1450725942850113, 0.2847272455692291),
                    (4095, 0.33678582310676575, -0.13365517556667328),
                ],
            ),
        ] {
            let (l, r) = run_fruity_exact(&st);
            for (i, gl, gr) in gold {
                assert!(close(l[i as usize], gl) && close(r[i as usize], gr), "got {}, {} want {}, {} at index {}", l[i as usize], r[i as usize], gl, gr, i);
            }
        }
    }

    /// the exact C++ run: state -> effect (prepare), then process 1024, then process the
    /// remaining 3072 from offset 1024
    fn run_fruity_exact(st: &[i32]) -> (Vec<f32>, Vec<f32>) {
        let (mut l, mut r) = signal();
        let s = fruity::parse(&ints(st)).expect("state parses");
        let mut fx = fruity::make();
        fx.prepare(44100.0);
        let mut p: EffectParams = [0.0; crate::effects::MAX_EFFECT_PARAMS];
        fruity::to_params_into(&s, &mut p[..fruity::PARAMS]);
        fx.process(&mut l[..1024], &mut r[..1024], 1024, &p, 120.0);
        fx.process(&mut l[1024..], &mut r[1024..], 3072, &p, 120.0);
        (l, r)
    }

    #[test]
    fn fruity_chorus_import_checks() {
        let st = ints(&[1, 36, 469, 1004, 2832, 293, 3500, 0, 428, 0, 0, 3887, 1024]);
        let s = fruity::parse(&st).expect("state parses");
        let p = fruity::to_params(&s);
        assert_eq!(fruity::from_params(&p)[2], 1004);
        assert_eq!(fruity::param_text(11, 1.0), "on");
        // a state FL does not read (version 2) or too short keeps the generic chorus
        assert!(fruity::parse(&ints(&[2, 512, 2250, 341, 1500, 2500, 3500, 23, 0, 0, 0, 2500, 0])).is_none());
        let short: Vec<u8> = ints(&[1, 0, 0, 0]);
        assert!(fruity::parse(&short).is_none());
    }

    #[test]
    fn hyper_chorus_goldens() {
        let run = |raws: &[i32; 11], instance: i32, gold: &[(i32, f32, f32)]| {
            let (in_l, in_r) = signal();
            let mut e = hyper::Engine::new(instance);
            let val = |i: usize, raw: i32| {
                ((raw - hyper::RAW_MIN[i]) as f64 / (hyper::RAW_MAX[i] - hyper::RAW_MIN[i]) as f64).clamp(0.0, 1.0) as f32
            };
            for i in 0..hyper::PARAMS {
                e.set_param(i, val(i, hyper::DEFAULTS[i]));
            }
            for i in 0..hyper::PARAMS {
                e.set_param(i, val(i, raws[i]));
            }
            e.set_rate(44100.0);
            let mut io = vec![0f32; 8192];
            for n in 0..4096 {
                io[2 * n] = in_l[n];
                io[2 * n + 1] = in_r[n];
            }
            for s0 in (0..4096).step_by(512) {
                let mut chunk = io[2 * s0..2 * s0 + 1024].to_vec();
                let inp = chunk.clone();
                e.render(&inp, &mut chunk, 512);
                io[2 * s0..2 * s0 + 1024].copy_from_slice(&chunk);
            }
            for &(i, gl, gr) in gold {
                assert!(close(io[2 * i as usize], gl) && close(io[2 * i as usize + 1], gr), "hyper i={i}");
            }
            let _ = instance;
        };
        run(
            &[562, 919, 499, 505, 709, 716, 1, 19247, 10900, 191, 1000],
            0,
            &[
                (100, 0.0, -0.4115639328956604),
                (1000, -0.658551037311554f32, 0.28647756576538086),
                (2047, 0.24743860960006714, -0.5088979005813599),
                (3000, -0.5171564221382141, -0.3630276620388031),
                (4095, 0.08128821104764938, 0.18811003863811493),
            ],
        );
        run(
            &[1000, 555, 0, 400, 300, 300, 0, 22000, 120, 368, 750],
            2,
            &[
                (100, 0.0, -0.398922324180603f32),
                (1000, -1.1528236865997314f32, 0.2839684784412384),
                (2047, 0.5115746855735779f32, -0.3330395221710205),
                (3000, -0.6094785928726196f32, 0.17040175199508667),
                (4095, -0.11666109412908554f32, 0.21931695938110352),
            ],
        );
        assert_eq!(hyper::rand_state(1), 1u32 * 214013 + 2531011);
    }

    #[test]
    fn hyper_chorus_import_checks() {
        let st = ints(&[2, 1000, 555, 0, 400, 300, 300, 0, 22000, 120, 368, 750, 0]);
        let s = hyper::parse(&st).expect("state parses");
        let p = hyper::to_params(&s);
        assert_eq!(hyper::from_params(&p)[9], 368);
        assert_eq!(hyper::param_text(8, 0.0), "off");
        assert!(hyper::parse(&ints(&[3, 1000, 555, 0, 400, 300, 300, 0, 22000, 120, 368, 750, 0])).is_none());
        // the wrapper half of the test: finite, wet output through the Effect interface
        let (mut l, mut r) = signal();
        let mut fx = hyper::make(2);
        fx.prepare(48000.0);
        let mut pp: EffectParams = [0.0; crate::effects::MAX_EFFECT_PARAMS];
        hyper::to_params_into(&s, &mut pp[..hyper::PARAMS]);
        fx.process(&mut l, &mut r, 4096, &pp, 120.0);
        assert!(l.iter().all(|v| v.is_finite()) && r.iter().all(|v| v.is_finite()));
        let (in_l, _) = signal();
        assert!(l.iter().zip(&in_l).any(|(a, b)| a != b));
        // instance state bytes
        assert_eq!(hyper::instance_of(&hyper::instance_state(2)), 2);
        assert_eq!(hyper::instance_of(&[]), 0);
    }

    #[test]
    fn vintage_chorus_goldens() {
        let run = |raws: &[i32; 17], gold: &[(i32, f32, f32)]| {
            let (in_l, in_r) = signal();
            let mut e = vintage::Engine::new(0);
            e.set_rate(44100.0);
            for (i, raw) in raws.iter().enumerate() {
                let v = ((raw - vintage::RAW_MIN[i]) as f64 / (vintage::RAW_MAX[i] - vintage::RAW_MIN[i]) as f64).clamp(0.0, 1.0) as f32;
                e.set_param(i, v);
            }
            let mut io = vec![0f32; 8192];
            for n in 0..4096 {
                io[2 * n] = in_l[n];
                io[2 * n + 1] = in_r[n];
            }
            for s0 in (0..4096).step_by(512) {
                let mut chunk = io[2 * s0..2 * s0 + 1024].to_vec();
                let inp = chunk.clone();
                e.render(&inp, &mut chunk, 512, 120.0, -1.0, false);
                io[2 * s0..2 * s0 + 1024].copy_from_slice(&chunk);
            }
            for &(i, gl, gr) in gold {
                assert!(close(io[2 * i as usize], gl) && close(io[2 * i as usize + 1], gr), "vintage i={i}");
            }
        };
        run(
            &[2, 0, 211046, 1, 2411, 960, 1985, 5121, 0, 1, 4420, 6000, 273, 0, 0, 0, 0],
            &[
                (100, 0.0, -0.05606573447585106),
                (1000, -0.3413679003715515, 0.20469821989536285),
                (2047, 0.1487489938735962, -0.28199973702430725),
                (3000, -0.31699514389038086, -0.43230289220809937),
                (4095, 0.1255197525024414, 0.0810704305768013),
            ],
        );
        run(
            &[2, 0, 80, 0, 0, 60, 3000, 3000, 0, 0, 0, 3000, 0, 3000, 0, 0, 0],
            &[
                (100, -1.2527654007499223e-06, -0.053655341267585754),
                (1000, -0.44306400418281555, 0.25606146454811096),
                (2047, 0.23425261676311493, -0.21375307440757751),
                (3000, -0.5793180465698242, -0.13371579349040985),
                (4095, 0.05595953390002251, 0.11362095922231674),
            ],
        );
        run(
            &[0, 1, 49152, 0, 3000, 60, 3000, 3000, 0, 0, 0, 3000, 0, 0, 0, 0, 0],
            &[
                (100, 0.0, -0.05365874245762825),
                (1000, -0.5095958113670349, 0.2809423506259918),
                (2047, 0.17256303131580353, -0.3563305139541626),
                (3000, -0.471851646900177, -0.30123069882392883),
                (4095, 0.0959278866648674, 0.13436323404312134),
            ],
        );
    }

    #[test]
    fn vintage_chorus_import_checks() {
        let st = ints(&[1, 2, 0, 211046, 1, 2411, 960, 1985, 5121, 0, 1, 4420, 6000, 273, 0, 0, 0, 0]);
        let s = vintage::parse(&st).expect("state parses");
        let p = vintage::to_params(&s);
        assert_eq!(vintage::from_params(&p)[2], 211046);
        let mut fx = vintage::make_default();
        fx.prepare(44100.0);
        let (mut l, mut r) = signal();
        let mut pp: EffectParams = [0.0; crate::effects::MAX_EFFECT_PARAMS];
        vintage::to_params_into(&s, &mut pp[..vintage::PARAMS]);
        fx.process(&mut l, &mut r, 4096, &pp, 120.0);
        assert!(l.iter().all(|v| v.is_finite()) && r.iter().all(|v| v.is_finite()));
        assert_ne!(l[3000], signal().0[3000]);
        assert_eq!(vintage::param_text(0, 0.0), "Chorus 1");
        assert!(vintage::parse(&ints(&[2, 2, 0, 211046, 1, 2411, 960, 1985, 5121, 0, 1, 4420, 6000, 273, 0, 0, 0, 0])).is_none());
        assert_eq!(chorus_controls("Fruity Chorus"), fruity::PARAMS);
        assert_eq!(chorus_controls("Hyper Chorus"), hyper::PARAMS);
        assert_eq!(chorus_controls("Vintage Chorus"), vintage::PARAMS);
        assert_eq!(chorus_controls("nope"), 0);
    }
}
