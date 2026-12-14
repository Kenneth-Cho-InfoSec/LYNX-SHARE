//! Port of the Harmless engine core of `src/core/Harmless.{h,cpp}`: the derived patch
//! (§1.2…§1.19), the shape / phaser tables, `colourEntry`, the amplitude envelope, the
//! voice records, unison / portamento / mono-legato / voice stealing and `Engine::render`.
//!
//! The front-end glue (`HarmlessInstrument`: the `Instrument` interface, the mailbox and
//! the rack rebuild) waits for the Rust port of the `core/Instruments.h` framework, as the
//! other engine ports do. `Patch`, `Engine` and the note API are all here.

#![allow(clippy::needless_range_loop)]

use std::sync::OnceLock;

use crate::harmless_fx::Rack;
use crate::host_slide::HostSlide;

const BANK_SIZE: usize = 528;
const HARMONIC_COUNT: usize = 524;
const COMBO_INDEX: usize = 100;
const CUSTOM_FLAG_INDEX: usize = 107;
const CUSTOM_INDEX: usize = 108;
const PI: f64 = 3.141592653589793;
const TWO_PI: f64 = 2.0 * PI;
const LN2: f64 = std::f64::consts::LN_2;
const LOG2_OF_440: f64 = 8.781359713524659;
const TWO_PI_F: f64 = (2.0 * PI) as f32 as f64;
const MILLI: f64 = 0.001f32 as f64;

#[inline]
fn ln001() -> f64 {
    0.01f64.ln()
}

/// `f32(x)`: round a double to float and widen it back.
#[inline]
fn f32v(x: f64) -> f64 {
    x as f32 as f64
}

#[inline]
fn rint(x: f64) -> f64 {
    x.round_ties_even()
}

#[inline]
fn rintf(x: f32) -> f32 {
    x.round_ties_even()
}

#[inline]
fn sgn(x: f64) -> f64 {
    if x > 0.0 {
        1.0
    } else if x < 0.0 {
        -1.0
    } else {
        0.0
    }
}

/// float → int64 as numpy's astype on x86 (non-finite or out-of-range → INT64_MIN).
#[inline]
fn to_i64(x: f64) -> i64 {
    if !x.is_finite() || x.abs() >= 9.2233720368547758e18 {
        i64::MIN
    } else {
        x as i64
    }
}

/// numpy's pairwise summation (the reference's table normalisations).
fn pairwise_sum(a: &[f64]) -> f64 {
    let n = a.len();
    if n < 8 {
        return a.iter().sum();
    }
    if n <= 128 {
        let mut r = [0.0f64; 8];
        r.copy_from_slice(&a[..8]);
        let mut i = 8;
        while i < n - (n % 8) {
            for j in 0..8 {
                r[j] += a[i + j];
            }
            i += 8;
        }
        let mut res = ((r[0] + r[1]) + (r[2] + r[3])) + ((r[4] + r[5]) + (r[6] + r[7]));
        for &v in &a[i..] {
            res += v;
        }
        return res;
    }
    let mut n2 = n / 2;
    n2 -= n2 % 8;
    pairwise_sum(&a[..n2]) + pairwise_sum(&a[n2..])
}

/// One pass of the sine-bank kernel: groups of 8 partials, the two-term recurrence
/// `x ← c·x − y`, and the per-lane sums `acc[8·j + lane]` (same IEEE order as the C++).
fn bank_kernel(
    osc0: &mut [f64],
    osc1: &mut [f64],
    osc_c: &[f64],
    t: &[f64],
    a: &[f64],
    top: usize,
    m: usize,
    kp: &[f64],
    acc: &mut [f64],
) {
    let mut g = 0;
    while g < top {
        let mut x = [0.0f64; 8];
        let mut y = [0.0f64; 8];
        let mut c = [0.0f64; 8];
        let mut tt = [0.0f64; 8];
        let mut d = [0.0f64; 8];
        for l in 0..8 {
            let i = g + l;
            x[l] = osc0[i];
            y[l] = osc1[i];
            c[l] = osc_c[i];
            tt[l] = t[i];
            d[l] = a[i] - t[i];
        }
        for j in 0..m {
            let k = kp[j];
            let base = 8 * j;
            for l in 0..8 {
                let s = x[l];
                acc[base + l] += (tt[l] + d[l] * k) * s;
                x[l] = c[l] * s - y[l];
                y[l] = s;
            }
        }
        for l in 0..8 {
            osc0[g + l] = x[l];
            osc1[g + l] = y[l];
        }
        g += 8;
    }
}

// ---------------------------------------------------------------------------------------------------------------
// Tables (§1.3, §1.4, §1.6, §1.8, §1.9)

fn shape_of(code: i32) -> (usize, f64) {
    match code {
        0 => (2048, 0.0),
        1 => (4096, 2047.5),
        2 => (4096, 2047.5),
        3 => (2048, 2047.0),
        4 => (1024, 0.0),
        5 => (2048, 1023.5),
        6 => (2048, 1023.5),
        7 => (1024, 1023.0),
        8 => (682, 0.0),
        9 => (1024, 0.0),
        10 => (1365, 0.0),
        11 => (1024, 0.0),
        12 => (4096, 2047.5),
        13 => (1024, 0.0),
        14 => (4096, 2047.5),
        15 => (4096, 2047.5),
        16 => (2048, 1023.5),
        100 => (1024, 511.5),
        101 => (682, 340.5),
        102 => (341, 170.0),
        103 => (512, 255.5),
        104 => (2048, 1023.5),
        105 => (1536, 767.5),
        106 => (768, 383.5),
        107 => (1024, 511.5),
        108 => (1024, 511.5),
        _ => (2048, 0.0),
    }
}

fn l72(d: f64) -> f64 {
    10.0f64.powf(-72.0 * d / 20.0) * (1.0 - d.powf(16.0))
}

fn build_shape(code: i32) -> Vec<f64> {
    let (n, _origin) = shape_of(code);
    let mut t = vec![0.0f64; n];
    for i in 0..n {
        let x = i as f64 / (n - 1) as f64;
        let mut v = 0.0;
        match code {
            0 => v = l72(x),
            1 | 2 | 103 => {
                let d = 1.0 - (1.0 - ((i + n / 2) % n) as f64 * 2.0 / n as f64).abs();
                v = if code != 2 { l72(d) } else { 1.0 - l72(d) };
            }
            3 => v = l72(1.0 - x),
            4 => v = (PI * x / 2.0).cos().powf(4.0),
            5 => v = (PI * x).sin().powf(4.0),
            6 => v = (PI * x).cos().powf(4.0),
            7 => v = (PI * x / 2.0).sin().powf(4.0),
            8 => v = (PI * x / 2.0).cos(),
            9 => v = 0.00075 * (1001.0f64.powf(1.0 - x) - 1.0) + 0.25 * (1.0 - x),
            10 => v = l72(1.0 - (PI * x / 2.0).cos()),
            11 => {
                v = (1.5 * PI * (1.0 - x)).sin().powf(2.0) * (PI * x / 2.0).cos().powf(2.0)
            }
            12 => {
                v = if i < n / 2 {
                    (1.0 - (1.0 + (2.0 * PI * x).cos()) / 4.0).powf(2.0)
                } else {
                    l72((i - n / 2) as f64 / (n - 1) as f64 * 2.0)
                }
            }
            13 => v = 10.0f64.powf(-0.9 * (PI * x / 2.0).sin().powf(2.0)),
            14 => v = (4.0 * PI * x).cos().powf(4.0),
            15 => {
                let b = (PI * x).sin().powf(2.0);
                v = (6.0 * PI * x).cos().powf(4.0) * b * b + 0.125 * b;
            }
            100 | 108 => v = (PI * x).sin().powf(6.0),
            105 => v = (2.0 * PI * x).sin().powf(8.0),
            16 | 102 | 104 => {
                let m = n / 3;
                let j = i.min(n - 1 - i);
                v = if j < m {
                    (PI * j as f64 * 0.5 / m as f64).sin().powf(4.0)
                } else {
                    1.0
                };
            }
            101 | 107 => {
                let c = n / 2;
                let z = (2 * (i as i64 - c as i64)) as f64 / (n - 1) as f64 * 2.0 * PI;
                let sinc = if i != c { z.sin() / z } else { 1.0 };
                v = if code == 101 {
                    sinc * (PI * x).sin().powf(2.0)
                } else {
                    -sinc * (PI * x).sin().powf(2.0).powf(0.125)
                };
            }
            106 => {
                v = -(1.0 - ((i as i64 - n as i64 / 2) as f64).abs() / (n as f64 / 2.0)).powf(2.0)
            }
            _ => {}
        }
        t[i] = v;
    }
    let rms = match code {
        100 => 7,
        101 => 9,
        102 => 10,
        103 => 18,
        104 => 5,
        105 => 5,
        107 => 10,
        108 => 7,
        _ => 0,
    };
    if rms != 0 {
        let sq: Vec<f64> = t.iter().map(|v| v * v).collect();
        let norm = (pairwise_sum(&sq) / n as f64).sqrt();
        for v in &mut t {
            *v = *v * rms as f64 / norm;
        }
    }
    for v in &mut t {
        *v = f32v(*v);
    }
    t
}

const PHASER_SIZE: [usize; 10] = [1024, 1024, 1024, 1024, 1024, 1024, 2048, 2048, 2048, 2048];
const PHASER_F18: [f64; 10] = [1024.0, 1024.0, 1024.0, 1024.0, 1024.0, 1024.0, 2048.0, 2048.0, 2048.0, 2048.0];
const PHASER_F1C: [f64; 10] = [1024.0, 1024.0, 1024.0, 1024.0, 1024.0, 1024.0, 1024.0, 512.0, 2048.0, 2048.0];

fn l72f(d: f64) -> f64 {
    let e = ((d * -72.0) as f32 * (10.0f64.ln() / 20.0) as f32) as f64;
    e.exp() as f32 as f64 * (1.0 - d.powf(16.0))
}

fn build_phaser(ty: usize) -> Vec<f64> {
    let n = PHASER_SIZE[ty];
    let mut t = vec![0.0f64; n];
    let th = |i: usize, shift: usize| 2.0 * PI * ((i + shift) % n) as f64 / n as f64;
    for i in 0..n {
        match ty {
            0 => t[i] = th(i, 3 * n / 4).sin() + 1.0,
            1 => {
                let v = (1.0 - ((i + n / 2) % n) as f64 * (2.0 / n as f64)).abs();
                t[i] = v * v;
            }
            2 => t[i] = (i as f64 * PI / n as f64).sin(),
            3 => {
                let s = th(i, 3 * n / 4).sin() * 0.5 + 0.5;
                t[i] = s.powf(3.0).powf(2.0);
            }
            4 => {
                let a = 1.0 - (1.0 - ((i + n / 2) % n) as f64 * (2.0 / n as f64)).abs();
                t[i] = l72f(a);
            }
            5 => {
                let s = (th(i, 3 * n / 4).sin() * 0.5 + 0.5).powf(2.0);
                t[i] = l72f(1.0 - s * s);
            }
            6 => {
                let a = 1.0 - (th(i, n / 4).sin() * 0.5 + 0.5);
                let t1 = l72f(a);
                let b = th(i, 3 * n / 4).sin() * 0.5 + 0.5;
                let t2 = l72f(1.0 - b * b);
                t[i] = f32v(t1) + t2 * 4.0;
            }
            9 => t[i] = th(i, 3 * n / 4).sin(),
            _ => {}
        }
    }
    if ty == 7 {
        let l50 = 1.0 / (n - 1) as f64;
        for i in 0..n {
            t[(i + n / 8) % n] =
                ((4.0 * i as f64 * l50 + 0.75) * 2.0 * PI).sin().mul_add(1.0, 1.0) * (1.0 - i as f64 * l50);
        }
    }
    if ty == 8 {
        for i in 0..n / 2 {
            let s = (((i + 3 * n / 8) % n) as f64 * (4.0 * PI / n as f64)).sin();
            let e = (f32v(1.0 - s.abs()) * 1000001.0f64.ln()).exp();
            let f = (1.0 - f32v(e - 1.0) / 1000000.0) * sgn(s) + 1.0;
            t[i + n / 4] = f.powf(3.0);
        }
    }
    for v in &mut t {
        *v = f32v(*v);
    }
    let sq: Vec<f64> = t.iter().map(|v| v * v).collect();
    let r = (pairwise_sum(&sq) / n as f64).sqrt();
    if r > 0.0 {
        let k = f32v(1.0 / r);
        for v in &mut t {
            *v = f32v(*v * k);
        }
    }
    t.push(t[0]); // periodic: entry N = entry 0
    t
}

struct Tables {
    filter: Vec<Vec<f64>>,
    resonance: Vec<Vec<f64>>,
    phaser: Vec<Vec<f64>>,
    base_ratio: [f64; BANK_SIZE],
    eq: [[f64; BANK_SIZE]; 6],
    lhp: [f64; 8],
    smooth_saw: [f32; 12],
}

impl Tables {
    fn new() -> Self {
        let mut t = Tables {
            filter: (0..17).map(build_shape).collect(),
            resonance: (0..9).map(|c| build_shape(100 + c)).collect(),
            phaser: (0..10).map(build_phaser).collect(),
            base_ratio: [0.0; BANK_SIZE],
            eq: [[0.0; BANK_SIZE]; 6],
            lhp: [0.0; 8],
            smooth_saw: [0.0; 12],
        };
        t.base_ratio[0] = 1.0;
        t.base_ratio[1] = 0.5;
        t.base_ratio[2] = 1.5;
        t.base_ratio[3] = 2.5;
        for k in 1..=HARMONIC_COUNT {
            t.base_ratio[k + 3] = k as f64;
        }
        for k in 0..6 {
            for i in 0..BANK_SIZE {
                let lr = t.base_ratio[i].log2();
                let mut w = ((PI * (lr - k as f64).clamp(-1.0, 1.0)).cos() + 1.0) / 2.0;
                if (k == 0 && lr - (k as f64) < 0.0) || (k == 5 && lr - (k as f64) > 0.0) {
                    w = 1.0;
                }
                t.eq[k][i] = w;
            }
        }
        for i in 0..8 {
            let r = t.base_ratio[i].max(1.0);
            t.lhp[i] = ((PI * r.log2() / 5.0f64.log2()).cos().mul_add(1.0, 1.0) / 2.0).powf(5.0);
        }
        for k in 1..=12 {
            t.smooth_saw[k - 1] = ((-11.148862085948322 / k as f64)
                * ((k as f64 * 0.2617993877991494).sin() / k as f64).powf(2.0)) as f32;
        }
        t
    }
}

