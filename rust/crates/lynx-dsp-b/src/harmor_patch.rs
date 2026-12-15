//! Port of the derived-patch half of `src/core/Harmor.cpp`: the closed-form
//! tables (filter/resonance shapes, masks, global EQ, phaser), the derived
//! `Part` (`Part::build` and its timbre / local-EQ / clip-protection /
//! filter / unison / module-chain / phaser / prism / pluck / harmonizer-mask
//! laws) and the plugin-level `Patch` (`build_patch` / `apply_fl_param`),
//! plus `harmor_fallbacks` for a plain saved state.
//!
//! The effects rack is prepared from the state (distortion / chorus / delay /
//! reverb / compressor through `crate::harmless_fx::HarmorRack`, the port of
//! `hlfx::HarmorRack`) and kept on the patch when any unit is on, as the C++
//! keeps its `FxHook`; `build_patch` passes an empty compressor state, as
//! the C++ default does. Not ported: resynthesis planes:
//! a resynthesis-mode image reports the sample-not-found fallback and the
//! part plays its timbres, because `analyseResynthesis` needs FL's
//! `FlResampler`, which is not in this crate. The voice `Record`/`Engine`
//! render is likewise not ported. See `PORTING.md`.

use crate::harmor::{parse_harmor_state, CurveData, PartData, StateData};
use crate::harmor_engine::{f32d, harmonic_positions, rndi, sgn, Art, Curve};
use crate::harmor_image::{parse_image, Image, BANK_SIZE};

pub const LN2: f64 = std::f64::consts::LN_2;
pub const LN001: f64 = -4.605170185988092; // log(0.01)
pub const PI: f64 = 3.141592653589793;
/// f32(0.001) of the model.
pub const MILLI: f64 = 0.001f32 as f64;
const ZTH: f64 = 5.960464477539063e-08;
const LN10_OVER_20: f64 = 0.115129255;
fn x0_log() -> f64 {
    // log2(440 · 2^(−57/12)) — log2 of 16.3516 Hz (C++ `x0Log`)
    (440.0 * 2f64.powf(-57.0 / 12.0)).log2()
}

/// (3^x − 1)/2, exactly 1 at x = 1 (float32 as the DLL).
pub fn g3(x: f64) -> f64 {
    let x = f32d(x);
    if x == 1.0 {
        1.0
    } else {
        let ln3 = f32d(3.0f64.ln());
        f32d(f32d((x * ln3).exp() - 1.0) * 0.5)
    }
}

fn db_of2(x: f64) -> f64 {
    // float(exp(float(f32(x·−72)·f32(ln10/20))))
    let a = (x * -72.0) as f32;
    f32d(((a as f64) * (LN10_OVER_20 as f32 as f64)).exp())
}

fn p16(x: f64) -> f64 {
    let x4 = x * x * x * x;
    x4 * x4 * x4 * x4
}

/// numpy's pairwise summation for f64 arrays.
pub fn pairwise_sum_f64(a: &[f64]) -> f64 {
    if a.len() < 8 {
        return a.iter().sum();
    }
    if a.len() <= 128 {
        let mut r = [0.0f64; 8];
        r.copy_from_slice(&a[..8]);
        let mut i = 8;
        while i < a.len() - (a.len() % 8) {
            for j in 0..8 {
                r[j] += a[i + j];
            }
            i += 8;
        }
        let mut res = ((r[0] + r[1]) + (r[2] + r[3])) + ((r[4] + r[5]) + (r[6] + r[7]));
        while i < a.len() {
            res += a[i];
            i += 1;
        }
        return res;
    }
    let mut n2 = a.len() / 2;
    n2 -= n2 % 8;
    pairwise_sum_f64(&a[..n2]) + pairwise_sum_f64(&a[n2..])
}

// ---------------------------------------------------------------------------------------------------------------
// Tables (tabs.py): filter/resonance shapes, masks, global EQ — regenerated from closed forms

/// A shape/mask table (C++ `Table`); the scalar fields are float32-valued.
#[derive(Debug, Clone, PartialEq)]
pub struct Table {
    pub t: Vec<f32>,
    pub o: f64,
    pub e_l: f64,
    pub e_r: f64,
    pub s: f64,
    pub s2: f64,
    pub flag: bool,
}

impl Default for Table {
    fn default() -> Self {
        Self { t: Vec::new(), o: 0.0, e_l: 1.0, e_r: 1.0, s: 1024.0, s2: 1024.0, flag: false }
    }
}

impl Table {
    pub fn new(t: Vec<f32>, origin: f64, el: f64, er: f64, s: f64, s2: f64) -> Self {
        Self { t, o: f32d(origin), e_l: f32d(el), e_r: f32d(er), s: f32d(s), s2: f32d(s2), flag: true }
    }
}

fn zero_cut(t: &mut [f32], th: f64) {
    for v in t.iter_mut() {
        if (*v as f64).abs() < th {
            *v = 0.0;
        }
    }
}

/// Drop the leading run equal to entry 0 (keeping one) and the trailing run
/// equal to the last (keeping one); returns the leading count dropped.
fn trim_table(t: &mut Vec<f32>) -> i32 {
    let bits = |v: f32| v.to_bits();
    let n = t.len();
    if n == 0 {
        return 0;
    }
    let first = bits(t[0]);
    let mut k = 1usize;
    while k < n && bits(t[k]) == first {
        k += 1;
    }
    k -= 1;
    t.drain(..k);
    let mut m = t.len();
    while m > 1 && bits(t[m - 2]) == bits(t[m - 1]) {
        m -= 1;
    }
    t.resize(m, 0.0);
    k as i32
}

fn finish(tab: &mut Table, code: i32) {
    zero_cut(&mut tab.t, ZTH);
    if !(200..=299).contains(&code) {
        let k = trim_table(&mut tab.t);
        tab.o = f32d(tab.o - k as f64);
    }
    if tab.t.len() < 2 {
        let neutral = if !(100..=199).contains(&code) { 1.0f32 } else { 0.0f32 };
        tab.flag = !tab.t.is_empty() && tab.t[0] != neutral;
    }
}

fn mk(n: usize, s: &mut f64) -> Vec<f32> {
    *s = 1.0 / (n - 1) as f64;
    vec![0.0f32; n]
}

fn tab_of(t: Vec<f32>, o: f64, el: f64, er: f64) -> Table {
    Table::new(t, o, el, er, 1024.0, 1024.0)
}

/// The filter-shape / resonance-shape table for the known codes;
/// `None` for the others (C++ `shapeTable`).
pub fn shape_table(code: i32, curve: Option<&Curve>) -> Option<Table> {
    let mut s = 0.0f64;
    let two_pi = 2.0 * PI;
    let mut tab: Option<Table> = None;
    if code == 0 {
        let mut t = mk(2048, &mut s);
        for i in 0..2048 {
            let x = i as f64 * s;
            t[i] = (db_of2(x) * (1.0 - p16(x))) as f32;
        }
        tab = Some(tab_of(t, 0.0, 1.0, 0.0));
    } else if code == 1 || code == 2 {
        let n = 4096usize;
        let mut t = vec![0.0f32; n];
        s = 2.0 / n as f64;
        for i in 0..n {
            let u = 1.0 - (1.0 - (((i + n / 2) % n) as f64 * s)).abs();
            let v = db_of2(u) * (1.0 - p16(u));
            t[i] = (if code == 1 { v } else { 1.0 - v }) as f32;
        }
        tab = Some(tab_of(t, 0.5 * (n - 1) as f64, 1.0, 1.0));
    } else if code == 3 {
        let mut t = mk(2048, &mut s);
        for i in 0..2048 {
            let x = 1.0 - i as f64 * s;
            t[i] = (db_of2(x) * (1.0 - p16(x))) as f32;
        }
        tab = Some(tab_of(t, 2047.0, 0.0, 1.0));
    } else if code == 4 || code == 7 {
        let mut t = mk(1024, &mut s);
        for i in 0..1024 {
            let c = ((1.0 - i as f64 * s) * PI).cos() + 1.0;
            let v = if code == 4 { 1.0 - c * 0.5 } else { c * 0.5 };
            t[i] = (v * v) as f32;
        }
        tab = Some(if code == 4 { tab_of(t, 0.0, 1.0, 0.0) } else { tab_of(t, 1023.0, 0.0, 1.0) });
    } else if code == 5 || code == 6 {
        let mut t = mk(2048, &mut s);
        for i in 0..2048 {
            let c = ((1.0 - i as f64 * s) * two_pi).cos() + 1.0;
            let v = if code == 5 { 1.0 - c * 0.5 } else { c * 0.5 };
            t[i] = (v * v) as f32;
        }
        tab = Some(tab_of(t, 0.5 * 2047.0, 1.0, 1.0));
    } else if code == 9 {
        let mut t = mk(1024, &mut s);
        for i in 0..1024 {
            let x = 1.0 - i as f64 * s;
            t[i] = (f32d((f32d(x) * 1001.0f64.ln()).exp()) - 1.0) as f32;
            t[i] = ((t[i] as f64) * 0.00075 + x * 0.25) as f32;
        }
        tab = Some(tab_of(t, 0.0, 1.0, 0.0));
    } else if code == 14 {
        let mut t = mk(4096, &mut s);
        for i in 0..4096 {
            let c = (((1.0 - i as f64 * s) * 25.132741228718345).cos() + 1.0) * 0.5;
            t[i] = (c * c) as f32;
        }
        tab = Some(tab_of(t, 0.5 * 4095.0, 1.0, 1.0));
    } else if code == 8 || code == 10 {
        let n = if code == 8 { 682 } else { 1365 };
        let mut t = mk(n, &mut s);
        for i in 0..n {
            let c = ((1.0 - i as f64 * s * 0.5) * PI).cos();
            if code == 8 {
                t[i] = (1.0 - (c + 1.0)) as f32;
            } else {
                let u = 1.0 - (1.0 - (c + 1.0));
                t[i] = (db_of2(u) * (1.0 - p16(u))) as f32;
            }
        }
        tab = Some(tab_of(t, 0.0, 1.0, 0.0));
    } else if code == 11 {
        let mut t = mk(1024, &mut s);
        for i in 0..1024 {
            let a = 1.0 - (((1.0 - i as f64 * s) * 9.42477796076938).cos() + 1.0) * 0.5;
            t[i] = (a * (1.0 - (((1.0 - i as f64 * s) * PI).cos() + 1.0) * 0.5)) as f32;
        }
        tab = Some(tab_of(t, 0.0, 1.0, 0.0));
    } else if code == 12 {
        let (n, half) = (4096usize, 2048usize);
        let mut t = mk(n, &mut s);
        for i in 0..n {
            if i < half {
                let v = 1.0 - (((1.0 - i as f64 * s) * two_pi).cos() + 1.0) * 0.25;
                t[i] = (v * v) as f32;
            } else {
                let x = (i - half) as f64 * s * 2.0;
                t[i] = (db_of2(x) * (1.0 - p16(x))) as f32;
            }
        }
        tab = Some(tab_of(t, 0.5 * (n - 1) as f64, 1.0, 0.0));
    } else if code == 13 {
        let mut t = mk(1024, &mut s);
        for i in 0..1024 {
            let c = ((1.0 - i as f64 * s) * PI).cos();
            let a = ((1.0 - (c + 1.0) * 0.5) * 18.0 + -18.0) as f32;
            t[i] = ((a as f64) * (LN10_OVER_20 as f32 as f64)).exp() as f32;
        }
        tab = Some(tab_of(t, 0.0, 1.0, 0.0));
    } else if code == 15 {
        let mut t = mk(4096, &mut s);
        for i in 0..4096 {
            let a = (((1.0 - i as f64 * s) * 37.69911184307752).cos() + 1.0) * 0.5;
            let b = 1.0 - (((1.0 - i as f64 * s) * two_pi).cos() + 1.0) * 0.5;
            t[i] = (a * a * b * b + b * 0.125) as f32;
        }
        tab = Some(tab_of(t, 0.5 * 4095.0, 1.0, 1.0));
    } else if code == 16 {
        let (n, m) = (2048usize, 682usize);
        let mut t = vec![1.0f32; n];
        s = 0.5 / m as f64;
        for i in 0..m {
            let mut v = 1.0 - (((1.0 - i as f64 * s) * two_pi).cos() + 1.0) * 0.5;
            v = v * v;
            t[i] = v as f32;
            t[n - 1 - i] = v as f32;
        }
        tab = Some(tab_of(t, 0.5 * (n - 1) as f64, 1.0, 1.0));
    } else if code == 100 || code == 108 {
        let mut t = mk(1024, &mut s);
        for i in 0..1024 {
            let c = ((1.0 - i as f64 * s) * two_pi).cos();
            if code == 100 {
                t[i] = ((1.0 - (c + 1.0) * 0.5) * 7.0 - 1.0) as f32;
            } else {
                let mut v = (1.0 - (c + 1.0) * 0.5) * 6.8 - 0.8;
                if i > 512 {
                    v -= (((1.0 - i as f64 * s) * two_pi).cos() + 1.0) * 3.0;
                }
                t[i] = v as f32;
            }
        }
        tab = Some(tab_of(t, 0.5 * 1023.0, 1.0, 0.0));
    } else if code == 101 {
        let n = 1536usize;
        let mut t = mk(n, &mut s);
        let d16 = s * 9.42477796076938;
        for i in 0..n {
            let d30 = 1.0 - (((1.0 - i as f64 * s) * two_pi).cos() + 1.0) * 0.5;
            t[i] = (((i as i32 - (n / 2) as i32) as f64 * d16).cos() * d30 * 6.25) as f32;
        }
        tab = Some(tab_of(t, 0.5 * (n - 1) as f64, 1.0, 0.0));
    } else if code == 102 || code == 104 {
        let n = if code == 102 { 512 } else { 1024 };
        let mut t = vec![if code == 102 { 5.8f32 } else { 5.4f32 }; n];
        let m = n / 3;
        s = 0.5 / m as f64;
        for i in 0..m {
            let mut v = 1.0 - (((1.0 - i as f64 * s) * two_pi).cos() + 1.0) * 0.5;
            v = if code == 102 { v * 5.8 } else { v * v * 5.4 };
            t[i] = v as f32;
            t[n - 1 - i] = v as f32;
        }
        tab = Some(tab_of(t, 0.5 * (n - 1) as f64, 1.0, 0.0));
    } else if code == 103 {
        let n = 512usize;
        let mut t = vec![0.0f32; n];
        s = 2.0 / n as f64;
        for i in 0..n {
            t[i] = ((1.0 - (((i + n / 2) % n) as f64 * s)).abs() * 6.9) as f32;
        }
        tab = Some(tab_of(t, 0.5 * (n - 1) as f64, 1.0, 0.0));
    } else if code == 105 {
        let mut t = mk(1536, &mut s);
        for i in 0..1536 {
            let v = 1.0 - (((1.0 - i as f64 * s) * 12.566370614359172).cos() + 1.0) * 0.5;
            t[i] = (v * v * 6.2) as f32;
        }
        tab = Some(tab_of(t, 0.5 * 1535.0, 1.0, 0.0));
    } else if code == 106 {
        let mut t = mk(682, &mut s);
        for i in 0..682 {
            t[i] = (-(1.0 - (((1.0 - i as f64 * s) * two_pi).cos() + 1.0) * 0.5) * 8.0) as f32;
        }
        tab = Some(tab_of(t, 0.5 * 681.0, 1.0, 0.0));
    } else if code == 107 {
        let (n, h) = (1024usize, 512usize);
        let mut t = mk(n, &mut s);
        for i in 0..n {
            let d31 = 1.0 - (((1.0 - i as f64 * s) * two_pi).cos() + 1.0) * 0.5;
            let d30 = (i as i32 - h as i32) as f64 * 2.0 * s * 2.0 * PI;
            let sc = if i == h { 1.0 } else { d30.sin() / d30 };
            let p = if d31 == 0.0 { 0.0 } else { d31.powf(0.00125) };
            t[i] = (-sc * p * 10.0) as f32;
        }
        tab = Some(tab_of(t, 0.5 * (n - 1) as f64, 1.0, 0.0));
    } else if (code == 17 || code == 18 || code == 110 || code == 111) && curve.is_some() {
        let n = 1024usize;
        let mut t = curve.unwrap().render(n as i32, 0.0);
        if code >= 110 {
            for v in &mut t {
                *v = *v * 24.0;
            }
            tab = Some(Table::new(t, 0.5 * (n - 1) as f64, 1.0, 1.0, n as f64 * 0.25, n as f64));
        } else {
            for v in &mut t {
                *v = *v * *v;
            }
            let mut k = 0usize;
            while k < n / 2 && t[k] == 1.0 {
                k += 1;
            }
            let er = f32d(1.0 - (k as f64 * 2.0) / n as f64);
            let mut k = 0usize;
            while k < n / 2 && t[n - k - 1] == 1.0 {
                k += 1;
            }
            let el = f32d(1.0 - (k as f64 * 2.0) / n as f64);
            let mut tt = Table::new(t, 0.5 * (n - 1) as f64, 1.0, 1.0, n as f64 * 0.25, n as f64);
            tt.e_r = er;
            tt.e_l = el;
            tab = Some(tt);
        }
    }
    if let Some(mut t) = tab {
        finish(&mut t, code);
        Some(t)
    } else {
        None
    }
}

