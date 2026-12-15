//! Port of `src/core/PitchShifterFl.{h,cpp}`: FL Studio's Pitch Shifter.
//!
//! The plug-in state (record 0xD5), its raw↔normalised parameter laws, the
//! slot-parameter conversion and texts, and the CRT `tanhf`/`expf` the engines
//! use; both audio engines (the pitch-synchronous PSOLA with its spectral
//! pitch detector and the granular shifter, each with the shared delay/
//! feedback section) behind `Engine`; and the `Effect` wrapper
//! (`PitchShifterEffect` / `make`). The engines compute in single precision in
//! the C++'s fixed operation order, so the output is block-size independent
//! and matches the DLL goldens bit for bit.

use lynx_dsp::effects::EffectParams;

/// The plug-in's saved state (record 0xD5: 75 bytes version 7, 69 version 6).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct State {
    pub version: i32,
    /// 0 pitch (cents), 1 formant (cents), 2 analysis channel (0 L, 1 R, 2 L+R),
    /// 3 mix (0…2400 = 0…100 %), 4 grain duration (2000…15000 = 20…150 ms),
    /// 5 grain density (100…500 %), 6 jitter (0…100 %), 7 random (0…100 %),
    /// 8 delay (1…768), 9 delay feedback (0…100 %), 10 delay mode
    /// (0 off, 1 post, 2 pre, 3 delay only), 11 formant correction (0…65536),
    /// 12 pitch mode (0 relative, 1…3 = C4…C6)
    pub params: [i32; 13],
    pub tempo_sync: bool,
    /// 0 = PSOLA ("FFT"), 1 = granular
    pub engine: i32,
    /// pitch detector: 0 = fast, 1 = accurate
    pub detector: i32,
}

impl Default for State {
    fn default() -> Self {
        Self {
            version: 7,
            params: [0, 0, 0, 2400, 8500, 200, 0, 0, 768, 0, 0, 65536, 0],
            tempo_sync: false,
            engine: 0,
            detector: 0,
        }
    }
}

const RAW_MIN: [i32; 13] = [-1200, -1200, 0, 0, 2000, 100, 0, 0, 1, 0, 0, 0, 0];
const RAW_MAX: [i32; 13] = [1200, 1200, 2, 2400, 15000, 500, 100, 100, 768, 100, 3, 65536, 3];

/// Range of parameter `i`'s raw value (0 / 1 outside 0…13).
pub fn raw_min(i: i32) -> i32 {
    if (0..13).contains(&i) {
        RAW_MIN[i as usize]
    } else {
        0
    }
}

pub fn raw_max(i: i32) -> i32 {
    if (0..13).contains(&i) {
        RAW_MAX[i as usize]
    } else {
        1
    }
}

/// Normalised parameter value of knob `i` (what FL automation and the engine
/// see) from its raw value: `(raw − min) / (max − min)`, clamped to 0…1.
pub fn normalised(i: i32, raw: i32) -> f32 {
    if !(0..13).contains(&i) {
        return 0.0;
    }
    let scale = 1.0 / (RAW_MAX[i as usize] - RAW_MIN[i as usize]) as f64;
    let v = (raw - RAW_MIN[i as usize]) as f64 * scale;
    (if v < 0.0 {
        0.0
    } else if v > 1.0 {
        1.0
    } else {
        v
    }) as f32
}

/// Parses a saved Pitch Shifter state: version, 13 parameters, the
/// formant-correction knob copy (ignored), tempo-sync byte, engine, detector;
/// version 7 adds its spectrum speed and two display bytes (69 / 75 bytes).
pub fn parse_pitch_shifter(d: &[u8]) -> Option<State> {
    if d.len() < 69 {
        return None;
    }
    let i32_at = |o: usize| i32::from_le_bytes(d[o..o + 4].try_into().unwrap());
    let version = i32_at(0);
    if version != 6 && version != 7 {
        return None;
    }
    let mut s = State { version, ..State::default() };
    for k in 0..13 {
        s.params[k] = i32_at(4 + 4 * k);
    }
    s.tempo_sync = d[60] != 0;
    s.engine = if i32_at(61) != 0 { 1 } else { 0 };
    s.detector = if i32_at(65) != 0 { 1 } else { 0 };
    Some(s)
}

/// The slot's parameters: [0…12] the knobs normalised, [13] engine
/// (1 = granular), [14] accurate detector, [15] delay tempo sync.
pub const NUM_PARAMS: usize = 16;

pub fn to_params(s: &State, p: &mut EffectParams) {
    for i in 0..13 {
        p[i] = normalised(i as i32, s.params[i]);
    }
    p[13] = if s.engine == 1 { 1.0 } else { 0.0 };
    p[14] = if s.detector == 1 { 1.0 } else { 0.0 };
    p[15] = if s.tempo_sync { 1.0 } else { 0.0 };
}

pub fn from_params(p: &EffectParams) -> State {
    let mut s = State::default();
    for i in 0..13 {
        let v = p[i].clamp(0.0, 1.0) as f64;
        s.params[i] = raw_min(i as i32) + (v * (raw_max(i as i32) - raw_min(i as i32)) as f64).round() as i32;
    }
    s.engine = if p[13] >= 0.5 { 1 } else { 0 };
    s.detector = if p[14] >= 0.5 { 1 } else { 0 };
    s.tempo_sync = p[15] >= 0.5;
    s
}

pub fn param_text(param: i32, v: f32) -> String {
    if (13..NUM_PARAMS as i32).contains(&param) {
        const NAMES: [[&str; 2]; 3] = [["FFT", "granular"], ["fast", "accurate"], ["off", "on"]];
        return NAMES[(param - 13) as usize][(v >= 0.5) as usize].to_string();
    }
    if !(0..13).contains(&param) {
        return String::new();
    }
    let raw = raw_min(param)
        + ((v.clamp(0.0, 1.0) as f64) * (raw_max(param) - raw_min(param)) as f64).round() as i32;
    match param {
        0 | 1 => format!("{:+.2} st", raw as f64 / 100.0),
        2 => (if raw == 0 {
            "left"
        } else if raw == 1 {
            "right"
        } else {
            "left + right"
        })
        .to_string(),
        3 => format!("{:.0}%", raw as f64 / 24.0),
        4 => format!("{:.0} ms", raw as f64 / 100.0),
        5 => format!("{raw}%"),
        8 => format!("{:.0} ms", 1.0 + 999.0 * (raw - 1) as f64 / 767.0),
        10 => (if raw == 0 {
            "off"
        } else if raw == 1 {
            "post"
        } else if raw == 2 {
            "pre"
        } else {
            "no shift"
        })
        .to_string(),
        11 => format!("{:.0}%", raw as f64 * 100.0 / 65536.0),
        12 => (if raw == 0 {
            "relative"
        } else if raw == 1 {
            "C4"
        } else if raw == 2 {
            "C5"
        } else {
            "C6"
        })
        .to_string(),
        _ => format!("{raw}%"),
    }
}

// --- the run-time's tanhf (the engines' soft-clip table is built from it) ---

const EXP_HEAD: [f32; 32] = [
    1.0, 1.021484375, 1.04296875, 1.06640625, 1.08984375, 1.11328125, 1.138671875, 1.162109375, 1.1875,
    1.21484375, 1.240234375, 1.267578125, 1.294921875, 1.32421875, 1.353515625, 1.3828125, 1.4140625,
    1.443359375, 1.4765625, 1.5078125, 1.541015625, 1.57421875, 1.609375, 1.64453125, 1.681640625,
    1.716796875, 1.755859375, 1.79296875, 1.833984375, 1.873046875, 1.9140625, 1.95703125,
];

const EXP_TAIL: [u32; 32] = [
    0x0000_0000, 0x39d8_6988, 0x3aab_0d9f, 0x3a40_7404, 0x3a2e_0f1e, 0x3a90_e62d, 0x38f4_dce0, 0x3ad3_bea3,
    0x3adf_c146, 0x39d3_9b9c, 0x3ad4_c982, 0x3ac1_0c0c, 0x3afb_5aa6, 0x3a85_6ad3, 0x3a41_f752, 0x3a8f_d607,
    0x391e_6678, 0x3aee_bd1d, 0x398a_39f4, 0x3ab1_3329, 0x3a9c_a845, 0x3ae6_f619, 0x3a92_3054, 0x3aa0_7647,
    0x391f_9958, 0x3aee_de5f, 0x39cd_eec0, 0x3ae4_1b9d, 0x37c6_e7c0, 0x3a92_e66f, 0x3a95_f454, 0x38ec_b6d0,
];

fn float_of(b: u32) -> f32 {
    f32::from_bits(b)
}

/// MSVC CRT `tanhf`: |x| < 0.9 and 0.9 ≤ |x| ≤ 1 use two rational forms;
/// 1 < |x| ≤ 10 goes through e^{2|x|} by a 32-entry table and a cubic; above
/// 10 the result is ±1.
pub fn tanhf_crt(x: f32) -> f32 {
    let bx = x.to_bits();
    let ax = bx & 0x7fff_ffff;
    if ax < 0x3900_0000 {
        return x;
    }
    if ax > 0x7f80_0000 {
        return x + x;
    }
    let sign = 1.0f32 - (if ax != bx { 1.0f32 } else { 0.0 }) * 2.0f32;
    let a = sign * x;
    if a > 10.0 {
        return 1.0f32 * sign;
    }
    if !(1.0f32 < a) {
        let g = a * a;
        let ga = g * a;
        let (p, q) = if 0.9f32 > a {
            (
                (g * float_of(0x384d_2b7d) - float_of(0x3abf_bc9e)) * g - float_of(0x3e90_58e0),
                g * float_of(0x3eaf_769c) + float_of(0x3f58_8550),
            )
        } else {
            (
                (g * float_of(0x3820_89d8) - float_of(0x3aa1_8e00)) * g - float_of(0x3e76_79b1),
                g * float_of(0x3e95_c65f) + float_of(0x3f38_db60),
            )
        };
        return ((p * ga) / q + a) * sign;
    }
    let mut x2 = a + a;
    let mut t = x2 * float_of(0x4238_aa3b); // 32/ln2
    t = if t > 0.0 { t + 0.5 } else { t - 0.5 };
    let k = t as i32;
    let j = (k & 31) as usize;
    let head = EXP_HEAD[j];
    let tail = float_of(EXP_TAIL[j]);
    x2 -= k as f32 * float_of(0x3cb1_7000); // ln2/32, high part
    let m = (k & !31) / 32;
    let lo = (-k) as f32 * float_of(0x3585_fdf4); // ln2/32, low part
    let r = lo + x2;
    let r2 = r * r;
    let mut e = (r * float_of(0x3e2a_aaab) + 0.5) * r2;
    e = (e + lo) + x2;
    e = e * (tail + head);
    e = (e + tail) + head;
    let m1 = m / 2;
    let m2 = m - m1;
    e = e * float_of(((m1 + 127) as u32) << 23);
    e = e * float_of(((m2 + 127) as u32) << 23);
    (1.0f32 - 2.0f32 / (e + 1.0)) * sign
}