fn tables() -> &'static Tables {
    static T: OnceLock<Tables> = OnceLock::new();
    T.get_or_init(Tables::new)
}

/// nearest-entry read (quality ≤ 1) and linear interpolation (quality 2) of a shape.
fn shape_read(t: &[f64], mut x: f32, interpolate: bool) -> f64 {
    let n = t.len();
    if x.is_nan() {
        x = 0.0;
    } else if x.is_infinite() {
        x = if x > 0.0 { (n - 1) as f32 } else { -1.0 };
    }
    if !interpolate {
        return t[rintf(x.clamp(0.0, (n - 1) as f32)) as usize];
    }
    let i = to_i64(rintf(x - 0.5) as f64);
    let fr = (x - i as f32) as f64;
    if i < 0 {
        return t[0];
    }
    if i >= (n - 1) as i64 {
        return t[n - 1];
    }
    f32v(t[i as usize] * (1.0 - fr) + t[i as usize + 1] * fr)
}

fn g3(v: f64) -> f64 {
    if v == 1.0 {
        1.0
    } else {
        f32v(((f32v(v) * 3.0f64.ln()).exp() - 1.0) * 0.5)
    }
}

fn g11(v: f64) -> f64 {
    if v == 1.0 {
        1.0
    } else {
        f32v(((f32v(v) * 11.0f64.ln()).exp() - 1.0) * 0.1)
    }
}

/// Colour amplitude and phase (cycles) at the 0-based harmonic index `x`
/// (0.5 / 1.5 for Sub 3 / Sub 4) — §1.4.
fn colour_entry(colour: i32, x: f64, custom: Option<&[f32]>, amplitude: &mut f64, phase: &mut f64) {
    let t = x as i64;
    let mut a = 0.0f64;
    let mut ph = 0.0f64;
    match colour {
        7 => {
            a = ((1.0 / (x + 1.0)) * 7.0f64.ln()).exp() - 1.0;
            a *= 0.2916666666666667;
            ph = (t & 1) as f64 * 0.75;
        }
        1 => a = 0.5f64.sqrt() / (x * 0.5 + 1.0),
        2 => a = 0.5 / (x * 0.25 + 1.0),
        5 | 6 => {
            if (t & 1) == 0 {
                a = 1.1 / (x + 1.0);
            } else {
                a = if colour == 5 {
                    1.1 / ((x + 1.0) * x)
                } else {
                    (1.1 / (x + 1.0)) * (1.0 / f32v(x.powf(0.2)))
                };
                ph = 0.25;
            }
        }
        8 => {
            a = f32v(0.5 / (x + 1.0));
            if (t & 1) != 0 {
                a += 0.5 / (x * 0.5 + 1.0);
            }
        }
        9 => {
            a = f32v(1.0 / ((x + 1.0) * 3.0));
            if (t & 1) != 0 {
                a = f32v(a + 1.0 / ((x * 0.5 + 1.0) * 3.0));
            }
            if (t & 3) == 3 {
                a += 1.0 / ((x * 0.25 + 1.0) * 3.0);
            }
        }
        10 => {
            a = f32v(0.5 / (x + 1.0));
            if (t & 1) != 0 {
                a = f32v(a + 0.25 / (x * 0.5 + 1.0));
            }
            if (t & 3) == 3 {
                a += 0.125 / (x * 0.25 + 1.0);
            }
        }
        11 => {
            let i = rint(x) as usize; // round half to even: Sub 3 → 0, Sub 4 → 2
            *amplitude = custom.map_or(0.0, |c| c[i] as f64);
            *phase = custom.map_or(0.0, |c| c[i + HARMONIC_COUNT] as f64);
            return;
        }
        _ => {
            a = 1.0 / (x + 1.0);
            if colour == 3 {
                ph = (t & 1) as f64 * 0.25;
            }
            if colour == 4 {
                ph = if (t & 3) == 1 { 0.5 } else { 0.0 };
            }
        }
    }
    *amplitude = f32v(a);
    *phase = f32v(ph);
}

/// IPP's uniform generators (REA round 24 §1.3): integer recurrence, double / float output.
struct UniformGenerator {
    e0: i32,
    e1: i32,
    e2: i32,
    borrow: i32,
    l: u32,
}

impl UniformGenerator {
    fn new(seed: u32) -> Self {
        const A: u32 = 69069;
        const C: u32 = 0x3c6ef373;
        let s1 = seed.wrapping_mul(A).wrapping_add(C);
        UniformGenerator {
            e0: (s1 as i32 as u32).wrapping_mul(A).wrapping_add(C) as i32,
            e1: s1 as i32,
            e2: seed as i32,
            borrow: -1,
            l: 0x436cbae9,
        }
    }

    fn next(&mut self) -> i32 {
        let mut v = (self.e1 as u32)
            .wrapping_sub(self.e0 as u32)
            .wrapping_add(self.borrow as u32) as i32;
        self.borrow = if v < 0 { -1 } else { 0 };
        if v < 0 {
            v = (v as u32).wrapping_sub(18) as i32;
        }
        self.e0 = self.e1;
        self.e1 = self.e2;
        self.e2 = v;
        self.l = self.l.wrapping_mul(69069).wrapping_add(0x3c6ef373);
        (v as u32).wrapping_add(self.l) as i32
    }

    fn state(&self) -> u32 {
        self.e2 as u32
    }
}

// ---------------------------------------------------------------------------------------------------------------
// Patch: everything derived from the raw state, the rate, the quality and the tempo (§1.2…§1.19)

const HZ_TYPES: [[i32; 4]; 5] = [[-1, 0, 2, 5], [0, 0, 2, 5], [1, 0, 2, 5], [-1, 1, 1, 10], [0, 2, 1, 10]];

/// Derived patch: everything read once from the raw state.
#[derive(Clone)]
pub struct Patch {
    pub p: [i32; 100],
    pub t: [i32; 7],
    pub fs: f64,
    pub quality: i32,
    pub block: i32,
    a570: [f64; BANK_SIZE],
    p598: [f64; BANK_SIZE],
    ratio: [f64; BANK_SIZE],
    grit_table: [f64; BANK_SIZE],
    mask: [f64; 12],
    mix: f64,
    mix_lfo: f64,
    lhp: f64,
    d: f64,
    grit: f64,
    master_vol: f64,
    gain580: [f64; 4],
    pitch_offset: i32,
    a: f64,
    dn: f64,
    r: f64,
    ftype: i32,
    rtype: i32,
    ph_type: i32,
    w: f64,
    lo: f64,
    hi: f64,
    knob: f64,
    kt: f64,
    fcut_scale: f64,
    env_amount: f64,
    lfo_cut: f64,
    adaptive: bool,
    fe_attack: f64,
    fe_decay: f64,
    curve_attack: [f64; 3],
    curve_decay: [f64; 3],
    knob_c: f64,
    motion_c: f64,
    noise_length: f64,
    noise_step: f64,
    r_offset: f64,
    r_mul: f64,
    r_k: f64,
    r_c: f64,
    lfo_shape: i32,
    lfo_global: bool,
    lfo_attack: f64,
    lfo_inc: f64,
    lfo_p13: f64,
    lfo_pitch: f64,
    vib: f64,
    vib_inc: f64,
    vib_r: f64,
    unison: i32,
    uni_gain: f64,
    uni_s: f64,
    uni_phase: f64,
    ph_rand: f64,
    kamp: f64,
    pub host_ev5: f64,
    pub host_ev4: f64,
    pluck_t: f64,
    pluck_num: f64,
    pluck_start: i32,
    porta: f64,
    trem: f64,
    trem_inc: f64,
    trem_s: f64,
    max_step: f64,
    trem_m: i64,
    hz_mix2: f64,
    hz_w: f64,
    hz_wl: f64,
    hz_strength: f64,
    hz_type: [i32; 4],
    ph_mix: f64,
    ph_w: f64,
    ph_wl: f64,
    ph_ol: f64,
    ph_inc: f64,
}

impl Default for Patch {
    fn default() -> Self {
        Patch {
            p: [0; 100],
            t: [0; 7],
            fs: 44100.0,
            quality: 0,
            block: 88,
            a570: [0.0; BANK_SIZE],
            p598: [0.0; BANK_SIZE],
            ratio: [0.0; BANK_SIZE],
            grit_table: [0.0; BANK_SIZE],
            mask: [0.0; 12],
            mix: 0.0,
            mix_lfo: 0.0,
            lhp: 0.0,
            d: 1.0,
            grit: 0.0,
            master_vol: 0.0,
            gain580: [0.0; 4],
            pitch_offset: 0,
            a: 0.0,
            dn: -1.0,
            r: 0.0,
            ftype: 0,
            rtype: 100,
            ph_type: 0,
            w: 1024.0,
            lo: 0.0,
            hi: 0.0,
            knob: 0.0,
            kt: 0.0,
            fcut_scale: 0.0,
            env_amount: 0.0,
            lfo_cut: 0.0,
            adaptive: false,
            fe_attack: 0.0,
            fe_decay: 0.0,
            curve_attack: [0.0; 3],
            curve_decay: [0.0; 3],
            knob_c: 0.0,
            motion_c: 0.0,
            noise_length: 0.0,
            noise_step: 0.0,
            r_offset: 0.0,
            r_mul: 1.0,
            r_k: 1024.0,
            r_c: -0.125,
            lfo_shape: 0,
            lfo_global: false,
            lfo_attack: 0.0,
            lfo_inc: 0.0,
            lfo_p13: 0.0,
            lfo_pitch: 0.0,
            vib: 0.0,
            vib_inc: 0.0,
            vib_r: 0.0,
            unison: 1,
            uni_gain: 1.0,
            uni_s: 0.0,
            uni_phase: 0.0,
            ph_rand: 0.0,
            kamp: 0.0,
            host_ev5: 1.0,
            host_ev4: 0.0,
            pluck_t: -1.0,
            pluck_num: 0.0,
            pluck_start: 0,
            porta: 0.0,
            trem: 0.0,
            trem_inc: 0.0,
            trem_s: 0.0,
            max_step: 0.0,
            trem_m: 0,
            hz_mix2: 0.0,
            hz_w: 0.0,
            hz_wl: 0.0,
            hz_strength: 0.0,
            hz_type: [0; 4],
            ph_mix: 0.0,
            ph_w: 0.0,
            ph_wl: 0.0,
            ph_ol: 0.0,
            ph_inc: 0.0,
        }
    }
}

impl Patch {
    fn curve(x: f64) -> [f64; 3] {
        if x == 0.0 {
            return [0.0, 0.0, 0.0];
        }
        let q = f32v(f32v((x.abs() * 1000001.0f64.ln()).exp() - 1.0) * x.copysign(1.0));
        [q, f32v(1.0 / q.abs()), f32v((q.abs() + 1.0).ln())]
    }

    fn curve_value(rec: &[f64; 3], t: f64) -> f64 {
        let [q, a, b] = *rec;
        if q == 0.0 {
            return t;
        }
        if q > 0.0 {
            f32v(1.0 - (((1.0 - t) * b).exp() - 1.0) * a)
        } else {
            f32v(((t * b).exp() - 1.0) * a)
        }
    }

    #[inline]
    fn x(&self, i: usize) -> f64 {
        f32v(self.p[i] as f64 * MILLI)
    }