/// Mask tables (codes 400…800): 2160 entries, 240 per octave from log2 f = X0 + 1.
pub fn mask_table(curve: &Curve) -> Table {
    const N: usize = 2160;
    let mut t = curve.render(2161, 0.0);
    t.resize(N, 0.0);
    for v in &mut t {
        *v = *v * *v;
    }
    let o = f32d(((-1.0 - x0_log()) + 0.0020833333333333333) / 9.0 * (N - 1) as f64);
    let mut tab = Table::new(t, o, 1.0, 1.0, f32d(N as f64 / 9.0), N as f64);
    finish(&mut tab, 400);
    tab
}

/// The global EQ table (code 300): 2421 entries before trimming, 240 per
/// octave from log2 16.35 − 1, cosine skirts, (4v)², with the mix.
pub fn global_eq(curve: &Curve, mix: f32) -> (Table, f64) {
    let x0 = x0_log();
    let n = crate::harmor_engine::rndi(10.083333333333334 * 240.0) as usize;
    let mut tab = vec![0.0f32; n + 1];
    let body = curve.render(2161, 0.0);
    tab[240..240 + 2161].copy_from_slice(&body);
    if mix != 1.0 {
        let add = (1.0 - mix) * 0.25;
        for v in &mut tab[240..240 + 2161] {
            *v = *v * mix + add;
        }
    }
    let d = tab[240] as f64 * 0.5;
    let mut st = 1.0 / 240.0;
    for i in 0..240 {
        tab[i] = ((((1.0 - i as f64 * st) * PI).cos() + 1.0) * d) as f32;
    }
    let d = tab[2400] as f64 * 0.5;
    let m = (n - 0x961) as i32;
    st = 1.0 / m as f64;
    for i in 1..=m {
        tab[2400 + i as usize] = (((i as f64 * st * PI).cos() + 1.0) * d) as f32;
    }
    tab.resize(n, 0.0);
    for v in &mut tab {
        let w = *v * 4.0;
        *v = w * w;
    }
    let mut o = f32d(((-x0) + 0.0020833333333333333) / 10.083333333333334 * (n - 1) as f64);
    let s = f32d(n as f64 / 10.083333333333334);
    let mut i = n - 1;
    while i >= 1 && tab[i] <= 0.0 {
        i -= 1;
    }
    let fmax = f32d(2f64.powf(x0 + i as f64 / 240.0));
    zero_cut(&mut tab, ZTH);
    let k = trim_table(&mut tab);
    o = f32d(o - k as f64);
    (Table::new(tab, o, 1.0, 1.0, s, 1024.0), fmax)
}

// ---------------------------------------------------------------------------------------------------------------
// Phaser tables (hphaser.py): closed forms, RMS-normalised

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct PhaserInfo {
    pub n: i32,
    pub f18: f64,
    pub f1c: f64,
}

/// Phaser type codes and their table sizes / scale factors (C++ `phaserInfo`).
pub fn phaser_info(code: i32) -> PhaserInfo {
    match code {
        200..=205 => PhaserInfo { n: 1024, f18: 1024.0, f1c: 1024.0 },
        206 => PhaserInfo { n: 2048, f18: 2048.0, f1c: 1024.0 },
        207 => PhaserInfo { n: 2048, f18: 2048.0, f1c: 512.0 },
        208 | 209 => PhaserInfo { n: 2048, f18: 2048.0, f1c: 2048.0 },
        _ => PhaserInfo { n: 0, f18: 1024.0, f1c: 1024.0 },
    }
}

fn l72f(d: f64) -> f64 {
    let a = (d * -72.0) as f32;
    f32d(((a as f64) * ((10f64.ln() / 20.0) as f32 as f64)).exp()) * (1.0 - d.powf(16.0))
}

/// The phaser table of a code (C++ `phaserTable`); empty for unknown codes.
pub fn phaser_table(code: i32) -> Vec<f32> {
    let n = phaser_info(code).n;
    if n <= 0 {
        return Vec::new();
    }
    let nu = n as usize;
    let mut t = vec![0.0f64; nu];
    let th = |i: i32, sh: i32| 2.0 * PI * (((i + sh) % n) as f64) / n as f64;
    for i in 0..n {
        let v = &mut t[i as usize];
        if code == 200 {
            *v = th(i, 3 * n / 4).sin() + 1.0;
        } else if code == 201 {
            let a = (1.0 - (((i + n / 2) % n) as f64 * (2.0 / n as f64))).abs();
            *v = a * a;
        } else if code == 202 {
            *v = (i as f64 * PI / n as f64).sin();
        } else if code == 203 {
            let s = th(i, 3 * n / 4).sin() * 0.5 + 0.5;
            *v = s.powf(3.0).powf(2.0);
        } else if code == 204 {
            *v = l72f(1.0 - (1.0 - (((i + n / 2) % n) as f64 * (2.0 / n as f64))).abs());
        } else if code == 205 {
            let s = th(i, 3 * n / 4).sin() * 0.5 + 0.5;
            let s2 = s * s;
            *v = l72f(1.0 - s2 * s2);
        } else if code == 206 {
            let a = 1.0 - (th(i, n / 4).sin() * 0.5 + 0.5);
            let t1 = l72f(a);
            let b = th(i, 3 * n / 4).sin() * 0.5 + 0.5;
            let t2 = l72f(1.0 - b * b);
            *v = f32d(t1) + t2 * 4.0;
        } else if code == 209 {
            *v = th(i, 3 * n / 4).sin();
        }
    }
    if code == 207 {
        let l50 = 1.0 / (n - 1) as f64;
        for i in 0..n {
            let dst = ((i + n / 8) % n) as usize;
            t[dst] = (((4.0 * i as f64 * l50 + 0.75) * 2.0 * PI).sin() + 1.0) * (1.0 - i as f64 * l50);
        }
    }
    if code == 208 {
        for i in 0..n / 2 {
            let s = (((i + 3 * n / 8) % n) as f64 * (4.0 * PI / n as f64)).sin();
            let e = (f32d(1.0 - s.abs()) * 1000001.0f64.ln()).exp();
            let f = (1.0 - f32d(e - 1.0) / 1000000.0) * sgn(s) + 1.0;
            t[(i + n / 4) as usize] = f.powf(3.0);
        }
    }
    let mut sq = vec![0.0f64; nu];
    for i in 0..nu {
        t[i] = f32d(t[i]);
        sq[i] = t[i] * t[i];
    }
    let r = (pairwise_sum_f64(&sq) / nu as f64).sqrt();
    let mut out = vec![0.0f32; nu];
    for i in 0..nu {
        out[i] = (if r > 0.0 { t[i] * (1.0 / r) as f32 as f64 } else { t[i] }) as f32;
    }
    out
}

// ---------------------------------------------------------------------------------------------------------------
// Per-part patch (hmodel.Part / Filt)

/// The module kinds of the chain (C++ `Module`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Module {
    Leq,
    Prism,
    Harmonizer,
    Filter,
    Phaser,
    Pluck,
    Blur,
    Prot,
    Clip,
    Volume,
    Hrand,
}

/// Per-type unison detune factors (DLL data 0x928290: 3×9 constants).
pub const UNISON_DETUNE_D: [[f64; 9]; 3] = [
    [0.3069306930693069, -0.2897196261682243, 0.3924050632911392, -0.22302158273381295, 0.5081967213114754,
     -0.2366412213740458, 0.43661971830985913, -0.34831460674157305, 0.2743362831858407],
    [0.8904719501335708, 1.0764262648008611, 0.9115770282588879, 1.1025358324145536, 1.0341261633919339,
     1.1668611435239207, 0.8539709649871904, 1.2062726176115801, 1.0],
    [1.0, 1.0, 1.0, 1.0, 1.0, 1.0, 1.0, 1.0, 1.0],
];