// --- shared engine helpers (PitchShifterFl.cpp) -------------------------------------------------------

const K_GRAINS: usize = 20;
const K_CLIP_SIZE: usize = 1001;
const K_WIN_SIZE: usize = 1024;

fn fmin_(a: f32, b: f32) -> f32 {
    if b < a {
        b
    } else {
        a
    }
}
fn fmax_(a: f32, b: f32) -> f32 {
    if b > a {
        b
    } else {
        a
    }
}

/// expf: exp(t) as e^{k·ln2/64}·(1 + r + r²/2 + r³/6) in double, rounded to
/// float (the run-time's SSE2 path).
fn expf_crt(x: f32) -> f32 {
    use std::sync::OnceLock;
    static TABLE: OnceLock<[f64; 64]> = OnceLock::new();
    let table = TABLE.get_or_init(|| {
        let mut t = [0.0f64; 64];
        for (i, v) in t.iter_mut().enumerate() {
            *v = (i as f64 / 64.0).exp2();
        }
        t
    });
    let xd = x as f64;
    let t = xd * 92.33248261689366;
    if !xd.is_finite() || t >= 8192.0 || t < -9600.0 {
        return xd.exp() as f32;
    }
    let k = t.round_ties_even() as i64;
    let r = xd - k as f64 * 0.010830424696249145;
    let q = (r * r) * (r * 0.16666666666666666 + 0.5) + r;
    let e = table[(k & 63) as usize];
    ((q * e + e) * (2.0f64).powi(((k - (k & 63)) / 64) as i32)) as f32
}

/// soft-clip table shared by both engines: tanh on 1001 points of [−5, 5]
fn clip_table() -> Vec<f32> {
    let step = 10.0f32 / (K_CLIP_SIZE - 1) as f32;
    (0..K_CLIP_SIZE).map(|i| tanhf_crt(i as f32 * step - 5.0)).collect()
}

/// squared-sine window of n points, computed in double and rounded
fn sine_squared(n: i32) -> Vec<f32> {
    let n = n.max(0) as usize;
    (0..n)
        .map(|i| {
            let s = (std::f64::consts::PI / (n as f64 - 1.0)) * i as f64;
            let s = s.sin();
            (s * s) as f32
        })
        .collect()
}

fn clip_lookup(tab: &[f32], index: f32, gain: f32) -> f32 {
    let v = fmax_(0.0, fmin_(999.0, index));
    let i = v as usize;
    let fr = v - i as f32;
    ((1.0f32 - fr) * tab[i] + fr * tab[i + 1]) * gain
}

// 3-stage high-pass of the delay feedback path (transposed direct form II)
#[derive(Clone, Copy)]
struct FeedbackCoefs {
    c: [f32; 15],
}

fn feedback_coefs(rate: f32) -> FeedbackCoefs {
    struct Row {
        rate: i32,
        s1: [u32; 5],
        s2b1: u32,
        s2b2: u32,
        s2a1: u32,
        s2a2: u32,
        s3b1: u32,
        s3a1: u32,
    }
    const ROWS: [Row; 6] = [
        Row {
            rate: 22050,
            s1: [0x3f74_76de, 0xbff4_4ac0, 0x3f74_1eae, 0xbffa_216d, 0x3f74_76de],
            s2b1: 0xc000_08d5,
            s2b2: 0x3f80_11b1,
            s2a1: 0xbffd_a9aa,
            s2a2: 0x3f7b_8813,
            s3b1: 0xbf80_1c88,
            s3a1: 0xbf78_cea6,
        },
        Row {
            rate: 48000,
            s1: [0x3f7a_a288, 0xbffa_8fac, 0x3f7a_7cdf, 0xbffd_4bb6, 0x3f7a_a289],
            s2b1: 0xc000_193e,
            s2b2: 0x3f80_3284,
            s2a1: 0xbffe_f264,
            s2a2: 0x3f7d_eff6,
            s3b1: 0xbf7f_c18e,
            s3a1: 0xbf7c_abb2,
        },
        Row {
            rate: 88200,
            s1: [0x3f7d_10ef, 0xbffc_fde4, 0x3f7c_eae8, 0xbffe_86d5, 0x3f7d_10f8],
            s2b1: 0xc000_193e,
            s2b2: 0x3f80_3284,
            s2a1: 0xbfff_6e65,
            s2a2: 0x3f7e_e01b,
            s3b1: 0xbf7f_c18e,
            s3a1: 0xbf7e_2ebf,
        },
        Row {
            rate: 96000,
            s1: [0x3f7d_4da2, 0xbffd_3a93, 0x3f7d_2793, 0xbffe_a56b, 0x3f7d_4da2],
            s2b1: 0xc000_193e,
            s2b2: 0x3f80_3284,
            s2a1: 0xbfff_7a52,
            s2a2: 0x3f7e_f771,
            s3b1: 0xbf7f_c18e,
            s3a1: 0xbf7e_5478,
        },
        Row {
            rate: 192000,
            s1: [0x3f7e_a5e7, 0xbffe_92be, 0x3f7e_7fa4, 0xbfff_504a, 0x3f7e_a148],
            s2b1: 0xc000_193e,
            s2b2: 0x3f80_3284,
            s2a1: 0xbfff_bd17,
            s2a2: 0x3f7f_7ae3,
            s3b1: 0xbf7f_c18e,
            s3a1: 0xbf7f_2f37,
        },
        Row {
            rate: 0,
            s1: [0x3f7a_2a76, 0xbffa_17a3, 0x3f7a_04df, 0xbffd_0ea7, 0x3f7a_2a75],
            s2b1: 0xc000_193e,
            s2b2: 0x3f80_3284,
            s2a1: 0xbffe_da1d,
            s2a2: 0x3f7d_c179,
            s3b1: 0xbf7f_c18e,
            s3a1: 0xbf7c_60dc,
        },
    ];
    let r = (rate as f64).round() as i32;
    let mut row = &ROWS[5];
    for k in ROWS.iter().take(5) {
        if k.rate == r {
            row = k;
        }
    }
    let mut c = [0.0f32; 15];
    c[..5].copy_from_slice(&row.s1.map(float_of));
    c[5] = 1.0;
    c[6] = float_of(row.s2b1);
    c[7] = float_of(row.s2b2);
    c[8] = float_of(row.s2a1);
    c[9] = float_of(row.s2a2);
    c[10] = 1.0;
    c[11] = float_of(row.s3b1);
    c[13] = float_of(row.s3a1);
    FeedbackCoefs { c }
}

/// one channel of the feedback high-pass: three transposed-DF2 biquads
#[derive(Default)]
struct FeedbackFilter {
    s1: [f32; 3],
    s2: [f32; 3],
}

impl FeedbackFilter {
    fn run(&mut self, k: &FeedbackCoefs, x: f32) -> f32 {
        let mut inp = x;
        for s in 0..3 {
            let c = &k.c[5 * s..5 * s + 5];
            let y = inp * c[0] + self.s1[s];
            self.s1[s] = (inp * c[1] + self.s2[s]) - y * c[3];
            self.s2[s] = inp * c[2] - y * c[4];
            inp = y;
        }
        inp
    }
}

/// The granular engine's random source (MSVC rand() recurrence). In FL one
/// state is shared by every instance; LYNX gives each instance its own,
/// starting where a freshly loaded engine starts.
struct Lcg {
    s: u32,
}

impl Default for Lcg {
    fn default() -> Self {
        Self { s: 233994 }
    }
}

impl Lcg {
    fn next(&mut self) -> i32 {
        self.s = self.s.wrapping_mul(0x343fd).wrapping_add(0x269ec3);
        ((self.s >> 16) & 0x7fff) as i32
    }
}

/// radix-2 complex FFT in double (forward, scaled by 1/n); bins are (re, im)
fn fft_forward_scaled(a: &mut [(f64, f64)]) {
    let n = a.len();
    let mut j = 0usize;
    for i in 1..n {
        let mut bit = n >> 1;
        while j & bit != 0 {
            j ^= bit;
            bit >>= 1;
        }
        j ^= bit;
        if i < j {
            a.swap(i, j);
        }
    }
    let mut len = 2usize;
    while len <= n {
        let half = len / 2;
        for k in 0..half {
            let ang = -2.0 * 3.141592653589793238462643383 * k as f64 / len as f64;
            let w = (ang.cos(), ang.sin());
            let mut i = 0;
            while i < n {
                let u = a[i + k];
                let v = a[i + k + half];
                let v = (v.0 * w.0 - v.1 * w.1, v.0 * w.1 + v.1 * w.0);
                a[i + k] = (u.0 + v.0, u.1 + v.1);
                a[i + k + half] = (u.0 - v.0, u.1 - v.1);
                i += len;
            }
        }
        len <<= 1;
    }
    let inv = 1.0 / n as f64;
    for c in a.iter_mut() {
        c.0 *= inv;
        c.1 *= inv;
    }
}