    /// Derive the patch from `modelParams` (the 100 knobs, the 7 combos and the optional
    /// Custom colour table), at `rate`, quality `q` and tempo `bpm`.
    pub fn build(&mut self, raw: &[f32], rate: f64, q: i32, bpm: f64) {
        let tab = tables();
        for i in 0..100 {
            self.p[i] = if raw[i].is_finite() { raw[i].round() as i32 } else { 0 };
        }
        for i in 0..7 {
            let v = raw[COMBO_INDEX + i];
            self.t[i] = if v.is_finite() { v.round() as i32 } else { 0 };
        }
        let custom: Option<&[f32]> = if raw[CUSTOM_FLAG_INDEX] > 0.5 {
            Some(&raw[CUSTOM_INDEX..])
        } else {
            None
        };
        self.fs = rate;
        self.quality = q.clamp(0, 2);
        let fs = self.fs;
        const CONTROL_BLOCKS: [f64; 3] = [88.0, 44.0, 8.0];
        self.block = 4.max((rint(CONTROL_BLOCKS[self.quality as usize] / 4.0 * (44100.0 / fs)) as i32) * 4);

        // colour × timbre EQ (table A) and colour phases
        let colour = self.t[4];
        let mut a = [0.0f64; BANK_SIZE];
        for i in 0..HARMONIC_COUNT {
            colour_entry(
                colour,
                i as f64,
                custom,
                &mut a[i + 4],
                &mut self.p598[i + 4],
            );
        }
        a[0] = 1.0;
        self.p598[0] = 0.0;
        a[1] = a[4];
        self.p598[1] = self.p598[4];
        colour_entry(colour, 0.5, custom, &mut a[2], &mut self.p598[2]);
        colour_entry(colour, 1.5, custom, &mut a[3], &mut self.p598[3]);
        let mut g = [0.0f64; 6];
        for k in 0..6 {
            g[k] = g3(f32v((self.p[k + 5] + 1024) as f64 * 0.0009765625));
        }
        for i in 0..BANK_SIZE {
            let mut w = tab.eq[0][i] * g[0];
            for k in 1..6 {
                w += tab.eq[k][i] * g[k];
            }
            self.a570[i] = f32v(a[i] * w);
        }
        for j in 0..12 {
            let v = self.p[j + 11];
            self.mask[j] = if v != 0 {
                g11(self.x(11 + j).abs()).copysign(v as f64)
            } else {
                0.0
            };
        }
        self.mix = self.x(23);
        self.mix_lfo = self.x(24);
        self.lhp = g11(f32v(self.p[1] as f64 * 0.0009765625));
        self.gain580 = [
            f32v(self.p[62] as f64 * 0.00390625),
            f32v(self.p[2] as f64 * 0.0009765625),
            f32v(self.p[3] as f64 * 0.0009765625),
            f32v(self.p[4] as f64 * 0.0009765625),
        ];
        self.d = (self.p[39] as f64 * 0.0008333333333333334 * LN2).exp();
        self.ratio = tab.base_ratio;
        for k in 0..HARMONIC_COUNT {
            self.ratio[k + 4] = 1.0 + k as f64 * self.d;
        }
        self.ratio[2] = self.d * 0.5 + 1.0;
        self.ratio[3] = self.d * 1.5 + 1.0;
        for i in 0..BANK_SIZE {
            self.grit_table[i] = ((self.ratio[i] - 1.0) * 0.41887902047863906).sin();
        }
        self.grit_table[0] = 0.0;
        let xg = f32v(self.p[40] as f64 * MILLI);
        let inner = if xg != 0.0 {
            ((xg.abs() * 65.0f64.ln()).exp() - 1.0) * sgn(xg)
        } else {
            0.0
        };
        self.grit = f32v(f32v(inner) * -0.0125);
        let x36 = self.x(36);
        self.master_vol = f32v(
            (if x36 == 1.0 {
                1.0
            } else {
                f32v((x36 * 3.0f64.ln()).exp() - 1.0) * 0.5
            }) * 0.75,
        );
        self.pitch_offset = self.p[38] - 1200;
        let a_inner = (fs as f32) * (((self.x(26) * 101.0f64.ln()).exp() - 1.0) as f32);
        self.a = a_inner as f64 * 0.05;
        self.dn = if self.p[27] >= 1000 {
            -1.0
        } else {
            fs * (f32v((self.x(27) * 1001.0f64.ln()).exp() - 1.0) * 0.11995 + 0.05)
        };
        self.r = fs * (f32v((self.x(28) * 101.0f64.ln()).exp() - 1.0) * 0.024900000000000002 + 0.01);

        // filter (§1.6)
        self.ftype = self.t[0].clamp(0, 16);
        self.w = f32v(((1.0 - self.p[56] as f64 * 0.004) * LN2).exp() * 1024.0);
        let m = f32v(682.6666666666666 / self.w);
        let (mut e_l, mut e_r) = (1.0, 0.0);
        match self.ftype {
            1 | 2 | 5 | 6 | 14 | 15 | 16 => {
                e_l = 1.0;
                e_r = 1.0;
            }
            3 | 7 => {
                e_l = 0.0;
                e_r = 1.0;
            }
            _ => {}
        }
        let m1 = f32v(m * e_l);
        let m2 = f32v(m * e_r);
        self.lo = f32v((440.0 * 2.0f64.powf(-31.0 / 12.0)).ln() / LN2 - (m1 - m1.min(1.0)));
        self.hi = f32v(17000.0f64.ln() / LN2 + (m2 - m2.min(1.0)));
        self.knob = f32v(self.lo + self.p[54] as f64 * 0.0001220703125 * f32v(self.hi - self.lo));
        self.kt = self.x(57);
        self.fcut_scale = f32v(f32v(self.hi - self.lo) * 0.5);
        self.adaptive = self.p[47] > 0;
        self.env_amount = if self.adaptive {
            self.x(52)
        } else {
            f32v(self.x(52) * f32v(self.hi - self.lo))
        };
        self.lfo_cut = f32v(self.x(58) * 6.0);
        let x48 = self.x(48);
        let x49 = self.x(49);
        self.fe_attack = if self.p[48] >= 1000 {
            0.0
        } else {
            f32v(1.0 / (fs * f32v((x48 * 1001.0f64.ln()).exp() - 1.0) * 0.12 + 1.0))
        };
        self.fe_decay = if self.p[49] >= 1000 {
            0.0
        } else {
            f32v(-1.0 / (fs * f32v((x49 * 1001.0f64.ln()).exp() - 1.0) * 0.12 + 1.0))
        };
        self.curve_attack = Self::curve(self.x(50));
        self.curve_decay = Self::curve(self.x(51));
        self.knob_c = f32v((ln001() / (fs * 0.1 / self.block as f64)).exp());
        self.motion_c = f32v((ln001() / (fs * 1.25 / self.block as f64)).exp());

        // resonance (§1.8)
        self.rtype = 100 + self.t[1].clamp(0, 8);
        let e = ((f32v((self.p[61] + 2400) as f64 * 0.00020833333333333335) * 201.0f64.ln()).exp()
            - 1.0) as f32 as f64;
        self.noise_length = e * 2.4900226757369612 + 1.9954648526077097;
        self.noise_step = self.block as f64 / (self.noise_length * 0.001 * fs);
        self.r_offset = f32v(self.p[61] as f64 * 0.0008333333333333334);
        self.r_mul = f32v((self.r_offset * LN2).exp());
        let hz_scale = self.p[60] != 0;
        let adaptive_width = self.p[63] > 0;
        self.r_k = if hz_scale {
            if adaptive_width { 71.0389328 } else { 0.384 }
        } else if adaptive_width {
            94718.5703
        } else {
            1024.0
        };
        self.r_c = if hz_scale {
            if adaptive_width { 0.5 } else { -1.5 }
        } else if adaptive_width {
            0.875
        } else {
            -0.125
        };

        // LFO, vibrato (§1.12)
        self.lfo_shape = self.p[86];
        self.lfo_global = self.p[87] > 0;
        self.lfo_attack = f32v(1.0 / (fs * f32v((self.x(88) * 101.0f64.ln()).exp() - 1.0) * 0.05 + 1.0));
        let tempo = f32v(bpm as f32 as f64 / ((fs * 3840.0) as f32 as f64));
        let v89 = self.p[89];
        self.lfo_inc = sgn(v89 as f64) * (f32v(v89.abs() as f64 * MILLI) * LN2).exp() * tempo;
        self.lfo_p13 = f32v(v89 as f64 * 0.6 + 1200.0);
        let x42 = self.x(42);
        self.lfo_pitch = f32v(
            f32v(if x42 != 0.0 {
                ((x42.abs() * 101.0f64.ln()).exp() - 1.0) * sgn(x42)
            } else {
                0.0
            }) * 12.0,
        );
        self.vib = f32v(self.p[41] as f64 * 0.075);
        self.vib_inc = f32v(6.0 / fs);
        self.vib_r = f32v(3.0 / fs);

        // unison (§1.14)
        self.unison = self.p[65].clamp(1, 9);
        let n = self.unison as f64;
        self.uni_gain = if self.unison == 1 {
            1.0
        } else {
            let inner = f32v((f32v(1.0 - 1.0 / n) * 3.0f64.ln()).exp() - 1.0);
            f32v(1.0 - inner * 0.5)
        };
        self.uni_s = f32v(f32v((f32v(self.p[67] as f64 * 0.00390625) * 41.0f64.ln()).exp() - 1.0) * 1.875);
        self.uni_phase = f32v(self.p[68] as f64 * 0.0078125);
        let x0 = f32v(self.p[0] as f64 * MILLI);
        self.ph_rand = f32v(f32v(x0 * x0) * sgn(self.p[0] as f64));
        self.kamp = f32v((ln001() / (0.01 * fs)).exp());

        // pluck (§1.11)
        self.pluck_t = if self.p[31] >= 1000 {
            -1.0
        } else {
            f32v((self.x(31) * 1001.0f64.ln()).exp() - 1.0) * 0.11975
        };
        self.pluck_num = ln001() * self.block as f64 * (1.0 / fs);
        self.pluck_start = 1 - rint(fs * 0.002 / self.block as f64) as i32;

        // portamento (§1.15)
        let x45 = self.x(45);
        let inner = (f32v(sgn(x45) * fs) * f32v((x45.abs() * 41.0f64.ln()).exp() - 1.0)) as f32;
        self.porta = (inner as f64 / (self.block as f64 * 26.666666666666668)) as f32 as f64;

        // stereo tremolo (§1.17)
        self.trem = self.x(25);
        self.trem_inc = f32v(2.5 / fs);
        self.trem_m = rint(fs * 0.1) as i64;
        self.trem_s = f32v(1.0 / (self.trem_m + 1) as f64);
        self.max_step = f32v(0.001 * (44100.0 / fs));

        // harmonizer (§1.10)
        let hm = f32v(self.p[79] as f64 * MILLI);
        self.hz_mix2 = f32v(hm * hm);
        self.hz_w = f32v(self.p[80] as f64 * MILLI);
        self.hz_wl = f32v(self.p[81] as f64 * MILLI);
        self.hz_strength = f32v((self.p[83] as f64 * 0.00390625 * LN2).exp() * 1.3310003559094952);
        self.hz_type = HZ_TYPES[self.p[84].clamp(0, 4) as usize];

        // phaser (§1.9)
        self.ph_type = self.t[2].clamp(0, 9);
        self.ph_mix = f32v(self.p[71] as f64 * MILLI);
        self.ph_w = f32v(self.p[73] as f64 * 0.0001);
        self.ph_wl = f32v(self.p[74] as f64 * 0.0005);
        self.ph_ol = f32v(self.p[76] as f64 * 0.0005);
        let v77 = self.p[77];
        self.ph_inc = sgn(v77 as f64) * (f32v(v77.abs() as f64 * MILLI) * LN2).exp() * tempo;
    }
}

// one-pole smoother (double variant; output stored as float) — §1.13
#[derive(Clone, Default)]
struct Smooth {
    c: f64,
    s: f64,
}

impl Smooth {
    fn set_n(&mut self, n: f64) {
        self.c = if n > 0.0 { (ln001() / n.max(1.0)).exp() } else { 0.0 };
    }

    /// `run` with x and y aliased (the envelope renders in place).
    fn run_in_place(&mut self, y: &mut [f64], n: usize) {
        let mut st = self.s;
        for v in y.iter_mut().take(n) {
            let x = f32v(*v);
            st = x + (st - x) * self.c;
            *v = f32v(st);
        }
        self.s = if st.abs() >= 5.960464477539063e-08 { st } else { 0.0 };
    }

    fn run_zero(&mut self, y: &mut [f64], n: usize) {
        let mut st = self.s;
        for v in y.iter_mut().take(n) {
            st = 0.0 + (st - 0.0) * self.c;
            *v = f32v(st);
        }
        self.s = if st.abs() >= 5.960464477539063e-08 { st } else { 0.0 };
    }
}

/// The few live patch values the envelope reads each block.
#[derive(Clone, Copy)]
struct EnvPatch {
    dn: f64,
    r: f64,
    p30: i32,
    host_ev5: f64,
}

// volume envelope (§1.13)
#[derive(Clone, Default)]
struct AmpEnv {
    out: Smooth,
    dec: Smooth,
    fs: f64,
    slope: f64,
    last: f64,
    last_out: f64,
    n30: i64,
    cnt: i64,
    end: i64,
    state: i32,
}

impl AmpEnv {
    fn start(&mut self, patch: &Patch, vel: f64, variation: f64) {
        *self = AmpEnv::default();
        self.fs = patch.fs;
        let mut a = patch.a * variation;
        if patch.p[29] > 0 {
            a *= 1.0 - f32v(vel * 1.125).min(1.0);
        }
        let zero = a <= 0.0;
        self.n30 = rint(self.fs * 0.03) as i64;
        let na = a.min(self.n30 as f64);
        self.out.set_n(na);
        self.state = 1;
        self.cnt = 1;
        let a02 = self.fs * 0.2;
        if a < a02 {
            let d = 1.0 - a / a02;
            self.cnt = rint(a02 * d * d) as i64 + 1;
            a = a02;
        }
        self.end = rint(a + na) as i64 + 1;
        self.slope = 1.0 / (a + 1.0);
        self.out.s = if zero { 1.0 } else { 0.0 };
        self.last = f32v(self.cnt as f64 * self.slope);
        self.last_out = 1.0;
    }

    fn release(&mut self) {
        if self.state < 6 {
            self.state = 6;
            self.end = -1;
        }
    }

    /// the 30 ms declick fade, after which the record is removed
    fn kill(&mut self) {
        self.state = 9;
        self.cnt = 0;
        self.end = self.n30;
        self.out.set_n(self.n30 as f64);
        self.dec.c = 0.0;
    }

    fn render(&mut self, res: &mut [f64], n: usize, ep: &EnvPatch) {
        let mut k = 0usize;
        while k < n {
            if self.end <= self.cnt {
                if self.end == -1 {
                    self.out.set_n(self.n30 as f64);
                    self.dec.set_n(ep.r * if ep.p30 > 0 { ep.host_ev5 } else { 1.0 });
                } else if self.state < 9 {
                    self.out.set_n(self.fs * 0.08);
                    if ep.dn >= 0.0 {
                        self.dec.set_n(ep.dn);
                    } else {
                        self.dec.c = 1.0;
                    }
                    self.state = self.state.max(3);
                } else {
                    self.state = 10;
                }
                self.dec.s = self.last;
                self.end = 0x7fffffff;
            }
            let m = ((self.end - self.cnt).min((n - k) as i64)) as usize;
            if self.state < 3 {
                let off = (self.cnt as f64 * self.slope) as f32;
                let sl = self.slope as f32;
                for j in 0..m {
                    res[k + j] = (off + j as f32 * sl).min(1.0f32) as f64;
                }
            } else {
                self.dec.run_zero(&mut res[k..k + m], m);
            }
            self.last = res[k + m - 1];
            self.out.run_in_place(&mut res[k..k + m], m);
            self.cnt += m as i64;
            k += m;
        }
        self.last_out = res[n - 1];
    }
}

// plugin-wide running state shared by the voices
#[derive(Clone, Default)]
struct Globals {
    vib_phase: f64,
    lfo_phase: f64,
    ph_phase: f64,
    counter: i64,
}

impl Globals {
    fn advance(&mut self, p: &Patch, n: i32) {
        self.lfo_phase += p.lfo_inc * n as f64;
        let ph = (self.ph_phase + p.ph_inc * n as f64) * 0.25;
        self.ph_phase = (ph - ph.trunc()) * 4.0;
        let vib = f32v(self.vib_phase + f32v(p.vib_inc * (n as f32 as f64)));
        self.vib_phase = f32v(vib - vib.trunc());
        self.counter += n as i64;
    }
}

const UNISON_TABLE: [[f32; 9]; 3] = [
    [0.877, 1.069, 0.929, 1.181, 1.031, 1.129, 0.887, 1.117, 0.977],
    [1.0; 9],
    [
        0.8904719352722168,
        1.0764262676239014,
        0.911577045917511,
        1.1025358438491821,
        1.0341261625289917,
        1.1668611764907837,
        0.8539709448814392,
        1.2062726020812988,
        1.0,
    ],
];

// ---------------------------------------------------------------------------------------------------------------
// One voice record: a full independent copy of the voice per unison sub-voice

#[derive(Clone)]
struct Record {
    a: [f64; BANK_SIZE],
    t: [f64; BANK_SIZE],
    bl: [f64; BANK_SIZE],
    phase: [f64; BANK_SIZE],
    freq: [f64; BANK_SIZE],
    osc0: [f64; BANK_SIZE],
    osc1: [f64; BANK_SIZE],
    osc_c: [f64; BANK_SIZE],
    osc_s: [f64; BANK_SIZE],
    osc_f: [f64; BANK_SIZE],
    hz: [f32; BANK_SIZE],
    l2: [f32; BANK_SIZE],
    pluck_level: [f32; BANK_SIZE],
    pluck_decay: [f32; BANK_SIZE],