/// One filter of a part (C++ `Filt`); the scalar fields are float32-valued.
#[derive(Debug, Clone, PartialEq)]
pub struct Filt {
    pub code: i32,
    pub rcode: i32,
    pub tab: Table,
    pub rtab: Table,
    pub mask: Table,
    pub rmask: Table,
    pub has_rtab: bool,
    pub noise: bool,
    pub adapt_env: bool,
    pub hz: bool,
    pub rhz: bool,
    pub radapt: bool,
    pub w: f64,
    pub lo: f64,
    pub hi: f64,
    pub span: f64,
    pub span2: f64,
    pub knob: f64,
    pub kt: f64,
    pub envamt: f64,
    pub rw: f64,
    pub rofs_oct: f64,
    pub rofs_f: f64,
    pub k0: f64,
    pub r: i32,
}

impl Default for Filt {
    fn default() -> Self {
        Self {
            code: 0, rcode: 0,
            tab: Table::default(), rtab: Table::default(), mask: Table::default(), rmask: Table::default(),
            has_rtab: false, noise: false, adapt_env: false, hz: false, rhz: false, radapt: false,
            w: 0.0, lo: 0.0, hi: 0.0, span: 0.0, span2: 0.0, knob: 0.0, kt: 0.0, envamt: 0.0,
            rw: 0.0, rofs_oct: 0.0, rofs_f: 0.0, k0: 0.0, r: 0,
        }
    }
}

fn shp<'a>(pd: &'a PartData, i: usize) -> &'a CurveData {
    static EMPTY: std::sync::OnceLock<CurveData> = std::sync::OnceLock::new();
    if i < pd.shp.len() {
        &pd.shp[i]
    } else {
        EMPTY.get_or_init(CurveData::default)
    }
}

fn curve_of(cd: &CurveData, centre: f64) -> Curve {
    Curve::new(&cd.pts, centre)
}

/// The derived part (C++ `Part`): everything built from the state, the rate and the tempo.
#[derive(Debug, Clone, PartialEq)]
pub struct Part {
    pub k: i32,
    pub fs: f64,
    pub b: i32,
    pub prec: i32,
    pub p: [i32; 386],
    pub enabled: bool,
    pub blend: i32,
    pub glide_v: i32,
    pub submode: i32,
    pub pmode: i32,
    pub clip_mode: i32,
    pub ph_code: i32,
    pub prism_mul: i32,
    pub prism_lvl: i32,
    pub order: [i32; 12],
    pub arts: Vec<Art>,
    pub d: f64,
    pub ratio: [f64; BANK_SIZE],
    pub t1: [f32; BANK_SIZE],
    pub t2: [f32; BANK_SIZE],
    pub leq: [f32; BANK_SIZE],
    pub phtab: [f64; BANK_SIZE],
    pub geq_t: Table,
    pub l2fmax: f64,
    pub k19c: f64,
    pub fmax: f64,
    pub main: f64,
    pub gain: f64,
    pub main_lfo: f64,
    pub modx: f64,
    pub mody: f64,
    pub modz: f64,
    pub glide: f64,
    pub glide_hz: f64,
    pub mainpitch: f64,
    pub pitch: f64,
    pub abmix: i32,
    pub phase0: f64,
    pub phrand: f64,
    pub gain12: f64,
    pub tmix: f64,
    pub fx: f64,
    pub mix12: f64,
    pub pitchamt: f64,
    pub subg: [f32; 4],
    pub blur_on: bool,
    pub tb_a: f32,
    pub tb_d: f32,
    pub prot_amt: f32,
    pub lvl248: f32,
    pub blur_mix: f32,
    pub autog: f32,
    pub blur_shape: [[f32; 2]; 2],
    pub has_blur_mask: bool,
    pub has_hm_mask: bool,
    pub blur_mask: [f32; BANK_SIZE],
    pub hm_mask: [f32; BANK_SIZE],
    pub hr_st: i32,
    pub hr_cnt: i32,
    pub hr_tab: [f32; BANK_SIZE],
    pub prot_tab: [f32; BANK_SIZE],
    pub clip_tab: [f32; BANK_SIZE],
    pub prot_end: i32,
    pub prot_st: i32,
    pub clip_st: i32,
    pub clip_cnt: i32,
    /// 0: per-partial table, 1: none, 2: constant
    pub clip_c: i32,
    pub clip_const: f32,
    pub has_uni_tab: bool,
    pub uni_tab: [f32; BANK_SIZE],
    pub filt: [Filt; 2],
    pub nuni: i32,
    pub unitype: i32,
    pub uni_gain: f64,
    pub uni_pan: f64,
    pub uni_s: f64,
    pub uni_ph: f64,
    pub uni_inv: bool,
    pub uni_d: [f64; 9],
    pub porta_t: f64,
    pub porta_var: bool,
    pub porta_lim: i32,
    pub trem_d: f64,
    pub trem_rate: f64,
    pub trem_gap: f64,
    pub vib_depth: f64,
    pub vib_rate: f64,
    pub chain: [Module; 12],
    pub chain_len: i32,
    pub first_f: i32,
    pub b69: bool,
    pub hz_s: f64,
    pub hz_w: f64,
    pub ph_on: bool,
    pub ph_tab: Vec<f32>,
    pub ph_mask: Table,
    pub ph_f18: f64,
    pub ph_f1c: f64,
    pub ph_w: f64,
    pub ph_rate: f64,
    pub prism_k: f64,
    pub prism_const: f64,
    pub prism_tab: [f64; BANK_SIZE],
    pub pk_tab: [f32; BANK_SIZE],
    pub pk_tab_dll: [f32; BANK_SIZE],
    pub t2raw: [f32; BANK_SIZE],
    pub pk_base: f64,
    pub hz_dist: [f64; 9],
    pub max_map_rand_art: i32,
    pub any_env_global: bool,
    /// part +0x30: the part's pitch knob in cents (formant reference)
    pub part30: f64,
    /// part +0x238 (combo +0x47): auto gain measured after the image
    pub misc47: i32,
    /// X/Y/Z smoothing coefficient (plugin +0x1118)
    pub xyz_c: f32,
    /// part +0x1a0: note start delay in samples (part parameter 2)
    pub delay_smp: f32,
    /// part +0x660 segment 0: the record's attack fade (part misc +4), empty = off
    pub fade_in: Vec<f32>,
    pub img: Option<Image>,
    // resynthesis step (part +0x164 blocks, +0x168 samples, +0x190 = 1/+0x168), sharpening (+0x158, sign +0x170),
    // column-speed reference (+0x15c) and the plugin's scrub-offset decay (+0x10e0)
    pub rs164: i32,
    pub rs168: i32,
    pub rs170: i32,
    pub rs190: f64,
    pub sharp: f32,
    pub rs15c: f32,
    pub rs10e0: f32,
    pub fallbacks: Vec<String>,
}

impl Default for Part {
    fn default() -> Self {
        Self {
            k: 0, fs: 44100.0, b: 88, prec: 0,
            p: [0; 386],
            enabled: false,
            blend: 0, glide_v: 0, submode: 0, pmode: 1, clip_mode: 0, ph_code: 200, prism_mul: 0, prism_lvl: 0,
            order: [0; 12],
            arts: Vec::new(),
            d: 1.0,
            ratio: [0.0; BANK_SIZE],
            t1: [0.0; BANK_SIZE], t2: [0.0; BANK_SIZE], leq: [0.0; BANK_SIZE],
            phtab: [0.0; BANK_SIZE],
            geq_t: Table::default(),
            l2fmax: 0.0, k19c: 0.0, fmax: 0.0,
            main: 1.0, gain: 0.5, main_lfo: 0.0, modx: 0.0, mody: 0.0, modz: 0.0,
            glide: 0.0, glide_hz: 0.0, mainpitch: 0.0, pitch: 0.0,
            abmix: 0,
            phase0: 0.0, phrand: 0.0, gain12: 1.0, tmix: 0.0, fx: 0.0, mix12: 0.0, pitchamt: 0.0,
            subg: [0.0; 4],
            blur_on: false,
            tb_a: 0.0, tb_d: 0.0, prot_amt: 1.0, lvl248: 0.0, blur_mix: 0.0, autog: 0.0,
            blur_shape: [[0.0; 2]; 2],
            has_blur_mask: false, has_hm_mask: false,
            blur_mask: [0.0; BANK_SIZE], hm_mask: [0.0; BANK_SIZE],
            hr_st: 0, hr_cnt: 0,
            hr_tab: [0.0; BANK_SIZE],
            prot_tab: [0.0; BANK_SIZE], clip_tab: [0.0; BANK_SIZE],
            prot_end: 0, prot_st: 0, clip_st: 0, clip_cnt: 0,
            clip_c: 0, clip_const: 0.0,
            has_uni_tab: false,
            uni_tab: [0.0; BANK_SIZE],
            filt: [Filt::default(), Filt::default()],
            nuni: 1, unitype: 0,
            uni_gain: 1.0, uni_pan: 0.0, uni_s: 0.0, uni_ph: 0.0,
            uni_inv: false,
            uni_d: [0.0; 9],
            porta_t: 0.0, porta_var: false, porta_lim: 0,
            trem_d: 0.0, trem_rate: 0.0, trem_gap: 0.0, vib_depth: 0.0, vib_rate: 0.0,
            chain: [Module::Leq; 12],
            chain_len: 0, first_f: 0,
            b69: false,
            hz_s: 0.0, hz_w: 0.0,
            ph_on: false,
            ph_tab: Vec::new(),
            ph_mask: Table::default(),
            ph_f18: 1024.0, ph_f1c: 1024.0, ph_w: 0.0, ph_rate: 0.0,
            prism_k: 0.0, prism_const: -1.0,
            prism_tab: [0.0; BANK_SIZE],
            pk_tab: [0.0; BANK_SIZE], pk_tab_dll: [0.0; BANK_SIZE], t2raw: [0.0; BANK_SIZE],
            pk_base: 0.0,
            hz_dist: [0.0; 9],
            max_map_rand_art: -1,
            any_env_global: false,
            part30: 0.0,
            misc47: 0,
            xyz_c: 0.0,
            delay_smp: 0.0,
            fade_in: Vec::new(),
            img: None,
            rs164: 1, rs168: 1, rs170: 0,
            rs190: 1.0,
            sharp: 0.0, rs15c: 1.0, rs10e0: 0.0,
            fallbacks: Vec::new(),
        }
    }
}

impl Part {
    fn sub_positions(&self) -> (f64, f64) {
        if self.submode == 0 { (0.5, 1.5) } else { (0.0, 0.0) }
    }

    /// FUN_00888ed0: curve sampled per partial position (index 4+i at
    /// log2(i+1)·length/9), [1] = [4], [2]/[3] at the sub positions, [0] = 1;
    /// a constant curve fills every entry with its value.
    pub fn harm_curve(&self, cd: &CurveData) -> ([f32; BANK_SIZE], bool, f64) {
        let mut v = [0.0f32; BANK_SIZE];
        let c = curve_of(cd, 0.0);
        let y0 = c.y[0] as f32 as f64;
        let cst = c.constant();
        if cst {
            v.fill(c.y[0] as f32);
        } else {
            let xs = harmonic_positions(c.length);
            let r = c.render_at(&xs);
            v[4..4 + r.len()].copy_from_slice(&r);
            v[1] = v[4];
            let l = c.length / 9.0;
            let (sub0, sub1) = self.sub_positions();
            v[2] = c.value_at((sub0 + 1.0).log2() * l) as f32;
            v[3] = c.value_at((sub1 + 1.0).log2() * l) as f32;
        }
        v[0] = 1.0;
        (v, cst, y0)
    }

    /// FUN_00874640: [start, end) after removing leading/trailing runs equal
    /// to `val` (bitwise), rounded to 8.
    pub fn trim8(v: &[f32; BANK_SIZE], val: f32) -> (i32, i32) {
        let mut k2 = 0usize;
        while k2 < BANK_SIZE && v[k2].to_bits() == val.to_bits() {
            k2 += 1;
        }
        let st = (((k2 as i32 - 7).max(0) + 7) & !7) as usize;
        let mut e = BANK_SIZE;
        while e > st && v[e - 1].to_bits() == val.to_bits() {
            e -= 1;
        }
        let e = ((e + 7) & !7).min(BANK_SIZE);
        (st as i32, e as i32)
    }