// ================================================================================== granular engine
struct Granular {
    fb_l: f32,
    fb_r: f32,
    rate: f32,
    buf_l: Vec<f32>,
    buf_r: Vec<f32>,
    buf_len: i32,
    wpos: i32,
    semis: f32,
    density: f32,
    jitter: f32,
    rand_amt: f32,
    mix: f32,
    grain_len: i32,
    spacing: i32,
    countdown: i32,
    ratio: f32,
    jitter_scale: f32,
    active: [i32; K_GRAINS],
    length: [i32; K_GRAINS],
    remain: [i32; K_GRAINS],
    pos: [f32; K_GRAINS],
    step: [f32; K_GRAINS],
    window: Vec<f32>,
    prev_l: f32,
    prev_r: f32,
    d_cur: f32,
    d_coef: f32,
    d_target: f32,
    d_max: f32,
    d_min: f32,
    feedback: f32,
    tempo: f32,
    d_len: i32,
    d_write: i32,
    mode: i32,
    d_l: Vec<f32>,
    d_r: Vec<f32>,
    clip: Vec<f32>,
    clip_gain: f32,
    clip_drive: f32,
    clip_output: bool,
    fc: FeedbackCoefs,
    ff_l: FeedbackFilter,
    ff_r: FeedbackFilter,
    rng: Lcg,
}

impl Default for Granular {
    fn default() -> Self {
        Self {
            fb_l: 0.0,
            fb_r: 0.0,
            rate: 44100.0,
            buf_l: Vec::new(),
            buf_r: Vec::new(),
            buf_len: 0,
            wpos: 0,
            semis: 0.0,
            density: 2.5,
            jitter: 0.0,
            rand_amt: 0.0,
            mix: 0.5,
            grain_len: 0,
            spacing: 0,
            countdown: 0,
            ratio: 1.0,
            jitter_scale: 0.0,
            active: [0; K_GRAINS],
            length: [0; K_GRAINS],
            remain: [0; K_GRAINS],
            pos: [0.0; K_GRAINS],
            step: [0.0; K_GRAINS],
            window: Vec::new(),
            prev_l: 0.0,
            prev_r: 0.0,
            d_cur: 0.0,
            d_coef: 0.0,
            d_target: 0.0,
            d_max: 0.0,
            d_min: 0.0,
            feedback: 0.5,
            tempo: 120.0,
            d_len: 0,
            d_write: 0,
            mode: 1,
            d_l: Vec::new(),
            d_r: Vec::new(),
            clip: Vec::new(),
            clip_gain: 1.0,
            clip_drive: 0.2,
            clip_output: true,
            fc: FeedbackCoefs { c: [0.0; 15] },
            ff_l: FeedbackFilter::default(),
            ff_r: FeedbackFilter::default(),
            rng: Lcg::default(),
        }
    }
}

impl Granular {
    fn set_rate(&mut self, r: f32) {
        self.rate = r;
        self.buf_len = (r * 0.2f32) as i32;
        self.buf_l = vec![0.0; self.buf_len.max(1) as usize];
        self.buf_r = vec![0.0; self.buf_len.max(1) as usize];
        self.wpos = 0;
        self.semis = 0.0;
        self.jitter_scale = r * float_of(0x3d39_c277); // rate·2000/44100
        self.prev_l = 0.0;
        self.prev_r = 0.0;
        self.density = 2.5;
        self.jitter = 0.0;
        self.rand_amt = 0.0;
        self.mix = 0.5;
        self.ratio = 1.0;
        self.grain_len = (r * float_of(0xc3d2_dcfe)) as i32; // a negative start value: the first grain starts at once
        self.spacing = ((self.grain_len as f32 * 0.4f32) as f64).round() as i32;
        self.countdown = self.spacing;
        self.d_len = (r * 4.01f32) as i32;
        self.d_max = (self.d_len - 1) as f32;
        self.d_l = vec![0.0; self.d_len as usize];
        self.d_r = vec![0.0; self.d_len as usize];
        self.d_min = r * 0.001f32;
        self.d_write = 0;
        self.d_target = r * 0.1f32;
        self.d_cur = self.d_target;
        self.d_coef = 4.41f32 / r;
        self.feedback = 0.5;
        self.mode = 1;
        self.tempo = 120.0;
        self.clip = clip_table();
        self.clip_gain = 1.0;
        self.clip_drive = 0.2;
        self.clip_output = true;
        self.ff_l = FeedbackFilter::default();
        self.ff_r = FeedbackFilter::default();
        self.fc = feedback_coefs(r);
        self.fb_l = 0.0;
        self.fb_r = 0.0;
        self.active = [0; K_GRAINS];
        self.window = sine_squared(K_WIN_SIZE as i32);
    }

    fn clear(&mut self) {
        self.buf_l.fill(0.0);
        self.buf_r.fill(0.0);
        self.d_l.fill(0.0);
        self.d_r.fill(0.0);
        self.ff_l = FeedbackFilter::default();
        self.ff_r = FeedbackFilter::default();
        self.fb_l = 0.0;
        self.fb_r = 0.0;
        self.active = [0; K_GRAINS];
    }

    fn set_param(&mut self, id: i32, v: f32) {
        match id {
            0 => {
                self.semis = v;
                self.ratio = (2.0f64).powf((v * 0.083333336f32) as f64) as f32;
            }
            1 => self.grain_len = ((v * 0.001f32) * self.rate) as i32,
            2 => self.density = v,
            3 => self.jitter = v,
            4 => self.rand_amt = v,
            5 => self.mix = v,
            6 => {
                self.d_target = (v * self.rate) * 0.001f32;
                self.d_target = fmax_(self.d_min, fmin_(self.d_target, self.d_max));
            }
            7 => self.feedback = v,
            8 => self.mode = (v as f64).round() as i32,
            9 => self.tempo = v,
            10 => {
                self.d_target = ((v * self.rate) * 15.0f32) / self.tempo;
                self.d_target = fmin_(self.d_target, self.d_max);
            }
            _ => {} // 11…14: not used by the plug-in
        }
    }

    fn interp(&self, b: &[f32], ip: i32, fr: f32, fr2: f32) -> f32 {
        let buf_len = self.buf_len;
        let im1 = if ip - 1 >= 0 { ip - 1 } else { buf_len + ip - 1 };
        let mut ip1 = ip + 1;
        if ip1 >= buf_len {
            ip1 -= buf_len;
        }
        let ip2 = if ip + 2 < buf_len { ip + 2 } else { ip + 2 - buf_len };
        let c3 = float_of(0x3eaa_aa9f);
        let c6 = float_of(0x3e2a_aac1);
        let y0 = b[ip as usize];
        let ym = b[im1 as usize];
        let y1 = b[ip1 as usize];
        let y2 = b[ip2 as usize];
        let a = (y1 - (ym * c3 + y0 * 0.5f32)) - y2 * c6;
        let bq = (y2 * c6 - ym * c6) + (y0 - y1) * 0.5f32;
        let cq = (y1 * 0.5f32 + ym * 0.5f32) - y0;
        ((a + bq * fr2) * fr + y0) + cq * fr2
    }