    used: bool,
    dead: bool,
    first: bool,
    knob_init: bool,
    motion_init: bool,
    pluck_on: bool,
    pluck_dirty: bool,
    lr_init: bool,
    note: usize,
    cnt: i32,
    ctrl_left: i32,
    fe_curve: i32,
    glide_n: i32,
    pluck_init: i32,
    osc_top: i32,
    osc_age: i32,
    pluck_cnt: i64,
    trem: i64,
    vel: f64,
    final_pitch: f64,
    final_vol: f64,
    final_pan: f64,
    vol_factor: f64,
    note_pan: f64,
    u_phase: f64,
    u_pan: f64,
    u_det: f64,
    u_var: f64,
    u_lfo: f64,
    env: AmpEnv,
    prev_ac: f64,
    fe_t: f64,
    fe_inc: f64,
    knob_s: f64,
    motion: f64,
    lfo_phase: f64,
    lfo_r: f64,
    vib_r: f64,
    l: f64,
    u: f64,
    e: f64,
    lvl: [f32; 6],
    glide_slope: [f32; 6],
    glide_c: f64,
    porta_vel: f64,
    final_fcut: f64,
    final_fres: f64,
    nacc: f64,
    rnd: f64,
    seed: u32,
    nseed: u32,
    lf0: f64,
    f0: f64,
    pos: f64,
    ph70: f64,
    ph_ph: f64,
    lr_prev: [f64; 2],
}

impl Default for Record {
    fn default() -> Self {
        Record {
            a: [0.0; BANK_SIZE],
            t: [0.0; BANK_SIZE],
            bl: [0.0; BANK_SIZE],
            phase: [0.0; BANK_SIZE],
            freq: [0.0; BANK_SIZE],
            osc0: [0.0; BANK_SIZE],
            osc1: [0.0; BANK_SIZE],
            osc_c: [0.0; BANK_SIZE],
            osc_s: [0.0; BANK_SIZE],
            osc_f: [0.0; BANK_SIZE],
            hz: [0.0; BANK_SIZE],
            l2: [0.0; BANK_SIZE],
            pluck_level: [0.0; BANK_SIZE],
            pluck_decay: [0.0; BANK_SIZE],
            used: false,
            dead: false,
            first: true,
            knob_init: false,
            motion_init: false,
            pluck_on: false,
            pluck_dirty: true,
            lr_init: false,
            note: 0,
            cnt: 8,
            ctrl_left: 0,
            fe_curve: 0,
            glide_n: 0,
            pluck_init: 0,
            osc_top: 0,
            osc_age: 0,
            pluck_cnt: 0,
            trem: 0,
            vel: 0.0,
            final_pitch: 0.0,
            final_vol: 1.0,
            final_pan: 0.0,
            vol_factor: 1.0,
            note_pan: 0.0,
            u_phase: 0.5,
            u_pan: 0.0,
            u_det: 0.0,
            u_var: 1.0,
            u_lfo: 0.0,
            env: AmpEnv::default(),
            prev_ac: 0.0,
            fe_t: 0.0,
            fe_inc: 0.0,
            knob_s: 0.0,
            motion: 0.0,
            lfo_phase: 0.0,
            lfo_r: 0.0,
            vib_r: 0.0,
            l: 0.0,
            u: 0.5,
            e: 0.0,
            lvl: [0.0; 6],
            glide_slope: [0.0; 6],
            glide_c: 0.0,
            porta_vel: 1.0,
            final_fcut: 0.0,
            final_fres: 0.0,
            nacc: 0.0,
            rnd: 0.5,
            seed: 0,
            nseed: 0,
            lf0: 0.0,
            f0: 0.0,
            pos: 0.0,
            ph70: 0.0,
            ph_ph: 0.0,
            lr_prev: [0.0; 2],
        }
    }
}

#[derive(Clone)]
struct Note {
    used: bool,
    ghost: bool,
    released: bool,
    stamped: bool,
    key: i32,
    lynx_note: u32,
    vel: f64,
    fvol: f64,
    fpan: f64,
    final_pitch: f64,
    vol_factor: f64,
    note_pan: f64,
    start: i64,
    stamp: i64,
    records: [usize; 9],
    count: i32,
    slide: HostSlide,
}

impl Default for Note {
    fn default() -> Self {
        Note {
            used: false,
            ghost: false,
            released: false,
            stamped: false,
            key: 0,
            lynx_note: 0,
            vel: 0.0,
            fvol: 0.0,
            fpan: 0.0,
            final_pitch: 0.0,
            vol_factor: 1.0,
            note_pan: 0.0,
            start: 0,
            stamp: 0,
            records: [0; 9],
            count: 0,
            slide: HostSlide::default(),
        }
    }
}

/// Deterministic PCG-style generator (FL seeds its own from the clock).
#[derive(Clone)]
struct Random {
    state: u32,
}

impl Default for Random {
    fn default() -> Self {
        Random { state: 0x6A09E667 }
    }
}

impl Random {
    fn next(&mut self) -> u32 {
        self.state = self.state.wrapping_mul(747796405).wrapping_add(2891336453);
        let w = ((self.state >> ((self.state >> 28) + 4)) ^ self.state).wrapping_mul(277803737);
        (w >> 22) ^ w
    }
}

fn levels(nt: &Note) -> [f32; 6] {
    [
        nt.fpan as f32,
        nt.fvol as f32,
        nt.final_pitch as f32,
        0.0,
        0.0,
        nt.vel as f32,
    ]
}

#[derive(Clone, Copy)]
struct Ramp {
    start: f64,
    step: f64,
    end: f64,
}

// ---------------------------------------------------------------------------------------------------------------
// The engine

/// The Harmless engine: voice pool, notes, unison, portamento, stealing and rendering.
pub struct Engine {
    pub p: Patch,
    g: Globals,
    random: Random,
    rack: Rack,
    n: i64,
    trem_prev: f64,
    slot: Option<usize>,
    slot_levels: bool,
    slot_lv: [f32; 6],
    max_poly: i32,

    pub next_fcut: f64,
    pub next_fres: f64,

    records: Vec<Record>,
    free_list: [usize; Engine::MAX_RECORDS],
    free_count: usize,
    notes: Vec<Note>,
    order: Vec<usize>,
    mono: [f64; Engine::MAX_HOST_BLOCK],
    mix_l: [f64; Engine::MAX_HOST_BLOCK],
    mix_r: [f64; Engine::MAX_HOST_BLOCK],
    trem_l: [f64; Engine::MAX_HOST_BLOCK],
    trem_r: [f64; Engine::MAX_HOST_BLOCK],
    env_buf: [f64; Engine::MAX_HOST_BLOCK],
    rack_l: [f32; Engine::MAX_HOST_BLOCK],
    rack_r: [f32; Engine::MAX_HOST_BLOCK],
    kpow: [f64; Engine::MAX_CONTROL_BLOCK + 1],
    lane_sums: [f64; 8 * Engine::MAX_CONTROL_BLOCK],
    amps: [f64; BANK_SIZE],
    kpow_for: f64,
}

impl Default for Engine {
    fn default() -> Self {
        Self::new()
    }
}

impl Engine {
    pub const MAX_RECORDS: usize = 96;
    pub const MAX_NOTES: usize = 256;
    pub const MAX_HOST_BLOCK: usize = 512;
    pub const MAX_CONTROL_BLOCK: usize = 1024;

    pub fn new() -> Self {
        let _ = tables();
        let mut e = Engine {
            p: Patch::default(),
            g: Globals::default(),
            random: Random::default(),
            rack: Rack::new(),
            n: 0,
            trem_prev: 0.0,
            slot: None,
            slot_levels: false,
            slot_lv: [0.0; 6],
            max_poly: 0,
            next_fcut: 0.0,
            next_fres: 0.0,
            records: vec![Record::default(); Self::MAX_RECORDS],
            free_list: [0; Self::MAX_RECORDS],
            free_count: 0,
            notes: vec![Note::default(); Self::MAX_NOTES],
            order: Vec::with_capacity(Self::MAX_NOTES),
            mono: [0.0; Self::MAX_HOST_BLOCK],
            mix_l: [0.0; Self::MAX_HOST_BLOCK],
            mix_r: [0.0; Self::MAX_HOST_BLOCK],
            trem_l: [0.0; Self::MAX_HOST_BLOCK],
            trem_r: [0.0; Self::MAX_HOST_BLOCK],
            env_buf: [0.0; Self::MAX_HOST_BLOCK],
            rack_l: [0.0; Self::MAX_HOST_BLOCK],
            rack_r: [0.0; Self::MAX_HOST_BLOCK],
            kpow: [0.0; Self::MAX_CONTROL_BLOCK + 1],
            lane_sums: [0.0; 8 * Self::MAX_CONTROL_BLOCK],
            amps: [0.0; BANK_SIZE],
            kpow_for: -1.0,
        };
        e.reset();
        e
    }

    pub fn reset(&mut self) {
        for r in &mut self.records {
            r.used = false;
        }
        self.free_count = Self::MAX_RECORDS;
        for i in 0..Self::MAX_RECORDS {
            self.free_list[i] = Self::MAX_RECORDS - 1 - i;
        }
        for n in &mut self.notes {
            n.used = false;
        }
        self.order.clear();
        self.g = Globals::default();
        self.random = Random::default();
        self.n = 0;
        self.trem_prev = 0.0;
        self.slot = None;
        self.slot_levels = false;
    }

    /// No voice is sounding (a scan of the records would miss the cache).
    pub fn idle(&self) -> bool {
        self.free_count == Self::MAX_RECORDS
    }

    /// The rack's tail has gone quiet too.
    pub fn rack_quiet(&self) -> bool {
        self.rack.quiet()
    }

    /// The effects rack (prepared by the caller when the front-end rebuilds it).
    pub fn rack_mut(&mut self) -> &mut Rack {
        &mut self.rack
    }

    /// Prepare the rack from the current patch.
    pub fn prepare_rack(&mut self, bpm: f64, preset: Option<std::sync::Arc<crate::harmless_fx::MaximusPreset>>) {
        self.rack.prepare(&self.p.p, &self.p.t, self.p.fs, bpm, preset);
    }

    /// The plugin-wide phases (set by a song-position jump).
    pub fn globals_mut(&mut self) -> (&mut f64, &mut f64) {
        (&mut self.g.lfo_phase, &mut self.g.ph_phase)
    }

    /// One host block with nothing sounding: the plugin-wide phases, the sample counter
    /// and the rack's clock run (`HarmlessInstrument::render`'s idle path).
    pub fn advance_idle(&mut self, n: usize) {
        self.g.advance(&self.p, n as i32);
        self.n += n as i64;
        self.rack.advance(n as i32);
    }

    /// After an idle block the tremolo ramp starts from the patch's depth.
    pub fn sync_tremolo(&mut self) {
        self.trem_prev = self.p.trem;
    }

    /// The LFO and phaser phase increments per sample (song-position jumps).
    pub fn phase_increments(&self) -> (f64, f64) {
        (self.p.lfo_inc, self.p.ph_inc)
    }

    /// Set the plugin-wide phases from a song position in samples (`std::modf` in the C++).
    pub fn jump_song_phases(&mut self, n_pos: f64) {
        self.g.lfo_phase = (n_pos * self.p.lfo_inc).fract();
        self.g.ph_phase = 4.0 * (n_pos * self.p.ph_inc / 4.0).fract();
    }

    /// velocity 0…1, `vol_factor` = Final.Vol / channel volume, `note_pan`, `pitch_offset` cents.
    pub fn note_on(
        &mut self,
        key: i32,
        velocity: f64,
        vol_factor: f64,
        channel_vol: f64,
        note_pan: f64,
        channel_pan: f64,
        pitch_offset: f64,
    ) -> usize {
        let vel = velocity.min(1.0);
        let fvol = channel_vol * vol_factor;
        let fpan = note_pan + channel_pan;
        let final_pitch = f32v(100.0 * key as f64 - 6000.0 + pitch_offset);

        // polyphony: steal the record with the smallest stamp once the limit is reached (§1.18)
        let limit = if self.max_poly > 0 {
            self.max_poly
        } else {
            1.max(Self::MAX_RECORDS as i32 / self.p.unison - 1)
        };
        {
            let mut candidates = 0;
            let mut victim: Option<usize> = None;
            for &i in &self.order {
                let nt = &self.notes[i];
                if nt.ghost || !nt.stamped || nt.count == 0 {
                    continue;
                }
                candidates += 1;
                if victim.is_none() || nt.stamp < self.notes[victim.unwrap()].stamp {
                    victim = Some(i);
                }
            }
            if candidates >= limit {
                if let Some(v) = victim {
                    self.steal(v);
                }
            }
        }

        let index = self.allocate_note();
        self.notes[index] = Note::default();
        {
            let nt = &mut self.notes[index];
            nt.used = true;
            nt.key = key;
            nt.vel = vel;
            nt.fvol = fvol;
            nt.fpan = fpan;
            nt.final_pitch = final_pitch;
            nt.vol_factor = vol_factor;
            nt.note_pan = note_pan;
            nt.start = self.n;
        }

        if self.p.p[44] > 0 && self.slot.is_some() {
            // legato: the sounding records move to the new note, the old note becomes a held ghost
            let old_index = self.slot.unwrap();
            let (recs, cnt, old_lv) = {
                let old = &mut self.notes[old_index];
                let recs = old.records;
                let cnt = old.count;
                old.count = 0;
                old.ghost = true;
                let lv = levels(old);
                (recs, cnt, lv)
            };
            {
                let nt = &mut self.notes[index];
                nt.records = recs;
                nt.count = cnt;
            }
            let (fp, vf, npan, vel, fvol, fpan) = {
                let nt = &self.notes[index];
                (nt.final_pitch, nt.vol_factor, nt.note_pan, nt.vel, nt.fvol, nt.fpan)
            };
            for k in 0..cnt as usize {
                let r = recs[k];
                let v = &mut self.records[r];
                v.note = index;
                v.final_pitch = fp;
                v.vol_factor = vf;
                v.note_pan = npan;
                v.vel = vel;
                v.final_vol = fvol;
                v.final_pan = fpan;
                v.porta_vel = if self.p.p[46] <= 0 {
                    1.0
                } else {
                    f32v((1.0 - vel * 0.85) as f32 as f64).powf(2.0)
                };
            }
            self.order.push(index);
            self.slot = Some(index);
            self.porta(index, old_lv, false, false);
            self.slot_lv = levels(&self.notes[index]);
            self.slot_levels = true;
            return index;
        }

        // the records of a new note (one per unison sub-voice)
        self.ensure_free_records(self.p.unison as usize);
        let mut shared_rnd = 0.0;
        for k in 0..self.p.unison {
            let Some(r) = self.allocate_record() else {
                break;
            };
            let seed = self.random.next();
            let mut rnd = self.random.next() as f64 / 4294967296.0;
            if k == 0 {
                shared_rnd = rnd;
            }
            if self.p.lfo_global {
                rnd = shared_rnd;
            }
            self.start_record(r, index, k, seed, rnd);
            let c = self.notes[index].count as usize;
            self.notes[index].records[c] = r;
            self.notes[index].count += 1;
        }
        self.notes[index].stamped = true;
        self.notes[index].stamp = self.n;
        self.order.push(index);
        if self.p.p[43] > 0 && self.slot_levels {
            self.porta(index, self.slot_lv, true, true);
        }
        self.slot = Some(index);
        self.slot_lv = levels(&self.notes[index]);
        self.slot_levels = true;
        index
    }