    fn uni_table(&mut self) {
        let n = self.nuni;
        let t = self.unitype;
        self.uni_d = [0.0; 9];
        if n < 2 {
            return;
        }
        let inv_n1 = f32d(1.0 / (n - 1) as f64);
        let inv_n = f32d(1.0 / n as f64);
        let tt = t.min(2);
        let mut acc = 0.0f64;
        for kk in 0..n {
            let mut b;
            if t < 3 {
                // C++: fabs((float)((float)(kk * invN1) * 2.0f) - 1.0f)
                b = f32d(f32d(kk as f64 * inv_n1) * 2.0 - 1.0).abs();
            } else {
                b = if t == 3 { (kk as f64 + 0.25) / (n as f64 - 0.5) } else { (kk as f64 + 0.5) * inv_n };
                b = (b * 2.0 - 1.0).abs();
            }
            let flip = (n & 1) == 1 && n < 2 * kk;
            if ((kk & 1) == 1) != flip {
                b = -b;
            }
            if t < 3 {
                self.uni_d[kk as usize] = if tt < 1 {
                    b + inv_n1 * UNISON_DETUNE_D[0][kk as usize]
                } else {
                    b * UNISON_DETUNE_D[tt as usize][kk as usize]
                };
                acc += self.uni_d[kk as usize];
            } else {
                self.uni_d[kk as usize] = b;
            }
        }
        if t < 2 {
            for kk in 0..n {
                self.uni_d[kk as usize] -= acc / n as f64;
            }
        }
    }

    fn local_eq(&self, pd: &PartData) -> [f32; BANK_SIZE] {
        let c = curve_of(shp(pd, 0), 0.0);
        let mut v = [0.0f32; BANK_SIZE];
        let (sub0, sub1) = self.sub_positions();
        if c.constant() {
            v.fill(c.y[0] as f32);
        } else {
            let xs = harmonic_positions(c.length);
            let r = c.render_at(&xs);
            v[4..4 + r.len()].copy_from_slice(&r);
            v[1] = v[4];
            let l = c.length / 9.0;
            let x2 = (sub0 + 1.0).log2() * l;
            let x3 = (sub1 + 1.0).log2() * l;
            v[2] = c.render_at(&[x2])[0];
            v[3] = c.render_at(&[x3])[0];
        }
        v[0] = 1.0;
        let mut out = v;
        if self.pmode >= 1 {
            for i in 0..516 {
                let w = v[4 + i] * 4.0;
                out[4 + i] = (w * w) / (i + 1) as f32;
            }
            let mut w = v[1] * 4.0;
            out[1] = w * w;
            w = v[2] * 4.0;
            out[2] = (w * w) / ((sub0 + 1.0) as f32);
            w = v[3] * 4.0;
            out[3] = (w * w) / ((sub1 + 1.0) as f32);
        } else {
            for i in 0..BANK_SIZE {
                out[i] = v[i] * v[i];
            }
        }
        out[0] = 1.0;
        out
    }

    fn build_timbre(&mut self, pd: &PartData) {
        let (sub0, sub1) = self.sub_positions();
        for t in 0..2 {
            let c = curve_of(shp(pd, 2 + t), 0.0);
            let mut v = [0.0f32; BANK_SIZE];
            let r = c.render(516, 0.0);
            v[4..4 + r.len()].copy_from_slice(&r);
            v[0] = 1.0;
            v[2] = if sub0 != 0.0 { c.render(2, sub0 / 515.0 * c.length)[1] } else { v[4] };
            v[3] = if sub1 != 0.0 { c.render(2, sub1 / 515.0 * c.length)[1] } else { v[4] };
            for i in 1..BANK_SIZE {
                let w = v[i] * 4.0;
                v[i] = w * w;
            }
            v[1] = v[4];
            if t == 0 {
                self.t1 = v;
            } else {
                self.t2 = v;
            }
        }
        // timbre blending (FUN_0088f310, combo +0x00)
        for i in 0..BANK_SIZE {
            match self.blend {
                1 => self.t2[i] = (self.t1[i] - self.t2[i]).max(0.0),
                2 => self.t2[i] = self.t2[i] * self.t1[i],
                3 => self.t2[i] = if self.t1[i] > self.t2[i] { self.t1[i] } else { self.t2[i] },
                4 => self.t2[i] = if self.t1[i] < self.t2[i] { self.t1[i] } else { self.t2[i] },
                _ => {}
            }
        }
        self.t2raw = self.t2; // (pluck blend: finished once the pluck table exists, without the local EQ)
        self.leq = self.local_eq(pd);
        if self.order[0] == 0 {
            for i in 0..BANK_SIZE {
                self.t1[i] *= self.leq[i];
                if self.blend != 5 {
                    self.t2[i] *= self.leq[i];
                }
            }
        }
        let c = curve_of(shp(pd, 1), 0.5);
        let ph = c.render(516, 0.0);
        self.phtab = [0.0; BANK_SIZE];
        for i in 0..516 {
            self.phtab[4 + i] = ph[i] as f64;
        }
        self.phtab[1] = self.phtab[4];
        self.phtab[2] = if sub0 != 0.0 { c.render(2, sub0 / 515.0 * c.length)[1] as f64 } else { self.phtab[4] };
        self.phtab[3] = if sub1 != 0.0 { c.render(2, sub1 / 515.0 * c.length)[1] as f64 } else { self.phtab[4] };
        self.phtab[0] = 0.0;
        for v in &mut self.phtab {
            *v += 1.0;
        }
    }

    fn build_clip_prot(&mut self, pd: &PartData) {
        // protection table (FUN_00889470): curve shp 5, trimmed on 0.0, squared from max(start, 1)
        let (v, _cst, _y0) = self.harm_curve(shp(pd, 5));
        let (st, e) = Self::trim8(&v, 0.0);
        self.prot_tab = v;
        for i in st.max(1)..e {
            self.prot_tab[i as usize] *= self.prot_tab[i as usize];
        }
        self.prot_end = e;
        self.prot_st = st;
        // clip table (FUN_00889750): curve shp 6, trimmed on float(mode == 0)
        let m = self.clip_mode;
        if !(0..=4).contains(&m) {
            self.clip_cnt = 0;
            self.fallbacks.push(format!("clip mode {m} (off)"));
            return;
        }
        const FAC: [f32; 5] = [4.0, 128.0, 32.0, 2.0, 2.0];
        let fac = FAC[m as usize];
        let recip = m == 1 || m == 2;
        let (v, cst, y0) = self.harm_curve(shp(pd, 6));
        let (st, e) = Self::trim8(&v, if m == 0 { 1.0 } else { 0.0 });
        self.clip_tab = v;
        for i in st..e {
            let idx = i as usize;
            let mut t = self.clip_tab[idx];
            if m == 0 && t == 1.0 {
                t = 3.4e38;
                self.clip_tab[idx] = t;
                continue;
            }
            let mut dd = (t * 2.0) as f64;
            dd = dd * dd * fac as f64;
            if recip {
                if dd <= ZTH {
                    dd = ZTH;
                }
                t = (1.0 / dd) as f32;
            } else {
                t = dd as f32;
            }
            self.clip_tab[idx] = t;
        }
        self.clip_st = st;
        self.clip_cnt = e - st;
        if !cst {
            self.clip_c = 0;
        } else if m == 0 && y0 == 1.0 {
            self.clip_c = 1;
        } else {
            let dd = ((y0 as f32) * 2.0) as f64;
            self.clip_c = 2;
            self.clip_const = (dd * dd * fac as f64) as f32;
        }
    }

    fn build_filter(&mut self, pd: &PartData, f: i32) {
        let o = 12 * f;
        let (code, rcode) = (pd.i(0x34 + 4 * f as usize), pd.i(0x3c + 4 * f as usize));
        let cur;
        let cur_ref = if code == 17 || code == 18 {
            cur = curve_of(shp(pd, (10 + code - 17) as usize), 0.0);
            Some(&cur)
        } else {
            None
        };
        let mut fl = Filt::default();
        fl.code = code;
        fl.rcode = rcode;
        match shape_table(code, cur_ref) {
            Some(t) => fl.tab = t,
            None => {
                fl.tab = Table::default();
                fl.tab.t = vec![1.0];
                fl.tab.flag = false;
                self.fallbacks.push(format!("filter shape {code} (off)"));
            }
        }
        let rc;
        let rc_ref = if rcode == 110 || rcode == 111 {
            rc = curve_of(shp(pd, (12 + rcode - 110) as usize), 0.5);
            Some(&rc)
        } else {
            None
        };
        fl.noise = rcode == 109;
        fl.has_rtab = false;
        if !fl.noise {
            match shape_table(rcode, rc_ref) {
                Some(t) => {
                    fl.rtab = t;
                    fl.has_rtab = true;
                }
                None => self.fallbacks.push(format!("resonance shape {rcode} (off)")),
            }
        }
        fl.mask = mask_table(&curve_of(shp(pd, (18 + f) as usize), 0.0));
        fl.rmask = mask_table(&curve_of(shp(pd, (20 + f) as usize), 0.0));
        let p = &self.p;
        fl.adapt_env = p[(51 + o) as usize] > 0;
        fl.hz = p[(53 + o) as usize] != 0;
        fl.w = f32d(p[(54 + o) as usize] as f64 * 0.004);
        let w_big = f32d(0.6666666666666666 / ((1.0 - fl.w) * LN2).exp());
        let a = f32d(w_big * fl.tab.e_l);
        let b = f32d(w_big * fl.tab.e_r);
        let (lo0, hi0) = (6.19802618f64, 14.1146927f64);
        fl.lo = f32d(lo0 - f32d(a - sgn(a) * a.min(1.0)));
        fl.hi = f32d(hi0 + f32d(b - sgn(b) * b.min(1.0)));
        fl.span = f32d(fl.hi - fl.lo);
        fl.span2 = f32d(fl.span * 2.0);
        fl.knob = f32d(fl.lo + f32d(f32d(p[(52 + o) as usize] as f64 * 0.0001220703125) * fl.span));
        fl.kt = f32d(p[(55 + o) as usize] as f64 * MILLI);
        fl.envamt = f32d(p[(56 + o) as usize] as f64 * MILLI);
        fl.r = p[(57 + o) as usize];
        fl.rhz = p[(58 + o) as usize] != 0;
        fl.rw = f32d(p[(59 + o) as usize] as f64 * 0.004);
        fl.rofs_oct = f32d(p[(60 + o) as usize] as f64 * 0.0008333333333333334);
        fl.rofs_f = f32d((fl.rofs_oct * LN2).exp());
        fl.radapt = p[(61 + o) as usize] >= 1;
        let s_big = if fl.has_rtab { fl.rtab.s } else { 1024.0 };
        if !fl.rhz {
            fl.k0 = if !fl.radapt { s_big } else { f32d(s_big * (0.057762265046662105f64 * -27.0).exp() * 440.0) };
        } else {
            fl.k0 = if !fl.radapt {
                f32d(s_big * 0.000375)
            } else {
                f32d(s_big * 0.000375 * (0.057762265046662105f64 * -15.0).exp() * 440.0)
            };
        }
        self.filt[f as usize] = fl;
    }