    fn process(&mut self, inp: &[f32], out: &mut [f32], n: usize) {
        for i in 0..n {
            let x0 = inp[2 * i];
            let x1 = inp[2 * i + 1];
            let (mut dl, mut dr) = (0.0f32, 0.0f32);
            let (mut a, mut b) = (x0, x1);
            if self.mode != 1 {
                self.d_cur = (self.d_target - self.d_cur) * self.d_coef + self.d_cur;
                let id = self.d_cur as i32;
                let mut r1 = self.d_write - id;
                let fr = self.d_cur - id as f32;
                while r1 < 0 {
                    r1 += self.d_len;
                }
                let mut r2 = r1 - 1;
                while r2 < 0 {
                    r2 += self.d_len;
                }
                let g = 1.0f32 - fr;
                dl = g * self.d_l[r1 as usize] + fr * self.d_l[r2 as usize];
                dr = g * self.d_r[r1 as usize] + fr * self.d_r[r2 as usize];
                if self.mode == 2 {
                    a = x0 + self.fb_l;
                    b = x1 + self.fb_r;
                } else if self.mode == 3 {
                    a = dl;
                    b = dr;
                }
            }
            // anti-alias one-pole for upward shifts
            let c = ((2.0f32 - self.ratio) as f64).min(1.0) as f32;
            let pl = ((c + 1.0f32) * a + (1.0f32 - c) * self.prev_l) * 0.5f32;
            self.prev_l = a;
            let pr = ((c + 1.0f32) * b + (1.0f32 - c) * self.prev_r) * 0.5f32;
            self.prev_r = b;
            self.buf_l[self.wpos as usize] = pl;
            self.buf_r[self.wpos as usize] = pr;
            self.wpos += 1;
            if self.wpos >= self.buf_len {
                self.wpos = 0;
            }
            self.countdown -= 1;
            if self.countdown < 1 {
                let r = self.rng.next();
                self.spacing = (self.grain_len as f32 / self.density + 0.5f32) as i32;
                self.countdown = self.spacing
                    - ((r as f32 * float_of(0xb800_0100)) * (self.jitter * self.jitter_scale)) as i32;
                let mut k = 0;
                while k < K_GRAINS && self.active[k] != 0 {
                    k += 1;
                }
                if k < K_GRAINS {
                    self.active[k] = 1;
                    let mut off = (((self.ratio - 1.0f32) as f64) * (self.grain_len as f64)) as i32;
                    if !(self.ratio > 1.0f32) {
                        off = 0;
                    }
                    let r2 = self.rng.next();
                    let mut p = (self.wpos - off - 5) as f32
                        - ((r2 as f32 * float_of(0x3800_0100)) * (self.rand_amt * self.jitter_scale));
                    while 0.0f32 > p {
                        p += self.buf_len as f32;
                    }
                    while !((self.buf_len as f32) > p) {
                        p -= self.buf_len as f32;
                    }
                    self.pos[k] = p;
                    self.step[k] = self.ratio;
                    self.length[k] = self.grain_len;
                    self.remain[k] = self.grain_len;
                }
            }
            let (mut sl, mut sr) = (0.0f32, 0.0f32);
            for k in 0..K_GRAINS {
                if self.active[k] == 0 {
                    continue;
                }
                let mut wi = (1.0f32 - self.remain[k] as f32 / self.length[k] as f32)
                    * (K_WIN_SIZE as f32 - 1.0f32);
                let wix = wi as usize;
                wi -= wix as f32;
                let mut w = (1.0f32 - wi) * self.window[wix];
                if wix != K_WIN_SIZE - 1 {
                    w = wi * self.window[wix + 1] + w;
                }
                let p = self.pos[k];
                let ip = p as i32;
                let fr = p - ip as f32;
                let fr2 = fr * fr;
                sl = sl + self.interp(&self.buf_l, ip, fr, fr2) * w;
                sr = sr + self.interp(&self.buf_r, ip, fr, fr2) * w;
                let mut np = p + self.step[k];
                if !(np < self.buf_len as f32) {
                    np -= self.buf_len as f32;
                }
                self.pos[k] = np;
                self.remain[k] -= 1;
                if self.remain[k] < 1 {
                    self.active[k] = 0;
                }
            }
            if self.clip_output {
                sl = clip_lookup(&self.clip, (sl * self.clip_drive) * 501.0f32 + 500.0f32, self.clip_gain);
                sr = clip_lookup(&self.clip, (sr * self.clip_drive) * 501.0f32 + 500.0f32, self.clip_gain);
            }
            if self.mode != 1 {
                let (fl, fr) = match self.mode {
                    2 => (dl, dr),
                    3 => (sl, sr),
                    4 => (dl, dr),
                    _ => (0.0, 0.0),
                };
                self.fb_l = self.ff_l.run(&self.fc, fl) * self.feedback;
                self.fb_r = self.ff_r.run(&self.fc, fr) * self.feedback;
                if !self.clip_output {
                    self.fb_l = clip_lookup(&self.clip, (self.fb_l * self.clip_drive) * 501.0f32 + 500.0f32, self.clip_gain);
                    self.fb_r = clip_lookup(&self.clip, (self.clip_drive * self.fb_r) * 501.0f32 + 500.0f32, self.clip_gain);
                }
                let (wl, wr) = match self.mode {
                    2 => (sl, sr),
                    3 => (x0 + self.fb_l, x1 + self.fb_r),
                    4 => (sl + self.fb_l, sr + self.fb_r),
                    _ => (0.0, 0.0),
                };
                self.d_l[self.d_write as usize] = wl;
                self.d_r[self.d_write as usize] = wr;
                self.d_write += 1;
                if self.d_write > self.d_len - 1 {
                    self.d_write = 0;
                }
            }
            let wet_l = if self.mode == 4 { sl + self.fb_l } else { sl };
            let wet_r = if self.mode == 4 { sr + self.fb_r } else { sr };
            out[2 * i] = self.mix * wet_l + (1.0f32 - self.mix) * x0;
            out[2 * i + 1] = self.mix * wet_r + (1.0f32 - self.mix) * x1;
        }
    }
}

// ================================================================================== PSOLA engine with pitch detector
struct Psola {
    rate: f32,
    hp: [f32; 5],
    hs1: f32,
    hs2: f32,
    channel: i32,
    zc_coef: f32,
    zc_threshold: f32,
    fade_step: f32,
    fade: f32,
    zc: f32,
    sgn: f32,
    ring_l: Vec<f32>,
    ring_r: Vec<f32>,
    ring_len: i32,
    ring_pos: i32,
    // delay lines aligning the dry and unvoiced signals with the analysis
    v_l: Vec<f32>,
    u_l: Vec<f32>,
    v_r: Vec<f32>,
    u_r: Vec<f32>,
    dry_l: Vec<f32>,
    dry_r: Vec<f32>,
    lag: i32,
    lag_alloc: i32,
    lag_pos: i32,
    ana_count: i32,
    mark: i32,
    period: i32,
    syn_count: i32,
    pitch_mode: i32,
    ratio: f32,
    semis: f32,
    form_ratio: f32,
    form_semis: f32,
    active: [i32; K_GRAINS],
    length: [i32; K_GRAINS],
    remain: [i32; K_GRAINS],
    pos: [f32; K_GRAINS],
    step: [f32; K_GRAINS],
    window: Vec<f32>,
    // detector
    fft_n: i32,
    frame_len: i32,
    frame_alloc: i32,
    frame_pos: i32,
    bin_lo: i32,
    bin_hi: i32,
    frame: Vec<f32>,
    frame_win: Vec<f32>,
    mag: Vec<f32>,
    spec: Vec<(f64, f64)>,
    mag_exp: f32,
    harm_width: f32,
    detected: f32,
    f0: f32,
    smooth_a: f32,
    smooth_b: f32,
    peak_pos: [f32; 100],
    peak_amp: [f32; 100],
    // delay / feedback
    mix: f32,
    d_cur: f32,
    d_coef: f32,
    d_target: f32,
    d_max: f32,
    d_min: f32,
    feedback: f32,
    tempo: f32,
    d_len: i32,
    d_write: i32,
    mode: i32,
    d_l: Vec<f32>,
    d_r: Vec<f32>,
    clip: Vec<f32>,
    clip_gain: f32,
    clip_output: bool,
    fc: FeedbackCoefs,
    ff_l: FeedbackFilter,
    ff_r: FeedbackFilter,
    fb_l: f32,
    fb_r: f32,
}

impl Default for Psola {
    fn default() -> Self {
        Self {
            rate: 44100.0,
            hp: [0.0; 5],
            hs1: 0.0,
            hs2: 0.0,
            channel: 1,
            zc_coef: 0.0,
            zc_threshold: 0.6,
            fade_step: 0.0,
            fade: 1.0,
            zc: 0.0,
            sgn: 0.0,
            ring_l: Vec::new(),
            ring_r: Vec::new(),
            ring_len: 0,
            ring_pos: 0,
            v_l: Vec::new(),
            u_l: Vec::new(),
            v_r: Vec::new(),
            u_r: Vec::new(),
            dry_l: Vec::new(),
            dry_r: Vec::new(),
            lag: 0,
            lag_alloc: 0,
            lag_pos: 0,
            ana_count: 500,
            mark: 0,
            period: 500,
            syn_count: 600,
            pitch_mode: 1,
            ratio: 1.0,
            semis: 0.0,
            form_ratio: 1.0,
            form_semis: 0.0,
            active: [0; K_GRAINS],
            length: [0; K_GRAINS],
            remain: [0; K_GRAINS],
            pos: [0.0; K_GRAINS],
            step: [0.0; K_GRAINS],
            window: Vec::new(),
            fft_n: 4096,
            frame_len: 2048,
            frame_alloc: 8916,
            frame_pos: 0,
            bin_lo: 0,
            bin_hi: 0,
            frame: Vec::new(),
            frame_win: Vec::new(),
            mag: Vec::new(),
            spec: Vec::new(),
            mag_exp: 0.2,
            harm_width: 2.0,
            detected: 60.0,
            f0: 60.0,
            smooth_a: 0.0,
            smooth_b: 0.0,
            peak_pos: [0.0; 100],
            peak_amp: [0.0; 100],
            mix: 1.0,
            d_cur: 0.0,
            d_coef: 0.0,
            d_target: 0.0,
            d_max: 0.0,
            d_min: 0.0,
            feedback: 0.5,
            tempo: 120.0,
            d_len: 0,
            d_write: 0,
            mode: 1,
            d_l: Vec::new(),
            d_r: Vec::new(),
            clip: Vec::new(),
            clip_gain: 1.0,
            clip_output: true,
            fc: FeedbackCoefs { c: [0.0; 15] },
            ff_l: FeedbackFilter::default(),
            ff_r: FeedbackFilter::default(),
            fb_l: 0.0,
            fb_r: 0.0,
        }
    }
}