    pub fn note_off(&mut self, index: usize) {
        self.notes[index].released = true;
        if self.notes[index].ghost {
            self.remove_note(index);
            return;
        }
        if self.slot == Some(index) {
            self.slot = None;
            let mut g: Option<usize> = None;
            for &i in &self.order {
                if self.notes[i].ghost && (g.is_none() || self.notes[i].start > self.notes[g.unwrap()].start) {
                    g = Some(i);
                }
            }
            if let Some(g) = g {
                // the sound goes back to the most recent held note
                let (recs, cnt) = {
                    let nt = &mut self.notes[index];
                    (nt.records, nt.count)
                };
                {
                    let gh = &mut self.notes[g];
                    gh.records = recs;
                    gh.count = cnt;
                    gh.ghost = false;
                }
                self.notes[index].count = 0;
                let (fp, vf, npan, vel, fvol, fpan) = {
                    let gh = &self.notes[g];
                    (gh.final_pitch, gh.vol_factor, gh.note_pan, gh.vel, gh.fvol, gh.fpan)
                };
                for k in 0..cnt as usize {
                    let r = recs[k];
                    let v = &mut self.records[r];
                    v.note = g;
                    v.final_pitch = fp;
                    v.vol_factor = vf;
                    v.note_pan = npan;
                    v.vel = vel;
                    v.final_vol = fvol;
                    v.final_pan = fpan;
                    v.porta_vel = if self.p.p[46] <= 0 {
                        1.0
                    } else {
                        f32v((1.0 - self.p.host_ev4.min(1.0) * 0.85) as f32 as f64).powf(2.0)
                    };
                }
                self.slot = Some(g);
                let old_lv = levels(&self.notes[index]);
                self.porta(g, old_lv, false, false);
                self.slot_lv = levels(&self.notes[g]);
                self.slot_levels = true;
                self.remove_note(index);
                return;
            }
        }
        for k in 0..self.notes[index].count as usize {
            let r = self.notes[index].records[k];
            self.release_record(r);
        }
        if self.notes[index].stamped {
            self.notes[index].stamp = self.n + i64::MIN;
        }
        if self.notes[index].count == 0 {
            self.remove_note(index);
        }
    }

    /// Every note fades out (30 ms) and is forgotten (choke / stop).
    pub fn all_notes_off(&mut self) {
        let mut i = 0;
        while i < self.order.len() {
            let ni = self.order[i];
            let count = self.notes[ni].count as usize;
            for k in 0..count {
                let r = self.notes[ni].records[k];
                if self.records[r].env.state < 9 {
                    self.records[r].env.kill();
                }
            }
            self.notes[ni].released = true;
            self.notes[ni].stamped = false;
            if self.notes[ni].ghost || self.notes[ni].count == 0 {
                self.remove_note(ni);
                continue;
            }
            i += 1;
        }
        self.slot = None;
    }

    /// The oldest held note of a key (`note` ≠ 0: the one LYNX note started), or `None`.
    pub fn find_held(&self, key: i32, note: u32) -> Option<usize> {
        for &i in &self.order {
            let nt = &self.notes[i];
            if nt.key == key && !nt.released && (note == 0 || nt.lynx_note == note) {
                return Some(i);
            }
        }
        None
    }

    /// FL's slide notes: move a sounding note's Final.Vol / Final.Pan.
    pub fn set_note_levels(&mut self, key: i32, vol_factor: f64, note_pan: f64) {
        for &i in &self.order {
            let nt = &mut self.notes[i];
            if nt.key != key || nt.released {
                continue;
            }
            if vol_factor >= 0.0 {
                nt.vol_factor = vol_factor;
            }
            if !note_pan.is_nan() {
                nt.note_pan = note_pan;
            }
            let (vf, np) = (nt.vol_factor, nt.note_pan);
            for k in 0..nt.count as usize {
                let r = nt.records[k];
                self.records[r].vol_factor = vf;
                self.records[r].note_pan = np;
            }
        }
    }

    pub fn set_lynx_note(&mut self, index: usize, note: u32) {
        if index < self.notes.len() {
            self.notes[index].lynx_note = note;
        }
    }

    /// Anchor a note's slide to the channel pitch it started with.
    pub fn anchor_note(&mut self, index: usize, reference: f32) {
        if index < self.notes.len() {
            self.notes[index].slide.anchor(reference, 1.0);
        }
    }

    /// The channel pitch moved: every non-ghost note follows.
    pub fn follow_pitch(&mut self, now: f32) {
        for &ni in &self.order {
            if !self.notes[ni].ghost {
                self.notes[ni].slide.follow(now);
            }
        }
    }

    /// A slide note: the sounding, unreleased notes glide to `to` (cents) over `samples`.
    pub fn slide_to(&mut self, to: f64, samples: f32) {
        for &ni in &self.order {
            let nt = &mut self.notes[ni];
            if !nt.released && !nt.ghost && nt.count > 0 {
                let from = to - (nt.final_pitch - nt.slide.cents as f64);
                nt.slide.start(from as f32, samples);
            }
        }
    }

    fn ramp(&self, prev: f64, target: f64, n: usize) -> Ramp {
        let d = f32v(target - prev);
        if d == 0.0 {
            return Ramp { start: prev, step: 0.0, end: prev };
        }
        let mut step = f32v(d / n as f64);
        let mut end = target;
        if step.abs() > self.p.max_step {
            step = self.p.max_step.copysign(step);
            end = f32v(prev + step * n as f64);
        }
        Ramp { start: prev, step, end }
    }

    fn lr_gains(p: &Patch, v: &Record) -> (f64, f64) {
        let vol = f32v(p.master_vol * f32v(f32v(v.final_vol + v.lvl[1] as f64) * p.uni_gain));
        let pan = f32v(f32v(v.final_pan + v.lvl[0] as f64) + v.u_pan).clamp(-1.0, 1.0);
        let t = (1.0 + pan) * 0.7853981633974483;
        (f32v(vol * t.cos()), f32v(vol * t.sin()))
    }

    fn allocate_note(&mut self) -> usize {
        for i in 0..Self::MAX_NOTES {
            if !self.notes[i].used {
                return i;
            }
        }
        // full: forget the oldest note (its records stop)
        let oldest = self.order[0];
        let count = self.notes[oldest].count as usize;
        for k in 0..count {
            let r = self.notes[oldest].records[k];
            self.free_record(r);
        }
        self.notes[oldest].count = 0;
        if self.slot == Some(oldest) {
            self.slot = None;
        }
        self.remove_note(oldest);
        oldest
    }

    fn remove_note(&mut self, index: usize) {
        self.notes[index].used = false;
        self.order.retain(|&i| i != index);
    }

    fn allocate_record(&mut self) -> Option<usize> {
        if self.free_count == 0 {
            return None;
        }
        self.free_count -= 1;
        let r = self.free_list[self.free_count];
        self.records[r].used = true;
        Some(r)
    }

    fn free_record(&mut self, r: usize) {
        if !self.records[r].used {
            return;
        }
        self.records[r].used = false;
        self.free_list[self.free_count] = r;
        self.free_count += 1;
    }

    /// Capacity fallback (LYNX's own, outside FL's behaviour): stop the oldest records at once.
    fn ensure_free_records(&mut self, needed: usize) {
        while self.free_count < needed {
            let mut victim: Option<usize> = None;
            let mut best = i64::MAX;
            for &i in &self.order {
                let nt = &self.notes[i];
                if nt.count == 0 {
                    continue;
                }
                let key = if nt.stamped { nt.stamp } else { i64::MIN + nt.start };
                if victim.is_none() || key < best {
                    victim = Some(i);
                    best = key;
                }
            }
            let Some(victim) = victim else { return };
            let count = self.notes[victim].count as usize;
            for k in 0..count {
                let r = self.notes[victim].records[k];
                self.free_record(r);
            }
            self.notes[victim].count = 0;
            self.notes[victim].stamped = false;
            if self.notes[victim].released && Some(victim) != self.slot {
                self.remove_note(victim);
            }
        }
    }

    /// Legato hand-over if it is the current note with held notes, then a 30 ms fade of every sub-voice.
    fn steal(&mut self, index: usize) {
        if self.slot == Some(index)
            && self.order.iter().any(|&i| self.notes[i].ghost)
        {
            self.note_off(index);
            return;
        }
        let count = self.notes[index].count as usize;
        for k in 0..count {
            let r = self.notes[index].records[k];
            if self.records[r].env.state < 9 {
                self.records[r].env.kill();
            }
        }
        self.notes[index].stamped = false;
    }

    fn collect(&mut self) {
        let mut oi = 0;
        while oi < self.order.len() {
            let ni = self.order[oi];
            let count = self.notes[ni].count as usize;
            let mut kept = 0usize;
            for k in 0..count {
                let r = self.notes[ni].records[k];
                if self.records[r].dead {
                    self.free_record(r);
                } else {
                    self.notes[ni].records[kept] = r;
                    kept += 1;
                }
            }
            self.notes[ni].count = kept as i32;
            if kept == 0 && !self.notes[ni].ghost && self.notes[ni].released && Some(ni) != self.slot {
                self.remove_note(ni);
                continue;
            }
            oi += 1;
        }
    }

    fn porta(&mut self, ni: usize, old_lv: [f32; 6], wrap: bool, zero_pan_vol_vel: bool) {
        let new_lv = levels(&self.notes[ni]);
        let count = self.notes[ni].count as usize;
        let recs = self.notes[ni].records;
        let porta = self.p.porta;
        for k in 0..count {
            let v = &mut self.records[recs[k]];
            if zero_pan_vol_vel {
                v.lvl[0] = 0.0;
                v.lvl[1] = 0.0;
                v.lvl[5] = 0.0;
            } else {
                for j in [0usize, 1, 5] {
                    v.lvl[j] = (v.lvl[j] + old_lv[j]) - new_lv[j];
                }
            }
            for j in [2usize, 3, 4] {
                v.lvl[j] = (v.lvl[j] + old_lv[j]) - new_lv[j];
            }
            if wrap {
                let sg = if v.lvl[2] > 0.0 {
                    1.0
                } else if v.lvl[2] < 0.0 {
                    -1.0
                } else {
                    0.0
                };
                while (v.lvl[2] as f64).abs() > 1250.0 {
                    v.lvl[2] = (v.lvl[2] as f64 - sg * 1200.0) as f32;
                }
            }
            let t = f32v(porta * v.porta_vel);
            if t > 0.0 {
                v.glide_n = -1;
                v.glide_c = f32v((ln001() / t).exp());
            } else {
                let nb = 1 - rint(t) as i32;
                v.glide_n = nb;
                let k2 = f32v(-1.0 / nb as f64) as f32;
                for j in 0..6 {
                    v.glide_slope[j] = v.lvl[j] * k2;
                }
            }
        }
    }

    fn start_record(&mut self, r: usize, note: usize, k: i32, seed: u32, rnd: f64) {
        let nt = &self.notes[note];
        let p = &self.p;
        let v = &mut self.records[r];
        v.used = true;
        v.dead = false;
        v.note = note;
        v.vel = nt.vel;
        v.final_pitch = nt.final_pitch;
        v.final_vol = nt.fvol;
        v.final_pan = nt.fpan;
        v.vol_factor = nt.vol_factor;
        v.note_pan = nt.note_pan;
        let n = p.unison;
        if n == 1 {
            v.u_phase = 0.5;
            v.u_pan = 0.0;
            v.u_det = 0.0;
            v.u_var = 1.0;
            v.u_lfo = 0.0;
        } else {
            let nf = n as f64;
            let mut ph = f32v(f32v(k as f64 / nf) * p.uni_phase);
            let u = f32v(f32v(k as f64 / (nf - 1.0)) * 2.0 - 1.0);
            v.u_pan = f32v(f32v(u * 0.0078125) * p.p[66] as f64);
            let mut s = u.abs();
            if k & 1 != 0 {
                s = -s;
            }
            if (n & 1) != 0 && n < 2 * k {
                s = -s;
            }
            let d = f32v(s * UNISON_TABLE[p.p[70].clamp(0, 2) as usize][k as usize] as f64);
            v.u_det = f32v(d * p.uni_s);
            if p.p[70] == 2 {
                let x = p.uni_phase;
                let x4 = (x * x) * (x * x);
                ph = f32v((v.u_det * 0.00057762265046662107).exp() * 100000.0 * x4 * x4);
            }
            v.u_phase = f32v(ph + 0.5 - rint(ph));
            v.u_var = f32v(((s.abs() - 1.0) * p.p[69] as f64 * 0.0078125f32 as f64 * 3.0 * LN2).exp());
            v.u_lfo = f32v(f32v(s * p.p[69] as f64) * 0.00390625f32 as f64);
        }
        v.env.start(p, v.vel, v.u_var);
        v.cnt = 8;
        v.a.fill(0.0);
        v.t.fill(0.0);
        v.bl.fill(1.0);
        v.phase.fill(0.0);
        v.freq.fill(0.0);
        v.hz.fill(0.0);
        v.l2.fill(0.0);
        v.osc_top = 0;
        v.osc_age = 0;
        v.ctrl_left = 0;
        v.first = true;
        v.prev_ac = f32v(2147483648.0);
        v.fe_t = 0.0;
        v.fe_inc = f32v(p.fe_attack * p.block as f64);
        v.fe_curve = 0;
        v.knob_init = false;
        v.motion_init = false;
        v.lfo_phase = 0.0;
        v.lfo_r = p.lfo_attack;
        v.vib_r = p.vib_r;
        v.l = 0.0;
        v.u = 0.5;
        v.e = 0.0;
        v.lvl.fill(0.0);
        v.glide_slope.fill(0.0);
        v.glide_n = 0;
        v.glide_c = 0.0;
        v.porta_vel = if p.p[46] <= 0 {
            1.0
        } else {
            f32v((1.0 - v.vel * 0.85) as f32 as f64).powf(2.0)
        };
        v.pluck_on = p.pluck_t >= 0.0 && p.p[35] == 0;
        v.pluck_cnt = (p.pluck_start as i64).min(-rint(p.a / p.block as f64) as i64);
        v.pluck_level.fill(0.0);
        v.pluck_level[1] = 1.0;
        v.pluck_decay.fill(1.0);
        v.pluck_init = 0;
        v.pluck_dirty = true;
        v.trem = p.trem_m;
        v.lr_init = false;
        v.final_fcut = self.next_fcut;
        v.final_fres = self.next_fres;
        v.nacc = 0.0;
        v.seed = seed;
        v.nseed = seed;
        v.rnd = rnd;
        v.lf0 = 0.0;
        v.f0 = 0.0;
        v.pos = 0.0;
        v.ph70 = 0.0;
        v.ph_ph = 0.0;
    }