    fn build_image(&mut self, pd: &PartData, engine_rev: i32) {
        let d = parse_image(&pd.tail_bytes);
        if d.resynth && engine_rev >= 1 {
            // resynthesis needs FL's FlResampler, which is not in this crate: the
            // analysis is unavailable, so the part plays its timbres (as the C++
            // does when the sample cannot be found/read)
            self.fallbacks.push(format!(
                "resynthesis sample not found or unreadable ({}): the part plays its timbres",
                d.path
            ));
            return;
        } else if !d.usable {
            if !d.why.is_empty() {
                let w = d.why.clone();
                self.fallbacks.push(w);
            }
            return;
        }
        let mut im = Image::default();
        im.cols = d.cols;
        im.rows = d.rows;
        im.stride = d.stride;
        im.gain = d.gain.clone();
        im.freq = d.freq.clone();
        im.has_gain = !d.gain.is_empty();
        im.has_freq = !d.freq.is_empty();
        let mut why = String::new();
        if !im.loop_setup(&d, &mut why) {
            self.fallbacks.push(why);
            return;
        }
        // normalisation: 1 / sqrt(max over columns of Σ (amp_i/(i + 1))²), at least 2^-12
        if im.has_gain {
            let stride = im.stride as usize;
            let mut a = vec![0.0f32; stride];
            let mut best = 0.0f32;
            for c in 0..im.cols {
                im.pix2amp(&im.gain[c as usize * stride..(c as usize + 1) * stride].to_vec(), &mut a);
                let a2: Vec<f64> = (0..im.rows)
                    .map(|i| {
                        let w = 1.0f32 / (i + 1) as f32;
                        let x = a[i as usize] * w;
                        (x * x) as f64
                    })
                    .collect();
                let sm = pairwise_sum_f64(&a2) as f32;
                if sm > best {
                    best = sm;
                }
            }
            let mut x = (best as f64).sqrt() as f32;
            if x <= 0.000244140625 {
                x = 0.000244140625;
            }
            im.k38 = (1.0 / x as f64) as f32;
        }
        im.set_gain_scale((self.p[88] as f64 * 0.016 * LN2).exp() - 1.0);
        im.toff = self.p[83] as f64 * 9.5367431640625e-07;
        {
            let v = (self.p[82] as f64).abs() as f32 * 0.001;
            let d16 = v as f64 * v as f64;
            let d13 = (d16 * 2.0 * self.fs) / self.b as f64;
            im.sm_coef = if d13 > 0.0 { (-4.6051701859880918 / d13).exp() as f32 } else { 0.0 };
            if self.p[82] == 0 {
                im.sm_thr = 0.0;
            } else if self.p[82] < 0 {
                im.sm_thr = 2147483648.0;
            } else {
                im.sm_thr = ((d16 * 250.0) / (im.cols as f64).max(5.960464477539063e-08)) as f32;
            }
        }
        im.speed = self.p[84] as f64 * 0.0001 * (self.p[85] as f64 * 0.0001 * LN2).exp()
            * (self.b as f64 / (im.ms_col * 0.001 * self.fs));
        im.interp_gain = self.p[87];
        im.interp_freq = self.p[91];
        im.fmode = self.p[90];
        im.gmix = (self.p[89] as f32) * 0.001;
        im.fmix = (self.p[94] as f32) * 0.001;
        {
            let mut sc = (self.p[92] as f32 * 0.001) as f64;
            if im.fmode == 0 {
                sc *= LN2;
            } else if im.fmode == 2 {
                sc = ((sc as f32 + 2.0) * 32.0).max(0.0) as f64;
            } else if im.fmode == 3 {
                sc = (sc + 2.0) * 0.125;
            }
            im.k174 = sc as f32; // × object +0x104 (1.0 without resynthesis planes)
        }
        {
            // "Image formant mutation" curve per partial → positions (i + 1)·2^(−2v)
            let c = curve_of(shp(pd, 9), 0.5);
            let flat = c.y.iter().all(|&y| y as f32 == 0.5);
            if !flat {
                let xs = harmonic_positions(c.length);
                let r = c.render_at(&xs);
                let mut v = [0.0f32; BANK_SIZE];
                v[..r.len()].copy_from_slice(&r);
                for i in 0..BANK_SIZE {
                    im.t78[i] = ((i + 1) as f64 * (((v[i] * -2.0f32) as f64) * LN2).exp()) as f32;
                }
                im.has_t78 = true;
            }
        }
        {
            // image freq local mask (curve 25) per partial, trimmed on 1.0 (516 entries)
            let c = curve_of(shp(pd, 25), 0.0);
            let mut mv = [0.0f32; BANK_SIZE];
            if c.constant() {
                mv[..516].fill(c.y[0] as f32);
            } else {
                let xs = harmonic_positions(c.length);
                let r = c.render_at(&xs);
                mv[..r.len()].copy_from_slice(&r);
            }
            let mut arr516 = [0.0f32; 516];
            arr516.copy_from_slice(&mv[..516]);
            let one = 1.0f32;
            let mut k2 = 0usize;
            while k2 < 516 && arr516[k2].to_bits() == one.to_bits() {
                k2 += 1;
            }
            let st = (((k2 as i32 - 7).max(0) + 7) & !7) as usize;
            let mut e = 516usize;
            while e > st && arr516[e - 1].to_bits() == one.to_bits() {
                e -= 1;
            }
            let e = ((e + 7) & !7).min(516);
            im.fmask = mv;
            im.fmask_st = st as i32;
            im.fmask_n = (e - st) as i32;
        }
        if im.has_freq && im.has_gain && im.rows >= 16 {
            im.pitch_track();
        }
        self.img = Some(im);
    }