impl Psola {
    fn set_rate(&mut self, r: f32) {
        self.rate = r;
        self.semis = 0.0;
        self.form_semis = 0.0;
        self.mag_exp = 0.2;
        self.harm_width = 2.0;
        self.channel = 1;
        self.mix = 1.0;
        let ri = (r as f64).round() as i32;
        self.hp = if ri == 22050 {
            [0.989976, -1.979952, 0.989976, -1.9798515, 0.98005253]
        } else if ri == 48000 {
            [0.99538267, -1.9907653, 0.99538267, -1.9907441, 0.9907867]
        } else if ri == 88200 {
            [0.9974845, -1.994969, 0.9974845, -1.9949627, 0.9949754]
        } else if ri == 96000 {
            [0.99768865, -1.9953773, 0.99768865, -1.995372, 0.99538267]
        } else if ri == 192000 {
            [0.99884367, -1.9976873, 0.99884367, -1.997686, 0.99768865]
        } else {
            [0.9949754, -1.9899508, 0.9949754, -1.9899255, 0.989976]
        };
        self.hs1 = 0.0;
        self.hs2 = 0.0;
        self.sgn = 0.0;
        self.zc = 0.0;
        self.zc_threshold = 0.6;
        self.fade = 1.0;
        self.zc_coef = 42115.5f32 / r;
        self.fade_step = float_of(0x4285_5556) / r; // 66.66667
        self.ring_len = (r * float_of(0x3db9_c277)) as i32;
        self.ring_l = vec![0.0; self.ring_len.max(1) as usize];
        self.ring_r = vec![0.0; self.ring_len.max(1) as usize];
        self.ring_pos = 0;
        self.frame_len = (r * float_of(0x3d3e_37c6)) as i32;
        self.frame_alloc = 8916;
        self.frame = vec![0.0; self.frame_alloc as usize];
        self.frame_pos = 0;
        self.lag = (self.frame_len as f32 * 1.2f32) as i32;
        self.lag_alloc = (self.frame_alloc as f32 * 1.2f32) as i32;
        let n = self.lag_alloc as usize;
        self.v_l = vec![0.0; n];
        self.u_l = vec![0.0; n];
        self.v_r = vec![0.0; n];
        self.u_r = vec![0.0; n];
        self.dry_l = vec![0.0; n];
        self.dry_r = vec![0.0; n];
        self.lag_pos = 0;
        self.fft_n = if (r as i32) > 89999 { 8192 } else { 4096 };
        self.mag = vec![0.0; self.fft_n as usize];
        self.spec = vec![(0.0, 0.0); self.fft_n as usize];
        self.f0 = 60.0;
        self.detected = 60.0;
        self.pitch_mode = 1;
        self.smooth_a = r * float_of(0x33f3_7a97);
        self.smooth_b = 1.0f32 - self.smooth_a;
        let inv_rate = 1.0f32 / r;
        self.bin_lo = ((self.fft_n as f32 * 60.0f32) * inv_rate) as i32;
        self.bin_hi = ((self.fft_n as f32 * 1500.0f32) * inv_rate) as i32;
        self.d_len = ((r as f64) * 4.01) as i32;
        self.d_min = r * 0.001f32;
        self.d_max = (self.d_len - 1) as f32;
        self.d_l = vec![0.0; self.d_len as usize];
        self.d_r = vec![0.0; self.d_len as usize];
        self.d_write = 0;
        self.feedback = 0.5;
        self.mode = 1;
        self.d_target = r * 0.1f32;
        self.d_cur = self.d_target;
        self.d_coef = 4.41f32 / r;
        self.tempo = 120.0;
        self.clip = clip_table();
        self.clip_gain = 1.0;
        self.clip_output = true;
        self.ff_l = FeedbackFilter::default();
        self.ff_r = FeedbackFilter::default();
        self.fb_l = 0.0;
        self.fb_r = 0.0;
        self.fc = feedback_coefs(r);
        self.frame_win = sine_squared(self.frame_len);
        self.ratio = (2.0f64).powf((self.semis * 0.083333336f32) as f64) as f32;
        self.form_ratio = (2.0f64).powf((self.form_semis * 0.083333336f32) as f64) as f32;
        self.syn_count = 600;
        self.ana_count = 500;
        self.mark = 0;
        self.period = 500;
        self.active = [0; K_GRAINS];
        self.window = sine_squared(K_WIN_SIZE as i32);
    }

    fn clear(&mut self) {
        for v in [
            &mut self.ring_l,
            &mut self.ring_r,
            &mut self.v_l,
            &mut self.u_l,
            &mut self.v_r,
            &mut self.u_r,
            &mut self.dry_l,
            &mut self.dry_r,
            &mut self.d_l,
            &mut self.d_r,
            &mut self.frame,
        ] {
            v.fill(0.0);
        }
        self.ff_l = FeedbackFilter::default();
        self.ff_r = FeedbackFilter::default();
        self.fb_l = 0.0;
        self.fb_r = 0.0;
        self.hs1 = 0.0;
        self.hs2 = 0.0;
        self.active = [0; K_GRAINS];
    }

    fn set_param(&mut self, id: i32, v: f32) {
        match id {
            0 => {
                self.semis = v;
                self.ratio = (2.0f64).powf((v * 0.083333336f32) as f64) as f32;
            }
            1 => {
                self.form_semis = v;
                self.form_ratio = (2.0f64).powf((v * 0.083333336f32) as f64) as f32;
            }
            2 => self.channel = (v as f64).round() as i32,
            3 => self.mix = v,
            4 => {
                self.d_target = (v * self.rate) * 0.001f32;
                self.d_target = fmax_(self.d_min, fmin_(self.d_target, self.d_max));
            }
            5 => self.feedback = v,
            6 => self.mode = (v as f64).round() as i32,
            7 => self.tempo = v,
            8 => {
                self.d_target = (15.0f32 / self.tempo) * (v * self.rate);
                self.d_target = fmax_(fmin_(self.d_target, self.d_max), 1.0f32);
            }
            9 => {
                self.frame_len = ((v * self.rate) * float_of(0x37be_37c6)) as i32; // 1/44100
                if self.frame_len > self.frame_alloc - 1 {
                    self.frame_len = self.frame_alloc - 1;
                }
                self.frame.fill(0.0);
                self.frame_pos = 0;
                self.lag = (self.frame_len as f32 * 1.2f32) as i32;
                for d in [&mut self.v_l, &mut self.u_l, &mut self.v_r, &mut self.u_r, &mut self.dry_l, &mut self.dry_r] {
                    d.fill(0.0);
                }
                self.lag_pos = 0;
                self.frame_win = sine_squared(self.frame_len);
            }
            10 => self.pitch_mode = (v as f64).round() as i32,
            _ => {} // 11, 12: soft-clip options the plug-in never sends
        }
    }

    fn detect(&mut self) {
        // a frame longer than the FFT (192 kHz with the accurate detector) overruns the plug-in's buffer: only the
        // first fftN samples are transformed here
        let fft_n = self.fft_n as usize;
        let used = (self.frame_len as usize).min(fft_n);
        for i in 0..used {
            self.spec[i] = (self.frame[i] as f64, 0.0);
        }
        for i in used..fft_n {
            self.spec[i] = (0.0, 0.0);
        }
        fft_forward_scaled(&mut self.spec);
        let ex = (self.mag_exp * 0.5f32) as f64;
        for i in 0..fft_n {
            let c = self.spec[i];
            let p = c.0 * c.0 + c.1 * c.1;
            self.mag[i] = p.powf(ex) as f32;
        }
        let mut count = 0usize;
        for k in (self.bin_lo.max(1) as usize)..(self.bin_hi as usize).min(fft_n - 1) {
            if count == 100 {
                break;
            }
            let m0 = self.mag[k];
            let mm = self.mag[k - 1];
            let mp = self.mag[k + 1];
            if !(m0 > mm) || !(m0 > mp) {
                continue;
            }
            let d = mp - mm;
            let half = d * 0.5f32;
            let curv = ((mp + mm) - (m0 + m0)) * 0.5f32;
            self.peak_amp[count] = m0 - (d * d) * (0.0625f32 / curv);
            self.peak_pos[count] = k as f32 - (0.5f32 / curv) * half;
            count += 1;
        }
        let mut best = 0usize;
        for i in 1..count {
            if !(self.peak_amp[best] > self.peak_amp[i]) {
                best = i;
            }
        }
        let candidates = (best * 2).min(count);
        let mut best_pos = self.peak_pos[0];
        let mut best_score = float_of(0xb077_63df);
        let quarter = (self.fft_n / 4) as usize;
        for c in 0..candidates {
            let f = self.peak_pos[c];
            let mut score = 0.0f32;
            let mut j = (f * 0.25f32) as i32;
            if j < quarter as i32 {
                let sigma = f * self.harm_width;
                let inv = 1.0f64 / f as f64;
                let g = -1.0f32 / (sigma * sigma);
                while (j as usize) < quarter {
                    let jf = j as f32;
                    let co = ((jf as f64 * 6.283185307179586) * inv).cos() as f32;
                    let dj = jf - f;
                    let e = expf_crt((dj * dj) * g);
                    score = (co * self.mag[j as usize]) * e + score;
                    j += 1;
                }
            }
            if score >= best_score {
                best_score = score;
                best_pos = f;
            }
        }
        self.detected = (best_pos * self.rate) / self.fft_n as f32;
    }

    fn interp(&self, b: &[f32], ip: i32, fr: f32, fr2: f32) -> f32 {
        let ring_len = self.ring_len;
        let mut im1 = ip - 1;
        if im1 < 0 {
            im1 += ring_len;
        }
        let mut ip1 = ip + 1;
        if ip1 > ring_len - 1 {
            ip1 -= ring_len;
        }
        let mut ip2 = ip + 2;
        if ip2 > ring_len - 1 {
            ip2 -= ring_len;
        }
        let c3 = float_of(0x3eaa_aa9f);
        let c6 = float_of(0x3e2a_aac1);
        let y0 = b[ip as usize];
        let ym = b[im1 as usize];
        let y1 = b[ip1 as usize];
        let y2 = b[ip2 as usize];
        let a = (y1 - (y0 * 0.5f32 + ym * c3)) - y2 * c6;
        let cq = (ym + y1) * 0.5f32 - y0;
        let bq = (y2 * c6 - ym * c6) + (y0 - y1) * 0.5f32;
        ((bq * fr2 + a) * fr + y0) + cq * fr2
    }