    fn release_record(&mut self, r: usize) {
        let v = &mut self.records[r];
        v.env.release();
        if self.p.pluck_t >= 0.0 && (self.p.p[35] == 0 || v.env.state > 5) {
            v.pluck_on = true;
            v.pluck_cnt = v.pluck_cnt.max(0);
        }
        if v.fe_inc > 0.0 {
            // a rising filter envelope jumps to the decay branch keeping its value (§1.7)
            let e = Patch::curve_value(
                if v.fe_curve == 0 { &self.p.curve_attack } else { &self.p.curve_decay },
                v.fe_t,
            );
            let [q, _a, b] = self.p.curve_decay;
            let mut t = e;
            if q > 0.0 {
                t = 1.0 - ((1.0 - e) * q.abs() + 1.0).ln() / b;
            } else if q < 0.0 {
                t = (e * q.abs() + 1.0).ln() / b;
            }
            v.fe_t = f32v(t);
            v.fe_inc = f32v(self.p.fe_decay * self.p.block as f64);
            v.fe_curve = 1;
        }
    }

    fn lfo_value(&self, v: &mut Record, local_ac: f64) {
        let sh = self.p.lfo_shape;
        let r2 = f32v(v.lfo_r * v.lfo_r);
        let mut l0 = 0.0f64;
        match sh {
            9 => {
                v.l = f32v(v.e * r2);
                v.u = v.l;
                return;
            }
            10 => {
                v.l = f32v(f32v(f32v(v.knob_s - self.p.lo) * f32v(1.0 / f32v(self.p.hi - self.p.lo))) * r2);
                v.u = v.l;
                return;
            }
            11 => {
                let mut u = f32v(f32v(v.rnd) * v.lfo_r);
                u = f32v(u * v.lfo_r);
                v.l = f32v(u * 2.0 - 1.0);
                v.u = u;
                return;
            }
            12 => {
                v.l = f32v(f32v(v.vel + v.lvl[5] as f64) * r2);
                v.u = v.l;
                return;
            }
            13 => {
                let mut x = f32v((local_ac + self.p.lfo_p13) * 0.0002777777777777778);
                x = x.clamp(-1.0, 1.0);
                v.l = f32v(x * r2);
                v.u = f32v((v.l + 1.0) * 0.5);
                return;
            }
            _ => {}
        }
        let d = v.lfo_phase + v.u_lfo;
        match sh {
            5 => {
                let q = rint(d * 3.0 - 0.5) as i64;
                l0 = (q % 3) as f64 - 1.0;
            }
            1 => {
                let x = f32v((d - rint(d)) * TWO_PI_F) as f32;
                let mut sum = 0.0f32;
                let w = tables().smooth_saw;
                for k in 0..12 {
                    let arg = ((k + 1) as f32 * x) as f64;
                    sum += w[k] * arg.sin() as f32;
                }
                l0 = sum as f64;
            }
            2 => {
                let s = f32v((((d - rint(d)) + 0.5) * TWO_PI_F).sin());
                let mut q = f32v(1.0 - s.abs());
                q = q * q * q;
                l0 = f32v(sgn(s) * (1.0 - q * q));
            }
            3 => {
                let e = d - 0.5;
                l0 = f32v((e - rint(e)) * 2.0);
            }
            4 => l0 = ((to_i64(rint(d * 2.0 - 0.5)) & 1) * 2 - 1) as f64,
            6 => {
                let e = d + 0.25;
                l0 = f32v(((e - rint(e - 0.5)) * 4.0 - 2.0).abs() - 1.0);
            }
            7 => {
                let e = d - 0.5;
                let x = f32v((e - rint(e)) + 0.5);
                l0 = f32v(x * x * x * 2.0 - 1.0);
            }
            8 => {
                let z = (d + 0.5) * TWO_PI_F;
                l0 = f32v((z.sin() + ((z + 7.0) * 0.2).sin()) * 0.5);
            }
            _ => l0 = f32v((((d - rint(d)) + 0.5) * TWO_PI_F).sin()),
        }
        v.l = f32v(l0 * r2);
        v.u = f32v((v.l + 1.0) * 0.5);
    }

    fn harmonizer(&mut self, v: &mut Record, n_harm: usize) {
        let mut w = if self.p.p[82] <= 0 {
            self.p.hz_w
        } else {
            f32v(self.p.hz_w * f32v(v.vel + v.lvl[5] as f64))
        };
        if self.p.hz_wl > 0.0 {
            w = f32v(w + f32v(v.u * self.p.hz_wl.min(f32v(1.0 - w))));
        } else if self.p.hz_wl < 0.0 {
            w = f32v(w + f32v(v.u * self.p.hz_wl.max(-w)));
        }
        if w <= 0.0 {
            return;
        }
        let [st0, add, mul, dd] = self.p.hz_type;
        let s = f32v(1.0 / f32v(f32v(w * dd as f64) + 1.0)) as f32;
        let mut c = 1.0f32 - s;
        let mut total = 1.0f32;
        let mut step = 2i32;
        let n = n_harm.saturating_sub(4);
        let mut a = [0.0f32; BANK_SIZE];
        let mut src = [0.0f32; BANK_SIZE];
        for i in 0..n {
            a[i] = self.amps[i + 4] as f32;
            src[i] = a[i];
        }
        while c > 0.0 {
            let g = f32v(1.0f64.min(f32v((c * c) as f64 * c as f64 * self.p.hz_strength)) * self.p.hz_mix2) as f32;
            total += g;
            let start = step + st0;
            let count = (n as i32 - start - 1) / step + 1;
            if count > 0 && start >= 0 && (start as usize) < n {
                for j in 0..count as usize {
                    let idx = start as usize + j * step as usize;
                    a[idx] += src[j] * g;
                }
            }
            step = step * mul + add;
            c -= s;
        }
        let inv = f32v(1.0 / total as f64) as f32;
        for i in 0..n {
            self.amps[i + 4] = (a[i] * inv) as f64;
        }
    }

    fn band_limit(&self, v: &mut Record, from: usize, to: usize) {
        let fs = self.p.fs;
        let lo1 = 32.0 / fs;
        let lo0 = 16.0 / fs;
        let hi0 = 16000.0 / fs;
        let hi1 = 17000.0 / fs;
        for i in from..to {
            let f = v.freq[i] as f32 as f64;
            let mut b = 1.0;
            if f > hi0 {
                let r = 1.0 - (f - hi0) * (1.0 / (hi1 - hi0));
                b = r * r;
            }
            if f > hi1 {
                b = 0.0;
            }
            if f < lo1 {
                let r = 1.0 - (lo1 - f) * (1.0 / (lo1 - lo0));
                b = r * r;
            }
            if f < lo0 {
                b = 0.0;
            }
            v.bl[i] = b;
        }
    }

    fn active_limit(&self, v: &Record, n: usize, freq_phaser: bool) -> usize {
        if self.p.quality >= 2 || freq_phaser {
            return n;
        }
        let mut last = n;
        while last > 8 && v.bl[last - 1] == 0.0 {
            last -= 1;
        }
        last
    }