    /// Build the derived part (C++ `Part::build`).
    pub fn build(&mut self, pd: &PartData, s: &StateData, index: i32, rate: f64, block: i32, bpm: f64, precision: i32, engine_rev: i32) {
        self.k = index;
        self.fs = rate;
        self.b = block;
        self.prec = precision;
        self.p = pd.p;
        self.enabled = pd.misc[0x44] != 0;
        self.blend = pd.i(0x00);
        self.glide_v = pd.i(0x08);
        self.submode = pd.i(0x18);
        self.pmode = pd.i(0x1c);
        self.order = pd.order;
        let env_rate = 2.0 * block as f64 / rate;
        let tempo_rate = block as f64 * (1.0 / rate) * bpm * 0.016666666666666666;
        self.arts = (0..43).map(|_| Art::default()).collect();
        self.max_map_rand_art = -1;
        self.any_env_global = false;
        for i in 0..43usize {
            let mut a = Art::default();
            if i < pd.arts.len() {
                a.build(i as i32, &pd.arts[i], env_rate, tempo_rate);
            }
            let v = self.p[343 + i];
            if v < 1001 {
                let nn = (rate * ((v as f64 * 0.009 * LN2).exp() - 1.0)) / (block as f64 * 51.1);
                a.smooth = if nn > 0.0 { f32d((LN001 / nn).exp()) } else { 0.0 };
            } else {
                a.smooth = 1.0;
            }
            if a.has_map_rand {
                self.max_map_rand_art = self.max_map_rand_art.max(i as i32);
            }
            self.any_env_global = self.any_env_global || a.env_global;
            self.arts[i] = a;
        }
        let p43 = if self.p[43] != 0 { self.p[43] } else { 1 };
        self.d = self.p[42] as f64 / (p43 as f64 * 10000.0);
        if !(self.d > 0.0) {
            self.d = 1.0;
        }
        self.ratio = [0.0; BANK_SIZE];
        if self.pmode >= 1 {
            for i in 0..516 {
                self.ratio[4 + i] = 1.0 + i as f64 * self.d;
            }
        } else {
            let qd = (self.d * 0.125).exp2();
            let mut v = 1.0;
            for i in 0..516 {
                self.ratio[4 + i] = v;
                v *= qd;
            }
        }
        if self.submode == 0 {
            self.ratio[2] = self.d * 0.5 + 1.0;
            self.ratio[3] = self.d * 1.5 + 1.0;
        } else {
            self.ratio[2] = 0.25;
            self.ratio[3] = 0.125;
        }
        self.ratio[1] = 0.5;
        self.ratio[0] = 0.0;
        self.build_timbre(pd);
        let (geq, fmax) = global_eq(&curve_of(shp(pd, 17), 0.0), pd.fl(0x30));
        self.geq_t = geq;
        let neglog2d = f32d(-(self.d.ln() * 1.4426950408889634));
        if self.pmode == 0 {
            self.l2fmax = f32d(fmax.ln() * 1.4426950408889634);
            self.k19c = f32d((neglog2d * LN2).exp() * 8.0);
        }
        self.fmax = f32d(fmax * (((0.0625f32 as f64) + f32d(neglog2d)) * LN2).exp());
        let g = &s.g;
        self.main = g3(g[11] as f64 * 0.001);
        self.abmix = g[10];
        self.main_lfo = f32d(g[15] as f64 * MILLI);
        self.modx = f32d(g[0] as f64 * 0.001953125);
        self.mody = f32d(g[1] as f64 * 0.001953125);
        apply_xyz_coef(self, s, rate, block);
        self.modz = f32d(g[2] as f64 * 0.001953125);
        {
            let pdv = self.p[2];
            let sec = if pdv >= 0 {
                ((pdv as f64 * 0.3125) / (bpm as f32 as f64)) as f32
            } else {
                (((pdv as f64 * -0.020833333333333332 * LN2).exp() - 1.0) * 0.00392156862745098) as f32
            };
            self.delay_smp = sec * (rate as i32 as f32);
        }
        {
            self.fade_in.clear();
            let v = pd.i(0x04);
            if v != 0 {
                let x = ((v as f32) * 0.001) as f64;
                let ms = x * x * 25.0;
                let n = ((ms * 0.001 * (rate as i32 as f64)).round_ties_even() as i32).max(1);
                let w = (1.0 / ((n + 1) as f64) * PI) as f32;
                self.fade_in = (0..n)
                    .map(|i| {
                        let c = (((n - i) as f32 * w) as f64).cos() as f32;
                        ((c as f64 + 1.0) * 0.5) as f32
                    })
                    .collect();
            }
        }
        self.misc47 = pd.i(0x47);
        {
            let x = f32d((self.glide_v as f64).abs() * MILLI);
            let gv = if x == 1.0 { 1.0 } else { f32d(((x * f32d(7.0f64.ln())).exp() - 1.0) * f32d(1.0 / 6.0)) };
            let n = (f32d(gv * 25.0) * 0.001 * rate).max(1.0);
            self.glide = f32d((LN001 / n).exp());
            self.glide_hz = if self.glide_v < 1 { 0.0 } else { f32d(LN001 / (n * (0.057762265046662105f64 * 3.0).exp() * 308.0)) };
        }
        self.mainpitch = g[14] as f64;
        let p41 = if self.p[41] != 0 { self.p[41] } else { 1 };
        let pr = if self.p[40] > 0 { self.p[40] as f64 / (p41 as f64 * 10000.0) } else { 1.0 };
        self.pitch = f32d(self.mainpitch + (pr.ln() * 1.4426950408889634 * 1200.0 - 1200.0));
        self.part30 = pr.ln() * 1.4426950408889634 * 1200.0 - 1200.0;
        self.phase0 = f32d(self.p[0] as f64 * MILLI);
        {
            let x1 = f32d(self.p[1] as f64 * MILLI);
            self.phrand = f32d(f32d(x1 * x1) * sgn(self.p[1] as f64));
        }
        {
            let a = f32d(self.p[62] as f64 * 0.0009765625625) as f32;
            self.subg = [
                a * a,
                f32d(self.p[5] as f64 * f32d(1.0 / 1024.0)) as f32,
                f32d(self.p[6] as f64 * f32d(1.0 / 1024.0)) as f32,
                f32d(self.p[7] as f64 * f32d(1.0 / 1024.0)) as f32,
            ];
        }
        self.gain12 = g3(self.p[12] as f64 * 0.001);
        self.tmix = f32d(self.p[4] as f64 * MILLI);
        self.fx = f32d(self.p[10] as f64 * MILLI);
        self.mix12 = f32d(self.p[74] as f64 * MILLI);
        self.pitchamt = f32d(self.p[44] as f64 * 2.0);
        self.blur_on = pd.misc[0x46] != 0;
        let tbcoef = |v: i32, fs: f64, b: i32| -> f32 {
            let nn = (((v as f32 * 0.01) as f64 * LN2).exp() - 1.0) * 0.001 * fs / b as f64;
            if !(nn > 0.0) { 0.0 } else { (-4.6051701859880918 / nn).exp() as f32 }
        };
        self.tb_a = tbcoef(self.p[21], rate, block);
        self.tb_d = tbcoef(self.p[22], rate, block);
        {
            let x8 = (self.p[8] as f32) * 0.0009765625;
            // C++: (float)((exp((double)(x8 * 2.39789534f)) - 1.0) * (double)0.1f)
            self.prot_amt = if x8 == 1.0 {
                1.0
            } else {
                ((((x8 * 2.39789534f32) as f64).exp() - 1.0) * (0.1f32 as f64)) as f32
            };
        }
        self.lvl248 = (self.p[9] as f32) * 0.0009765625;
        self.blur_mix = ((self.p[20] as i64 * self.p[20] as i64) as f64 * 1e-06) as f32;
        for side in 0..2 {
            let q = self.p[24 + side];
            self.blur_shape[side] = if q < 1 {
                [0.0, 0.0]
            } else {
                let e = ((q as f32 * 0.001) as f64 * 1000001.0f64.ln()).exp() - 1.0;
                [((e as f32 as f64) + 1.0).ln() as f32, (1.0 / (e as f32 as f64)) as f32]
            };
        }
        {
            // blur mask (FUN_0088a1f0): curve shp 24 sampled per partial index, squared; all-1.0 → no mask
            let c = curve_of(shp(pd, 24), 0.0);
            let mut mv = [0.0f32; 516];
            if c.constant() {
                mv.fill(c.y[0] as f32);
            } else {
                let xs = harmonic_positions(c.length);
                let r = c.render_at(&xs);
                mv[..r.len()].copy_from_slice(&r);
            }
            self.has_blur_mask = mv.iter().any(|&v| v != 1.0);
            self.blur_mask = [0.0; BANK_SIZE];
            for i in 0..516 {
                self.blur_mask[i] = if mv[i] != 1.0 { mv[i] * mv[i] } else { mv[i] };
            }
        }
        self.clip_mode = pd.i(0x14);
        self.autog = (((self.p[13] as f32) * 0.001) * (self.p[13] as f32)) * 0.001;
        self.build_clip_prot(pd);
        {
            let c = curve_of(shp(pd, 8), 0.0);
            let flat = c.y.iter().all(|&y| y as f32 == 0.5);
            self.has_uni_tab = !flat;
            if self.has_uni_tab {
                let (v, _cst, _y0) = self.harm_curve(shp(pd, 8));
                for i in 0..BANK_SIZE {
                    let w2 = v[i] * 2.0;
                    self.uni_tab[i] = w2 * w2;
                }
            }
        }
        for f in 0..2 {
            self.build_filter(pd, f);
        }
        self.nuni = self.p[34].clamp(1, 9);
        self.unitype = self.p[35];
        self.uni_gain = if self.nuni < 2 {
            1.0
        } else {
            f32d(1.0 - f32d(((f32d(1.0 - f32d(1.0 / self.nuni as f64)) * 3.0f64.ln()).exp() - 1.0) * 0.5))
        };
        self.uni_ph = f32d(self.p[39] as f64 * MILLI);
        self.uni_inv = self.p[36] > 0;
        self.uni_pan = if self.p[37] < 0xc1 {
            f32d(self.p[37] as f64 * 0.005208333333333333)
        } else {
            f32d((self.p[37] - 0xc0) as f64 * 0.046875 + 1.0)
        };
        self.uni_s = f32d(f32d((((self.p[38] as f32) * 0.00390625) as f64 * 41.0f64.ln()).exp() - 1.0) * 1.875);
        self.uni_table();
        {
            let pt = if self.p[49] < 0 {
                (rate * ((self.p[49] as f64 * -0.015625 * LN2).exp() - 1.0)) / (block as f64 * 42.0)
            } else {
                ((rate * self.p[49] as f64) * 0.3125) / (bpm * block as f64)
            };
            self.porta_t = f32d(if self.p[47] != 0 { pt } else { -pt });
            self.porta_var = self.p[48] != 0;
            self.porta_lim = self.p[50];
        }
        self.trem_d = f32d(self.p[17] as f64 * MILLI);
        self.trem_rate = f32d(((6.0 - self.p[18] as f64 * 0.001) * LN2).exp() * (1.0 / rate));
        {
            let mut g19 = self.p[19] as f64 * 0.001;
            if g19.abs() >= 1.0 {
                g19 -= g19.trunc();
            }
            self.trem_gap = f32d(f32d(g19) * PI);
        }
        self.vib_depth = f32d(self.p[45] as f64 * 0.1);
        self.vib_rate = f32d((((3.0 - f32d(self.p[46] as f64 * MILLI)) * LN2)).exp() * (1.0 / rate));
        {
            // harmonic randomness (FUN_008895a0): curve 0x2f rendered like a timbre, centre 0.5, trimmed on 0, × 8 ln 2
            let c = curve_of(shp(pd, 4), 0.5);
            let (sub0, sub1) = self.sub_positions();
            let mut hv = [0.0f32; BANK_SIZE];
            let r = c.render(516, 0.0);
            hv[4..4 + r.len()].copy_from_slice(&r);
            hv[2] = if sub0 != 0.0 { c.render(2, sub0 / 515.0 * c.length)[1] } else { hv[4] };
            hv[3] = if sub1 != 0.0 { c.render(2, sub1 / 515.0 * c.length)[1] } else { hv[4] };
            hv[1] = hv[4];
            hv[0] = 0.0;
            let (st, e) = Self::trim8(&hv, 0.0);
            self.hr_st = st;
            self.hr_cnt = (e - st).max(0);
            let k8 = (LN2 * 8.0) as f32;
            for i in 0..self.hr_cnt as usize {
                hv[i] *= k8;
            }
            self.hr_tab = hv;
        }
        // module chain (FUN_008737e0)
        self.chain_len = 0;
        let order = self.order;
        for &c in &order {
            let m = if c == 0 && order[0] != 0 {
                Some(Module::Leq)
            } else if c == 1 {
                Some(Module::Prism)
            } else if c == 2 && self.hr_cnt > 0 {
                Some(Module::Hrand)
            } else if c == 3 {
                Some(Module::Harmonizer)
            } else if c == 4 || c == 5 {
                Some(Module::Filter)
            } else if c == 6 {
                Some(Module::Phaser)
            } else if c == 7 && pd.misc[0x46] == 0 {
                Some(Module::Pluck)
            } else if c == 8 {
                Some(Module::Blur)
            } else if c == 9 && self.prot_end - self.prot_st > 0 {
                Some(Module::Prot)
            } else if c == 10 && self.clip_cnt > 0 {
                Some(Module::Clip)
            } else if c == 11 {
                Some(Module::Volume)
            } else {
                None
            };
            if let Some(m) = m {
                self.chain[self.chain_len as usize] = m;
                self.chain_len += 1;
            }
        }
        if self.chain_len > 0 && self.chain[(self.chain_len - 1) as usize] == Module::Volume {
            self.chain_len -= 1;
        }
        let i4 = self.order.iter().position(|&c| c == 4).map(|i| i as i32).unwrap_or(12);
        let i5 = self.order.iter().position(|&c| c == 5).map(|i| i as i32).unwrap_or(12);
        self.first_f = if i4 < i5 { 0 } else { 1 };
        self.b69 = false;
        for &c in &self.order {
            if c == 0 && self.order[0] != 0 {
                self.b69 = true;
            }
            if c == 3 {
                self.b69 = false;
            }
        }
        self.hz_s = f32d((((self.p[29] as f32) * 0.00390625) as f64 * LN2).exp() * 1.3310003559094952);
        self.hz_w = f32d(self.p[28] as f64 * MILLI);
        self.ph_code = pd.i(0x28);
        if self.p[76] > 0 {
            self.ph_on = true;
            if self.ph_code == 209 || self.ph_code == 210 {
                if self.ph_code == 209 {
                    self.ph_tab = curve_of(shp(pd, 15), 0.5).render(1024, 0.0);
                    for v in &mut self.ph_tab {
                        *v *= 2.0;
                    }
                } else {
                    self.ph_tab = curve_of(shp(pd, 15), 0.0).render(1024, 0.0);
                    let mut sq = vec![0.0f64; 1024];
                    for i in 0..1024 {
                        self.ph_tab[i] *= self.ph_tab[i];
                        sq[i] = self.ph_tab[i] as f64 * self.ph_tab[i] as f64;
                    }
                    let rms = (pairwise_sum_f64(&sq) / 1024.0).sqrt();
                    if rms > 0.0 {
                        let kk = (1.0 / rms) as f32;
                        for v in &mut self.ph_tab {
                            *v *= kk;
                        }
                    }
                }
                self.ph_f18 = 1024.0;
                self.ph_f1c = 1024.0;
            } else if phaser_info(self.ph_code).n > 0 {
                self.ph_tab = phaser_table(self.ph_code);
                self.ph_f18 = phaser_info(self.ph_code).f18;
                self.ph_f1c = phaser_info(self.ph_code).f1c;
            } else {
                self.ph_on = false;
                self.fallbacks.push(format!("phaser type {} (off)", self.ph_code));
            }
            self.ph_mask = mask_table(&curve_of(shp(pd, 22), 0.0));
        }
        self.ph_w = f32d(self.p[78] as f64 * 0.0001);
        {
            let tpo = ((bpm as f32) / ((rate * 3840.0) as f32)) as f64;
            self.ph_rate = sgn(self.p[80] as f64) * (((self.p[80] as f64).abs() as f32 * 0.001) as f64 * LN2).exp() * tpo;
        }
        self.prism_k = f32d(self.p[26] as f64 * MILLI);
        self.prism_mul = pd.i(0x0c);
        self.prism_lvl = pd.i(0x10);
        {
            let c = curve_of(shp(pd, 7), 0.5);
            let (sub0, _sub1) = self.sub_positions();
            self.prism_tab = [0.0; BANK_SIZE];
            if c.constant() {
                self.prism_const = f32d(f32d(c.y[0] - 0.5) * 2.0);
                self.prism_tab.fill((c.y[0] as f32 as f64) - 0.5);
            } else {
                self.prism_const = -1.0;
                let xs = harmonic_positions(c.length);
                let r = c.render_at(&xs);
                for i in 0..516 {
                    self.prism_tab[4 + i] = r[i] as f64;
                }
                self.prism_tab[1] = self.prism_tab[4];
                let l = c.length / 9.0;
                self.prism_tab[2] = c.value_at((sub0 + 1.0).log2() * l);
                self.prism_tab[3] = c.value_at((sub0 + 1.0).log2() * l); // FUN_008890d0 reads the Sub 3 position for both
            }
            self.prism_tab[0] = 0.0;
            for v in &mut self.prism_tab {
                *v *= 2.0;
            }
            if self.prism_mul > 0 && self.prism_lvl == 0 {
                for v in &mut self.prism_tab {
                    *v += 1.0;
                }
            }
        }
        {
            let c = curve_of(shp(pd, 14), 0.0);
            let mut pv = [0.0f32; BANK_SIZE];
            if c.constant() {
                pv.fill(c.y[0] as f32);
            } else {
                let xs = harmonic_positions(c.length);
                let r = c.render_at(&xs);
                pv[4..4 + r.len()].copy_from_slice(&r);
                pv[1] = pv[4];
                let l = c.length / 9.0;
                let (sub0, sub1) = self.sub_positions();
                pv[2] = c.value_at((sub0 + 1.0).log2() * l) as f32;
                pv[3] = c.value_at((sub1 + 1.0).log2() * l) as f32;
            }
            pv[0] = 1.0;
            self.pk_tab[0] = 1.0;
            for i in 1..BANK_SIZE {
                // C++: 1 / exp(f32(f32(pv[i] - 1) * 16) * ln2)
                self.pk_tab[i] = (1.0 / ((f32d(f32d(pv[i] as f64 - 1.0) * 16.0)) * LN2).exp()) as f32;
            }
            self.pk_base = LN001 * block as f64 / rate;
            // the DLL's own table holds the reciprocal 2^((v − 1)·16); the pluck blend (mode 5) multiplies timbre 2 by it
            self.pk_tab_dll[0] = 1.0;
            for i in 1..BANK_SIZE {
                self.pk_tab_dll[i] = ((f32d(f32d(pv[i] as f64 - 1.0) * 16.0)) * LN2).exp() as f32;
            }
            if self.blend == 5 {
                let lo = (LN2 * -16.0).exp() as f32;
                for i in 0..BANK_SIZE {
                    self.t2[i] = (self.t2raw[i] * self.pk_tab_dll[i]).max(lo);
                }
            }
        }
        {
            let dc = curve_of(shp(pd, 16), 0.0);
            let dv = dc.render(9, dc.length / 8.0);
            for i in 0..9 {
                let w2 = dv[i] * 2.0;
                self.hz_dist[i] = if w2 == 1.0 {
                    1.0
                } else {
                    f32d((((w2 as f64) * 1.0986123085021973).exp() - 1.0) * 0.5)
                };
            }
        }
        {
            // harmonizer local mask (FUN_0088a0c0, part +0x610): curve per partial, squared where not 1
            let c = curve_of(shp(pd, 23), 0.0);
            let mut mv = [0.0f32; 516];
            if c.constant() {
                mv.fill(c.y[0] as f32);
            } else {
                let xs = harmonic_positions(c.length);
                let r = c.render_at(&xs);
                mv[..r.len()].copy_from_slice(&r);
            }
            self.has_hm_mask = mv.iter().any(|&x| x != 1.0);
            self.hm_mask = [0.0; BANK_SIZE];
            for i in 0..516 {
                self.hm_mask[i] = if mv[i] != 1.0 { mv[i] * mv[i] } else { mv[i] };
            }
        }
        if self.blend > 5 {
            self.fallbacks.push(format!("timbre blend mode {} (played as mode 0)", self.blend));
        }
        if pd.tail >= 4 + 0x2c {
            self.build_image(pd, engine_rev);
        }
        if self.img.as_ref().is_some_and(|im| im.resynth) {
            // unreachable without resynthesis planes (build_image never sets one)
            let p41 = if self.p[41] != 0 { self.p[41] } else { 1 };
            let pr = if self.p[40] > 0 { self.p[40] as f64 / (p41 as f64 * 10000.0) } else { 1.0 };
            let k148 = self.img.as_ref().map(|im| im.k148).unwrap_or(0.0);
            self.part30 = pr.ln() * 1.4426950408889634 * 1200.0 + k148;
            self.pitch = f32d(self.mainpitch + self.part30);
            self.rs164 = (((176.0 / block as f64)).round_ties_even() as i64).max(1) as i32;
            self.rs168 = block * self.rs164;
            self.rs190 = 1.0 / self.rs168 as f64;
            let a = ((self.p[86] as f32) * 0.001).abs();
            self.sharp = a * a;
            self.rs170 = if self.p[86] == 0 { 0 } else if self.p[86] < 0 { -1 } else { 1 };
            let ms_col = self.img.as_ref().map(|im| im.ms_col).unwrap_or(1.0);
            self.rs15c = (1.0 / (block as f64 / (ms_col * 0.001 * rate))) as f32;
            self.rs10e0 = (block as f64 * 0.0005) as f32;
        }
    }
}