    fn process(&mut self, inp: &[f32], out: &mut [f32], n: usize) {
        for i in 0..n {
            let xl = inp[2 * i];
            let xr = inp[2 * i + 1];
            let (mut dl, mut dr) = (0.0f32, 0.0f32);
            if self.mode != 1 {
                if self.mode == 4 {
                    self.d_cur = (self.d_target - self.d_cur) * self.d_coef + self.d_cur;
                } else {
                    let t = fmax_(self.d_target - self.lag as f32, 1.0f32);
                    self.d_cur = (t - self.d_cur) * self.d_coef + self.d_cur;
                }
                let id = self.d_cur as i32;
                let mut r1 = self.d_write - id;
                let fr = self.d_cur - id as f32;
                while r1 < 0 {
                    r1 += self.d_len;
                }
                let mut r2 = r1 - 1;
                while r2 < 0 {
                    r2 += self.d_len;
                }
                let g = 1.0f32 - fr;
                dl = g * self.d_l[r1 as usize] + fr * self.d_l[r2 as usize];
                dr = g * self.d_r[r1 as usize] + fr * self.d_r[r2 as usize];
            }
            let (mut l, mut r) = (xl, xr);
            if self.mode == 2 {
                l = self.fb_l + xl;
                r = self.fb_r + xr;
            } else if self.mode == 3 {
                l = dl;
                r = dr;
            }
            // analysis channel, DC high-pass, zero-crossing voicing fade
            let mut a = l;
            if self.channel != 1 {
                a = r;
                if self.channel != 2 {
                    a = (r + l) * 0.5f32;
                }
            }
            let y = a * self.hp[0] + self.hs1;
            self.hs1 = (a * self.hp[1] + self.hs2) - y * self.hp[3];
            self.hs2 = a * self.hp[2] - y * self.hp[4];
            let s = if y >= 0.0 { 1.0f32 } else { -1.0f32 };
            let prev_s = self.sgn;
            self.sgn = s;
            self.zc = (s - prev_s).abs() * 0.05f32 + self.zc * self.zc_coef;
            if self.zc > self.zc_threshold {
                self.fade -= self.fade_step;
                if !(self.fade >= 0.0) {
                    self.fade = 0.0;
                }
            } else {
                self.fade = self.fade_step + self.fade;
                if self.fade > 1.0 {
                    self.fade = 1.0;
                }
            }
            let voiced_l = self.fade * l;
            let unvoiced_l = (1.0f32 - self.fade) * l;
            let unvoiced_r = (1.0f32 - self.fade) * r;
            let voiced_r = r * self.fade;
            self.v_l[self.lag_pos as usize] = voiced_l;
            self.u_l[self.lag_pos as usize] = unvoiced_l;
            self.v_r[self.lag_pos as usize] = voiced_r;
            self.u_r[self.lag_pos as usize] = unvoiced_r;
            self.dry_l[self.lag_pos as usize] = xl;
            self.dry_r[self.lag_pos as usize] = xr;
            self.lag_pos += 1;
            if self.lag_pos > self.lag - 1 {
                self.lag_pos = 0;
            }
            let lag_pos = self.lag_pos as usize;
            let (lv_l, lu_l) = (self.v_l[lag_pos], self.u_l[lag_pos]);
            let (lv_r, lu_r) = (self.v_r[lag_pos], self.u_r[lag_pos]);
            let (ld_l, ld_r) = (self.dry_l[lag_pos], self.dry_r[lag_pos]);
            self.ring_l[self.ring_pos as usize] = lv_l;
            self.ring_r[self.ring_pos as usize] = lv_r;
            self.ring_pos += 1;
            if self.ring_pos > self.ring_len - 1 {
                self.ring_pos = 0;
            }
            // detector frame
            let mut c = voiced_l;
            if self.channel != 1 {
                c = voiced_r;
                if self.channel != 2 {
                    c = (voiced_r + voiced_l) * 0.5f32;
                }
            }
            self.frame[self.frame_pos as usize] = c * self.frame_win[self.frame_pos as usize];
            self.frame_pos += 1;
            if self.frame_pos > self.frame_len - 1 {
                self.frame_pos = 0;
                self.detect();
            }
            self.f0 = self.detected * self.smooth_a + self.smooth_b * self.f0;
            self.f0 = fmin_(fmax_(self.f0, 60.0f32), 1500.0f32);
            // analysis marks one period apart
            self.ana_count -= 1;
            if self.ana_count < 1 {
                self.mark = self.ring_pos - self.period;
                if self.mark < 0 {
                    self.mark += self.ring_len;
                }
                self.period = (self.rate / self.f0) as i32;
                self.ana_count = self.period;
            }
            // synthesis grains
            self.syn_count -= 1;
            if self.syn_count < 1 {
                let sp = if self.pitch_mode == 2 {
                    (float_of(0x3bfa_7eb7) / self.ratio) * self.rate
                } else if self.pitch_mode == 3 {
                    (float_of(0x3b7a_7eb7) / self.ratio) * self.rate
                } else if self.pitch_mode == 4 {
                    (float_of(0x3afa_7eb7) / self.ratio) * self.rate
                } else {
                    self.period as f32 / self.ratio
                };
                self.syn_count = sp as i32;
                let mut k = 0;
                while k < K_GRAINS && self.active[k] == 1 {
                    k += 1;
                }
                if k < K_GRAINS {
                    self.active[k] = 1;
                    self.pos[k] = self.mark as f32;
                    self.step[k] = self.form_ratio;
                    self.length[k] = (((self.period as f32 + self.period as f32) / self.step[k]) as i32);
                    self.remain[k] = (((self.period as f32 + self.period as f32) / self.step[k]) as i32);
                }
            }
            let (mut sl, mut sr) = (0.0f32, 0.0f32);
            for k in 0..K_GRAINS {
                if self.active[k] != 1 {
                    continue;
                }
                let mut wi = (1.0f32 - self.remain[k] as f32 / self.length[k] as f32)
                    * (K_WIN_SIZE as f32 - 1.0f32);
                let wix = wi as usize;
                wi -= wix as f32;
                let mut w = (1.0f32 - wi) * self.window[wix];
                if wix != K_WIN_SIZE - 1 {
                    w = wi * self.window[wix + 1] + w;
                }
                let ip = self.pos[k] as i32;
                let fr = self.pos[k] - ip as f32;
                let fr2 = fr * fr;
                sl = w * self.interp(&self.ring_l, ip, fr, fr2) + sl;
                sr = w * self.interp(&self.ring_r, ip, fr, fr2) + sr;
                let mut np = self.step[k] + self.pos[k];
                if np > (self.ring_len - 1) as f32 {
                    np -= self.ring_len as f32;
                }
                self.pos[k] = np;
                self.remain[k] -= 1;
                if self.remain[k] < 1 {
                    self.active[k] = 0;
                }
            }
            sl += lu_l;
            sr = lu_r + sr;
            if self.clip_output {
                let idx = float_of(0x42c8_6667) / self.clip_gain;
                sl = clip_lookup(&self.clip, idx * sl + 500.0f32, self.clip_gain);
                sr = clip_lookup(&self.clip, idx * sr + 500.0f32, self.clip_gain);
            }
            if self.mode != 1 {
                let (fl, fr) = if self.mode == 2 || self.mode == 4 {
                    (dl, dr)
                } else if self.mode == 3 {
                    (sl, sr)
                } else {
                    (0.0, 0.0)
                };
                self.fb_l = self.feedback * self.ff_l.run(&self.fc, fl);
                self.fb_r = self.ff_r.run(&self.fc, fr) * self.feedback;
                if !self.clip_output {
                    let idx = float_of(0x42c8_6667) / self.clip_gain;
                    self.fb_l = clip_lookup(&self.clip, idx * self.fb_l + 500.0f32, self.clip_gain);
                    self.fb_r = clip_lookup(&self.clip, idx * self.fb_r + 500.0f32, self.clip_gain);
                }
                let (wl, wr) = match self.mode {
                    2 => (sl, sr),
                    3 => (self.fb_l + xl, self.fb_r + xr),
                    4 => (self.fb_l + sl, self.fb_r + sr),
                    _ => (0.0, 0.0),
                };
                self.d_l[self.d_write as usize] = wl;
                self.d_r[self.d_write as usize] = wr;
                self.d_write += 1;
                if self.d_write > self.d_len - 1 {
                    self.d_write = 0;
                }
            }
            let wet_l = if self.mode == 4 { sl + self.fb_l } else { sl };
            let wet_r = if self.mode == 4 { sr + self.fb_r } else { sr };
            out[2 * i] = wet_l * self.mix + (1.0f32 - self.mix) * ld_l;
            out[2 * i + 1] = wet_r * self.mix + (1.0f32 - self.mix) * ld_r;
        }
    }
}

// ===================================================================================================== plug-in level
/// FL's Pitch Shifter engines behind one state: `st.engine` selects PSOLA (0)
/// or granular (1). Both run per sample in single precision in 512-frame
/// chunks, so the output does not depend on the host block size.
pub struct Engine {
    st: State,
    rate: f64,
    tempo: f64,
    psola: Psola,
    gran: Granular,
    io: Vec<f32>,
}

impl Default for Engine {
    fn default() -> Self {
        Self::new()
    }
}

impl Engine {
    pub fn new() -> Self {
        let mut e = Self {
            st: State::default(),
            rate: 44100.0,
            tempo: 120.0,
            psola: Psola::default(),
            gran: Granular::default(),
            io: Vec::new(),
        };
        e.prepare(44100.0);
        e
    }

    fn send_param(&mut self, i: usize) {
        let raw = self.st.params[i];
        let x = normalised(i as i32, raw);
        let combined_formant = |st: &State| -> f32 {
            let fo = ((normalised(1, st.params[1]) as f64 - 0.5) * 24.0) as f32;
            let pi = ((normalised(0, st.params[0]) as f64 - 0.5) * 24.0) as f32;
            let keep = 1.0f32 - normalised(11, st.params[11]);
            let v = fo + pi * keep;
            if v < -12.0f32 {
                -12.0
            } else if v > 12.0f32 {
                12.0
            } else {
                v
            }
        };
        let correction = normalised(11, self.st.params[11]) < 1.0f32;
        match i {
            0 => {
                let semis = ((x as f64 - 0.5) * 24.0) as f32;
                self.psola.set_param(0, semis);
                if correction {
                    let cf = combined_formant(&self.st);
                    self.psola.set_param(1, cf);
                }
                self.gran.set_param(0, semis);
            }
            1 => {
                let v = if correction {
                    combined_formant(&self.st)
                } else {
                    ((x as f64 - 0.5) * 24.0) as f32
                };
                self.psola.set_param(1, v);
            }
            2 => self.psola.set_param(2, (raw + 1) as f32),
            3 => {
                self.psola.set_param(3, x);
                self.gran.set_param(5, x);
            }
            4 => self.gran.set_param(1, (raw as f64 / 100.0) as f32),
            5 => self.gran.set_param(2, (raw as f64 / 100.0) as f32),
            6 => self.gran.set_param(3, x),
            7 => self.gran.set_param(4, x),
            8 => {
                if !self.st.tempo_sync {
                    let ms = x * 999.0f32 + 1.0f32;
                    self.psola.set_param(4, ms);
                    self.gran.set_param(6, ms);
                } else {
                    self.psola.set_param(8, x * 16.0f32);
                    self.gran.set_param(10, x * 16.0f32);
                }
            }
            9 => {
                self.psola.set_param(5, x);
                self.gran.set_param(7, x);
            }
            10 => {
                self.psola.set_param(6, (raw + 1) as f32);
                self.gran.set_param(8, (raw + 1) as f32);
            }
            11 => {
                let cf = combined_formant(&self.st);
                self.psola.set_param(1, cf);
            }
            12 => self.psola.set_param(10, (raw + 1) as f32),
            _ => {}
        }
    }