    fn control_block(&mut self, v: &mut Record, vib_ph: f64, knob_target: f64) {
        let tab = tables();
        let fs = self.p.fs;
        if v.glide_n != 0 {
            if v.glide_n < 0 {
                let c = v.glide_c as f32;
                for x in &mut v.lvl {
                    *x *= c;
                }
            } else {
                for j in 0..6 {
                    v.lvl[j] += v.glide_slope[j];
                }
                v.glide_n -= 1;
            }
        }
        v.fe_t = f32v(v.fe_t + v.fe_inc);
        if v.fe_t >= 1.0 && v.fe_inc > 0.0 {
            v.fe_t = f32v(1.0 - ((1.0 - v.fe_t) / v.fe_inc) * self.p.fe_decay * self.p.block as f64);
            v.fe_inc = f32v(self.p.fe_decay * self.p.block as f64);
            v.fe_curve = 1;
        }
        if v.fe_t < 0.0 {
            v.fe_t = 0.0;
        }
        let e = Patch::curve_value(
            if v.fe_curve == 0 { &self.p.curve_attack } else { &self.p.curve_decay },
            v.fe_t,
        );
        v.e = e;
        v.knob_s = f32v(knob_target + (v.knob_s - knob_target) * self.p.knob_c);

        // pitch (§1.5)
        let mut local_ac = f32v(f32v(v.final_pitch + self.p.pitch_offset as f64) + v.lvl[2] as f64);
        if self.p.p[41] != 0 {
            local_ac = f32v(local_ac + (f32v(vib_ph * TWO_PI_F)).sin() * self.p.vib * v.vib_r * v.vib_r);
        }
        self.lfo_value(v, local_ac);
        let det = if self.p.p[99] <= 0 {
            v.u_det
        } else {
            f32v(v.u_det * f32v(v.vel + v.lvl[5] as f64))
        };
        local_ac = f32v(f32v(local_ac + f32v(self.p.lfo_pitch * v.l)) + det);
        let changed = local_ac != v.prev_ac;
        let old_cnt = v.cnt;
        let freq_phaser = self.p.p[71] != 0 && self.p.ph_type == 9;
        let mut lim = self.active_limit(v, v.cnt as usize, freq_phaser);
        if changed {
            let lf0 = f32v(
                LOG2_OF_440
                    + (f32v(f32v(local_ac * 0.01f32 as f64) + 60.0) - 57.0) * 0.08333333333333333,
            );
            let f0 = f32v((lf0 * LN2).exp());
            v.lf0 = lf0;
            v.f0 = f0;
            let mut x = f32v(f32v(17000.0 / f0) / self.p.d);
            if self.p.quality > 0 {
                x = f32v(x * 1.5);
            }
            let mut nh = if self.p.quality < 2 {
                (rint(x).min(1.0e9).max(1.0) as i32) + 4
            } else {
                BANK_SIZE as i32
            };
            nh = nh.min(BANK_SIZE as i32);
            let c = (nh + 7) & !7;
            if c > v.cnt {
                v.cnt = c;
            }
            let n = v.cnt as usize;
            let scale = f0 * (1.0 / fs);
            for i in 0..n {
                v.freq[i] = self.p.ratio[i] * scale;
            }
            if self.p.grit != 0.0 {
                let gs = f32v(f0 * self.p.grit) * (1.0 / fs);
                for i in 0..n {
                    v.freq[i] += self.p.grit_table[i] * gs;
                }
            }
            if !freq_phaser {
                self.band_limit(v, 1, n);
            }
            lim = self.active_limit(v, n, freq_phaser);
            let fs_f = fs as f32;
            let inv_ln2 = (1.0 / LN2) as f32;
            for i in 0..lim {
                v.hz[i] = v.freq[i] as f32 * fs_f;
                v.l2[i] = (v.hz[i] as f64).ln() as f32 * inv_ln2;
            }
        }
        let n = v.cnt as usize;

        // 1. colour × EQ, 2. mask
        let mut m = self.p.mix;
        if self.p.mix_lfo > 0.0 {
            m = f32v(m + f32v(v.u * self.p.mix_lfo.min(f32v(1.0 - m))));
        } else if self.p.mix_lfo < 0.0 {
            m = f32v(m + f32v(v.u * self.p.mix_lfo.max(-m)));
        }
        for i in 0..lim {
            self.amps[i] = self.p.a570[i];
        }
        let one_minus_m = f32v(1.0 - m);
        if m > 0.0 && self.p.p[34] == 0 {
            for i in 4..lim {
                self.amps[i] = f32v(self.p.a570[i] * (self.p.mask[(i - 4) % 12] * m + one_minus_m));
            }
        }
        let harmonize = self.p.p[79] != 0;
        if self.p.p[85] == 0 && harmonize {
            self.harmonizer(v, lim);
        }

        // 4. filter (§1.6)
        let kt = f32v(f32v(v.lf0 - 7.0) * self.p.kt);
        let lo_kt = f32v(self.p.lo + kt);
        let p0 = f32v(
            f32v(v.knob_s + kt)
                + f32v(f32v(v.final_fcut + v.lvl[3] as f64) * self.p.fcut_scale),
        );
        let mut pos = if p0 < lo_kt {
            lo_kt
        } else if p0 > self.p.hi {
            self.p.hi
        } else {
            p0
        };
        if self.p.lfo_cut > 0.0 {
            pos = f32v(pos + f32v(v.u * self.p.lfo_cut.min(f32v(self.p.hi - pos))));
        } else if self.p.lfo_cut < 0.0 {
            pos = f32v(pos + f32v(v.u * self.p.lfo_cut.max(f32v(lo_kt - pos))));
        }
        let amount = if self.p.p[53] <= 0 {
            self.p.env_amount
        } else {
            f32v(self.p.env_amount * f32v(v.vel + v.lvl[5] as f64))
        };
        if !self.p.adaptive {
            pos = f32v(pos + (e - 0.5) * amount);
        } else if amount > 0.0 {
            pos = f32v(pos + f32v(f32v(self.p.hi - pos) * e) * amount);
        } else {
            pos = f32v(pos - f32v(f32v(lo_kt - pos) * e) * amount);
        }
        v.pos = pos;
        let fc = (pos * LN2).exp();
        let interp = self.p.quality == 2;
        {
            let table = &tab.filter[self.p.ftype as usize];
            let origin = shape_of(self.p.ftype).1;
            if self.p.p[55] == 0 {
                let k = self.p.w as f32;
                let off = f32v(origin - f32v(pos * self.p.w)) as f32;
                for i in 0..lim {
                    self.amps[i] = f32v(self.amps[i] * shape_read(table, v.l2[i] * k + off, interp));
                }
            } else {
                let b = f32v(self.p.w * 0.9);
                let k = f32v(b / fc) as f32;
                let off = f32v(origin - b) as f32;
                for i in 0..lim {
                    self.amps[i] = f32v(self.amps[i] * shape_read(table, v.hz[i] * k + off, interp));
                }
            }
        }

        // 5. resonance (§1.8)
        let mut xr = f32v(
            f32v(self.p.p[59] as f64 * MILLI) + f32v(v.final_fres + v.lvl[4] as f64) * 0.5,
        );
        xr = xr.clamp(0.0, 1.0);
        let inner = if xr == 1.0 {
            1.0
        } else {
            f32v(((xr * 11.0f64.ln()).exp() - 1.0) * (0.1f32 as f64))
        };
        let mut ra = f32v(inner * 0.25);
        if self.p.p[64] != 0 {
            v.motion = if !v.motion_init {
                pos
            } else {
                f32v(pos + (v.motion - pos) * self.p.motion_c)
            };
            v.motion_init = true;
            let dd = (pos - v.motion).abs();
            ra = f32v(ra * f32v(dd * dd).min(1.0));
        }
        if ra > 0.0 && self.p.rtype == 108 {
            // Noise: energy-preserving random gates, held for the grain length
            let q = f32v(f32v(ra * 4.0).powf(3.0) * 9999.0 / self.p.noise_length);
            let hi_v = f32v(q + 1.0) as f32;
            let qf = q as f32;
            let mut rng = UniformGenerator::new(v.nseed);
            let sc = hi_v as f64 * 2f64.powi(-32);
            let of = (0.0f32 + hi_v) as f64 * 0.5;
            let keep = (hi_v as f64).sqrt() as f32;
            for i in 0..n {
                let mut x = (rng.next() as f64 * sc + of) as f32;
                if x < qf {
                    x = 0.0;
                }
                if x > 0.0 {
                    x = keep;
                }
                if i < lim {
                    self.amps[i] = f32v(self.amps[i] * x as f64);
                }
            }
            v.nacc += self.p.noise_step;
            if v.nacc >= 1.0 {
                v.nacc = v.nacc.fract();
                v.nseed = rng.state();
            }
        }
        if ra > 0.0 && self.p.rtype != 108 {
            let k = if self.p.p[63] <= 0 {
                self.p.r_k
            } else {
                f32v(self.p.r_k / v.f0)
            };
            let table = &tab.resonance[(self.p.rtype - 100) as usize];
            let ro = shape_of(self.p.rtype).1;
            let kf = k as f32;
            let off = if self.p.p[60] == 0 {
                f32v(ro - f32v(f32v(pos + self.p.r_offset) * k)) as f32
            } else {
                f32v(ro - fc * self.p.r_mul * k) as f32
            };
            let gc = (self.p.r_c - v.lf0) as f32;
            let raf = ra as f32;
            for i in 0..lim {
                let base = if self.p.p[60] == 0 { v.l2[i] } else { v.hz[i] };
                let x = base * kf + off;
                let rr = shape_read(table, x, interp) as f32;
                let mut g1 = (v.l2[i] + gc) * raf;
                g1 = g1.max(0.0);
                let mut g = g1 * rr + 1.0;
                g = g.max(0.0);
                self.amps[i] = f32v(self.amps[i] * g as f64);
            }
        }
        if self.p.p[85] == 1 && harmonize {
            self.harmonizer(v, lim);
        }

        // 6. phaser (§1.9)
        let mut freq_mod = false;
        if self.p.p[71] != 0 {
            let f18 = PHASER_F18[self.p.ph_type as usize];
            let f1c = PHASER_F1C[self.p.ph_type as usize];
            let key = f32v(f32v(v.lf0 * self.p.p[78] as f64) * MILLI);
            let a1 = f32v(-(self.p.p[75] as f64) * MILLI);
            let b1 = f32v(a1 - f32v(v.l * self.p.ph_ol));
            let c1 = f32v(b1 - v.u_lfo);
            let d1 = f32v(c1 * f18);
            let base = f32v(d1 - f32v(v.ph_ph * f1c));
            let mut k = 0.0;
            let mut off = 0.0;
            let octave = self.p.p[72] == 0;
            if octave {
                k = (((self.p.ph_w - 1.0) * 8.0 + v.l * self.p.ph_wl * 2.0) * LN2).exp() * 12.0 * f1c;
                off = base - key * k;
            } else if self.p.p[72] == 1 {
                k = (((self.p.ph_w - 1.0) * 8.0 + v.l * self.p.ph_wl * 2.0) * LN2).exp() * 0.005 * f1c;
                off = base - key * f18;
            } else {
                k = ((2.0 - f32v(self.p.ph_w + f32v(v.l * self.p.ph_wl))) * f1c) / v.f0;
                off = base - key * f18;
            }
            let table = &tab.phaser[self.p.ph_type as usize];
            let np = PHASER_SIZE[self.p.ph_type as usize];
            let kf = k as f32;
            let offf = off as f32;
            let mixv = self.p.ph_mix;
            let one_minus = f32v(1.0 - mixv);
            let amt = if self.p.ph_type == 9 {
                f32v(f32v(f32v(mixv * mixv * mixv) * LN2) * 0.25)
            } else {
                0.0
            };
            for i in 0..lim {
                let base = if octave { v.l2[i] } else { v.hz[i] };
                let x = base * kf + offf;
                let pv = if interp {
                    let ii = to_i64(rintf(x - 0.5) as f64);
                    let fr = (x - ii as f32) as f64;
                    let j = (ii & (np as i64 - 1)) as usize;
                    f32v(table[j] * (1.0 - fr) + table[j + 1] * fr)
                } else {
                    table[(to_i64(rintf(x) as f64) & (np as i64 - 1)) as usize]
                };
                if self.p.ph_type == 9 {
                    let mulv = ((pv * amt) as f32 as f64).exp() as f32;
                    let prod = mulv * v.hz[i];
                    v.freq[i] = f32v(prod as f64 * (1.0 / fs) as f32 as f64);
                } else {
                    self.amps[i] = f32v(self.amps[i] * f32v(pv * mixv + one_minus));
                }
            }
            freq_mod = self.p.ph_type == 9;
        }
        if self.p.p[85] == 2 && harmonize {
            self.harmonizer(v, lim);
        }

        // 7. pluck (§1.11)
        if v.pluck_on {
            if v.pluck_cnt >= 0 {
                if v.pluck_dirty || v.pluck_init < n as i32 || self.p.p[34] > 0 {
                    let mut tt = self.p.pluck_t;
                    if self.p.p[32] > 0 {
                        tt *= v.vel * v.vel;
                    }
                    let f3 = f32v(self.p.pluck_num / (tt + 0.25)) as f32;
                    for i in 0..n {
                        let mut rate = 0.0f32;
                        if self.p.p[33] == 0 {
                            rate = self.p.ratio[i] as f32 * f3;
                        } else {
                            rate = f3 / (self.p.a570[i] as f32).abs().max(0.001);
                        }
                        if self.p.p[34] > 0 && m > 0.0 && i >= 4 {
                            rate = (rate as f64 * (self.p.mask[(i - 4) % 12] * m + one_minus_m)) as f32;
                        }
                        v.pluck_decay[i] = (rate as f64).exp() as f32;
                    }
                    v.pluck_dirty = false;
                }
                if v.pluck_init < n as i32 {
                    for i in v.pluck_init as usize..n {
                        v.pluck_level[i] = if v.pluck_cnt < 1 {
                            1.0
                        } else {
                            (v.pluck_decay[i] as f64).powf(v.pluck_cnt as f64) as f32
                        };
                    }
                    v.pluck_init = n as i32;
                }
                for i in 0..n {
                    if i < lim {
                        self.amps[i] = f32v(self.amps[i] * v.pluck_level[i] as f64);
                    }
                    v.pluck_level[i] *= v.pluck_decay[i];
                }
            }
            v.pluck_cnt += 1;
        }
        if self.p.p[85] == 3 && harmonize {
            self.harmonizer(v, lim);
        }

        // 8. low-harmonics protection, 9. special gains
        for i in 0..8 {
            self.amps[i] += (self.p.a570[i] - self.amps[i]) * tab.lhp[i] * self.p.lhp;
        }
        for i in 0..4 {
            self.amps[i] *= self.p.gain580[i];
        }

        // 10. band limit, partials entering the bank, initial phases
        if changed || freq_mod {
            if freq_mod {
                self.band_limit(v, 1, n);
            }
            if old_cnt < n as i32 && !v.first {
                let fl = v.freq[old_cnt as usize - 1];
                if fl > 0.0 {
                    let r = (v.phase[old_cnt as usize - 1] - v.ph70) / fl;
                    v.ph70 = v.phase[n - 1];
                    for i in old_cnt as usize..n {
                        v.phase[i] += v.freq[i] * r;
                    }
                }
            }
        }
        if v.first {
            let f1 = v.freq[4];
            let rr = (f1 * 277.0 * self.g.counter as f64).fract();
            let dv = if self.p.ph_rand > 0.0 {
                self.p.ph_rand * rr
            } else if self.p.ph_rand < 0.0 {
                self.p.ph_rand * self.p.ph_rand * rr
            } else {
                0.0
            };
            let mut base = self.p.p598;
            if self.p.ph_rand < 0.0 {
                // spectral random: a uniform draw in [0, x²] for every position
                let hi = -self.p.ph_rand;
                let sc = hi * 2f64.powi(-32);
                let of = hi * 0.5;
                let mut rng = UniformGenerator::new(v.seed);
                for i in 0..BANK_SIZE {
                    base[i] += rng.next() as f64 * sc + of;
                }
            }
            v.ph70 = base[n - 1];
            let r = (v.u_phase + dv) / f1;
            v.phase = base;
            for i in 0..n {
                v.phase[i] = base[i] + v.freq[i] * r;
            }
            for i in 0..4 {
                v.phase[i] = 0.0;
            }
        }
        self.amps[0] = f32v(f32v(self.p.gain580[0] * ra) * v.pluck_level[1] as f64);
        let f_new = fc * self.p.r_mul * (1.0 / fs);
        if v.freq[0] != f_new {
            v.freq[0] = f_new;
            let f = f32v(f_new);
            let lo1 = 32.0 / fs;
            let lo0 = 16.0 / fs;
            let hi0 = 16000.0 / fs;
            let hi1 = 17000.0 / fs;
            let mut b = 1.0;
            if f > hi1 || f < lo0 {
                b = 0.0;
            } else if f > hi0 {
                b = (1.0 - (f - hi0) / (hi1 - hi0)).powf(2.0);
            } else if f < lo1 {
                b = (1.0 - (lo1 - f) / (lo1 - lo0)).powf(2.0);
            }
            v.bl[0] = b;
        }
        for i in 0..lim {
            v.t[i] = f32v(if self.p.quality < 2 {
                self.amps[i] * v.bl[i]
            } else {
                self.amps[i]
            });
        }
        for i in lim..n {
            v.t[i] = 0.0;
        }
        v.prev_ac = if freq_mod { f32v(2147483648.0) } else { local_ac };
        v.first = false;
    }

    fn render_bank(&mut self, v: &mut Record, m: usize, at: usize) {
        if self.kpow_for != self.p.kamp {
            for j in 0..=Self::MAX_CONTROL_BLOCK {
                self.kpow[j] = self.p.kamp.powf(j as f64);
            }
            self.kpow_for = self.p.kamp;
        }
        let n = v.cnt as usize;
        let mut top = n;
        while top > 0 && v.a[top - 1] == 0.0 && v.t[top - 1] == 0.0 {
            top -= 1;
        }
        top = (top + 7) & !7;
        let resync = v.osc_age + m as i32 > 8192;
        if resync {
            v.osc_age = 0;
        }
        let geometric = self.p.grit == 0.0 && !(self.p.p[71] != 0 && self.p.ph_type == 9) && top > 4;
        let mut any_changed = resync || top > v.osc_top as usize;
        if !any_changed {
            let mut differ = false;
            for i in 0..top {
                differ |= v.freq[i] != v.osc_f[i];
            }
            any_changed = differ;
        }
        let (mut gr, mut gi, mut rr, mut ri) = (0.0, 0.0, 1.0, 0.0);
        if geometric && any_changed {
            let s = v.freq[4];
            gr = (TWO_PI * s).cos();
            gi = (TWO_PI * s).sin();
            rr = (TWO_PI * self.p.d * s).cos();
            ri = (TWO_PI * self.p.d * s).sin();
        }
        let up_to = if any_changed { top } else { 0 };
        for i in 0..up_to {
            let f = v.freq[i];
            let mut sw = 0.0;
            let mut cw = 0.0;
            let changed = resync || i >= v.osc_top as usize || f != v.osc_f[i];
            if geometric && i >= 4 {
                cw = gr;
                sw = gi;
                let nr = gr * rr - gi * ri;
                gi = gr * ri + gi * rr;
                gr = nr;
            }
            if !changed {
                continue;
            }
            if !geometric || i < 4 {
                sw = (TWO_PI * f).sin();
                cw = (TWO_PI * f).cos();
            }
            if !resync && i < v.osc_top as usize && v.osc_s[i].abs() > 1.0e-3 {
                // new frequency, same phase
                let x = v.osc0[i];
                let cos_theta = (x * (0.5 * v.osc_c[i]) - v.osc1[i]) / v.osc_s[i];
                v.osc1[i] = x * cw - cos_theta * sw;
            } else {
                let ph = v.phase[i];
                v.osc0[i] = (TWO_PI * ph).sin();
                v.osc1[i] = (TWO_PI * (ph - f)).sin();
            }
            v.osc_c[i] = 2.0 * cw;
            v.osc_s[i] = sw;
            v.osc_f[i] = f;
        }
        v.osc_top = top as i32;
        v.osc_age += m as i32;
        for x in &mut self.lane_sums[..8 * m] {
            *x = 0.0;
        }
        bank_kernel(
            &mut v.osc0,
            &mut v.osc1,
            &v.osc_c,
            &v.t,
            &v.a,
            top,
            m,
            &self.kpow,
            &mut self.lane_sums,
        );
        for j in 0..m {
            let a = &self.lane_sums[8 * j..];
            self.mono[at + j] = ((a[0] + a[4]) + (a[2] + a[6])) + ((a[1] + a[5]) + (a[3] + a[7]));
        }
        let km = self.kpow[m];
        for i in 0..n {
            let t = v.t[i];
            let mut a = v.a[i];
            a = t + (a - t) * km;
            if t == 0.0 && a.abs() < 1e-30 {
                a = 0.0;
            }
            v.a[i] = a;
            v.phase[i] += v.freq[i] * m as f64;
        }
    }