fn apply_xyz_coef(p: &mut Part, s: &StateData, fs: f64, b: i32) {
    // X/Y/Z smoothed per control block (FUN_008826b0), 100 ms; off when global misc +0x39 is 0
    p.xyz_c = if s.gmisc[0x39] != 0 {
        (-4.6051701859880918 / ((fs * 0.1) / b as f64)).exp() as f32
    } else {
        0.0
    };
}

// ---------------------------------------------------------------------------------------------------------------
// Plugin-level patch: both parts plus the global settings

#[derive(Debug, Clone)]
pub struct Patch {
    pub fs: f64,
    pub bpm: f64,
    pub fclamp: f64,
    pub coef: f64,
    pub master_target: f64,
    pub b: i32,
    pub prec: i32,
    pub mono_mode: i32,
    pub vrmode: i32,
    pub maxrk: i32,
    pub e8: i32,
    pub legato: bool,
    pub porta: bool,
    pub porta_vel: bool,
    pub arp_any: bool,
    pub arp_desc: bool,
    pub leg_lim: f64,
    pub kfade: f32,
    pub parts: [Part; 2],
    pub present: [bool; 2],
    pub act: [i32; 2],
    pub act_count: i32,
    pub declick: Vec<f32>,
    pub fallbacks: Vec<String>,
    /// the prepared effects rack (C++ `Patch::rack`, a shared `FxHook`):
    /// present only when at least one unit is on
    pub rack: Option<std::sync::Arc<std::sync::Mutex<crate::harmless_fx::HarmorRack>>>,
}

impl Default for Patch {
    fn default() -> Self {
        Self {
            fs: 44100.0, bpm: 120.0, fclamp: 0.0, coef: 0.0, master_target: 1.0,
            b: 88, prec: 0, mono_mode: 0, vrmode: 0, maxrk: 0, e8: 0,
            legato: false, porta: false, porta_vel: false,
            arp_any: false, arp_desc: false,
            leg_lim: 2147483647.0,
            kfade: 0.0,
            parts: [Part::default(), Part::default()],
            present: [false; 2],
            act: [0; 2],
            act_count: 0,
            declick: Vec::new(),
            fallbacks: Vec::new(),
            rack: None,
        }
    }
}

/// FL's automation of the listed parameters, as FL's ProcessParam stores them
/// (round 190pr): Mod X/Y/Z = raw/512; a filter's frequency knob =
/// lo + raw/8192 · span. In place.
pub fn apply_fl_param(patch: &mut Patch, k: i32, raw: i32) {
    if (772..=774).contains(&k) {
        let v = f32d(raw as f64 * 0.001953125);
        for part in &mut patch.parts {
            match k {
                772 => part.modx = v,
                773 => part.mody = v,
                _ => part.modz = v,
            }
        }
        return;
    }
    if k < 0 || k >= 772 || (k % 386 != 52 && k % 386 != 64) {
        return;
    }
    let part = (k / 386) as usize;
    let f = if k % 386 == 52 { 0 } else { 1 };
    let fl = &mut patch.parts[part].filt[f];
    fl.knob = (fl.lo + raw as f64 * 0.0001220703125 * fl.span) as f32 as f64;
}

/// Build the plugin patch from a parsed state (C++ `buildPatch` with an
/// empty compressor state: `engine_rev` is the channel's revision, 1 by
/// default). A compressor preset therefore reads as not available, exactly
/// as the C++ does with an empty compressor state.
pub fn build_patch(s: &StateData, fs: f64, bpm: f64, engine_rev: i32) -> Patch {
    build_patch_with_comp(s, fs, bpm, engine_rev, &[])
}

/// `buildPatch` with the channel's compressor state (the Maximus preset
/// bytes the rack loads when global misc +52 selects one, with globals
/// 49–52 written into its parameters 5, 8, 21 and 34 first).
pub fn build_patch_with_comp(s: &StateData, fs: f64, bpm: f64, engine_rev: i32, comp_state: &[u8]) -> Patch {
    let mut patch = Patch { fs, bpm, ..Patch::default() };
    let cr = s.gi(24);
    patch.b = ((rndi(cr as f64 * 0.01 * 0.001 * fs * 0.25) as i32) * 4).max(4);
    patch.prec = s.gi(28);
    patch.fclamp = f32d(1048576.0 / fs);
    for k in 0..2 {
        if s.parts[k].present {
            patch.present[k] = true;
            patch.parts[k].build(&s.parts[k], s, k as i32, fs, patch.b, bpm, patch.prec, engine_rev);
        }
    }
    let both = patch.present[0] && patch.present[1] && patch.parts[0].enabled && patch.parts[1].enabled;
    for k in 0..2 {
        if !patch.present[k] {
            continue;
        }
        let (mut mk, gain) = {
            let p = &patch.parts[k];
            let mut mk = 0.5f64;
            if both {
                let mut m = f32d(p.abmix as f64 * MILLI);
                m = if p.k == 0 { m } else { f32d(1.0 - m) };
                mk = f32d(f32d((m * 1.5707963267948966).cos().clamp(0.0, 1.0)) * 0.5625);
            }
            let x = f32d((p.p[11] as f64).abs() * MILLI);
            let gp = if x == 1.0 { 1.0 } else { f32d(((x * f32d(3.0f64.ln())).exp() - 1.0) * 0.5) };
            let gain = f32d(f32d(f32d(mk * p.main) * gp) * sgn(p.p[11] as f64));
            (mk, gain)
        };
        let _ = &mut mk;
        patch.parts[k].gain = gain;
        if patch.parts[k].enabled {
            patch.act[patch.act_count as usize] = k as i32;
            patch.act_count += 1;
            for f in &patch.parts[k].fallbacks.clone() {
                patch.fallbacks.push(format!("{}: {f}", if k == 0 { "part A" } else { "part B" }));
            }
        }
    }
    let mut maxrk = -1i32;
    for k in 0..2 {
        if patch.present[k] {
            maxrk = maxrk.max(patch.parts[k].max_map_rand_art);
        }
    }
    patch.maxrk = maxrk.max(0);
    patch.coef = f32d((LN001 / (0.015 * fs)).exp());
    {
        let x = ((s.g[12] as f32) * 0.001) as f64;
        patch.master_target = if x == 1.0 {
            1.0
        } else {
            f32d((((x as f32 * 1.09861231f32) as f64).exp() - 1.0) * (0.5f32 as f64))
        };
    }
    let nr = (rndi(10.0 * 0.001 * fs) as i32).max(1);
    patch.declick = (1..=nr)
        .map(|i| {
            let w = (i as f32 * (PI / (nr + 1) as f64) as f32) as f64;
            ((1.0 + w.cos()) * 0.5) as f32
        })
        .collect();
    patch.e8 = rndi(fs * 0.1) as i32;
    patch.kfade = (1.0 / (patch.e8 + 1) as f64) as f32;
    patch.legato = s.g[4] > 0;
    patch.porta = s.g[5] > 0;
    patch.porta_vel = s.g[6] >= 1;
    patch.mono_mode = s.gi(8);
    patch.vrmode = s.gi(12);
    patch.leg_lim = if s.g[3] > 0 { s.g[3] as f64 } else { 2147483647.0 };
    patch.arp_desc = s.g[16] != 0;
    for k in 0..2 {
        if patch.present[k] {
            for i in 0..31 {
                let a = &patch.parts[k].arts[i];
                patch.arp_any = patch.arp_any || (a.has_env && a.env.arp_on) || (a.lfo_on && a.lfo_env.arp_on);
            }
        }
    }
    // the effects rack (REA_rodada38): distortion, chorus, delay, reverb,
    // compressor in the state's order; kept only when a unit is on
    {
        use crate::harmless_fx::{make_maximus_preset, with_maximus_params, HarmorRack, HarmorRackSettings};
        let mut rs = HarmorRackSettings {
            g: s.g,
            order: s.order,
            distortion: s.gi(48),
            precision: patch.prec,
            fs,
            bpm,
            comp: None,
            comp_mix: 1000,
        };
        if s.gi(52) > 0 {
            if !comp_state.is_empty() {
                rs.comp = make_maximus_preset(&with_maximus_params(
                    comp_state.to_vec(),
                    &[(5, s.g[49]), (8, s.g[50]), (21, s.g[51]), (34, s.g[52])],
                ));
            }
            rs.comp_mix = s.g[49];
            if rs.comp.is_none() {
                patch.fallbacks.push(format!("compressor preset {} not available (off)", s.gi(52)));
            }
        }
        let mut rack = HarmorRack::new();
        rack.prepare(&rs);
        if rack.enabled() {
            patch.rack = Some(std::sync::Arc::new(std::sync::Mutex::new(rack)));
        }
    }
    patch
}