    /// As the plug-in's state load: every parameter re-sent.
    pub fn set_state(&mut self, s: &State) {
        self.st = *s;
        for i in 0..13 {
            self.send_param(i);
        }
    }

    /// One parameter change (automation).
    pub fn set_raw(&mut self, index: i32, raw: i32) {
        if !(0..13).contains(&index) {
            return;
        }
        self.st.params[index as usize] = raw.clamp(raw_min(index), raw_max(index));
        self.send_param(index as usize);
    }

    /// Host tempo (tempo-synced delay); 120 until set.
    pub fn set_tempo(&mut self, bpm: f64) {
        self.tempo = bpm;
        self.psola.set_param(7, bpm as f32);
        self.gran.set_param(9, bpm as f32);
    }

    /// As the host's sample-rate change: engines re-initialised.
    pub fn prepare(&mut self, sample_rate: f64) {
        self.rate = sample_rate;
        self.psola.set_rate(sample_rate as f32);
        self.gran.set_rate(sample_rate as f32);
        for i in 0..13 {
            self.send_param(i);
        }
        self.psola.set_param(9, if self.st.detector != 0 { 2048.0 } else { 1024.0 });
        if self.tempo != 120.0 {
            let t = self.tempo;
            self.set_tempo(t);
        }
    }

    /// Clears the audio history (keeps the parameters).
    pub fn reset(&mut self) {
        self.psola.clear();
        self.gran.clear();
    }

    /// What the plug-in reports to the host.
    pub fn latency_frames(&self) -> i32 {
        if self.st.engine == 0 {
            self.psola.lag
        } else {
            0
        }
    }

    /// In place, stereo (interleaved buffers are borrowed for the call).
    pub fn process(&mut self, left: &mut [f32], right: &mut [f32], num_frames: usize) {
        let mut off = 0;
        while off < num_frames {
            let n = 512.min(num_frames - off);
            self.io.resize(4 * n, 0.0);
            let (src, dst) = self.io.split_at_mut(2 * n);
            for i in 0..n {
                src[2 * i] = left[off + i];
                src[2 * i + 1] = right[off + i];
            }
            if self.st.engine == 0 {
                self.psola.process(src, dst, n);
            } else {
                self.gran.process(src, dst, n);
            }
            for i in 0..n {
                left[off + i] = dst[2 * i];
                right[off + i] = dst[2 * i + 1];
            }
            off += n;
        }
    }
}

/// The LYNX mixer effect (`EffectKind::flPitchShifter`).
pub struct PitchShifterEffect {
    engine: Engine,
    state: State,
    params0: EffectParams,
    loaded: bool,
    has_params0: bool,
    rate: f64,
    tempo: f64,
}

/// `psfl::make(params)` (`params` may be omitted): the slot's parameters, when
/// given, load in `prepare` so the latency is known before the first block.
pub fn make(params: Option<&EffectParams>) -> PitchShifterEffect {
    PitchShifterEffect {
        engine: Engine::new(),
        state: State::default(),
        params0: params.copied().unwrap_or([0.0; 192]),
        loaded: false,
        has_params0: params.is_some(),
        rate: 44100.0,
        tempo: 120.0,
    }
}

impl lynx_dsp::effects::Effect for PitchShifterEffect {
    fn prepare(&mut self, sample_rate: f64) {
        self.rate = sample_rate;
        if self.has_params0 && !self.loaded {
            self.state = from_params(&self.params0);
            self.loaded = true;
            self.engine.set_state(&self.state);
        }
        self.engine.prepare(sample_rate);
    }

    fn reset(&mut self) {
        self.engine.reset();
    }

    fn process(&mut self, left: &mut [f32], right: &mut [f32], n: usize, params: &EffectParams, bpm: f64) {
        if bpm > 0.0 && bpm != self.tempo {
            self.tempo = bpm;
            self.engine.set_tempo(bpm);
        }
        let s = from_params(params);
        if !self.loaded || s.engine != self.state.engine || s.detector != self.state.detector || s.tempo_sync != self.state.tempo_sync {
            // as FL's state load: every parameter re-sent, the engines re-initialised
            self.state = s;
            self.loaded = true;
            self.engine.set_state(&self.state);
            self.engine.prepare(self.rate);
        } else {
            for i in 0..13 {
                if s.params[i] != self.state.params[i] {
                    self.state.params[i] = s.params[i];
                    self.engine.set_raw(i as i32, s.params[i]);
                }
            }
        }
        self.engine.process(left, right, n);
    }

    fn latency_samples(&self) -> i32 {
        if self.loaded {
            self.engine.latency_frames()
        } else {
            0
        }
    }