    fn render_record(&mut self, v: &mut Record, n: usize) {
        let mut vib_ph = self.g.vib_phase;
        v.ph_ph = f32v(self.g.ph_phase);
        if self.p.lfo_global {
            v.lfo_phase = self.g.lfo_phase;
        }
        let knob_t = self.p.knob;
        if !v.knob_init {
            v.knob_s = knob_t;
            v.knob_init = true;
        }
        let mut k = 0usize;
        while k < n {
            if v.ctrl_left <= 0 {
                v.ctrl_left = self.p.block;
                self.control_block(v, vib_ph, knob_t);
            }
            let m = (v.ctrl_left)
                .min((n - k) as i32)
                .min(Self::MAX_CONTROL_BLOCK as i32) as usize;
            self.render_bank(v, m, k);
            v.lfo_phase += self.p.lfo_inc * m as f64;
            vib_ph = f32v(vib_ph + f32v(self.p.vib_inc * (m as f32 as f64)));
            v.ph_ph = f32v(v.ph_ph + self.p.ph_inc * m as f64);
            v.lfo_r = 1.0f64.min(f32v(v.lfo_r + f32v(self.p.lfo_attack * (m as f32 as f64))));
            v.vib_r = 1.0f64.min(f32v(v.vib_r + f32v(self.p.vib_r * (m as f32 as f64))));
            v.ctrl_left -= m as i32;
            k += m;
        }
        let ep = EnvPatch {
            dn: self.p.dn,
            r: self.p.r,
            p30: self.p.p[30],
            host_ev5: self.p.host_ev5,
        };
        v.env.render(&mut self.env_buf[..n], n, &ep);
        for j in 0..n {
            self.mono[j] = f32v(self.mono[j] * self.env_buf[j]);
        }
    }

    /// Add `n` samples to `left` / `right` (`n` ≤ [`Engine::MAX_HOST_BLOCK`]).
    pub fn render(
        &mut self,
        left: &mut [f32],
        right: &mut [f32],
        n: usize,
        channel_vol: f64,
        channel_pan: f64,
    ) {
        self.mix_l[..n].fill(0.0);
        self.mix_r[..n].fill(0.0);
        let live = self.free_count < Self::MAX_RECORDS;
        if !live {
            self.trem_prev = self.p.trem;
        }
        let mut trem = false;
        if self.p.trem != 0.0 && live {
            let ph = f32v((f32v(self.n as f64) * self.p.trem_inc).fract() * TWO_PI_F);
            let ph = if ph >= TWO_PI_F { f32v(ph - TWO_PI_F) } else { ph };
            let depth = self.ramp(self.trem_prev, self.p.trem, n);
            self.trem_prev = depth.end;
            let w = TWO_PI * self.p.trem_inc;
            for j in 0..n {
                let ang = w * j as f64 + ph;
                let dep = depth.start + depth.step * j as f64;
                self.trem_l[j] = f32v(1.0 + dep * ((1.25 * ang.cos()).abs() - 1.0));
                self.trem_r[j] = f32v(1.0 + dep * ((1.25 * ang.sin()).abs() - 1.0));
            }
            trem = true;
        }
        for oi in 0..self.order.len() {
            let ni = self.order[oi];
            if self.notes[ni].slide.moving() {
                let was = self.notes[ni].slide.cents;
                let now = self.notes[ni].slide.advance_first(n as f32);
                let d = (now - was) as f64;
                self.notes[ni].final_pitch += d;
                let count = self.notes[ni].count as usize;
                for k in 0..count {
                    let r = self.notes[ni].records[k];
                    self.records[r].final_pitch += d;
                }
            }
            let count = self.notes[ni].count as usize;
            for k in 0..count {
                let r = self.notes[ni].records[k];
                if self.records[r].dead {
                    continue;
                }
                self.records[r].final_vol = channel_vol * self.records[r].vol_factor;
                self.records[r].final_pan = self.records[r].note_pan + channel_pan;
                let mut v = std::mem::take(&mut self.records[r]);
                self.render_record(&mut v, n);
                let (gl, gr) = Self::lr_gains(&self.p, &v);
                if !v.lr_init {
                    v.lr_prev = [gl, gr];
                    v.lr_init = true;
                }
                let rl = self.ramp(v.lr_prev[0], gl, n);
                let rr = self.ramp(v.lr_prev[1], gr, n);
                v.lr_prev = [rl.end, rr.end];
                for j in 0..n {
                    let mut l = self.mono[j] * (rl.start + rl.step * j as f64);
                    let mut r = self.mono[j] * (rr.start + rr.step * j as f64);
                    if trem {
                        if v.trem < 1 {
                            l *= self.trem_l[j];
                            r *= self.trem_r[j];
                        } else {
                            let fade = (1.0 - v.trem as f64 * self.p.trem_s + j as f64 * self.p.trem_s).min(1.0);
                            l *= (1.0 - fade) + fade * self.trem_l[j];
                            r *= (1.0 - fade) + fade * self.trem_r[j];
                        }
                    }
                    self.mix_l[j] += l;
                    self.mix_r[j] += r;
                }
                if trem && v.trem >= 1 {
                    v.trem -= n as i64;
                }
                // end of a voice: below 1e-4 after the attack and not the current note → 30 ms fade
                if v.env.state == 10 {
                    v.dead = true;
                } else if v.env.state > 2 && v.env.state < 9 && Some(ni) != self.slot && v.env.last_out < 1e-4 {
                    v.env.kill();
                }
                self.records[r] = v;
            }
        }
        if self.rack.enabled() {
            // the DLL mixes the voices into a float buffer and runs the rack on it in place
            for j in 0..n {
                self.rack_l[j] = self.mix_l[j] as f32;
                self.rack_r[j] = self.mix_r[j] as f32;
            }
            self.rack
                .process(&mut self.rack_l[..n], &mut self.rack_r[..n], n, live);
            for j in 0..n {
                left[j] += self.rack_l[j];
                right[j] += self.rack_r[j];
            }
        } else {
            for j in 0..n {
                left[j] += self.mix_l[j] as f32;
                right[j] += self.mix_r[j] as f32;
            }
        }
        self.g.advance(&self.p, n as i32);
        self.n += n as i64;
        self.collect();
    }
}

// ---------------------------------------------------------------------------------------------------------------
// Tests

#[cfg(test)]
mod tests {
    use super::*;
    const PI_T: f64 = 3.14159265358979323846;

    /// The `harmless_engine` patch: the clean patch plus resonance, pluck, 3-voice unison,
    /// tremolo and an LFO on pitch (tests/tests.cpp). The Custom colour table is off, so
    /// the raw table is the 100 knobs, the 7 zero combos, the flag and the zero table.
    fn engine_raw() -> Vec<f32> {
        let mut p = [0i32; 100];
        for i in 11..23 {
            p[i] = 1000;
        }
        p[27] = 1000;
        p[28] = 250;
        p[31] = 1000;
        p[36] = 1000;
        p[37] = 1;
        p[47] = 1;
        p[49] = 500;
        p[51] = -300;
        p[54] = 8192;
        p[56] = 500;
        p[65] = 1;
        p[66] = 128;
        p[67] = 128;
        p[68] = 64;
        p[89] = 3000;
        p[91] = 500;
        p[95] = 144;
        p[97] = 500;
        p[98] = 500;
        p[54] = 3500;
        p[59] = 600;
        p[31] = 500;
        p[65] = 3;
        p[67] = 150;
        p[25] = 300;
        p[86] = 0;
        p[42] = 200;
        p[89] = 5000;
        let mut raw = vec![0.0f32; CUSTOM_INDEX + HARMONIC_COUNT * 2];
        for i in 0..100 {
            raw[i] = p[i] as f32;
        }
        raw
    }

    fn render_case(
        raw: &[f32],
        total: usize,
        gl: f32,
        gr: f32,
        off_at: isize,
    ) -> (Vec<f32>, Vec<f32>, Engine) {
        let mut patch = Patch::default();
        patch.build(raw, 44100.0, 0, 120.0);
        let mut engine = Engine::new();
        engine.p = patch;
        let vel = 100.0 / 128.0;
        // the front-end's noteOn: channel levels are still their defaults here
        let vol_factor = if engine.p.p[37] > 0 {
            (11.0f64.powf(1.28 * vel) - 1.0) / 10.0
        } else {
            1.0
        };
        let _ = engine.note_on(60, vel, vol_factor, 1.0, 0.0, 0.0, 0.0);
        let vol = (((gl as f64) * gl as f64 + (gr as f64) * gr as f64) * 0.5).sqrt();
        let pan = if vol > 0.0 {
            (gr as f64).atan2(gl as f64) * (4.0 / PI_T) - 1.0
        } else {
            0.0
        };
        let mut l = vec![0.0f32; total];
        let mut r = vec![0.0f32; total];
        let mut s = 0;
        while s < total {
            if off_at >= 0 && s == off_at as usize {
                if let Some(i) = engine.find_held(60, 0) {
                    engine.note_off(i);
                }
            }
            let m = 512.min(total - s);
            engine.render(&mut l[s..s + m], &mut r[s..s + m], m, vol, pan);
            s += m;
        }
        (l, r, engine)
    }

    #[test]
    fn engine_matches_the_cpp_reference_model() {
        let raw = engine_raw();
        let (l, r, mut engine) = render_case(&raw, 8192, 1.0, 1.0, 6144);
        let golden: [(usize, f32, f32); 7] = [
            (0, 0.0, 0.0),
            (10, -0.02220994, -0.06232700),
            (100, 0.40623373, 0.17308202),
            (1000, -0.04091963, -0.26821208),
            (3000, 0.14519004, 0.11027778),
            (6000, 0.50411958, 0.27901855),
            (8191, 0.02117692, -0.01466602),
        ];
        for (i, gl, gr) in golden {
            assert!(
                (l[i] - gl).abs() < 2e-6 && (r[i] - gr).abs() < 2e-6,
                "sample {i}: got ({}, {}), want ({gl}, {gr})",
                l[i],
                r[i]
            );
        }
        // after the release the record fades out and the instrument goes idle
        let mut tail = vec![0.0f32; 44100];
        let mut tail_r = vec![0.0f32; 44100];
        for at in (0..44100).step_by(512) {
            let m = 512.min(44100 - at);
            engine.render(&mut tail[at..at + m], &mut tail_r[at..at + m], m, 1.0, 0.0);
        }
        assert!(engine.idle());
    }

    #[test]
    fn engine_level_law_and_pan() {
        let raw = engine_raw();
        let full = render_case(&raw, 2048, 1.0, 1.0, -1).0;
        let half = render_case(&raw, 2048, 0.5, 0.5, -1).0;
        assert!((half[100] - 0.5 * full[100]).abs() < 1e-6 && full[100].abs() > 0.1);
        // no tremolo, no unison pan spread, full right pan
        let mut mono = raw.clone();
        mono[25] = 0.0;
        mono[65] = 1.0;
        let (pl, pr, _) = render_case(&mono, 2048, 0.0, 1.41421356, -1);
        let (mut el, mut er) = (0.0f64, 0.0f64);
        for i in 0..2048 {
            el += pl[i] as f64 * pl[i] as f64;
            er += pr[i] as f64 * pr[i] as f64;
        }
        assert!(el < 1e-10 * er && er > 1.0);
    }

    #[test]
    fn patch_derivation_from_the_default_state() {
        let mut raw = vec![0.0f32; CUSTOM_INDEX + HARMONIC_COUNT * 2];
        for i in 11..23 {
            raw[i] = 1000.0;
        }
        for (i, v) in [
            (27, 1000.0), (28, 250.0), (31, 1000.0), (36, 1000.0), (37, 1.0), (47, 1.0),
            (49, 500.0), (51, -300.0), (54, 8192.0), (56, 500.0), (65, 1.0), (66, 128.0),
            (67, 128.0), (68, 64.0), (89, 3000.0),
        ] {
            raw[i] = v;
        }
        let mut patch = Patch::default();
        patch.build(&raw, 44100.0, 0, 120.0);
        assert_eq!(patch.block, 88);
        assert_eq!(patch.unison, 1);
        assert_eq!(patch.ftype, 0);
        assert_eq!(patch.rtype, 100);
        assert_eq!(patch.ph_type, 0);
        // D = exp(p39/1200·ln2) = 1: harmonic k sits at ratio 1 + k
        assert!((patch.d - 1.0).abs() < 1e-15);
        assert_eq!(patch.ratio[4], 1.0);
        assert_eq!(patch.ratio[5], 2.0);
        assert_eq!(patch.ratio[2], 1.5);
        assert_eq!(patch.ratio[3], 2.5);
        // colour 0 (Saw): amplitude 1/(x+1), no phase
        let (mut amp, mut ph) = (0.0, 0.0);
        colour_entry(0, 4.0, None, &mut amp, &mut ph);
        assert!((amp - 0.2).abs() < 1e-7);
        assert_eq!(ph, 0.0);
        colour_entry(0, 0.5, None, &mut amp, &mut ph);
        assert!((amp - 2.0 / 3.0).abs() < 1e-7);
    }

    #[test]
    fn shape_and_phaser_tables_have_the_cpp_geometry() {
        let t = tables();
        assert_eq!(t.filter.len(), 17);
        assert_eq!(t.resonance.len(), 9);
        assert_eq!(t.phaser.len(), 10);
        // every shape starts at the C++ size, the phaser tables repeat entry 0 at the end
        assert_eq!(t.filter[0].len(), shape_of(0).0);
        assert_eq!(t.filter[1].len(), shape_of(1).0);
        assert_eq!(t.resonance[0].len(), 1024);
        assert_eq!(t.phaser[0].len(), PHASER_SIZE[0] + 1);
        assert_eq!(t.phaser[0][0], t.phaser[0][PHASER_SIZE[0]]);
        assert_eq!(t.base_ratio[0], 1.0);
        assert_eq!(t.base_ratio[4], 1.0);
        assert_eq!(t.base_ratio[527], 524.0);
    }
}