/// The fallback report for a saved state (C++ `harmorFallbacks` at the
/// default engine revision, without a compressor state or resynthesis
/// planes). "state not usable" when the state cannot be read.
pub fn harmor_fallbacks(state: &[u8]) -> Vec<String> {
    match parse_harmor_state(state) {
        None => vec!["state not usable".to_string()],
        Some(s) => build_patch(&s, 44100.0, 120.0, 1).fallbacks,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::harmor::{ArtData, CurveData, Point};

    fn set_i32(b: &mut [u8], off: usize, v: i32) {
        b[off..off + 4].copy_from_slice(&v.to_le_bytes());
    }

    fn const_curve(y: f64) -> CurveData {
        CurveData {
            pts: vec![
                Point { dx: 0.0, y, tension: 0.0, mode: 0, arp: 0 },
                Point { dx: 1.0, y, tension: 0.0, mode: 0, arp: 0 },
            ],
            ..CurveData::default()
        }
    }

    fn base_state() -> StateData {
        let mut s = StateData::default();
        s.version = 16;
        set_i32(&mut s.gmisc, 24, 200); // GI(24): control-rate divisor → B = 88 at 44.1 kHz
        s.g[11] = 1000; // main = g3(1) = 1
        for pi in 0..2 {
            let pd = &mut s.parts[pi];
            pd.present = pi == 0;
            pd.arts = (0..43).map(|_| ArtData::default()).collect();
            pd.shp = (0..26).map(|_| const_curve(0.5)).collect();
            pd.shp[3] = const_curve(0.25); // timbre 2
            pd.shp[4] = const_curve(0.5); // harmonic randomness: silent (flat at its 0.5 centre)
            pd.shp[23] = const_curve(1.0); // harmonizer mask: flat
            pd.shp[24] = const_curve(1.0); // blur mask: flat
            set_i32(&mut pd.misc, 0x44, 1); // enabled
            set_i32(&mut pd.misc, 0x3c, 109); // resonance 1: noise (no shape needed)
            set_i32(&mut pd.misc, 0x40, 109); // resonance 2: noise
        }
        s.parts[1].present = false;
        s
    }

    #[test]
    fn shape_and_phaser_tables_match_the_cpp_laws() {
        let t0 = shape_table(0, None).unwrap();
        assert_eq!(t0.t[0], 1.0); // dbOf2(0)·(1−0)
        assert_eq!(t0.e_l, 1.0);
        assert_eq!(t0.e_r, 0.0);
        assert!(shape_table(999, None).is_none());
        assert!(shape_table(109, None).is_none()); // noise resonance has no table
        assert!(shape_table(17, None).is_none()); // custom shapes need their curve
        let t100 = shape_table(100, None).unwrap();
        assert_eq!(t100.o, 511.5);
        assert_eq!(t100.e_r, 0.0);
        // phaser info (C++ phaserInfo)
        assert_eq!(phaser_info(200), PhaserInfo { n: 1024, f18: 1024.0, f1c: 1024.0 });
        assert_eq!(phaser_info(207), PhaserInfo { n: 2048, f18: 2048.0, f1c: 512.0 });
        assert_eq!(phaser_info(999).n, 0);
        // phaser table 202: sin(i·π/N), RMS-normalised to RMS 1
        let pt = phaser_table(202);
        assert_eq!(pt.len(), 1024);
        let ms = pt.iter().map(|v| (*v as f64) * (*v as f64)).sum::<f64>() / 1024.0;
        assert!((ms.sqrt() - 1.0).abs() < 1e-3, "rms {ms}");
        assert!(phaser_table(999).is_empty());
        // mask of a constant 0.5 curve: squared to 0.25, trimmed to one entry
        let mc = curve_of(&const_curve(0.5), 0.0);
        let mt = mask_table(&mc);
        assert_eq!(mt.t, vec![0.25]);
        // global EQ of a constant curve: finite fmax near the top of its range
        let (_gt, fmax) = global_eq(&mc, 1.0);
        assert!(fmax > 1000.0 && fmax.is_finite(), "{fmax}");
    }

    #[test]
    fn default_part_builds_the_cpp_patch() {
        let s = base_state();
        let patch = build_patch(&s, 44100.0, 120.0, 1);
        assert_eq!(patch.b, 88);
        assert_eq!(patch.prec, 0);
        assert!((patch.fclamp - f32d(1048576.0 / 44100.0)).abs() < 1e-12);
        assert!(patch.present[0] && !patch.present[1]);
        assert_eq!(patch.act_count, 1);
        assert_eq!(patch.act[0], 0);
        assert!(patch.fallbacks.is_empty(), "{:?}", patch.fallbacks);
        assert_eq!(patch.declick.len(), 441);
        assert!(patch.declick[0] > 0.9999 && patch.declick[0] <= 1.0);
        assert_eq!(patch.e8, 4410);
        let p = &patch.parts[0];
        assert!(p.enabled);
        assert_eq!(p.d, 1.0);
        assert_eq!(p.ratio[0], 0.0);
        assert_eq!(p.ratio[1], 0.5);
        assert_eq!(p.ratio[4], 1.0);
        assert!((p.ratio[5] - 2f64.powf(0.125)).abs() < 1e-15);
        assert_eq!(p.main, 1.0);
        assert_eq!(p.gain, 0.0); // P[11] = 0 → gp = 0
        assert_eq!(p.gain12, 0.0); // g3(0) = 0
        // timbres: constant 0.5 curve squared (×4)² = 4, then × leq (0.5² = 0.25, order[0] = 0)
        assert_eq!(p.t1[0], 1.0);
        assert_eq!(p.t1[1], 1.0);
        assert_eq!(p.t1[4], 1.0);
        assert_eq!(p.t1[519], 1.0);
        assert_eq!(p.leq[0], 1.0);
        assert_eq!(p.leq[4], 0.25);
        // pluck tables of the constant 0.5 curve: 2^(±8)
        assert!((p.pk_tab[4] - 256.0).abs() < 0.01, "{}", p.pk_tab[4]);
        assert!((p.pk_tab_dll[4] - 1.0 / 256.0).abs() < 1e-6);
        assert_eq!(p.pk_tab[0], 1.0);
        // protection: squared from index 1; clip constant mode 2 with factor 4
        assert_eq!(p.prot_tab[0], 1.0);
        assert_eq!(p.prot_tab[1], 0.25);
        assert_eq!(p.clip_c, 2);
        assert_eq!(p.clip_const, 4.0);
        assert_eq!(p.clip_cnt, 520);
        // filter 1: code 0 shape edges (eL 1, eR 0), w = 0 → W = 1/3; a = W·1 ≤ 1 and
        // b = W·0 = 0, so neither edge extends (a − sgn(a)·min(a,1) = 0)
        let fl = &p.filt[0];
        assert_eq!(fl.code, 0);
        assert!(fl.noise);
        assert!((fl.lo - 6.19802618).abs() < 1e-4, "{}", fl.lo);
        assert!((fl.hi - 14.1146927).abs() < 1e-4, "{}", fl.hi);
        assert!((fl.span - (fl.hi - fl.lo)).abs() < 1e-6);
        // default order (all zeros): no chain, second filter is "first"
        assert_eq!(p.chain_len, 0);
        assert_eq!(p.first_f, 1);
        assert!(!p.has_uni_tab && !p.has_blur_mask && !p.has_hm_mask);
        assert!(p.hz_dist.iter().all(|&v| v == 1.0));
        assert_eq!(p.nuni, 1);
    }

    #[test]
    fn unknown_shapes_and_modes_report_fallbacks() {
        let mut s = base_state();
        set_i32(&mut s.parts[0].misc, 0x34, 999); // filter 1 shape
        set_i32(&mut s.parts[0].misc, 0x3c, 998); // resonance 1 shape
        set_i32(&mut s.parts[0].misc, 0x14, 9); // clip mode
        set_i32(&mut s.parts[0].misc, 0x00, 7); // blend mode
        set_i32(&mut s.parts[0].misc, 0x28, 999); // phaser type
        s.parts[0].p[76] = 1; // phaser on
        set_i32(&mut s.gmisc, 52, 3); // compressor preset
        let patch = build_patch(&s, 44100.0, 120.0, 1);
        let contains = |needle: &str| patch.fallbacks.iter().any(|f| f.contains(needle));
        assert!(contains("part A: clip mode 9 (off)"), "{:?}", patch.fallbacks);
        assert!(contains("part A: filter shape 999 (off)"));
        assert!(contains("part A: resonance shape 998 (off)"));
        assert!(contains("part A: phaser type 999 (off)"));
        assert!(contains("part A: timbre blend mode 7 (played as mode 0)"));
        assert!(contains("compressor preset 3 not available (off)"));
        // the unknown filter shape falls back to the flat table
        assert_eq!(patch.parts[0].filt[0].tab.t, vec![1.0]);
        assert!(!patch.parts[0].ph_on);
        // and a garbage state reads as not usable
        assert_eq!(harmor_fallbacks(&[]), vec!["state not usable".to_string()]);
    }

    #[test]
    fn module_chain_and_two_part_gain_match_the_cpp_laws() {
        let mut s = base_state();
        s.parts[1].present = true;
        set_i32(&mut s.parts[1].misc, 0x44, 1);
        s.parts[0].order = [4, 1, 6, 11, 0, 2, 3, 7, 8, 9, 10, 5];
        s.parts[1].order = s.parts[0].order;
        s.g[10] = 500; // abmix: 0.5
        s.parts[0].p[11] = 1000;
        s.parts[1].p[11] = 1000;
        let patch = build_patch(&s, 44100.0, 120.0, 1);
        assert_eq!(patch.act_count, 2);
        let p = &patch.parts[0];
        use Module::*;
        assert_eq!(p.chain_len, 11);
        assert_eq!(
            &p.chain[..p.chain_len as usize],
            &[Filter, Prism, Phaser, Volume, Leq, Harmonizer, Pluck, Blur, Prot, Clip, Filter]
        );
        assert_eq!(p.first_f, 0);
        assert!(!p.b69); // the harmonizer (order value 3) clears it
        assert_eq!(p.hr_cnt, 0);
        // both parts: mk = cos(0.5·π/2)·0.5625 for A, cos(0.5·π/2)·0.5625 for B (1 − 0.5)
        let mk = f32d(f32d((0.5f64 * 1.5707963267948966).cos().clamp(0.0, 1.0)) * 0.5625);
        assert!((patch.parts[0].gain - f32d(f32d(mk * 1.0) * 1.0)).abs() < 1e-12, "{}", patch.parts[0].gain);
        assert!((patch.parts[1].gain - patch.parts[0].gain).abs() < 1e-12);
    }

    #[test]
    fn timbre_blend_modes_combine_before_the_local_eq() {
        // blend 3 (max): T2 = max(T1, T2) on the squared tables (4 vs 1), kept raw in T2raw
        let mut s = base_state();
        set_i32(&mut s.parts[0].misc, 0x00, 3);
        let patch = build_patch(&s, 44100.0, 120.0, 1);
        assert_eq!(patch.parts[0].t2raw[4], 4.0);
        assert_eq!(patch.parts[0].t2[4], 1.0); // then × leq 0.25 (order[0] = 0, blend ≠ 5)
        // blend 2 (multiply): T2 = T2·T1 = 1·4
        let mut s = base_state();
        set_i32(&mut s.parts[0].misc, 0x00, 2);
        let patch = build_patch(&s, 44100.0, 120.0, 1);
        assert_eq!(patch.parts[0].t2raw[4], 4.0);
    }

    #[test]
    fn fl_param_automation_moves_mod_and_filter_knobs() {
        let s = base_state();
        let mut patch = build_patch(&s, 44100.0, 120.0, 1);
        apply_fl_param(&mut patch, 772, 512);
        assert_eq!(patch.parts[0].modx, 1.0);
        apply_fl_param(&mut patch, 774, -256);
        assert_eq!(patch.parts[0].modz, -0.5);
        let fl = &patch.parts[0].filt[0];
        let (lo, span) = (fl.lo, fl.span);
        apply_fl_param(&mut patch, 52, 8192);
        assert!((patch.parts[0].filt[0].knob - f32d(lo + span)).abs() < 1e-6);
        let before = patch.parts[0].filt[0].knob;
        apply_fl_param(&mut patch, 9999, 0); // out of range: no-op
        apply_fl_param(&mut patch, 53, 0); // not a knob slot: no-op
        assert_eq!(patch.parts[0].filt[0].knob, before);
        // part B filter 2 knob (386 + 64)
        apply_fl_param(&mut patch, 386 + 64, 4096);
        let fl = &patch.parts[1].filt[1];
        assert!((fl.knob - f32d(fl.lo + 0.5 * fl.span)).abs() < 1e-6);
    }

    #[test]
    fn rack_is_prepared_from_the_state_and_kept_only_when_on() {
        // the default state has every rack unit off: no rack, no compressor fallback
        let s = base_state();
        let patch = build_patch(&s, 44100.0, 120.0, 1);
        assert!(patch.rack.is_none());
        // distortion type (global misc +48) turns the rack on
        let mut s = base_state();
        set_i32(&mut s.gmisc, 48, 1);
        let patch = build_patch(&s, 44100.0, 120.0, 1);
        let rack = patch.rack.as_ref().expect("rack kept when distortion is on");
        assert!(rack.lock().unwrap().enabled());
        // chorus (g[32]) and delay (g[39]) likewise
        let mut s = base_state();
        s.g[32] = 1;
        assert!(build_patch(&s, 44100.0, 120.0, 1).rack.is_some());
        let mut s = base_state();
        s.g[39] = 1;
        assert!(build_patch(&s, 44100.0, 120.0, 1).rack.is_some());
        // a compressor preset with no usable state still reads as not available,
        // and the rack stays absent when nothing else is on
        let mut s = base_state();
        set_i32(&mut s.gmisc, 52, 3);
        let patch = build_patch_with_comp(&s, 44100.0, 120.0, 1, &[0u8; 600]);
        assert!(patch.fallbacks.iter().any(|f| f == "compressor preset 3 not available (off)"));
        assert!(patch.rack.is_none());
        // and with no preset selected the compressor state is ignored entirely
        let s = base_state();
        let patch = build_patch_with_comp(&s, 44100.0, 120.0, 1, &[0u8; 600]);
        assert!(!patch.fallbacks.iter().any(|f| f.contains("compressor")));
    }
}