    fn as_any(&self) -> &dyn std::any::Any {
        self
    }
    fn as_any_mut(&mut self) -> &mut dyn std::any::Any {
        self
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// `pitchShifterTestState` (tests/tests.cpp): version 7, 75 bytes.
    fn test_state(p: [i32; 13], engine: i32, detector: i32) -> Vec<u8> {
        let mut b = Vec::new();
        let put_i = |b: &mut Vec<u8>, v: i32| b.extend_from_slice(&v.to_le_bytes());
        put_i(&mut b, 7);
        for v in p {
            put_i(&mut b, v);
        }
        put_i(&mut b, p[11]);
        b.push(0);
        put_i(&mut b, engine);
        put_i(&mut b, detector);
        put_i(&mut b, 1000);
        b.push(1);
        b.push(0);
        b
    }

    #[test]
    fn parse_both_engine_states() {
        // `pitch_shifter_exact` (tests/tests.cpp): the two REA_rodada61 states parse
        let a_bytes = test_state([500, -300, 2, 1900, 8500, 200, 0, 0, 768, 0, 0, 32768, 0], 0, 1);
        assert_eq!(a_bytes.len(), 75);
        let a = parse_pitch_shifter(&a_bytes).unwrap();
        assert_eq!(a.version, 7);
        assert_eq!(a.params, [500, -300, 2, 1900, 8500, 200, 0, 0, 768, 0, 0, 32768, 0]);
        assert!(!a.tempo_sync);
        assert_eq!((a.engine, a.detector), (0, 1));

        let b_bytes = test_state([-700, 0, 2, 2400, 6000, 300, 30, 20, 200, 40, 1, 65536, 0], 1, 0);
        let b = parse_pitch_shifter(&b_bytes).unwrap();
        assert_eq!(b.params, [-700, 0, 2, 2400, 6000, 300, 30, 20, 200, 40, 1, 65536, 0]);
        assert_eq!((b.engine, b.detector), (1, 0));

        // version 6 (69 bytes) parses; short/truncated/wrong-version do not
        let mut v6 = test_state([0; 13], 0, 0);
        v6.truncate(69);
        assert_eq!(parse_pitch_shifter(&v6).unwrap().version, 7); // version field untouched
        let mut v6b = v6.clone();
        v6b[0..4].copy_from_slice(&6i32.to_le_bytes());
        assert!(parse_pitch_shifter(&v6b).is_some());
        assert!(parse_pitch_shifter(&a_bytes[..68]).is_none());
        let mut bad = a_bytes.clone();
        bad[0..4].copy_from_slice(&5i32.to_le_bytes());
        assert!(parse_pitch_shifter(&bad).is_none());
    }

    #[test]
    fn range_and_normalised_laws() {
        assert_eq!((raw_min(0), raw_max(0)), (-1200, 1200));
        assert_eq!((raw_min(4), raw_max(4)), (2000, 15000));
        assert_eq!((raw_min(8), raw_max(8)), (1, 768));
        assert_eq!((raw_min(11), raw_max(11)), (0, 65536));
        assert_eq!((raw_min(-1), raw_max(13), raw_min(99)), (0, 1, 0));
        assert_eq!(normalised(13, 500), 0.0);
        assert_eq!(normalised(0, -1200), 0.0);
        assert_eq!(normalised(0, 1200), 1.0);
        assert_eq!(normalised(0, 0), 0.5);
        assert_eq!(normalised(0, -9999), 0.0); // clamped
        assert_eq!(normalised(0, 9999), 1.0);
        assert!((normalised(3, 1900) - 1900.0 / 2400.0).abs() < 1e-7);
        assert_eq!(normalised(11, 32768), 0.5);
    }

    #[test]
    fn params_round_trip() {
        for bytes in [
            test_state([500, -300, 2, 1900, 8500, 200, 0, 0, 768, 0, 0, 32768, 0], 0, 1),
            test_state([-700, 0, 2, 2400, 6000, 300, 30, 20, 200, 40, 1, 65536, 0], 1, 0),
        ] {
            let a = parse_pitch_shifter(&bytes).unwrap();
            let mut p = [0.0f32; 192];
            to_params(&a, &mut p);
            assert_eq!(from_params(&p), a);
        }
        // slot [13..16]: engine / detector / tempo sync at >= 0.5
        let mut p = [0.0f32; 192];
        p[13] = 0.5;
        p[14] = 0.49;
        p[15] = 1.0;
        let s = from_params(&p);
        assert_eq!((s.engine, s.detector, s.tempo_sync), (1, 0, true));
    }

    #[test]
    fn param_texts() {
        // the `pitch_shifter_exact` golden
        assert_eq!(param_text(0, 0.75), "+6.00 st");
        assert_eq!(param_text(0, 0.0), "-12.00 st");
        assert_eq!(param_text(1, 0.5), "+0.00 st");
        assert_eq!(param_text(2, 0.0), "left");
        assert_eq!(param_text(2, 0.5), "right");
        assert_eq!(param_text(2, 1.0), "left + right");
        assert_eq!(param_text(3, 1.0), "100%");
        assert_eq!(param_text(3, 0.0), "0%");
        assert_eq!(param_text(4, 0.0), "20 ms");
        assert_eq!(param_text(4, 1.0), "150 ms");
        assert_eq!(param_text(5, 1.0), "500%");
        assert_eq!(param_text(6, 0.5), "50%");
        assert_eq!(param_text(8, 0.0), "1 ms");
        assert_eq!(param_text(8, 1.0), "1000 ms");
        assert_eq!(param_text(9, 0.4), "40%");
        assert_eq!(param_text(10, 0.0), "off");
        assert_eq!(param_text(10, 0.34), "post");
        assert_eq!(param_text(10, 0.67), "pre");
        assert_eq!(param_text(10, 1.0), "no shift");
        assert_eq!(param_text(11, 0.5), "50%");
        assert_eq!(param_text(12, 0.0), "relative");
        assert_eq!(param_text(12, 0.34), "C4");
        assert_eq!(param_text(12, 0.67), "C5");
        assert_eq!(param_text(12, 1.0), "C6");
        assert_eq!(param_text(13, 0.0), "FFT");
        assert_eq!(param_text(13, 1.0), "granular");
        assert_eq!(param_text(14, 0.0), "fast");
        assert_eq!(param_text(14, 1.0), "accurate");
        assert_eq!(param_text(15, 0.0), "off");
        assert_eq!(param_text(15, 1.0), "on");
        assert_eq!(param_text(16, 0.5), "");
        assert_eq!(param_text(-1, 0.5), "");
    }

    #[test]
    fn tanhf_crt_matches_tanh() {
        assert_eq!(tanhf_crt(0.0), 0.0);
        assert_eq!(tanhf_crt(1.0e-9), 1.0e-9); // below the small-argument cutoff: identity
        assert_eq!(tanhf_crt(20.0), 1.0);
        assert_eq!(tanhf_crt(-20.0), -1.0);
        for i in -200..=200 {
            let x = i as f32 * 0.05;
            let got = tanhf_crt(x) as f64;
            let want = (x as f64).tanh();
            assert!((got - want).abs() < 1e-6, "x={x} got {got} want {want}");
            assert_eq!(tanhf_crt(-x), -tanhf_crt(x)); // exact oddness
        }
        assert_eq!(tanhf_crt(f32::INFINITY), 1.0); // ax == 0x7f800000 falls into the a > 10 branch
        assert_eq!(tanhf_crt(f32::NEG_INFINITY), -1.0);
        assert!(tanhf_crt(f32::NAN).is_nan());
    }

    fn engine_state(p: [i32; 13], engine: i32, detector: i32) -> State {
        State { version: 7, params: p, tempo_sync: false, engine, detector }
    }

    fn test_signal(n: usize) -> (Vec<f32>, Vec<f32>) {
        let l = (0..n)
            .map(|i| ((((i * 37) % 200) as f64 - 100.0) / 60.0) as f32 * 0.3f32)
            .collect();
        let r = (0..n)
            .map(|i| ((((i * 53) % 170) as f64 - 85.0) / 50.0) as f32 * 0.3f32)
            .collect();
        (l, r)
    }

    fn render(st: &State, blocks: &[usize]) -> (Vec<f32>, Vec<f32>) {
        let n: usize = blocks.iter().sum();
        let (mut l, mut r) = test_signal(n);
        let mut e = Engine::new();
        e.set_state(st);
        e.prepare(44100.0);
        let mut off = 0usize;
        for &b in blocks {
            e.process(&mut l[off..off + b], &mut r[off..off + b], b);
            off += b;
        }
        (l, r)
    }

    /// The engine runs per sample in fixed 512-frame chunks, so the host's block
    /// size must not change the output (PitchShifterFl.cpp `Engine::process`).
    #[test]
    fn host_block_size_does_not_change_output() {
        let states = [
            engine_state([500, -300, 2, 1900, 8500, 200, 0, 0, 768, 0, 0, 32768, 0], 0, 1),
            engine_state([-700, 0, 2, 2400, 6000, 300, 30, 20, 200, 40, 1, 65536, 0], 1, 0),
        ];
        let odd = [700, 333, 700, 333, 700, 333, 700, 333, 700, 333, 700, 333, 700, 333, 700, 261];
        assert_eq!(odd.iter().sum::<usize>(), 8192);
        for st in &states {
            let one = render(st, &[8192]);
            let many = render(st, &odd);
            assert_eq!(one, many, "engine {} differs with the host block size", st.engine);
        }
    }

    /// PSOLA reports its analysis lag (two detector lengths differ); the
    /// granular engine reports none (`Engine::latencyFrames`).
    #[test]
    fn latency_follows_the_engine_and_detector() {
        let mut e = Engine::new();
        e.set_state(&engine_state([0; 13], 0, 0));
        e.prepare(44100.0);
        assert_eq!(e.latency_frames(), 1228); // fast: frame 1024 · 1.2
        e.set_state(&engine_state([0; 13], 0, 1));
        e.prepare(44100.0);
        assert_eq!(e.latency_frames(), 2457); // accurate: frame 2048 · 1.2
        e.set_state(&engine_state([0; 13], 1, 1));
        e.prepare(44100.0);
        assert_eq!(e.latency_frames(), 0);
    }

    /// Mix 0 in the granular engine is the untouched input (the dry term is the
    /// sample itself).
    #[test]
    fn granular_mix_zero_passes_the_input() {
        let (mut l, mut r) = test_signal(2048);
        let (in_l, in_r) = (l.clone(), r.clone());
        let mut e = Engine::new();
        e.set_state(&engine_state([0, 0, 0, 0, 8500, 200, 0, 0, 768, 0, 0, 65536, 0], 1, 0));
        e.prepare(44100.0);
        e.process(&mut l, &mut r, 2048);
        assert_eq!(l, in_l);
        assert_eq!(r, in_r);
    }

    /// Mix 0 in PSOLA is the dry signal delayed through its lag line (written
    /// before it is read, so the copy is lag − 1 samples late).
    #[test]
    fn psola_mix_zero_is_the_delayed_dry() {
        let (mut l, mut r) = test_signal(4096);
        let (in_l, in_r) = (l.clone(), r.clone());
        let mut e = Engine::new();
        e.set_state(&engine_state([0, 0, 0, 0, 8500, 200, 0, 0, 768, 0, 0, 65536, 0], 0, 0));
        e.prepare(44100.0);
        let lag = e.latency_frames() as usize;
        e.process(&mut l, &mut r, 4096);
        let delay = lag - 1;
        for i in 0..4096 {
            let want_l = if i >= delay { in_l[i - delay] } else { 0.0 };
            let want_r = if i >= delay { in_r[i - delay] } else { 0.0 };
            assert_eq!(l[i], want_l, "L[{i}]");
            assert_eq!(r[i], want_r, "R[{i}]");
        }
    }

    /// `pitch_shifter_exact` (tests/tests.cpp): the DLL goldens on the same
    /// states and signal, odd host blocks (700/333), exact sample equality.
    #[test]
    fn engines_match_the_dll_goldens() {
        use lynx_dsp::effects::Effect as _;
        let in_l: Vec<f32> = (0..8192)
            .map(|n| (((n * 37) % 200 - 100) as f64 / 60.0) as f32 * 0.3f32)
            .collect();
        let in_r: Vec<f32> = (0..8192)
            .map(|n| (((n * 53) % 170 - 85) as f64 / 50.0) as f32 * 0.3f32)
            .collect();
        let run = |bytes: &[u8], latency: i32, gold: &[(usize, f32, f32)]| {
            let s = parse_pitch_shifter(bytes).unwrap();
            let mut params = [0.0f32; 192];
            to_params(&s, &mut params);
            let mut fx = make(Some(&params));
            assert_eq!(fx.latency_samples(), 0, "not loaded before prepare");
            fx.prepare(44100.0);
            assert_eq!(fx.latency_samples(), latency);
            let mut l = in_l.clone();
            let mut r = in_r.clone();
            let (mut i, mut k) = (0usize, 0usize);
            while i < 8192 {
                let n = (8192 - i).min(if k % 2 == 0 { 700 } else { 333 });
                fx.process(&mut l[i..i + n], &mut r[i..i + n], n, &params, 120.0);
                i += n;
                k += 1;
            }
            for &(idx, gl, gr) in gold {
                assert_eq!(l[idx], gl, "L[{idx}]");
                assert_eq!(r[idx], gr, "R[{idx}]");
            }
        };
        // "FFT" (PSOLA) engine: +5 st, formant −3 st, correction 50 %, mix 79 %, accurate detector
        run(
            &test_state([500, -300, 2, 1900, 8500, 200, 0, 0, 768, 0, 0, 32768, 0], 0, 1),
            2457,
            &[
                (1000, 0.0, 0.0),
                (3000, 0.142123833, 0.0878119618),
                (5000, 0.139498621, -0.365035176),
                (7000, 0.139498621, 0.161137447),
                (8191, 0.449655473, 0.453882188),
            ],
        );
        // granular engine: −7 st, 60 ms grains, density 300 %, jitter 30 %, random 20 %, post delay feedback 40 %
        run(
            &test_state([-700, 0, 2, 2400, 6000, 300, 30, 20, 200, 40, 1, 65536, 0], 1, 0),
            0,
            &[
                (1000, -0.0736689344, -0.349420458),
                (3000, 0.086801365, 0.0471927896),
                (5000, -0.0939825475, 0.31712544),
                (7000, -0.28462702, -0.437854528),
                (8191, 0.138916701, -0.0426892526),
            ],
        );
    }
}
