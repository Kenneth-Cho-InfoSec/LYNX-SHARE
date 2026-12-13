//! Port of `src/core/IldspMath.h` and `IldspMath.cpp`.
//!
//! Float math of FL Studio's shared DSP library: re-creations of the expf / powf / log10f /
//! sinf / cosf / sincosf / fminf / fmaxf routines of its statically linked C runtime, written
//! from their observed behaviour (clean-room) and checked bit for bit against the library in
//! three rounding modes. They evaluate in the thread's current SSE rounding mode like the
//! originals; the FMA variants are taken when the CPU has FMA (the library's own dispatch),
//! else the plain ones.
//!
//! Rounding mode: the port assumes the default round-to-nearest-even (every LYNX thread runs
//! in it; FTZ / DAZ do not change rounding). `cvt_d2i` uses `round_ties_even` for the
//! `_mm_cvtsd_si32` conversion, `cvtt_d2i` truncates like `_mm_cvttsd_si32`.

use crate::ildsp_tables::*;
use std::sync::atomic::{AtomicBool, Ordering};

pub fn dbits(v: f64) -> u64 {
    v.to_bits()
}
pub fn dfrom(u: u64) -> f64 {
    f64::from_bits(u)
}
pub fn fbits(v: f32) -> u32 {
    v.to_bits()
}
pub fn ffrom(u: u32) -> f32 {
    f32::from_bits(u)
}

pub fn cpu_has_fma() -> bool {
    #[cfg(target_arch = "x86_64")]
    {
        std::arch::is_x86_feature_detected!("fma")
    }
    #[cfg(target_arch = "aarch64")]
    {
        true // ARM64 always has a fused multiply-add (same IEEE result as x86 FMA)
    }
    #[cfg(not(any(target_arch = "x86_64", target_arch = "aarch64")))]
    {
        false
    }
}

static FORCE_NO_FMA: AtomicBool = AtomicBool::new(false);

/// test switch (false: follow the CPU)
pub fn set_force_no_fma(on: bool) {
    FORCE_NO_FMA.store(on, Ordering::Relaxed);
}
pub fn force_no_fma() -> bool {
    FORCE_NO_FMA.load(Ordering::Relaxed)
}

pub fn use_fma() -> bool {
    cpu_has_fma() && !force_no_fma()
}

/// fused multiply-add, exactly rounded like the hardware FMA
pub fn fma_d(a: f64, b: f64, c: f64) -> f64 {
    a.mul_add(b, c)
}
pub fn fma_f(a: f32, b: f32, c: f32) -> f32 {
    a.mul_add(b, c)
}

/// `_mm_cvtsd_si32`: the current rounding mode (round-to-nearest-even here)
pub fn cvt_d2i(v: f64) -> i32 {
    v.round_ties_even() as i32
}
/// `_mm_cvttsd_si32`: truncation
pub fn cvtt_d2i(v: f64) -> i32 {
    v as i32
}
/// `_mm_cvtsd_ss`: double to float, rounded
pub fn d2f(v: f64) -> f32 {
    v as f32
}

// expf
pub fn expf(xf: f32) -> f32 {
    let ax = fbits(xf) & 0x7fff_ffff;
    if ax >= 0x7f80_0000 {
        return if xf != xf {
            xf
        } else if fbits(xf) >> 31 != 0 {
            0.0
        } else {
            xf
        };
    }
    let x = xf as f64;
    let k = x * 92.332482616893657;
    if k >= 8192.0 {
        return f32::INFINITY;
    }
    if k < -9600.0 {
        return 0.0;
    }
    let n = cvt_d2i(k);
    let nd = n as f64;
    let j = (n & 63) as usize;
    let m = (n - j as i32) >> 6;
    let t = EXP2T[j];
    let p;
    if use_fma() {
        let r = fma_d(-nd, 0.010830424696249145, x);
        let q = fma_d(r, 0.16666666666666666, 0.5);
        let mut pp = fma_d(r * r, q, r);
        pp = fma_d(pp, t, t);
        p = pp;
    } else {
        let r = x - nd * 0.010830424696249145;
        let q = r * 0.16666666666666666 + 0.5;
        let mut pp = (r * r) * q + r;
        pp = pp * t + t;
        p = pp;
    }
    d2f(p * dfrom((((m + 1023) as i64) as u64) << 52))
}

// exp of a double t (powf's tail), FMA or plain variant
pub fn pow_exp_tail(t: f64, fused: bool) -> f64 {
    let k = t * 92.332482616893657;
    let n = cvt_d2i(k);
    let nd = n as f64;
    let r;
    let p;
    if fused {
        r = fma_d(-nd, 0.010830424696249145, t);
        let mut q = fma_d(0.16666666666666666, r, 0.5);
        q = fma_d(q, r, 1.0);
        let mut pp = r * q;
        let tt = EXP2T[(n & 63) as usize];
        pp = fma_d(pp, tt, tt);
        p = pp;
    } else {
        r = t - nd * 0.010830424696249145;
        let r0 = r;
        let q = 0.16666666666666666 * r + 0.5;
        let mut pp = (r * r0) * q + r0;
        let tt = EXP2T[(n & 63) as usize];
        pp = pp * tt + tt;
        p = pp;
    }
    dfrom(dbits(p).wrapping_add((((n >> 6) as i64) as u64) << 52))
}

// powf for finite x > 0 and finite y (what the engine uses); other cases follow the C standard
pub fn powf(xf: f32, yf: f32) -> f32 {
    let ay = fbits(yf) & 0x7fff_ffff;
    let ax = fbits(xf) & 0x7fff_ffff;
    if ay >= 0x7f80_0000 || ax >= 0x7f80_0000 || !(xf > 0.0) || ay == 0 {
        return xf.powf(yf); // not used by the engine
    }
    if ay == 0x3f80_0000 && fbits(yf) >> 31 == 0 {
        return xf;
    }
    let x = xf as f64;
    let y = yf as f64;
    let fused = use_fma();
    let lg;
    let xi = fbits(xf) as i32;
    if xi < 0x3f88_0000 && (x - 1.0).abs() < 0.0625 {
        let f = x - 1.0;
        let u = f / (f + 2.0);
        let uf = u * f;
        let s = u + u;
        let v = s * s;
        let a0 = v * 0.012500000003771751 + 0.083333333333331788;
        let a1 = v * 0.00043488777770761457 + 0.0022321399879194482;
        let sv = s * v;
        let sv3 = (v * v) * sv;
        let mut l = (sv3 * a1) + (sv * a0);
        l -= uf;
        lg = f + l;
        return d2f(pow_exp_tail(y * lg, false));
    }
    let xb = dbits(x);
    let mant = xb & 0x000f_ffff_ffff_ffff;
    let j = ((mant >> 44) as u32) + (((mant >> 43) & 1) as u32);
    let c = dfrom(((j | 0x3fe00) as u64) << 44);
    let m = dfrom(mant | 0x3fe0_0000_0000_0000);
    let e = ((xb >> 52) as i64 - 1023) as i32 as f64;
    let mut r = (c - m) * RCPT[j as usize];
    let s;
    if fused {
        let mut q = fma_d(0.33333333333333331, r, 0.5);
        q = fma_d(q, r, 1.0);
        s = r * q;
    } else {
        let mut q = 0.33333333333333331 * r + 0.5;
        q = q * r + 1.0;
        s = r * q;
    }
    r = (e * 0.69314718055994529 + LNT[j as usize]) - s;
    let t = y * r;
    if t > 88.72283935546875 {
        return f32::INFINITY;
    }
    if !(t > -103.2789306640625) {
        return 0.0;
    }
    d2f(pow_exp_tail(t, fused))
}

// log10f for finite x > 0
pub fn log10f(xf: f32) -> f32 {
    let mut xb = fbits(xf);
    if (xb & 0x7f80_0000) == 0x7f80_0000 {
        return if xf != xf {
            xf
        } else if xb >> 31 != 0 {
            f32::NAN
        } else {
            xf
        };
    }
    if !(xf > 0.0) {
        return if xf == 0.0 { f32::NEG_INFINITY } else { f32::NAN };
    }
    let mut e = ((xb >> 23) as i32 - 127) as f32;
    let mut mb = xb & 0x007f_ffff;
    let d1 = (xf - 1.0).abs();
    let fused = use_fma();
    if e == -127.0 {
        // denormal input (not reached with DAZ)
        let t = ffrom(mb | 0x3f80_0000) - 1.0;
        let tb = fbits(t);
        e = ((tb >> 23) as i32 - 253) as f32;
        mb = tb & 0x007f_ffff;
        xb = tb; // the index below uses the normalised bits
    }
    if !(d1 < 0.0625) {
        let ib = (xb & 0x007f_0000) + ((xb & 0x0000_8000) << 1);
        let idx = (ib >> 16) as usize;
        let cm = ffrom(ib | 0x3f00_0000);
        let mm = ffrom(mb | 0x3f00_0000);
        let r = (cm - mm) * LGRCP[idx];
        let a;
        let mut b;
        if fused {
            let q = fma_f(0.333333343, r, 0.5);
            let s = fma_f(q, r * r, r) * 0.434294492;
            b = fma_f(e, 0.000248745637, -s);
            a = fma_f(0.30078125, e, LGHI[idx]);
        } else {
            let q = 0.333333343 * r + 0.5;
            let mut ss = q * (r * r) + r;
            ss *= 0.434294492;
            b = e * 0.000248745637 - ss;
            a = 0.30078125 * e + LGHI[idx];
        }
        b += LGLO[idx];
        return a + b;
    }
    let f = xf - 1.0;
    let u = f / (2.0 + f);
    let fu = f * u;
    let s = u + u;
    let v = s * s;
    let sv = s * v;
    let mut t;
    if fused {
        t = fma_f(0.0125000002, v, 0.0833333358);
        t = fma_f(t, sv, -fu);
    } else {
        t = 0.0125000002 * v + 0.0833333358;
        t = t * sv - fu;
    }
    let fh = ffrom(fbits(f) & 0xffff_0000);
    let fl = f - fh;
    t += fl;
    let a = t * 0.43359375;
    let mut b = fh * 0.000700731878;
    let c = fh * 0.43359375;
    if fused {
        b = fma_f(t, 0.000700731878, b);
    } else {
        b = t * 0.000700731878 + b;
    }
    b += a;
    b + c
}

// sinf / cosf (double evaluation after a reduction by π/2), |x| < 2^24
pub fn sin_poly(r: f64, fused: bool) -> f64 {
    let r2 = r * r;
    if fused {
        let mut p = fma_d(r2, 2.7557319223985893e-06, -0.00019841269841269841);
        p = fma_d(p, r2, 0.0083333333333333332);
        p = fma_d(p, r2, -0.16666666666666666);
        return fma_d(p, r * r2, r);
    }
    let mut p = r2 * 2.7557319223985893e-06 + -0.00019841269841269841;
    p = p * r2 + 0.0083333333333333332;
    p = p * r2 + -0.16666666666666666;
    p * (r * r2) + r
}

pub fn cos_poly(r: f64, fused: bool, fused_c: bool) -> f64 {
    let r2 = r * r;
    if fused {
        let c = if fused_c { fma_d(r2, -0.5, 1.0) } else { 1.0 - r2 * 0.5 };
        let mut p = fma_d(r2, -2.7557319223985888e-07, 2.4801587301587298e-05);
        p = fma_d(p, r2, -0.0013888888888888887);
        p = fma_d(p, r2, 0.041666666666666664);
        return fma_d(p, r2 * r2, c);
    }
    let c = 1.0 - r2 * 0.5;
    let mut p = r2 * -2.7557319223985888e-07 + 2.4801587301587298e-05;
    p = p * r2 + -0.0013888888888888887;
    p = p * r2 + 0.041666666666666664;
    p * (r2 * r2) + c
}

pub fn reduce(ax: f64, fused: bool, n: &mut i32, r: &mut f64) {
    if fused {
        *n = cvtt_d2i(fma_d(ax, 0.63661977236758138, 0.5));
        let nd = *n as f64;
        let a = fma_d(-nd, 1.5707963267341256, ax);
        *r = a - nd * 6.0771005065061922e-11;
    } else {
        *n = cvtt_d2i(ax * 0.63661977236758138 + 0.5);
        let nd = *n as f64;
        let a = ax - nd * 1.5707963267341256;
        *r = a - nd * 6.0771005065061922e-11;
    }
}

// the plain (no FMA) variants: polynomials in two halves, a second reduction step under heavy cancellation
pub fn sin_poly_nf(r: f64) -> f64 {
    let z = r * r;
    let mut a = 2.7557319223985893e-06 * z;
    let z2 = z * z;
    let mut b = 0.0083333333333333332 * z;
    let rz = r * z;
    a += -0.00019841269841269841;
    a *= z2;
    b += -0.16666666666666666;
    a += b;
    a *= rz;
    r + a
}

pub fn cos_poly_nf(r: f64) -> f64 {
    let z = r * r;
    let mut a = -2.7557319223985888e-07 * z;
    let z2 = z * z;
    let mut b = -0.0013888888888888887 * z;
    let mut c = -0.5 * z;
    a += 2.4801587301587298e-05;
    a *= z2;
    b += 0.041666666666666664;
    a += b;
    a *= z2;
    c += 1.0;
    c + a
}

// reduction by π/2 for π/4 < ax < 2^19 (plain variant); returns n, r and the remainder's biased exponent
pub fn reduce_nf(ax: f64, n: &mut i32, er: &mut i32) -> f64 {
    let t0 = ax * 0.63661977236758138 + 0.5;
    *n = cvtt_d2i(t0);
    let nd = *n as f64;
    let t = ax - 1.5707963267341256 * nd;
    let mut r = t - 6.0771005065061922e-11 * nd;
    *er = (((dbits(r) << 1) >> 53) as i32) as i32;
    let ex = (dbits(ax) >> 52) as i32;
    if ex - *er > 15 {
        let p2 = 6.077100506303966e-11 * nd;
        let mut p2t = 2.0222662487959506e-21 * nd;
        let t2 = t - p2;
        let mut w = t - t2;
        w -= p2;
        p2t -= w;
        r = t2 - p2t;
        *er = ((dbits(r) << 1) >> 53) as i32;
    }
    r
}

pub fn sinf(xf: f32) -> f32 {
    let x = xf as f64;
    let fused = use_fma();
    if !fused {
        let ax = x.abs();
        if !(ax > 0.78539816339744828) {
            if ax < 0.0078125 {
                if ax < 0.0001220703125 {
                    return xf;
                }
                let mut t = x * x;
                t *= x;
                t *= 0.16666666666666666;
                return d2f(x - t);
            }
            return d2f(sin_poly_nf(x));
        }
        let neg_in = x.is_sign_negative();
        let (mut n, mut er) = (0, 0);
        let r = reduce_nf(ax, &mut n, &mut er);
        let mut y;
        if er >= 0x3f2 {
            y = if n & 1 != 0 { cos_poly_nf(r) } else { sin_poly_nf(r) };
        } else if er > 0x3de {
            let z = r * r;
            y = if n & 1 != 0 { 1.0 - z * 0.5 } else { r - (0.16666666666666666 * r) * z };
        } else {
            y = if n & 1 != 0 { 1.0 } else { r };
        }
        if (((n >> 1) & 1) != 0) != neg_in {
            y = 0.0 - y;
        }
        return d2f(y);
    }
    let ax = x.abs();
    if !(ax > 0.78539816339744828) {
        if ax < 0.0078125 {
            if ax < 0.0001220703125 {
                return xf;
            }
            let x3 = (x * x) * x;
            return d2f(fma_d(x3, -0.16666666666666666, x));
        }
        return d2f(sin_poly(x, true));
    }
    let (mut n, mut r) = (0, 0.0);
    reduce(ax, true, &mut n, &mut r);
    let y = if n & 1 != 0 { cos_poly(r, true, true) } else { sin_poly(r, true) };
    let neg = ((n & 3) >= 2) != x.is_sign_negative();
    d2f(if neg { -y } else { y })
}

pub fn cosf(xf: f32) -> f32 {
    let x = xf as f64;
    let fused = use_fma();
    if !fused {
        let ax = x.abs();
        if !(ax > 0.78539816339744828) {
            return d2f(cos_poly_nf(x));
        }
        let (mut n, mut er) = (0, 0);
        let r = reduce_nf(ax, &mut n, &mut er);
        let mut y;
        if er >= 0x3f2 {
            y = if n & 1 != 0 { sin_poly_nf(r) } else { cos_poly_nf(r) };
        } else if er > 0x3de {
            let z = r * r;
            y = if n & 1 != 0 { r - (0.16666666666666666 * r) * z } else { 1.0 - z * 0.5 };
        } else {
            y = if n & 1 != 0 { r } else { 1.0 };
        }
        if ((n + 1) & 2) != 0 {
            y = 0.0 - y;
        }
        return d2f(y);
    }
    let ax = x.abs();
    if !(ax > 0.78539816339744828) {
        if ax < 0.0078125 {
            if ax < 0.0001220703125 {
                return 1.0;
            }
            return d2f(fma_d(-(x * 0.5), x, 1.0));
        }
        return d2f(cos_poly(x, true, false));
    }
    let (mut n, mut r) = (0, 0.0);
    reduce(ax, true, &mut n, &mut r);
    let y = if n & 1 != 0 { sin_poly(r, true) } else { cos_poly(r, true, false) };
    let neg = (((n + 1) >> 1) & 1) != 0;
    d2f(if neg { -y } else { y })
}

// sincosf: the library's vector float sine on (x, |x| + π/2), |x| < 10000
pub fn vsin1(x: f32) -> f32 {
    let a = x.abs();
    let k = a * 0.318309873 + 12582912.0;
    let par = fbits(k) << 31;
    let n = k - 12582912.0;
    let mut r = a - n * 3.140625;
    r -= n * 0.000967502594;
    r -= n * 1.50990672e-07;
    r -= n * 5.12668814e-12;
    let r2 = r * r;
    let rs = ffrom(fbits(r) ^ par);
    let mut p = 2.60578054e-06 * r2 + -0.000198096022;
    p = p * r2 + 0.00833306275;
    p = p * r2 + -0.166666597;
    let t = (r2 * p) * rs;
    ffrom(fbits(rs + t) ^ (fbits(x) & 0x8000_0000))
}

pub fn sincosf(x: f32) -> (f32, f32) {
    let a = x.abs();
    if !(a >= 0.000122070312) {
        return (x, 1.0 - (a * a) * 0.5);
    }
    let s = vsin1(x);
    let c = vsin1(a + 1.57079637);
    (s, c)
}

// tanf (round 167f): double evaluation, x + x³·P(x²)/Q(x²) on |x| ≤ π/4 after a two-step
// reduction by π/2 (odd quarter -> −1/t); |x| < 2⁻¹³ uses x + x³/3, |x| < 2⁻²⁷ returns x.
pub fn tan_poly(r: f64, fused: bool) -> f64 {
    let r2 = r * r;
    let num;
    let den;
    if fused {
        let nm = fma_d(-0.017203248047148168, r2, 0.38529607126399540);
        let dn = fma_d(fma_d(0.018442392569016560, r2, -0.51396505478854540), r2, 1.1558882143468838);
        num = nm;
        den = dn;
        return fma_d(r2 * r, num / den, r);
    }
    num = -0.017203248047148168 * r2 + 0.38529607126399540;
    den = (0.018442392569016560 * r2 + -0.51396505478854540) * r2 + 1.1558882143468838;
    r + (r2 * r) * (num / den)
}

pub fn tanf(xf: f32) -> f32 {
    if (fbits(xf) & 0x7f80_0000) == 0x7f80_0000 {
        return xf - xf; // ±inf -> NaN, NaN stays
    }
    let x = xf as f64;
    let ax = x.abs();
    let fused = use_fma();
    if ax <= 0.78539816339744828 {
        if ax < 7.450580596923828e-9 {
            return xf;
        }
        if ax < 0.0001220703125 {
            return d2f(if fused {
                fma_d(x * x * x, 0.33333333333333331, x)
            } else {
                (x * x * x) * 0.33333333333333331 + x
            });
        }
        return d2f(tan_poly(x, fused));
    }
    if ax >= 8388608.0 {
        return (x).tan() as f32;
    }
    let n;
    let r;
    if fused {
        n = cvtt_d2i(fma_d(ax, 0.63661977236758138, 0.5));
        let nd = n as f64;
        let a = fma_d(-nd, 1.5707963267341256, ax);
        r = a - nd * 6.0771005065061922e-11;
    } else {
        n = cvtt_d2i(ax * 0.63661977236758138 + 0.5);
        let nd = n as f64;
        let a = ax - nd * 1.5707963267341256;
        r = a - nd * 6.0771005065061922e-11;
    }
    let mut t = tan_poly(r, fused);
    if n & 1 != 0 {
        t = -1.0 / t;
    }
    d2f(if x < 0.0 { -t } else { t })
}

// fminf / fmaxf of the library (NaN -> the other operand; -0 < +0)
pub fn fmaxf(x: f32, y: f32) -> f32 {
    if x != x {
        return y;
    }
    if y != y {
        return x;
    }
    if y > x {
        return y;
    }
    if x == y && (fbits(x) >> 31) != 0 {
        return y;
    }
    x
}

pub fn fminf(x: f32, y: f32) -> f32 {
    if x != x {
        return y;
    }
    if y != y {
        return x;
    }
    if y > x {
        return x;
    }
    if x != y {
        return y;
    }
    if (fbits(x) >> 31) != 0 { x } else { y }
}

// exp of a double (the library's own, not the C runtime's): 2^(N/64) e^y with N = trunc (x · 64/ln 2),
// the table value split in three, a degree-6 polynomial; FMA or plain variant like the originals
pub fn exp_d(x: f64) -> f64 {
    let ax = dbits(x) & 0x7fff_ffff_ffff_ffff;
    if ax >= 0x7ff0_0000_0000_0000 {
        if x != x {
            return x + x;
        }
        return if (dbits(x) >> 63) != 0 { 0.0 } else { x };
    }
    if !(x <= 709.782712893384 && !(x < -744.0346068132731)) {
        if x > 709.782712893384 {
            return f64::INFINITY;
        }
        return if x > -745.1332191019411 { 4.9406564584124654e-324 } else { 0.0 };
    }
    if ax <= 0x3e50_0000_0000_0000 {
        return x + 1.0; // |x| <= 2^-26
    }
    let t = x * 92.33248261689366;
    let n = cvtt_d2i(t);
    let nd = n as f64;
    let q;
    if use_fma() {
        let x1 = fma_d(nd, -0.010830424696223417, x);
        let y = nd * -2.5728046223276688e-14 + x1;
        let mut p = fma_d(0.001388888888888889, y, 0.008333333333333333);
        p = fma_d(p, y, 0.041666666666666664);
        p = fma_d(p, y, 0.16666666666666666);
        p = fma_d(p, y, 0.5);
        q = fma_d(y * y, p, y);
    } else {
        let x1 = x + nd * -0.010830424696223417;
        let y = nd * -2.5728046223276688e-14 + x1;
        let mut a = 0.001388888888888889 * y + 0.008333333333333333;
        let mut b = 0.16666666666666666 * y;
        let y2 = y * y;
        b += 0.5;
        let y4 = y2 * y2;
        a *= y;
        b *= y2;
        a += 0.041666666666666664;
        b += y;
        a *= y4;
        q = b + a;
    }
    let j = (n & 63) as usize;
    let m = n >> 6;
    let mut r = q * EXP2T[j];
    r += EXPLOT[j];
    r += EXPHIT[j];
    if m > -1022 || (m == -1022 && r >= 1.0) {
        return dfrom(dbits(r).wrapping_add(((m as i64) as u64) << 52));
    }
    let sh = m + 1074;
    if sh >= 0 { r * dfrom(1u64 << sh) } else { 0.0 }
}

// natural log of a float x > 0 (log10f's twin: same reduction, ln tables and constants)
pub fn logf(xf: f32) -> f32 {
    let mut xb = fbits(xf);
    if (xb & 0x7fff_ffff) >= 0x7f80_0000 {
        return if xf != xf {
            ffrom(xb | 0x0040_0000)
        } else if xb >> 31 != 0 {
            f32::NAN
        } else {
            xf
        };
    }
    if !(xf > 0.0) {
        return if xf == 0.0 { f32::NEG_INFINITY } else { f32::NAN };
    }
    let mut e = ((xb >> 23) as i32 - 127) as f32;
    let mut mb = xb & 0x007f_ffff;
    let d1 = (xf - 1.0).abs();
    let fused = use_fma();
    if e == -127.0 {
        // denormal input (not reached with DAZ)
        let t = ffrom(mb | 0x3f80_0000) - 1.0;
        let tb = fbits(t);
        e = ((tb >> 23) as i32 - 253) as f32;
        mb = tb & 0x007f_ffff;
        xb = tb;
    }
    if !(d1 < 0.0625) {
        let ib = (xb & 0x007f_0000) + ((xb & 0x0000_8000) << 1);
        let idx = (ib >> 16) as usize;
        let cm = ffrom(ib | 0x3f00_0000);
        let mm = ffrom(mb | 0x3f00_0000);
        let r = (cm - mm) * LGRCP[idx];
        let a;
        let b;
        if fused {
            let q = fma_f(0.333333343, r, 0.5);
            let s = fma_f(q, r * r, r);
            let aa = fma_f(0.000031946183_f32, e, -s);
            let bb = fma_f(0.693115234375, e, LNHIT[idx]);
            a = aa;
            b = bb;
        } else {
            let mut q = r * 0.333333343 + 0.5;
            q *= r * r;
            let s = r + q;
            let mut aa = 0.000031946183_f32 * e;
            aa -= s;
            let bb = 0.693115234375 * e + LNHIT[idx];
            a = aa;
            b = bb;
        }
        return b + (a + LNLOT[idx]);
    }
    let f = xf - 1.0;
    let u = f / (2.0 + f);
    let fu = f * u;
    let s = u + u;
    let v = s * s;
    let sv = s * v;
    let mut t;
    if fused {
        t = fma_f(v, 0.0125000002, 0.0833333358);
        t = fma_f(t, sv, -fu);
    } else {
        t = v * 0.0125000002 + 0.0833333358;
        t = t * sv - fu;
    }
    f + t
}


#[cfg(test)]
mod tests {
    use super::*;

    // Golden values from a g++ -O2 build of src/core/IldspMath.{h,cpp} (the C++ oracle):
    // every function on a set of inputs covering its branches, in both dispatch modes.
    #[test]
    fn matches_the_cxx_library_bit_for_bit_plain() {
        set_force_no_fma(true);
        assert_eq!(expf(f32::from_bits(0x00000000)).to_bits(), 0x3f800000, "expf 00000000");
        assert_eq!(expf(f32::from_bits(0x80000000)).to_bits(), 0x3f800000, "expf 80000000");
        assert_eq!(expf(f32::from_bits(0x3f800000)).to_bits(), 0x402df854, "expf 3f800000");
        assert_eq!(expf(f32::from_bits(0xbf800000)).to_bits(), 0x3ebc5ab2, "expf bf800000");
        assert_eq!(expf(f32::from_bits(0x3f000000)).to_bits(), 0x3fd3094c, "expf 3f000000");
        assert_eq!(expf(f32::from_bits(0xbf000000)).to_bits(), 0x3f1b4598, "expf bf000000");
        assert_eq!(expf(f32::from_bits(0x3fc00000)).to_bits(), 0x408f69ff, "expf 3fc00000");
        assert_eq!(expf(f32::from_bits(0x40000000)).to_bits(), 0x40ec7326, "expf 40000000");
        assert_eq!(expf(f32::from_bits(0x40490fdb)).to_bits(), 0x41b92025, "expf 40490fdb");
        assert_eq!(expf(f32::from_bits(0x42c80000)).to_bits(), 0x7f800000, "expf 42c80000");
        assert_eq!(expf(f32::from_bits(0xc2c80000)).to_bits(), 0x0000001b, "expf c2c80000");
        assert_eq!(expf(f32::from_bits(0x447a0000)).to_bits(), 0x7f800000, "expf 447a0000");
        assert_eq!(expf(f32::from_bits(0x322bcc77)).to_bits(), 0x3f800000, "expf 322bcc77");
        assert_eq!(expf(f32::from_bits(0xb22bcc77)).to_bits(), 0x3f800000, "expf b22bcc77");
        assert_eq!(expf(f32::from_bits(0x3c000000)).to_bits(), 0x3f810101, "expf 3c000000");
        assert_eq!(expf(f32::from_bits(0x39000000)).to_bits(), 0x3f800400, "expf 39000000");
        assert_eq!(expf(f32::from_bits(0x0da24260)).to_bits(), 0x3f800000, "expf 0da24260");
        assert_eq!(expf(f32::from_bits(0x47f12000)).to_bits(), 0x7f800000, "expf 47f12000");
        assert_eq!(expf(f32::from_bits(0xbf490fdb)).to_bits(), 0x3ee970b9, "expf bf490fdb");
        assert_eq!(expf(f32::from_bits(0x3f490fdb)).to_bits(), 0x400c5eb3, "expf 3f490fdb");
        assert_eq!(expf(f32::from_bits(0x41200000)).to_bits(), 0x46ac14ee, "expf 41200000");
        assert_eq!(expf(f32::from_bits(0xc1200000)).to_bits(), 0x383e6bce, "expf c1200000");
        assert_eq!(expf(f32::from_bits(0x3eaaaa9f)).to_bits(), 0x3fb2a369, "expf 3eaaaa9f");
        assert_eq!(expf(f32::from_bits(0x42b00000)).to_bits(), 0x7ef882b7, "expf 42b00000");
        assert_eq!(expf(f32::from_bits(0xc2ae0000)).to_bits(), 0x00b33687, "expf c2ae0000");
        assert_eq!(expf(f32::from_bits(0x40e00000)).to_bits(), 0x44891443, "expf 40e00000");
        assert_eq!(powf(f32::from_bits(0x00000000), f32::from_bits(0x3f000000)).to_bits(), 0x00000000, "powf 00000000 3f000000");
        assert_eq!(powf(f32::from_bits(0x00000000), f32::from_bits(0x40000000)).to_bits(), 0x00000000, "powf 00000000 40000000");
        assert_eq!(powf(f32::from_bits(0x00000000), f32::from_bits(0xbf800000)).to_bits(), 0x7f800000, "powf 00000000 bf800000");
        assert_eq!(powf(f32::from_bits(0x00000000), f32::from_bits(0x40400000)).to_bits(), 0x00000000, "powf 00000000 40400000");
        assert_eq!(powf(f32::from_bits(0x80000000), f32::from_bits(0x3f000000)).to_bits(), 0x00000000, "powf 80000000 3f000000");
        assert_eq!(powf(f32::from_bits(0x80000000), f32::from_bits(0x40000000)).to_bits(), 0x00000000, "powf 80000000 40000000");
        assert_eq!(powf(f32::from_bits(0x80000000), f32::from_bits(0xbf800000)).to_bits(), 0xff800000, "powf 80000000 bf800000");
        assert_eq!(powf(f32::from_bits(0x80000000), f32::from_bits(0x40400000)).to_bits(), 0x80000000, "powf 80000000 40400000");
        assert_eq!(powf(f32::from_bits(0x3f800000), f32::from_bits(0x3f000000)).to_bits(), 0x3f800000, "powf 3f800000 3f000000");
        assert_eq!(powf(f32::from_bits(0x3f800000), f32::from_bits(0x40000000)).to_bits(), 0x3f800000, "powf 3f800000 40000000");
        assert_eq!(powf(f32::from_bits(0x3f800000), f32::from_bits(0xbf800000)).to_bits(), 0x3f800000, "powf 3f800000 bf800000");
        assert_eq!(powf(f32::from_bits(0x3f800000), f32::from_bits(0x40400000)).to_bits(), 0x3f800000, "powf 3f800000 40400000");
        assert_eq!(powf(f32::from_bits(0xbf800000), f32::from_bits(0x3f000000)).to_bits(), 0xffc00000, "powf bf800000 3f000000");
        assert_eq!(powf(f32::from_bits(0xbf800000), f32::from_bits(0x40000000)).to_bits(), 0x3f800000, "powf bf800000 40000000");
        assert_eq!(powf(f32::from_bits(0xbf800000), f32::from_bits(0xbf800000)).to_bits(), 0xbf800000, "powf bf800000 bf800000");
        assert_eq!(powf(f32::from_bits(0xbf800000), f32::from_bits(0x40400000)).to_bits(), 0xbf800000, "powf bf800000 40400000");
        assert_eq!(powf(f32::from_bits(0x3f000000), f32::from_bits(0x3f000000)).to_bits(), 0x3f3504f3, "powf 3f000000 3f000000");
        assert_eq!(powf(f32::from_bits(0x3f000000), f32::from_bits(0x40000000)).to_bits(), 0x3e800000, "powf 3f000000 40000000");
        assert_eq!(powf(f32::from_bits(0x3f000000), f32::from_bits(0xbf800000)).to_bits(), 0x40000000, "powf 3f000000 bf800000");
        assert_eq!(powf(f32::from_bits(0x3f000000), f32::from_bits(0x40400000)).to_bits(), 0x3e000000, "powf 3f000000 40400000");
        assert_eq!(powf(f32::from_bits(0xbf000000), f32::from_bits(0x3f000000)).to_bits(), 0xffc00000, "powf bf000000 3f000000");
        assert_eq!(powf(f32::from_bits(0xbf000000), f32::from_bits(0x40000000)).to_bits(), 0x3e800000, "powf bf000000 40000000");
        assert_eq!(powf(f32::from_bits(0xbf000000), f32::from_bits(0xbf800000)).to_bits(), 0xc0000000, "powf bf000000 bf800000");
        assert_eq!(powf(f32::from_bits(0xbf000000), f32::from_bits(0x40400000)).to_bits(), 0xbe000000, "powf bf000000 40400000");
        assert_eq!(powf(f32::from_bits(0x3fc00000), f32::from_bits(0x3f000000)).to_bits(), 0x3f9cc471, "powf 3fc00000 3f000000");
        assert_eq!(powf(f32::from_bits(0x3fc00000), f32::from_bits(0x40000000)).to_bits(), 0x40100000, "powf 3fc00000 40000000");
        assert_eq!(powf(f32::from_bits(0x3fc00000), f32::from_bits(0xbf800000)).to_bits(), 0x3f2aaaab, "powf 3fc00000 bf800000");
        assert_eq!(powf(f32::from_bits(0x3fc00000), f32::from_bits(0x40400000)).to_bits(), 0x40580000, "powf 3fc00000 40400000");
        assert_eq!(powf(f32::from_bits(0x40000000), f32::from_bits(0x3f000000)).to_bits(), 0x3fb504f3, "powf 40000000 3f000000");
        assert_eq!(powf(f32::from_bits(0x40000000), f32::from_bits(0x40000000)).to_bits(), 0x40800000, "powf 40000000 40000000");
        assert_eq!(powf(f32::from_bits(0x40000000), f32::from_bits(0xbf800000)).to_bits(), 0x3f000000, "powf 40000000 bf800000");
        assert_eq!(powf(f32::from_bits(0x40000000), f32::from_bits(0x40400000)).to_bits(), 0x41000000, "powf 40000000 40400000");
        assert_eq!(powf(f32::from_bits(0x40490fdb), f32::from_bits(0x3f000000)).to_bits(), 0x3fe2dfc5, "powf 40490fdb 3f000000");
        assert_eq!(powf(f32::from_bits(0x40490fdb), f32::from_bits(0x40000000)).to_bits(), 0x411de9e7, "powf 40490fdb 40000000");
        assert_eq!(powf(f32::from_bits(0x40490fdb), f32::from_bits(0xbf800000)).to_bits(), 0x3ea2f983, "powf 40490fdb bf800000");
        assert_eq!(powf(f32::from_bits(0x40490fdb), f32::from_bits(0x40400000)).to_bits(), 0x41f80cdc, "powf 40490fdb 40400000");
        assert_eq!(powf(f32::from_bits(0x42c80000), f32::from_bits(0x3f000000)).to_bits(), 0x41200000, "powf 42c80000 3f000000");
        assert_eq!(powf(f32::from_bits(0x42c80000), f32::from_bits(0x40000000)).to_bits(), 0x461c4000, "powf 42c80000 40000000");
        assert_eq!(powf(f32::from_bits(0x42c80000), f32::from_bits(0xbf800000)).to_bits(), 0x3c23d70a, "powf 42c80000 bf800000");
        assert_eq!(powf(f32::from_bits(0x42c80000), f32::from_bits(0x40400000)).to_bits(), 0x49742400, "powf 42c80000 40400000");
        assert_eq!(powf(f32::from_bits(0xc2c80000), f32::from_bits(0x3f000000)).to_bits(), 0xffc00000, "powf c2c80000 3f000000");
        assert_eq!(powf(f32::from_bits(0xc2c80000), f32::from_bits(0x40000000)).to_bits(), 0x461c4000, "powf c2c80000 40000000");
        assert_eq!(powf(f32::from_bits(0xc2c80000), f32::from_bits(0xbf800000)).to_bits(), 0xbc23d70a, "powf c2c80000 bf800000");
        assert_eq!(powf(f32::from_bits(0xc2c80000), f32::from_bits(0x40400000)).to_bits(), 0xc9742400, "powf c2c80000 40400000");
        assert_eq!(powf(f32::from_bits(0x447a0000), f32::from_bits(0x3f000000)).to_bits(), 0x41fcfb72, "powf 447a0000 3f000000");
        assert_eq!(powf(f32::from_bits(0x447a0000), f32::from_bits(0x40000000)).to_bits(), 0x49742400, "powf 447a0000 40000000");
        assert_eq!(powf(f32::from_bits(0x447a0000), f32::from_bits(0xbf800000)).to_bits(), 0x3a83126f, "powf 447a0000 bf800000");
        assert_eq!(powf(f32::from_bits(0x447a0000), f32::from_bits(0x40400000)).to_bits(), 0x4e6e6b28, "powf 447a0000 40400000");
        assert_eq!(powf(f32::from_bits(0x322bcc77), f32::from_bits(0x3f000000)).to_bits(), 0x38d1b717, "powf 322bcc77 3f000000");
        assert_eq!(powf(f32::from_bits(0x322bcc77), f32::from_bits(0x40000000)).to_bits(), 0x24e69595, "powf 322bcc77 40000000");
        assert_eq!(powf(f32::from_bits(0x322bcc77), f32::from_bits(0xbf800000)).to_bits(), 0x4cbebc20, "powf 322bcc77 bf800000");
        assert_eq!(powf(f32::from_bits(0x322bcc77), f32::from_bits(0x40400000)).to_bits(), 0x179abe15, "powf 322bcc77 40400000");
        assert_eq!(powf(f32::from_bits(0xb22bcc77), f32::from_bits(0x3f000000)).to_bits(), 0xffc00000, "powf b22bcc77 3f000000");
        assert_eq!(powf(f32::from_bits(0xb22bcc77), f32::from_bits(0x40000000)).to_bits(), 0x24e69595, "powf b22bcc77 40000000");
        assert_eq!(powf(f32::from_bits(0xb22bcc77), f32::from_bits(0xbf800000)).to_bits(), 0xccbebc20, "powf b22bcc77 bf800000");
        assert_eq!(powf(f32::from_bits(0xb22bcc77), f32::from_bits(0x40400000)).to_bits(), 0x979abe15, "powf b22bcc77 40400000");
        assert_eq!(powf(f32::from_bits(0x3c000000), f32::from_bits(0x3f000000)).to_bits(), 0x3db504f3, "powf 3c000000 3f000000");
        assert_eq!(powf(f32::from_bits(0x3c000000), f32::from_bits(0x40000000)).to_bits(), 0x38800000, "powf 3c000000 40000000");
        assert_eq!(powf(f32::from_bits(0x3c000000), f32::from_bits(0xbf800000)).to_bits(), 0x43000000, "powf 3c000000 bf800000");
        assert_eq!(powf(f32::from_bits(0x3c000000), f32::from_bits(0x40400000)).to_bits(), 0x35000000, "powf 3c000000 40400000");
        assert_eq!(powf(f32::from_bits(0x39000000), f32::from_bits(0x3f000000)).to_bits(), 0x3c3504f3, "powf 39000000 3f000000");
        assert_eq!(powf(f32::from_bits(0x39000000), f32::from_bits(0x40000000)).to_bits(), 0x32800000, "powf 39000000 40000000");
        assert_eq!(powf(f32::from_bits(0x39000000), f32::from_bits(0xbf800000)).to_bits(), 0x46000000, "powf 39000000 bf800000");
        assert_eq!(powf(f32::from_bits(0x39000000), f32::from_bits(0x40400000)).to_bits(), 0x2c000000, "powf 39000000 40400000");
        assert_eq!(powf(f32::from_bits(0x0da24260), f32::from_bits(0x3f000000)).to_bits(), 0x26901d7d, "powf 0da24260 3f000000");
        assert_eq!(powf(f32::from_bits(0x0da24260), f32::from_bits(0x40000000)).to_bits(), 0x00000000, "powf 0da24260 40000000");
        assert_eq!(powf(f32::from_bits(0x0da24260), f32::from_bits(0xbf800000)).to_bits(), 0x7149f2ca, "powf 0da24260 bf800000");
        assert_eq!(powf(f32::from_bits(0x0da24260), f32::from_bits(0x40400000)).to_bits(), 0x00000000, "powf 0da24260 40400000");
        assert_eq!(powf(f32::from_bits(0x47f12000), f32::from_bits(0x3f000000)).to_bits(), 0x43afae79, "powf 47f12000 3f000000");
        assert_eq!(powf(f32::from_bits(0x47f12000), f32::from_bits(0x40000000)).to_bits(), 0x50631d44, "powf 47f12000 40000000");
        assert_eq!(powf(f32::from_bits(0x47f12000), f32::from_bits(0xbf800000)).to_bits(), 0x3707e575, "powf 47f12000 bf800000");
        assert_eq!(powf(f32::from_bits(0x47f12000), f32::from_bits(0x40400000)).to_bits(), 0x58d5eaf1, "powf 47f12000 40400000");
        assert_eq!(powf(f32::from_bits(0xbf490fdb), f32::from_bits(0x3f000000)).to_bits(), 0xffc00000, "powf bf490fdb 3f000000");
        assert_eq!(powf(f32::from_bits(0xbf490fdb), f32::from_bits(0x40000000)).to_bits(), 0x3f1de9e7, "powf bf490fdb 40000000");
        assert_eq!(powf(f32::from_bits(0xbf490fdb), f32::from_bits(0xbf800000)).to_bits(), 0xbfa2f983, "powf bf490fdb bf800000");
        assert_eq!(powf(f32::from_bits(0xbf490fdb), f32::from_bits(0x40400000)).to_bits(), 0xbef80cdc, "powf bf490fdb 40400000");
        assert_eq!(powf(f32::from_bits(0x3f490fdb), f32::from_bits(0x3f000000)).to_bits(), 0x3f62dfc5, "powf 3f490fdb 3f000000");
        assert_eq!(powf(f32::from_bits(0x3f490fdb), f32::from_bits(0x40000000)).to_bits(), 0x3f1de9e7, "powf 3f490fdb 40000000");
        assert_eq!(powf(f32::from_bits(0x3f490fdb), f32::from_bits(0xbf800000)).to_bits(), 0x3fa2f983, "powf 3f490fdb bf800000");
        assert_eq!(powf(f32::from_bits(0x3f490fdb), f32::from_bits(0x40400000)).to_bits(), 0x3ef80cdc, "powf 3f490fdb 40400000");
        assert_eq!(powf(f32::from_bits(0x41200000), f32::from_bits(0x3f000000)).to_bits(), 0x404a62c2, "powf 41200000 3f000000");
        assert_eq!(powf(f32::from_bits(0x41200000), f32::from_bits(0x40000000)).to_bits(), 0x42c80000, "powf 41200000 40000000");
        assert_eq!(powf(f32::from_bits(0x41200000), f32::from_bits(0xbf800000)).to_bits(), 0x3dcccccd, "powf 41200000 bf800000");
        assert_eq!(powf(f32::from_bits(0x41200000), f32::from_bits(0x40400000)).to_bits(), 0x447a0000, "powf 41200000 40400000");
        assert_eq!(powf(f32::from_bits(0xc1200000), f32::from_bits(0x3f000000)).to_bits(), 0xffc00000, "powf c1200000 3f000000");
        assert_eq!(powf(f32::from_bits(0xc1200000), f32::from_bits(0x40000000)).to_bits(), 0x42c80000, "powf c1200000 40000000");
        assert_eq!(powf(f32::from_bits(0xc1200000), f32::from_bits(0xbf800000)).to_bits(), 0xbdcccccd, "powf c1200000 bf800000");
        assert_eq!(powf(f32::from_bits(0xc1200000), f32::from_bits(0x40400000)).to_bits(), 0xc47a0000, "powf c1200000 40400000");
        assert_eq!(powf(f32::from_bits(0x3eaaaa9f), f32::from_bits(0x3f000000)).to_bits(), 0x3f13cd35, "powf 3eaaaa9f 3f000000");
        assert_eq!(powf(f32::from_bits(0x3eaaaa9f), f32::from_bits(0x40000000)).to_bits(), 0x3de38e1a, "powf 3eaaaa9f 40000000");
        assert_eq!(powf(f32::from_bits(0x3eaaaa9f), f32::from_bits(0xbf800000)).to_bits(), 0x4040000d, "powf 3eaaaa9f bf800000");
        assert_eq!(powf(f32::from_bits(0x3eaaaa9f), f32::from_bits(0x40400000)).to_bits(), 0x3d17b407, "powf 3eaaaa9f 40400000");
        assert_eq!(powf(f32::from_bits(0x42b00000), f32::from_bits(0x3f000000)).to_bits(), 0x411617e3, "powf 42b00000 3f000000");
        assert_eq!(powf(f32::from_bits(0x42b00000), f32::from_bits(0x40000000)).to_bits(), 0x45f20000, "powf 42b00000 40000000");
        assert_eq!(powf(f32::from_bits(0x42b00000), f32::from_bits(0xbf800000)).to_bits(), 0x3c3a2e8c, "powf 42b00000 bf800000");
        assert_eq!(powf(f32::from_bits(0x42b00000), f32::from_bits(0x40400000)).to_bits(), 0x49266000, "powf 42b00000 40400000");
        assert_eq!(powf(f32::from_bits(0xc2ae0000), f32::from_bits(0x3f000000)).to_bits(), 0xffc00000, "powf c2ae0000 3f000000");
        assert_eq!(powf(f32::from_bits(0xc2ae0000), f32::from_bits(0x40000000)).to_bits(), 0x45ec8800, "powf c2ae0000 40000000");
        assert_eq!(powf(f32::from_bits(0xc2ae0000), f32::from_bits(0xbf800000)).to_bits(), 0xbc3c5264, "powf c2ae0000 bf800000");
        assert_eq!(powf(f32::from_bits(0xc2ae0000), f32::from_bits(0x40400000)).to_bits(), 0xc920c470, "powf c2ae0000 40400000");
        assert_eq!(powf(f32::from_bits(0x40e00000), f32::from_bits(0x3f000000)).to_bits(), 0x402953fd, "powf 40e00000 3f000000");
        assert_eq!(powf(f32::from_bits(0x40e00000), f32::from_bits(0x40000000)).to_bits(), 0x42440000, "powf 40e00000 40000000");
        assert_eq!(powf(f32::from_bits(0x40e00000), f32::from_bits(0xbf800000)).to_bits(), 0x3e124925, "powf 40e00000 bf800000");
        assert_eq!(powf(f32::from_bits(0x40e00000), f32::from_bits(0x40400000)).to_bits(), 0x43ab8000, "powf 40e00000 40400000");
        assert_eq!(log10f(f32::from_bits(0x00000000)).to_bits(), 0xff800000, "log10f 00000000");
        assert_eq!(log10f(f32::from_bits(0x80000000)).to_bits(), 0xff800000, "log10f 80000000");
        assert_eq!(log10f(f32::from_bits(0x3f800000)).to_bits(), 0x00000000, "log10f 3f800000");
        assert_eq!(log10f(f32::from_bits(0xbf800000)).to_bits(), 0x7fc00000, "log10f bf800000");
        assert_eq!(log10f(f32::from_bits(0x3f000000)).to_bits(), 0xbe9a209b, "log10f 3f000000");
        assert_eq!(log10f(f32::from_bits(0xbf000000)).to_bits(), 0x7fc00000, "log10f bf000000");
        assert_eq!(log10f(f32::from_bits(0x3fc00000)).to_bits(), 0x3e345144, "log10f 3fc00000");
        assert_eq!(log10f(f32::from_bits(0x40000000)).to_bits(), 0x3e9a209b, "log10f 40000000");
        assert_eq!(log10f(f32::from_bits(0x40490fdb)).to_bits(), 0x3efe8a6e, "log10f 40490fdb");
        assert_eq!(log10f(f32::from_bits(0x42c80000)).to_bits(), 0x40000000, "log10f 42c80000");
        assert_eq!(log10f(f32::from_bits(0xc2c80000)).to_bits(), 0x7fc00000, "log10f c2c80000");
        assert_eq!(log10f(f32::from_bits(0x447a0000)).to_bits(), 0x40400000, "log10f 447a0000");
        assert_eq!(log10f(f32::from_bits(0x322bcc77)).to_bits(), 0xc1000000, "log10f 322bcc77");
        assert_eq!(log10f(f32::from_bits(0xb22bcc77)).to_bits(), 0x7fc00000, "log10f b22bcc77");
        assert_eq!(log10f(f32::from_bits(0x3c000000)).to_bits(), 0xc006dc87, "log10f 3c000000");
        assert_eq!(log10f(f32::from_bits(0x39000000)).to_bits(), 0xc07a74fb, "log10f 39000000");
        assert_eq!(log10f(f32::from_bits(0x0da24260)).to_bits(), 0xc1f00000, "log10f 0da24260");
        assert_eq!(log10f(f32::from_bits(0x47f12000)).to_bits(), 0x40a2edab, "log10f 47f12000");
        assert_eq!(log10f(f32::from_bits(0xbf490fdb)).to_bits(), 0x7fc00000, "log10f bf490fdb");
        assert_eq!(log10f(f32::from_bits(0x3f490fdb)).to_bits(), 0xbdd6db1c, "log10f 3f490fdb");
        assert_eq!(log10f(f32::from_bits(0x41200000)).to_bits(), 0x3f800000, "log10f 41200000");
        assert_eq!(log10f(f32::from_bits(0xc1200000)).to_bits(), 0x7fc00000, "log10f c1200000");
        assert_eq!(log10f(f32::from_bits(0x3eaaaa9f)).to_bits(), 0xbef4494c, "log10f 3eaaaa9f");
        assert_eq!(log10f(f32::from_bits(0x42b00000)).to_bits(), 0x3ff8e4cf, "log10f 42b00000");
        assert_eq!(log10f(f32::from_bits(0xc2ae0000)).to_bits(), 0x7fc00000, "log10f c2ae0000");
        assert_eq!(log10f(f32::from_bits(0x40e00000)).to_bits(), 0x3f585858, "log10f 40e00000");
        assert_eq!(logf(f32::from_bits(0x00000000)).to_bits(), 0xff800000, "logf 00000000");
        assert_eq!(logf(f32::from_bits(0x80000000)).to_bits(), 0xff800000, "logf 80000000");
        assert_eq!(logf(f32::from_bits(0x3f800000)).to_bits(), 0x00000000, "logf 3f800000");
        assert_eq!(logf(f32::from_bits(0xbf800000)).to_bits(), 0x7fc00000, "logf bf800000");
        assert_eq!(logf(f32::from_bits(0x3f000000)).to_bits(), 0xbf317218, "logf 3f000000");
        assert_eq!(logf(f32::from_bits(0xbf000000)).to_bits(), 0x7fc00000, "logf bf000000");
        assert_eq!(logf(f32::from_bits(0x3fc00000)).to_bits(), 0x3ecf991f, "logf 3fc00000");
        assert_eq!(logf(f32::from_bits(0x40000000)).to_bits(), 0x3f317218, "logf 40000000");
        assert_eq!(logf(f32::from_bits(0x40490fdb)).to_bits(), 0x3f928683, "logf 40490fdb");
        assert_eq!(logf(f32::from_bits(0x42c80000)).to_bits(), 0x40935d8e, "logf 42c80000");
        assert_eq!(logf(f32::from_bits(0xc2c80000)).to_bits(), 0x7fc00000, "logf c2c80000");
        assert_eq!(logf(f32::from_bits(0x447a0000)).to_bits(), 0x40dd0c55, "logf 447a0000");
        assert_eq!(logf(f32::from_bits(0x322bcc77)).to_bits(), 0xc1935d8e, "logf 322bcc77");
        assert_eq!(logf(f32::from_bits(0xb22bcc77)).to_bits(), 0x7fc00000, "logf b22bcc77");
        assert_eq!(logf(f32::from_bits(0x3c000000)).to_bits(), 0xc09b43d5, "logf 3c000000");
        assert_eq!(logf(f32::from_bits(0x39000000)).to_bits(), 0xc1102cb3, "logf 39000000");
        assert_eq!(logf(f32::from_bits(0x0da24260)).to_bits(), 0xc28a27b5, "logf 0da24260");
        assert_eq!(logf(f32::from_bits(0x47f12000)).to_bits(), 0x413b9408, "logf 47f12000");
        assert_eq!(logf(f32::from_bits(0xbf490fdb)).to_bits(), 0x7fc00000, "logf bf490fdb");
        assert_eq!(logf(f32::from_bits(0x3f490fdb)).to_bits(), 0xbe775cac, "logf 3f490fdb");
        assert_eq!(logf(f32::from_bits(0x41200000)).to_bits(), 0x40135d8e, "logf 41200000");
        assert_eq!(logf(f32::from_bits(0xc1200000)).to_bits(), 0x7fc00000, "logf c1200000");
        assert_eq!(logf(f32::from_bits(0x3eaaaa9f)).to_bits(), 0xbf8c9f5d, "logf 3eaaaa9f");
        assert_eq!(logf(f32::from_bits(0x42b00000)).to_bits(), 0x408f4658, "logf 42b00000");
        assert_eq!(logf(f32::from_bits(0xc2ae0000)).to_bits(), 0x7fc00000, "logf c2ae0000");
        assert_eq!(logf(f32::from_bits(0x40e00000)).to_bits(), 0x3ff91395, "logf 40e00000");
        assert_eq!(sinf(f32::from_bits(0x00000000)).to_bits(), 0x00000000, "sinf 00000000");
        assert_eq!(sinf(f32::from_bits(0x80000000)).to_bits(), 0x80000000, "sinf 80000000");
        assert_eq!(sinf(f32::from_bits(0x3f800000)).to_bits(), 0x3f576aa4, "sinf 3f800000");
        assert_eq!(sinf(f32::from_bits(0xbf800000)).to_bits(), 0xbf576aa4, "sinf bf800000");
        assert_eq!(sinf(f32::from_bits(0x3f000000)).to_bits(), 0x3ef57744, "sinf 3f000000");
        assert_eq!(sinf(f32::from_bits(0xbf000000)).to_bits(), 0xbef57744, "sinf bf000000");
        assert_eq!(sinf(f32::from_bits(0x3fc00000)).to_bits(), 0x3f7f5bd5, "sinf 3fc00000");
        assert_eq!(sinf(f32::from_bits(0x40000000)).to_bits(), 0x3f68c7b7, "sinf 40000000");
        assert_eq!(sinf(f32::from_bits(0x40490fdb)).to_bits(), 0xb3bbbd2e, "sinf 40490fdb");
        assert_eq!(sinf(f32::from_bits(0x42c80000)).to_bits(), 0xbf01a12e, "sinf 42c80000");
        assert_eq!(sinf(f32::from_bits(0xc2c80000)).to_bits(), 0x3f01a12e, "sinf c2c80000");
        assert_eq!(sinf(f32::from_bits(0x447a0000)).to_bits(), 0x3f53ae61, "sinf 447a0000");
        assert_eq!(sinf(f32::from_bits(0x322bcc77)).to_bits(), 0x322bcc77, "sinf 322bcc77");
        assert_eq!(sinf(f32::from_bits(0xb22bcc77)).to_bits(), 0xb22bcc77, "sinf b22bcc77");
        assert_eq!(sinf(f32::from_bits(0x3c000000)).to_bits(), 0x3bffff55, "sinf 3c000000");
        assert_eq!(sinf(f32::from_bits(0x39000000)).to_bits(), 0x39000000, "sinf 39000000");
        assert_eq!(sinf(f32::from_bits(0x0da24260)).to_bits(), 0x0da24260, "sinf 0da24260");
        assert_eq!(sinf(f32::from_bits(0x47f12000)).to_bits(), 0xbf3d8337, "sinf 47f12000");
        assert_eq!(sinf(f32::from_bits(0xbf490fdb)).to_bits(), 0xbf3504f3, "sinf bf490fdb");
        assert_eq!(sinf(f32::from_bits(0x3f490fdb)).to_bits(), 0x3f3504f3, "sinf 3f490fdb");
        assert_eq!(sinf(f32::from_bits(0x41200000)).to_bits(), 0xbf0b44f8, "sinf 41200000");
        assert_eq!(sinf(f32::from_bits(0xc1200000)).to_bits(), 0x3f0b44f8, "sinf c1200000");
        assert_eq!(sinf(f32::from_bits(0x3eaaaa9f)).to_bits(), 0x3ea78605, "sinf 3eaaaa9f");
        assert_eq!(sinf(f32::from_bits(0x42b00000)).to_bits(), 0x3d10fdd0, "sinf 42b00000");
        assert_eq!(sinf(f32::from_bits(0xc2ae0000)).to_bits(), 0x3f5262a7, "sinf c2ae0000");
        assert_eq!(sinf(f32::from_bits(0x40e00000)).to_bits(), 0x3f283046, "sinf 40e00000");
        assert_eq!(cosf(f32::from_bits(0x00000000)).to_bits(), 0x3f800000, "cosf 00000000");
        assert_eq!(cosf(f32::from_bits(0x80000000)).to_bits(), 0x3f800000, "cosf 80000000");
        assert_eq!(cosf(f32::from_bits(0x3f800000)).to_bits(), 0x3f0a5140, "cosf 3f800000");
        assert_eq!(cosf(f32::from_bits(0xbf800000)).to_bits(), 0x3f0a5140, "cosf bf800000");
        assert_eq!(cosf(f32::from_bits(0x3f000000)).to_bits(), 0x3f60a940, "cosf 3f000000");
        assert_eq!(cosf(f32::from_bits(0xbf000000)).to_bits(), 0x3f60a940, "cosf bf000000");
        assert_eq!(cosf(f32::from_bits(0x3fc00000)).to_bits(), 0x3d90deaa, "cosf 3fc00000");
        assert_eq!(cosf(f32::from_bits(0x40000000)).to_bits(), 0xbed51133, "cosf 40000000");
        assert_eq!(cosf(f32::from_bits(0x40490fdb)).to_bits(), 0xbf800000, "cosf 40490fdb");
        assert_eq!(cosf(f32::from_bits(0x42c80000)).to_bits(), 0x3f5cc0ee, "cosf 42c80000");
        assert_eq!(cosf(f32::from_bits(0xc2c80000)).to_bits(), 0x3f5cc0ee, "cosf c2c80000");
        assert_eq!(cosf(f32::from_bits(0x447a0000)).to_bits(), 0x3f0ff813, "cosf 447a0000");
        assert_eq!(cosf(f32::from_bits(0x322bcc77)).to_bits(), 0x3f800000, "cosf 322bcc77");
        assert_eq!(cosf(f32::from_bits(0xb22bcc77)).to_bits(), 0x3f800000, "cosf b22bcc77");
        assert_eq!(cosf(f32::from_bits(0x3c000000)).to_bits(), 0x3f7ffe00, "cosf 3c000000");
        assert_eq!(cosf(f32::from_bits(0x39000000)).to_bits(), 0x3f800000, "cosf 39000000");
        assert_eq!(cosf(f32::from_bits(0x0da24260)).to_bits(), 0x3f800000, "cosf 0da24260");
        assert_eq!(cosf(f32::from_bits(0x47f12000)).to_bits(), 0xbf2c1b84, "cosf 47f12000");
        assert_eq!(cosf(f32::from_bits(0xbf490fdb)).to_bits(), 0x3f3504f3, "cosf bf490fdb");
        assert_eq!(cosf(f32::from_bits(0x3f490fdb)).to_bits(), 0x3f3504f3, "cosf 3f490fdb");
        assert_eq!(cosf(f32::from_bits(0x41200000)).to_bits(), 0xbf56cd64, "cosf 41200000");
        assert_eq!(cosf(f32::from_bits(0xc1200000)).to_bits(), 0xbf56cd64, "cosf c1200000");
        assert_eq!(cosf(f32::from_bits(0x3eaaaa9f)).to_bits(), 0x3f71e8b5, "cosf 3eaaaa9f");
        assert_eq!(cosf(f32::from_bits(0x42b00000)).to_bits(), 0x3f7fd6ed, "cosf 42b00000");
        assert_eq!(cosf(f32::from_bits(0xc2ae0000)).to_bits(), 0x3f11db28, "cosf c2ae0000");
        assert_eq!(cosf(f32::from_bits(0x40e00000)).to_bits(), 0x3f40ffbd, "cosf 40e00000");
        let (s, c) = sincosf(f32::from_bits(0x00000000)); assert_eq!((s.to_bits(), c.to_bits()), (0x00000000, 0x3f800000), "sincos 00000000");
        let (s, c) = sincosf(f32::from_bits(0x80000000)); assert_eq!((s.to_bits(), c.to_bits()), (0x80000000, 0x3f800000), "sincos 80000000");
        let (s, c) = sincosf(f32::from_bits(0x3f800000)); assert_eq!((s.to_bits(), c.to_bits()), (0x3f576aa4, 0x3f0a513f), "sincos 3f800000");
        let (s, c) = sincosf(f32::from_bits(0xbf800000)); assert_eq!((s.to_bits(), c.to_bits()), (0xbf576aa4, 0x3f0a513f), "sincos bf800000");
        let (s, c) = sincosf(f32::from_bits(0x3f000000)); assert_eq!((s.to_bits(), c.to_bits()), (0x3ef57744, 0x3f60a93e), "sincos 3f000000");
        let (s, c) = sincosf(f32::from_bits(0xbf000000)); assert_eq!((s.to_bits(), c.to_bits()), (0xbef57744, 0x3f60a93e), "sincos bf000000");
        let (s, c) = sincosf(f32::from_bits(0x3fc00000)); assert_eq!((s.to_bits(), c.to_bits()), (0x3f7f5bd4, 0x3d90de94), "sincos 3fc00000");
        let (s, c) = sincosf(f32::from_bits(0x40000000)); assert_eq!((s.to_bits(), c.to_bits()), (0x3f68c7b7, 0xbed51138), "sincos 40000000");
        let (s, c) = sincosf(f32::from_bits(0x40490fdb)); assert_eq!((s.to_bits(), c.to_bits()), (0xb3bbbd2e, 0xbf7fffff), "sincos 40490fdb");
        let (s, c) = sincosf(f32::from_bits(0x42c80000)); assert_eq!((s.to_bits(), c.to_bits()), (0xbf01a12e, 0x3f5cc0d2), "sincos 42c80000");
        let (s, c) = sincosf(f32::from_bits(0xc2c80000)); assert_eq!((s.to_bits(), c.to_bits()), (0x3f01a12e, 0x3f5cc0d2), "sincos c2c80000");
        let (s, c) = sincosf(f32::from_bits(0x447a0000)); assert_eq!((s.to_bits(), c.to_bits()), (0x3f53ae60, 0x3f0ff7d5), "sincos 447a0000");
        let (s, c) = sincosf(f32::from_bits(0x322bcc77)); assert_eq!((s.to_bits(), c.to_bits()), (0x322bcc77, 0x3f800000), "sincos 322bcc77");
        let (s, c) = sincosf(f32::from_bits(0xb22bcc77)); assert_eq!((s.to_bits(), c.to_bits()), (0xb22bcc77, 0x3f800000), "sincos b22bcc77");
        let (s, c) = sincosf(f32::from_bits(0x3c000000)); assert_eq!((s.to_bits(), c.to_bits()), (0x3bffff55, 0x3f7ffdff), "sincos 3c000000");
        let (s, c) = sincosf(f32::from_bits(0x39000000)); assert_eq!((s.to_bits(), c.to_bits()), (0x39000000, 0x3f7fffff), "sincos 39000000");
        let (s, c) = sincosf(f32::from_bits(0x0da24260)); assert_eq!((s.to_bits(), c.to_bits()), (0x0da24260, 0x3f800000), "sincos 0da24260");
        let (s, c) = sincosf(f32::from_bits(0x47f12000)); assert_eq!((s.to_bits(), c.to_bits()), (0xbf3d8328, 0xbf2c32f0), "sincos 47f12000");
        let (s, c) = sincosf(f32::from_bits(0xbf490fdb)); assert_eq!((s.to_bits(), c.to_bits()), (0xbf3504f3, 0x3f3504f3), "sincos bf490fdb");
        let (s, c) = sincosf(f32::from_bits(0x3f490fdb)); assert_eq!((s.to_bits(), c.to_bits()), (0x3f3504f3, 0x3f3504f3), "sincos 3f490fdb");
        let (s, c) = sincosf(f32::from_bits(0x41200000)); assert_eq!((s.to_bits(), c.to_bits()), (0xbf0b44f7, 0xbf56cd67), "sincos 41200000");
        let (s, c) = sincosf(f32::from_bits(0xc1200000)); assert_eq!((s.to_bits(), c.to_bits()), (0x3f0b44f7, 0xbf56cd67), "sincos c1200000");
        let (s, c) = sincosf(f32::from_bits(0x3eaaaa9f)); assert_eq!((s.to_bits(), c.to_bits()), (0x3ea78605, 0x3f71e8b4), "sincos 3eaaaa9f");
        let (s, c) = sincosf(f32::from_bits(0x42b00000)); assert_eq!((s.to_bits(), c.to_bits()), (0x3d10fdcf, 0x3f7fd6ef), "sincos 42b00000");
        let (s, c) = sincosf(f32::from_bits(0xc2ae0000)); assert_eq!((s.to_bits(), c.to_bits()), (0x3f5262a7, 0x3f11dafd), "sincos c2ae0000");
        let (s, c) = sincosf(f32::from_bits(0x40e00000)); assert_eq!((s.to_bits(), c.to_bits()), (0x3f283046, 0x3f40ffc1), "sincos 40e00000");
        assert_eq!(tanf(f32::from_bits(0x00000000)).to_bits(), 0x00000000, "tanf 00000000");
        assert_eq!(tanf(f32::from_bits(0x80000000)).to_bits(), 0x80000000, "tanf 80000000");
        assert_eq!(tanf(f32::from_bits(0x3f800000)).to_bits(), 0x3fc75923, "tanf 3f800000");
        assert_eq!(tanf(f32::from_bits(0xbf800000)).to_bits(), 0xbfc75923, "tanf bf800000");
        assert_eq!(tanf(f32::from_bits(0x3f000000)).to_bits(), 0x3f0bda7b, "tanf 3f000000");
        assert_eq!(tanf(f32::from_bits(0xbf000000)).to_bits(), 0xbf0bda7b, "tanf bf000000");
        assert_eq!(tanf(f32::from_bits(0x3fc00000)).to_bits(), 0x41619f6b, "tanf 3fc00000");
        assert_eq!(tanf(f32::from_bits(0x40000000)).to_bits(), 0xc00bd7b1, "tanf 40000000");
        assert_eq!(tanf(f32::from_bits(0x40490fdb)).to_bits(), 0x33bbbd2e, "tanf 40490fdb");
        assert_eq!(tanf(f32::from_bits(0x42c80000)).to_bits(), 0xbf1653a7, "tanf 42c80000");
        assert_eq!(tanf(f32::from_bits(0xc2c80000)).to_bits(), 0x3f1653a7, "tanf c2c80000");
        assert_eq!(tanf(f32::from_bits(0x447a0000)).to_bits(), 0x3fbc3395, "tanf 447a0000");
        assert_eq!(tanf(f32::from_bits(0x322bcc77)).to_bits(), 0x322bcc77, "tanf 322bcc77");
        assert_eq!(tanf(f32::from_bits(0xb22bcc77)).to_bits(), 0xb22bcc77, "tanf b22bcc77");
        assert_eq!(tanf(f32::from_bits(0x3c000000)).to_bits(), 0x3c0000ab, "tanf 3c000000");
        assert_eq!(tanf(f32::from_bits(0x39000000)).to_bits(), 0x39000000, "tanf 39000000");
        assert_eq!(tanf(f32::from_bits(0x0da24260)).to_bits(), 0x0da24260, "tanf 0da24260");
        assert_eq!(tanf(f32::from_bits(0x47f12000)).to_bits(), 0x3f8cf1cc, "tanf 47f12000");
        assert_eq!(tanf(f32::from_bits(0xbf490fdb)).to_bits(), 0xbf800000, "tanf bf490fdb");
        assert_eq!(tanf(f32::from_bits(0x3f490fdb)).to_bits(), 0x3f800000, "tanf 3f490fdb");
        assert_eq!(tanf(f32::from_bits(0x41200000)).to_bits(), 0x3f25fafa, "tanf 41200000");
        assert_eq!(tanf(f32::from_bits(0xc1200000)).to_bits(), 0xbf25fafa, "tanf c1200000");
        assert_eq!(tanf(f32::from_bits(0x3eaaaa9f)).to_bits(), 0x3eb14818, "tanf 3eaaaa9f");
        assert_eq!(tanf(f32::from_bits(0x42b00000)).to_bits(), 0x3d111516, "tanf 42b00000");
        assert_eq!(tanf(f32::from_bits(0xc2ae0000)).to_bits(), 0x3fb8a123, "tanf c2ae0000");
        assert_eq!(tanf(f32::from_bits(0x40e00000)).to_bits(), 0x3f5f1737, "tanf 40e00000");
        assert_eq!(exp_d(f64::from_bits(0x0000000000000000)).to_bits(), 0x3ff0000000000000, "exp_d 0000000000000000");
        assert_eq!(exp_d(f64::from_bits(0x8000000000000000)).to_bits(), 0x3ff0000000000000, "exp_d 8000000000000000");
        assert_eq!(exp_d(f64::from_bits(0x3ff0000000000000)).to_bits(), 0x4005bf0a8b145769, "exp_d 3ff0000000000000");
        assert_eq!(exp_d(f64::from_bits(0xbff0000000000000)).to_bits(), 0x3fd78b56362cef38, "exp_d bff0000000000000");
        assert_eq!(exp_d(f64::from_bits(0x3fe0000000000000)).to_bits(), 0x3ffa61298e1e069c, "exp_d 3fe0000000000000");
        assert_eq!(exp_d(f64::from_bits(0xbfe0000000000000)).to_bits(), 0x3fe368b2fc6f960a, "exp_d bfe0000000000000");
        assert_eq!(exp_d(f64::from_bits(0x4000000000000000)).to_bits(), 0x401d8e64b8d4ddae, "exp_d 4000000000000000");
        assert_eq!(exp_d(f64::from_bits(0xc000000000000000)).to_bits(), 0x3fc152aaa3bf81cc, "exp_d c000000000000000");
        assert_eq!(exp_d(f64::from_bits(0x3e112e0be826d695)).to_bits(), 0x3ff000000044b830, "exp_d 3e112e0be826d695");
        assert_eq!(exp_d(f64::from_bits(0x39b4484bfeebc2a0)).to_bits(), 0x3ff0000000000000, "exp_d 39b4484bfeebc2a0");
        assert_eq!(exp_d(f64::from_bits(0x4085e00000000000)).to_bits(), 0x7f0d945df4f8ec8e, "exp_d 4085e00000000000");
        assert_eq!(exp_d(f64::from_bits(0xc085e00000000000)).to_bits(), 0x00d14f2b0fb9307f, "exp_d c085e00000000000");
        assert_eq!(exp_d(f64::from_bits(0x40862e42fefa39ef)).to_bits(), 0x7fefffffffffff2a, "exp_d 40862e42fefa39ef");
        assert_eq!(exp_d(f64::from_bits(0xc0874046dfefd9d0)).to_bits(), 0x0000000000000002, "exp_d c0874046dfefd9d0");
        assert_eq!(exp_d(f64::from_bits(0xc0874910d52d3051)).to_bits(), 0x0000000000000000, "exp_d c0874910d52d3051");
        assert_eq!(exp_d(f64::from_bits(0x400921fb54442d18)).to_bits(), 0x403724046eb09339, "exp_d 400921fb54442d18");
        assert_eq!(exp_d(f64::from_bits(0x7e37e43c8800759c)).to_bits(), 0x7ff0000000000000, "exp_d 7e37e43c8800759c");
        assert_eq!(exp_d(f64::from_bits(0xfe37e43c8800759c)).to_bits(), 0x0000000000000000, "exp_d fe37e43c8800759c");
        assert_eq!(exp_d(f64::from_bits(0x3fd7ae147ae147ae)).to_bits(), 0x3ff729ebc574421d, "exp_d 3fd7ae147ae147ae");
        assert_eq!(exp_d(f64::from_bits(0x3ff00068db8bac71)).to_bits(), 0x4005bf9911109911, "exp_d 3ff00068db8bac71");
        assert_eq!(fmaxf(f32::from_bits(0x00000000), f32::from_bits(0x3f800000)).to_bits(), 0x3f800000, "fmax 00000000 3f800000");
        assert_eq!(fminf(f32::from_bits(0x00000000), f32::from_bits(0x3f800000)).to_bits(), 0x00000000, "fmin 00000000 3f800000");
        assert_eq!(fmaxf(f32::from_bits(0x80000000), f32::from_bits(0x3f800000)).to_bits(), 0x3f800000, "fmax 80000000 3f800000");
        assert_eq!(fminf(f32::from_bits(0x80000000), f32::from_bits(0x3f800000)).to_bits(), 0x80000000, "fmin 80000000 3f800000");
        assert_eq!(fmaxf(f32::from_bits(0x3f800000), f32::from_bits(0x3f800000)).to_bits(), 0x3f800000, "fmax 3f800000 3f800000");
        assert_eq!(fminf(f32::from_bits(0x3f800000), f32::from_bits(0x3f800000)).to_bits(), 0x3f800000, "fmin 3f800000 3f800000");
        assert_eq!(fmaxf(f32::from_bits(0xbf800000), f32::from_bits(0x3f800000)).to_bits(), 0x3f800000, "fmax bf800000 3f800000");
        assert_eq!(fminf(f32::from_bits(0xbf800000), f32::from_bits(0x3f800000)).to_bits(), 0xbf800000, "fmin bf800000 3f800000");
        assert_eq!(fmaxf(f32::from_bits(0x3f000000), f32::from_bits(0x3f800000)).to_bits(), 0x3f800000, "fmax 3f000000 3f800000");
        assert_eq!(fminf(f32::from_bits(0x3f000000), f32::from_bits(0x3f800000)).to_bits(), 0x3f000000, "fmin 3f000000 3f800000");
        assert_eq!(fmaxf(f32::from_bits(0xbf000000), f32::from_bits(0x3f800000)).to_bits(), 0x3f800000, "fmax bf000000 3f800000");
        assert_eq!(fminf(f32::from_bits(0xbf000000), f32::from_bits(0x3f800000)).to_bits(), 0xbf000000, "fmin bf000000 3f800000");
        assert_eq!(fmaxf(f32::from_bits(0x3fc00000), f32::from_bits(0x3f800000)).to_bits(), 0x3fc00000, "fmax 3fc00000 3f800000");
        assert_eq!(fminf(f32::from_bits(0x3fc00000), f32::from_bits(0x3f800000)).to_bits(), 0x3f800000, "fmin 3fc00000 3f800000");
        assert_eq!(fmaxf(f32::from_bits(0x40000000), f32::from_bits(0x3f800000)).to_bits(), 0x40000000, "fmax 40000000 3f800000");
        assert_eq!(fminf(f32::from_bits(0x40000000), f32::from_bits(0x3f800000)).to_bits(), 0x3f800000, "fmin 40000000 3f800000");
        assert_eq!(fmaxf(f32::from_bits(0x40490fdb), f32::from_bits(0x3f800000)).to_bits(), 0x40490fdb, "fmax 40490fdb 3f800000");
        assert_eq!(fminf(f32::from_bits(0x40490fdb), f32::from_bits(0x3f800000)).to_bits(), 0x3f800000, "fmin 40490fdb 3f800000");
        assert_eq!(fmaxf(f32::from_bits(0x42c80000), f32::from_bits(0x3f800000)).to_bits(), 0x42c80000, "fmax 42c80000 3f800000");
        assert_eq!(fminf(f32::from_bits(0x42c80000), f32::from_bits(0x3f800000)).to_bits(), 0x3f800000, "fmin 42c80000 3f800000");
        assert_eq!(fmaxf(f32::from_bits(0xc2c80000), f32::from_bits(0x3f800000)).to_bits(), 0x3f800000, "fmax c2c80000 3f800000");
        assert_eq!(fminf(f32::from_bits(0xc2c80000), f32::from_bits(0x3f800000)).to_bits(), 0xc2c80000, "fmin c2c80000 3f800000");
        assert_eq!(fmaxf(f32::from_bits(0x447a0000), f32::from_bits(0x3f800000)).to_bits(), 0x447a0000, "fmax 447a0000 3f800000");
        assert_eq!(fminf(f32::from_bits(0x447a0000), f32::from_bits(0x3f800000)).to_bits(), 0x3f800000, "fmin 447a0000 3f800000");
        assert_eq!(fmaxf(f32::from_bits(0x322bcc77), f32::from_bits(0x3f800000)).to_bits(), 0x3f800000, "fmax 322bcc77 3f800000");
        assert_eq!(fminf(f32::from_bits(0x322bcc77), f32::from_bits(0x3f800000)).to_bits(), 0x322bcc77, "fmin 322bcc77 3f800000");
        assert_eq!(fmaxf(f32::from_bits(0xb22bcc77), f32::from_bits(0x3f800000)).to_bits(), 0x3f800000, "fmax b22bcc77 3f800000");
        assert_eq!(fminf(f32::from_bits(0xb22bcc77), f32::from_bits(0x3f800000)).to_bits(), 0xb22bcc77, "fmin b22bcc77 3f800000");
        assert_eq!(fmaxf(f32::from_bits(0x3c000000), f32::from_bits(0x3f800000)).to_bits(), 0x3f800000, "fmax 3c000000 3f800000");
        assert_eq!(fminf(f32::from_bits(0x3c000000), f32::from_bits(0x3f800000)).to_bits(), 0x3c000000, "fmin 3c000000 3f800000");
        assert_eq!(fmaxf(f32::from_bits(0x39000000), f32::from_bits(0x3f800000)).to_bits(), 0x3f800000, "fmax 39000000 3f800000");
        assert_eq!(fminf(f32::from_bits(0x39000000), f32::from_bits(0x3f800000)).to_bits(), 0x39000000, "fmin 39000000 3f800000");
        assert_eq!(fmaxf(f32::from_bits(0x0da24260), f32::from_bits(0x3f800000)).to_bits(), 0x3f800000, "fmax 0da24260 3f800000");
        assert_eq!(fminf(f32::from_bits(0x0da24260), f32::from_bits(0x3f800000)).to_bits(), 0x0da24260, "fmin 0da24260 3f800000");
        assert_eq!(fmaxf(f32::from_bits(0x47f12000), f32::from_bits(0x3f800000)).to_bits(), 0x47f12000, "fmax 47f12000 3f800000");
        assert_eq!(fminf(f32::from_bits(0x47f12000), f32::from_bits(0x3f800000)).to_bits(), 0x3f800000, "fmin 47f12000 3f800000");
        assert_eq!(fmaxf(f32::from_bits(0xbf490fdb), f32::from_bits(0x3f800000)).to_bits(), 0x3f800000, "fmax bf490fdb 3f800000");
        assert_eq!(fminf(f32::from_bits(0xbf490fdb), f32::from_bits(0x3f800000)).to_bits(), 0xbf490fdb, "fmin bf490fdb 3f800000");
        assert_eq!(fmaxf(f32::from_bits(0x3f490fdb), f32::from_bits(0x3f800000)).to_bits(), 0x3f800000, "fmax 3f490fdb 3f800000");
        assert_eq!(fminf(f32::from_bits(0x3f490fdb), f32::from_bits(0x3f800000)).to_bits(), 0x3f490fdb, "fmin 3f490fdb 3f800000");
        assert_eq!(fmaxf(f32::from_bits(0x41200000), f32::from_bits(0x3f800000)).to_bits(), 0x41200000, "fmax 41200000 3f800000");
        assert_eq!(fminf(f32::from_bits(0x41200000), f32::from_bits(0x3f800000)).to_bits(), 0x3f800000, "fmin 41200000 3f800000");
        assert_eq!(fmaxf(f32::from_bits(0xc1200000), f32::from_bits(0x3f800000)).to_bits(), 0x3f800000, "fmax c1200000 3f800000");
        assert_eq!(fminf(f32::from_bits(0xc1200000), f32::from_bits(0x3f800000)).to_bits(), 0xc1200000, "fmin c1200000 3f800000");
        assert_eq!(fmaxf(f32::from_bits(0x3eaaaa9f), f32::from_bits(0x3f800000)).to_bits(), 0x3f800000, "fmax 3eaaaa9f 3f800000");
        assert_eq!(fminf(f32::from_bits(0x3eaaaa9f), f32::from_bits(0x3f800000)).to_bits(), 0x3eaaaa9f, "fmin 3eaaaa9f 3f800000");
        assert_eq!(fmaxf(f32::from_bits(0x42b00000), f32::from_bits(0x3f800000)).to_bits(), 0x42b00000, "fmax 42b00000 3f800000");
        assert_eq!(fminf(f32::from_bits(0x42b00000), f32::from_bits(0x3f800000)).to_bits(), 0x3f800000, "fmin 42b00000 3f800000");
        assert_eq!(fmaxf(f32::from_bits(0xc2ae0000), f32::from_bits(0x3f800000)).to_bits(), 0x3f800000, "fmax c2ae0000 3f800000");
        assert_eq!(fminf(f32::from_bits(0xc2ae0000), f32::from_bits(0x3f800000)).to_bits(), 0xc2ae0000, "fmin c2ae0000 3f800000");
        assert_eq!(fmaxf(f32::from_bits(0x40e00000), f32::from_bits(0x3f800000)).to_bits(), 0x40e00000, "fmax 40e00000 3f800000");
        assert_eq!(fminf(f32::from_bits(0x40e00000), f32::from_bits(0x3f800000)).to_bits(), 0x3f800000, "fmin 40e00000 3f800000");
        assert_eq!(pow_exp_tail(f64::from_bits(0x3fe0000000000000), false).to_bits(), 0x3ffa61298e1df9ee, "powtail 3fe0000000000000");
        assert_eq!(pow_exp_tail(f64::from_bits(0xbfe0000000000000), false).to_bits(), 0x3fe368b2fc6f8caf, "powtail bfe0000000000000");
        assert_eq!(pow_exp_tail(f64::from_bits(0x4008000000000000), false).to_bits(), 0x403415e5bf6fb106, "powtail 4008000000000000");
        assert_eq!(pow_exp_tail(f64::from_bits(0xc008000000000000), false).to_bits(), 0x3fa97db0ccceb0b0, "powtail c008000000000000");
    }

    #[test]
    fn matches_the_cxx_library_bit_for_bit_fma() {
        if !cpu_has_fma() {
            return; // the goldens are the FMA path's
        }
        set_force_no_fma(false);
        assert_eq!(expf(f32::from_bits(0x00000000)).to_bits(), 0x3f800000, "expf 00000000");
        assert_eq!(expf(f32::from_bits(0x80000000)).to_bits(), 0x3f800000, "expf 80000000");
        assert_eq!(expf(f32::from_bits(0x3f800000)).to_bits(), 0x402df854, "expf 3f800000");
        assert_eq!(expf(f32::from_bits(0xbf800000)).to_bits(), 0x3ebc5ab2, "expf bf800000");
        assert_eq!(expf(f32::from_bits(0x3f000000)).to_bits(), 0x3fd3094c, "expf 3f000000");
        assert_eq!(expf(f32::from_bits(0xbf000000)).to_bits(), 0x3f1b4598, "expf bf000000");
        assert_eq!(expf(f32::from_bits(0x3fc00000)).to_bits(), 0x408f69ff, "expf 3fc00000");
        assert_eq!(expf(f32::from_bits(0x40000000)).to_bits(), 0x40ec7326, "expf 40000000");
        assert_eq!(expf(f32::from_bits(0x40490fdb)).to_bits(), 0x41b92025, "expf 40490fdb");
        assert_eq!(expf(f32::from_bits(0x42c80000)).to_bits(), 0x7f800000, "expf 42c80000");
        assert_eq!(expf(f32::from_bits(0xc2c80000)).to_bits(), 0x0000001b, "expf c2c80000");
        assert_eq!(expf(f32::from_bits(0x447a0000)).to_bits(), 0x7f800000, "expf 447a0000");
        assert_eq!(expf(f32::from_bits(0x322bcc77)).to_bits(), 0x3f800000, "expf 322bcc77");
        assert_eq!(expf(f32::from_bits(0xb22bcc77)).to_bits(), 0x3f800000, "expf b22bcc77");
        assert_eq!(expf(f32::from_bits(0x3c000000)).to_bits(), 0x3f810101, "expf 3c000000");
        assert_eq!(expf(f32::from_bits(0x39000000)).to_bits(), 0x3f800400, "expf 39000000");
        assert_eq!(expf(f32::from_bits(0x0da24260)).to_bits(), 0x3f800000, "expf 0da24260");
        assert_eq!(expf(f32::from_bits(0x47f12000)).to_bits(), 0x7f800000, "expf 47f12000");
        assert_eq!(expf(f32::from_bits(0xbf490fdb)).to_bits(), 0x3ee970b9, "expf bf490fdb");
        assert_eq!(expf(f32::from_bits(0x3f490fdb)).to_bits(), 0x400c5eb3, "expf 3f490fdb");
        assert_eq!(expf(f32::from_bits(0x41200000)).to_bits(), 0x46ac14ee, "expf 41200000");
        assert_eq!(expf(f32::from_bits(0xc1200000)).to_bits(), 0x383e6bce, "expf c1200000");
        assert_eq!(expf(f32::from_bits(0x3eaaaa9f)).to_bits(), 0x3fb2a369, "expf 3eaaaa9f");
        assert_eq!(expf(f32::from_bits(0x42b00000)).to_bits(), 0x7ef882b7, "expf 42b00000");
        assert_eq!(expf(f32::from_bits(0xc2ae0000)).to_bits(), 0x00b33687, "expf c2ae0000");
        assert_eq!(expf(f32::from_bits(0x40e00000)).to_bits(), 0x44891443, "expf 40e00000");
        assert_eq!(powf(f32::from_bits(0x00000000), f32::from_bits(0x3f000000)).to_bits(), 0x00000000, "powf 00000000 3f000000");
        assert_eq!(powf(f32::from_bits(0x00000000), f32::from_bits(0x40000000)).to_bits(), 0x00000000, "powf 00000000 40000000");
        assert_eq!(powf(f32::from_bits(0x00000000), f32::from_bits(0xbf800000)).to_bits(), 0x7f800000, "powf 00000000 bf800000");
        assert_eq!(powf(f32::from_bits(0x00000000), f32::from_bits(0x40400000)).to_bits(), 0x00000000, "powf 00000000 40400000");
        assert_eq!(powf(f32::from_bits(0x80000000), f32::from_bits(0x3f000000)).to_bits(), 0x00000000, "powf 80000000 3f000000");
        assert_eq!(powf(f32::from_bits(0x80000000), f32::from_bits(0x40000000)).to_bits(), 0x00000000, "powf 80000000 40000000");
        assert_eq!(powf(f32::from_bits(0x80000000), f32::from_bits(0xbf800000)).to_bits(), 0xff800000, "powf 80000000 bf800000");
        assert_eq!(powf(f32::from_bits(0x80000000), f32::from_bits(0x40400000)).to_bits(), 0x80000000, "powf 80000000 40400000");
        assert_eq!(powf(f32::from_bits(0x3f800000), f32::from_bits(0x3f000000)).to_bits(), 0x3f800000, "powf 3f800000 3f000000");
        assert_eq!(powf(f32::from_bits(0x3f800000), f32::from_bits(0x40000000)).to_bits(), 0x3f800000, "powf 3f800000 40000000");
        assert_eq!(powf(f32::from_bits(0x3f800000), f32::from_bits(0xbf800000)).to_bits(), 0x3f800000, "powf 3f800000 bf800000");
        assert_eq!(powf(f32::from_bits(0x3f800000), f32::from_bits(0x40400000)).to_bits(), 0x3f800000, "powf 3f800000 40400000");
        assert_eq!(powf(f32::from_bits(0xbf800000), f32::from_bits(0x3f000000)).to_bits(), 0xffc00000, "powf bf800000 3f000000");
        assert_eq!(powf(f32::from_bits(0xbf800000), f32::from_bits(0x40000000)).to_bits(), 0x3f800000, "powf bf800000 40000000");
        assert_eq!(powf(f32::from_bits(0xbf800000), f32::from_bits(0xbf800000)).to_bits(), 0xbf800000, "powf bf800000 bf800000");
        assert_eq!(powf(f32::from_bits(0xbf800000), f32::from_bits(0x40400000)).to_bits(), 0xbf800000, "powf bf800000 40400000");
        assert_eq!(powf(f32::from_bits(0x3f000000), f32::from_bits(0x3f000000)).to_bits(), 0x3f3504f3, "powf 3f000000 3f000000");
        assert_eq!(powf(f32::from_bits(0x3f000000), f32::from_bits(0x40000000)).to_bits(), 0x3e800000, "powf 3f000000 40000000");
        assert_eq!(powf(f32::from_bits(0x3f000000), f32::from_bits(0xbf800000)).to_bits(), 0x40000000, "powf 3f000000 bf800000");
        assert_eq!(powf(f32::from_bits(0x3f000000), f32::from_bits(0x40400000)).to_bits(), 0x3e000000, "powf 3f000000 40400000");
        assert_eq!(powf(f32::from_bits(0xbf000000), f32::from_bits(0x3f000000)).to_bits(), 0xffc00000, "powf bf000000 3f000000");
        assert_eq!(powf(f32::from_bits(0xbf000000), f32::from_bits(0x40000000)).to_bits(), 0x3e800000, "powf bf000000 40000000");
        assert_eq!(powf(f32::from_bits(0xbf000000), f32::from_bits(0xbf800000)).to_bits(), 0xc0000000, "powf bf000000 bf800000");
        assert_eq!(powf(f32::from_bits(0xbf000000), f32::from_bits(0x40400000)).to_bits(), 0xbe000000, "powf bf000000 40400000");
        assert_eq!(powf(f32::from_bits(0x3fc00000), f32::from_bits(0x3f000000)).to_bits(), 0x3f9cc471, "powf 3fc00000 3f000000");
        assert_eq!(powf(f32::from_bits(0x3fc00000), f32::from_bits(0x40000000)).to_bits(), 0x40100000, "powf 3fc00000 40000000");
        assert_eq!(powf(f32::from_bits(0x3fc00000), f32::from_bits(0xbf800000)).to_bits(), 0x3f2aaaab, "powf 3fc00000 bf800000");
        assert_eq!(powf(f32::from_bits(0x3fc00000), f32::from_bits(0x40400000)).to_bits(), 0x40580000, "powf 3fc00000 40400000");
        assert_eq!(powf(f32::from_bits(0x40000000), f32::from_bits(0x3f000000)).to_bits(), 0x3fb504f3, "powf 40000000 3f000000");
        assert_eq!(powf(f32::from_bits(0x40000000), f32::from_bits(0x40000000)).to_bits(), 0x40800000, "powf 40000000 40000000");
        assert_eq!(powf(f32::from_bits(0x40000000), f32::from_bits(0xbf800000)).to_bits(), 0x3f000000, "powf 40000000 bf800000");
        assert_eq!(powf(f32::from_bits(0x40000000), f32::from_bits(0x40400000)).to_bits(), 0x41000000, "powf 40000000 40400000");
        assert_eq!(powf(f32::from_bits(0x40490fdb), f32::from_bits(0x3f000000)).to_bits(), 0x3fe2dfc5, "powf 40490fdb 3f000000");
        assert_eq!(powf(f32::from_bits(0x40490fdb), f32::from_bits(0x40000000)).to_bits(), 0x411de9e7, "powf 40490fdb 40000000");
        assert_eq!(powf(f32::from_bits(0x40490fdb), f32::from_bits(0xbf800000)).to_bits(), 0x3ea2f983, "powf 40490fdb bf800000");
        assert_eq!(powf(f32::from_bits(0x40490fdb), f32::from_bits(0x40400000)).to_bits(), 0x41f80cdc, "powf 40490fdb 40400000");
        assert_eq!(powf(f32::from_bits(0x42c80000), f32::from_bits(0x3f000000)).to_bits(), 0x41200000, "powf 42c80000 3f000000");
        assert_eq!(powf(f32::from_bits(0x42c80000), f32::from_bits(0x40000000)).to_bits(), 0x461c4000, "powf 42c80000 40000000");
        assert_eq!(powf(f32::from_bits(0x42c80000), f32::from_bits(0xbf800000)).to_bits(), 0x3c23d70a, "powf 42c80000 bf800000");
        assert_eq!(powf(f32::from_bits(0x42c80000), f32::from_bits(0x40400000)).to_bits(), 0x49742400, "powf 42c80000 40400000");
        assert_eq!(powf(f32::from_bits(0xc2c80000), f32::from_bits(0x3f000000)).to_bits(), 0xffc00000, "powf c2c80000 3f000000");
        assert_eq!(powf(f32::from_bits(0xc2c80000), f32::from_bits(0x40000000)).to_bits(), 0x461c4000, "powf c2c80000 40000000");
        assert_eq!(powf(f32::from_bits(0xc2c80000), f32::from_bits(0xbf800000)).to_bits(), 0xbc23d70a, "powf c2c80000 bf800000");
        assert_eq!(powf(f32::from_bits(0xc2c80000), f32::from_bits(0x40400000)).to_bits(), 0xc9742400, "powf c2c80000 40400000");
        assert_eq!(powf(f32::from_bits(0x447a0000), f32::from_bits(0x3f000000)).to_bits(), 0x41fcfb72, "powf 447a0000 3f000000");
        assert_eq!(powf(f32::from_bits(0x447a0000), f32::from_bits(0x40000000)).to_bits(), 0x49742400, "powf 447a0000 40000000");
        assert_eq!(powf(f32::from_bits(0x447a0000), f32::from_bits(0xbf800000)).to_bits(), 0x3a83126f, "powf 447a0000 bf800000");
        assert_eq!(powf(f32::from_bits(0x447a0000), f32::from_bits(0x40400000)).to_bits(), 0x4e6e6b28, "powf 447a0000 40400000");
        assert_eq!(powf(f32::from_bits(0x322bcc77), f32::from_bits(0x3f000000)).to_bits(), 0x38d1b717, "powf 322bcc77 3f000000");
        assert_eq!(powf(f32::from_bits(0x322bcc77), f32::from_bits(0x40000000)).to_bits(), 0x24e69595, "powf 322bcc77 40000000");
        assert_eq!(powf(f32::from_bits(0x322bcc77), f32::from_bits(0xbf800000)).to_bits(), 0x4cbebc20, "powf 322bcc77 bf800000");
        assert_eq!(powf(f32::from_bits(0x322bcc77), f32::from_bits(0x40400000)).to_bits(), 0x179abe15, "powf 322bcc77 40400000");
        assert_eq!(powf(f32::from_bits(0xb22bcc77), f32::from_bits(0x3f000000)).to_bits(), 0xffc00000, "powf b22bcc77 3f000000");
        assert_eq!(powf(f32::from_bits(0xb22bcc77), f32::from_bits(0x40000000)).to_bits(), 0x24e69595, "powf b22bcc77 40000000");
        assert_eq!(powf(f32::from_bits(0xb22bcc77), f32::from_bits(0xbf800000)).to_bits(), 0xccbebc20, "powf b22bcc77 bf800000");
        assert_eq!(powf(f32::from_bits(0xb22bcc77), f32::from_bits(0x40400000)).to_bits(), 0x979abe15, "powf b22bcc77 40400000");
        assert_eq!(powf(f32::from_bits(0x3c000000), f32::from_bits(0x3f000000)).to_bits(), 0x3db504f3, "powf 3c000000 3f000000");
        assert_eq!(powf(f32::from_bits(0x3c000000), f32::from_bits(0x40000000)).to_bits(), 0x38800000, "powf 3c000000 40000000");
        assert_eq!(powf(f32::from_bits(0x3c000000), f32::from_bits(0xbf800000)).to_bits(), 0x43000000, "powf 3c000000 bf800000");
        assert_eq!(powf(f32::from_bits(0x3c000000), f32::from_bits(0x40400000)).to_bits(), 0x35000000, "powf 3c000000 40400000");
        assert_eq!(powf(f32::from_bits(0x39000000), f32::from_bits(0x3f000000)).to_bits(), 0x3c3504f3, "powf 39000000 3f000000");
        assert_eq!(powf(f32::from_bits(0x39000000), f32::from_bits(0x40000000)).to_bits(), 0x32800000, "powf 39000000 40000000");
        assert_eq!(powf(f32::from_bits(0x39000000), f32::from_bits(0xbf800000)).to_bits(), 0x46000000, "powf 39000000 bf800000");
        assert_eq!(powf(f32::from_bits(0x39000000), f32::from_bits(0x40400000)).to_bits(), 0x2c000000, "powf 39000000 40400000");
        assert_eq!(powf(f32::from_bits(0x0da24260), f32::from_bits(0x3f000000)).to_bits(), 0x26901d7d, "powf 0da24260 3f000000");
        assert_eq!(powf(f32::from_bits(0x0da24260), f32::from_bits(0x40000000)).to_bits(), 0x00000000, "powf 0da24260 40000000");
        assert_eq!(powf(f32::from_bits(0x0da24260), f32::from_bits(0xbf800000)).to_bits(), 0x7149f2ca, "powf 0da24260 bf800000");
        assert_eq!(powf(f32::from_bits(0x0da24260), f32::from_bits(0x40400000)).to_bits(), 0x00000000, "powf 0da24260 40400000");
        assert_eq!(powf(f32::from_bits(0x47f12000), f32::from_bits(0x3f000000)).to_bits(), 0x43afae79, "powf 47f12000 3f000000");
        assert_eq!(powf(f32::from_bits(0x47f12000), f32::from_bits(0x40000000)).to_bits(), 0x50631d44, "powf 47f12000 40000000");
        assert_eq!(powf(f32::from_bits(0x47f12000), f32::from_bits(0xbf800000)).to_bits(), 0x3707e575, "powf 47f12000 bf800000");
        assert_eq!(powf(f32::from_bits(0x47f12000), f32::from_bits(0x40400000)).to_bits(), 0x58d5eaf1, "powf 47f12000 40400000");
        assert_eq!(powf(f32::from_bits(0xbf490fdb), f32::from_bits(0x3f000000)).to_bits(), 0xffc00000, "powf bf490fdb 3f000000");
        assert_eq!(powf(f32::from_bits(0xbf490fdb), f32::from_bits(0x40000000)).to_bits(), 0x3f1de9e7, "powf bf490fdb 40000000");
        assert_eq!(powf(f32::from_bits(0xbf490fdb), f32::from_bits(0xbf800000)).to_bits(), 0xbfa2f983, "powf bf490fdb bf800000");
        assert_eq!(powf(f32::from_bits(0xbf490fdb), f32::from_bits(0x40400000)).to_bits(), 0xbef80cdc, "powf bf490fdb 40400000");
        assert_eq!(powf(f32::from_bits(0x3f490fdb), f32::from_bits(0x3f000000)).to_bits(), 0x3f62dfc5, "powf 3f490fdb 3f000000");
        assert_eq!(powf(f32::from_bits(0x3f490fdb), f32::from_bits(0x40000000)).to_bits(), 0x3f1de9e7, "powf 3f490fdb 40000000");
        assert_eq!(powf(f32::from_bits(0x3f490fdb), f32::from_bits(0xbf800000)).to_bits(), 0x3fa2f983, "powf 3f490fdb bf800000");
        assert_eq!(powf(f32::from_bits(0x3f490fdb), f32::from_bits(0x40400000)).to_bits(), 0x3ef80cdc, "powf 3f490fdb 40400000");
        assert_eq!(powf(f32::from_bits(0x41200000), f32::from_bits(0x3f000000)).to_bits(), 0x404a62c2, "powf 41200000 3f000000");
        assert_eq!(powf(f32::from_bits(0x41200000), f32::from_bits(0x40000000)).to_bits(), 0x42c80000, "powf 41200000 40000000");
        assert_eq!(powf(f32::from_bits(0x41200000), f32::from_bits(0xbf800000)).to_bits(), 0x3dcccccd, "powf 41200000 bf800000");
        assert_eq!(powf(f32::from_bits(0x41200000), f32::from_bits(0x40400000)).to_bits(), 0x447a0000, "powf 41200000 40400000");
        assert_eq!(powf(f32::from_bits(0xc1200000), f32::from_bits(0x3f000000)).to_bits(), 0xffc00000, "powf c1200000 3f000000");
        assert_eq!(powf(f32::from_bits(0xc1200000), f32::from_bits(0x40000000)).to_bits(), 0x42c80000, "powf c1200000 40000000");
        assert_eq!(powf(f32::from_bits(0xc1200000), f32::from_bits(0xbf800000)).to_bits(), 0xbdcccccd, "powf c1200000 bf800000");
        assert_eq!(powf(f32::from_bits(0xc1200000), f32::from_bits(0x40400000)).to_bits(), 0xc47a0000, "powf c1200000 40400000");
        assert_eq!(powf(f32::from_bits(0x3eaaaa9f), f32::from_bits(0x3f000000)).to_bits(), 0x3f13cd35, "powf 3eaaaa9f 3f000000");
        assert_eq!(powf(f32::from_bits(0x3eaaaa9f), f32::from_bits(0x40000000)).to_bits(), 0x3de38e1a, "powf 3eaaaa9f 40000000");
        assert_eq!(powf(f32::from_bits(0x3eaaaa9f), f32::from_bits(0xbf800000)).to_bits(), 0x4040000d, "powf 3eaaaa9f bf800000");
        assert_eq!(powf(f32::from_bits(0x3eaaaa9f), f32::from_bits(0x40400000)).to_bits(), 0x3d17b407, "powf 3eaaaa9f 40400000");
        assert_eq!(powf(f32::from_bits(0x42b00000), f32::from_bits(0x3f000000)).to_bits(), 0x411617e3, "powf 42b00000 3f000000");
        assert_eq!(powf(f32::from_bits(0x42b00000), f32::from_bits(0x40000000)).to_bits(), 0x45f20000, "powf 42b00000 40000000");
        assert_eq!(powf(f32::from_bits(0x42b00000), f32::from_bits(0xbf800000)).to_bits(), 0x3c3a2e8c, "powf 42b00000 bf800000");
        assert_eq!(powf(f32::from_bits(0x42b00000), f32::from_bits(0x40400000)).to_bits(), 0x49266000, "powf 42b00000 40400000");
        assert_eq!(powf(f32::from_bits(0xc2ae0000), f32::from_bits(0x3f000000)).to_bits(), 0xffc00000, "powf c2ae0000 3f000000");
        assert_eq!(powf(f32::from_bits(0xc2ae0000), f32::from_bits(0x40000000)).to_bits(), 0x45ec8800, "powf c2ae0000 40000000");
        assert_eq!(powf(f32::from_bits(0xc2ae0000), f32::from_bits(0xbf800000)).to_bits(), 0xbc3c5264, "powf c2ae0000 bf800000");
        assert_eq!(powf(f32::from_bits(0xc2ae0000), f32::from_bits(0x40400000)).to_bits(), 0xc920c470, "powf c2ae0000 40400000");
        assert_eq!(powf(f32::from_bits(0x40e00000), f32::from_bits(0x3f000000)).to_bits(), 0x402953fd, "powf 40e00000 3f000000");
        assert_eq!(powf(f32::from_bits(0x40e00000), f32::from_bits(0x40000000)).to_bits(), 0x42440000, "powf 40e00000 40000000");
        assert_eq!(powf(f32::from_bits(0x40e00000), f32::from_bits(0xbf800000)).to_bits(), 0x3e124925, "powf 40e00000 bf800000");
        assert_eq!(powf(f32::from_bits(0x40e00000), f32::from_bits(0x40400000)).to_bits(), 0x43ab8000, "powf 40e00000 40400000");
        assert_eq!(log10f(f32::from_bits(0x00000000)).to_bits(), 0xff800000, "log10f 00000000");
        assert_eq!(log10f(f32::from_bits(0x80000000)).to_bits(), 0xff800000, "log10f 80000000");
        assert_eq!(log10f(f32::from_bits(0x3f800000)).to_bits(), 0x00000000, "log10f 3f800000");
        assert_eq!(log10f(f32::from_bits(0xbf800000)).to_bits(), 0x7fc00000, "log10f bf800000");
        assert_eq!(log10f(f32::from_bits(0x3f000000)).to_bits(), 0xbe9a209b, "log10f 3f000000");
        assert_eq!(log10f(f32::from_bits(0xbf000000)).to_bits(), 0x7fc00000, "log10f bf000000");
        assert_eq!(log10f(f32::from_bits(0x3fc00000)).to_bits(), 0x3e345144, "log10f 3fc00000");
        assert_eq!(log10f(f32::from_bits(0x40000000)).to_bits(), 0x3e9a209b, "log10f 40000000");
        assert_eq!(log10f(f32::from_bits(0x40490fdb)).to_bits(), 0x3efe8a6e, "log10f 40490fdb");
        assert_eq!(log10f(f32::from_bits(0x42c80000)).to_bits(), 0x40000000, "log10f 42c80000");
        assert_eq!(log10f(f32::from_bits(0xc2c80000)).to_bits(), 0x7fc00000, "log10f c2c80000");
        assert_eq!(log10f(f32::from_bits(0x447a0000)).to_bits(), 0x40400000, "log10f 447a0000");
        assert_eq!(log10f(f32::from_bits(0x322bcc77)).to_bits(), 0xc1000000, "log10f 322bcc77");
        assert_eq!(log10f(f32::from_bits(0xb22bcc77)).to_bits(), 0x7fc00000, "log10f b22bcc77");
        assert_eq!(log10f(f32::from_bits(0x3c000000)).to_bits(), 0xc006dc87, "log10f 3c000000");
        assert_eq!(log10f(f32::from_bits(0x39000000)).to_bits(), 0xc07a74fb, "log10f 39000000");
        assert_eq!(log10f(f32::from_bits(0x0da24260)).to_bits(), 0xc1f00000, "log10f 0da24260");
        assert_eq!(log10f(f32::from_bits(0x47f12000)).to_bits(), 0x40a2edab, "log10f 47f12000");
        assert_eq!(log10f(f32::from_bits(0xbf490fdb)).to_bits(), 0x7fc00000, "log10f bf490fdb");
        assert_eq!(log10f(f32::from_bits(0x3f490fdb)).to_bits(), 0xbdd6db1c, "log10f 3f490fdb");
        assert_eq!(log10f(f32::from_bits(0x41200000)).to_bits(), 0x3f800000, "log10f 41200000");
        assert_eq!(log10f(f32::from_bits(0xc1200000)).to_bits(), 0x7fc00000, "log10f c1200000");
        assert_eq!(log10f(f32::from_bits(0x3eaaaa9f)).to_bits(), 0xbef4494c, "log10f 3eaaaa9f");
        assert_eq!(log10f(f32::from_bits(0x42b00000)).to_bits(), 0x3ff8e4cf, "log10f 42b00000");
        assert_eq!(log10f(f32::from_bits(0xc2ae0000)).to_bits(), 0x7fc00000, "log10f c2ae0000");
        assert_eq!(log10f(f32::from_bits(0x40e00000)).to_bits(), 0x3f585858, "log10f 40e00000");
        assert_eq!(logf(f32::from_bits(0x00000000)).to_bits(), 0xff800000, "logf 00000000");
        assert_eq!(logf(f32::from_bits(0x80000000)).to_bits(), 0xff800000, "logf 80000000");
        assert_eq!(logf(f32::from_bits(0x3f800000)).to_bits(), 0x00000000, "logf 3f800000");
        assert_eq!(logf(f32::from_bits(0xbf800000)).to_bits(), 0x7fc00000, "logf bf800000");
        assert_eq!(logf(f32::from_bits(0x3f000000)).to_bits(), 0xbf317218, "logf 3f000000");
        assert_eq!(logf(f32::from_bits(0xbf000000)).to_bits(), 0x7fc00000, "logf bf000000");
        assert_eq!(logf(f32::from_bits(0x3fc00000)).to_bits(), 0x3ecf991f, "logf 3fc00000");
        assert_eq!(logf(f32::from_bits(0x40000000)).to_bits(), 0x3f317218, "logf 40000000");
        assert_eq!(logf(f32::from_bits(0x40490fdb)).to_bits(), 0x3f928683, "logf 40490fdb");
        assert_eq!(logf(f32::from_bits(0x42c80000)).to_bits(), 0x40935d8e, "logf 42c80000");
        assert_eq!(logf(f32::from_bits(0xc2c80000)).to_bits(), 0x7fc00000, "logf c2c80000");
        assert_eq!(logf(f32::from_bits(0x447a0000)).to_bits(), 0x40dd0c55, "logf 447a0000");
        assert_eq!(logf(f32::from_bits(0x322bcc77)).to_bits(), 0xc1935d8e, "logf 322bcc77");
        assert_eq!(logf(f32::from_bits(0xb22bcc77)).to_bits(), 0x7fc00000, "logf b22bcc77");
        assert_eq!(logf(f32::from_bits(0x3c000000)).to_bits(), 0xc09b43d5, "logf 3c000000");
        assert_eq!(logf(f32::from_bits(0x39000000)).to_bits(), 0xc1102cb3, "logf 39000000");
        assert_eq!(logf(f32::from_bits(0x0da24260)).to_bits(), 0xc28a27b5, "logf 0da24260");
        assert_eq!(logf(f32::from_bits(0x47f12000)).to_bits(), 0x413b9408, "logf 47f12000");
        assert_eq!(logf(f32::from_bits(0xbf490fdb)).to_bits(), 0x7fc00000, "logf bf490fdb");
        assert_eq!(logf(f32::from_bits(0x3f490fdb)).to_bits(), 0xbe775cac, "logf 3f490fdb");
        assert_eq!(logf(f32::from_bits(0x41200000)).to_bits(), 0x40135d8e, "logf 41200000");
        assert_eq!(logf(f32::from_bits(0xc1200000)).to_bits(), 0x7fc00000, "logf c1200000");
        assert_eq!(logf(f32::from_bits(0x3eaaaa9f)).to_bits(), 0xbf8c9f5d, "logf 3eaaaa9f");
        assert_eq!(logf(f32::from_bits(0x42b00000)).to_bits(), 0x408f4658, "logf 42b00000");
        assert_eq!(logf(f32::from_bits(0xc2ae0000)).to_bits(), 0x7fc00000, "logf c2ae0000");
        assert_eq!(logf(f32::from_bits(0x40e00000)).to_bits(), 0x3ff91395, "logf 40e00000");
        assert_eq!(sinf(f32::from_bits(0x00000000)).to_bits(), 0x00000000, "sinf 00000000");
        assert_eq!(sinf(f32::from_bits(0x80000000)).to_bits(), 0x80000000, "sinf 80000000");
        assert_eq!(sinf(f32::from_bits(0x3f800000)).to_bits(), 0x3f576aa4, "sinf 3f800000");
        assert_eq!(sinf(f32::from_bits(0xbf800000)).to_bits(), 0xbf576aa4, "sinf bf800000");
        assert_eq!(sinf(f32::from_bits(0x3f000000)).to_bits(), 0x3ef57744, "sinf 3f000000");
        assert_eq!(sinf(f32::from_bits(0xbf000000)).to_bits(), 0xbef57744, "sinf bf000000");
        assert_eq!(sinf(f32::from_bits(0x3fc00000)).to_bits(), 0x3f7f5bd5, "sinf 3fc00000");
        assert_eq!(sinf(f32::from_bits(0x40000000)).to_bits(), 0x3f68c7b7, "sinf 40000000");
        assert_eq!(sinf(f32::from_bits(0x40490fdb)).to_bits(), 0xb3bbbd2e, "sinf 40490fdb");
        assert_eq!(sinf(f32::from_bits(0x42c80000)).to_bits(), 0xbf01a12e, "sinf 42c80000");
        assert_eq!(sinf(f32::from_bits(0xc2c80000)).to_bits(), 0x3f01a12e, "sinf c2c80000");
        assert_eq!(sinf(f32::from_bits(0x447a0000)).to_bits(), 0x3f53ae61, "sinf 447a0000");
        assert_eq!(sinf(f32::from_bits(0x322bcc77)).to_bits(), 0x322bcc77, "sinf 322bcc77");
        assert_eq!(sinf(f32::from_bits(0xb22bcc77)).to_bits(), 0xb22bcc77, "sinf b22bcc77");
        assert_eq!(sinf(f32::from_bits(0x3c000000)).to_bits(), 0x3bffff55, "sinf 3c000000");
        assert_eq!(sinf(f32::from_bits(0x39000000)).to_bits(), 0x39000000, "sinf 39000000");
        assert_eq!(sinf(f32::from_bits(0x0da24260)).to_bits(), 0x0da24260, "sinf 0da24260");
        assert_eq!(sinf(f32::from_bits(0x47f12000)).to_bits(), 0xbf3d8337, "sinf 47f12000");
        assert_eq!(sinf(f32::from_bits(0xbf490fdb)).to_bits(), 0xbf3504f3, "sinf bf490fdb");
        assert_eq!(sinf(f32::from_bits(0x3f490fdb)).to_bits(), 0x3f3504f3, "sinf 3f490fdb");
        assert_eq!(sinf(f32::from_bits(0x41200000)).to_bits(), 0xbf0b44f8, "sinf 41200000");
        assert_eq!(sinf(f32::from_bits(0xc1200000)).to_bits(), 0x3f0b44f8, "sinf c1200000");
        assert_eq!(sinf(f32::from_bits(0x3eaaaa9f)).to_bits(), 0x3ea78605, "sinf 3eaaaa9f");
        assert_eq!(sinf(f32::from_bits(0x42b00000)).to_bits(), 0x3d10fdd0, "sinf 42b00000");
        assert_eq!(sinf(f32::from_bits(0xc2ae0000)).to_bits(), 0x3f5262a7, "sinf c2ae0000");
        assert_eq!(sinf(f32::from_bits(0x40e00000)).to_bits(), 0x3f283046, "sinf 40e00000");
        assert_eq!(cosf(f32::from_bits(0x00000000)).to_bits(), 0x3f800000, "cosf 00000000");
        assert_eq!(cosf(f32::from_bits(0x80000000)).to_bits(), 0x3f800000, "cosf 80000000");
        assert_eq!(cosf(f32::from_bits(0x3f800000)).to_bits(), 0x3f0a5140, "cosf 3f800000");
        assert_eq!(cosf(f32::from_bits(0xbf800000)).to_bits(), 0x3f0a5140, "cosf bf800000");
        assert_eq!(cosf(f32::from_bits(0x3f000000)).to_bits(), 0x3f60a940, "cosf 3f000000");
        assert_eq!(cosf(f32::from_bits(0xbf000000)).to_bits(), 0x3f60a940, "cosf bf000000");
        assert_eq!(cosf(f32::from_bits(0x3fc00000)).to_bits(), 0x3d90deaa, "cosf 3fc00000");
        assert_eq!(cosf(f32::from_bits(0x40000000)).to_bits(), 0xbed51133, "cosf 40000000");
        assert_eq!(cosf(f32::from_bits(0x40490fdb)).to_bits(), 0xbf800000, "cosf 40490fdb");
        assert_eq!(cosf(f32::from_bits(0x42c80000)).to_bits(), 0x3f5cc0ee, "cosf 42c80000");
        assert_eq!(cosf(f32::from_bits(0xc2c80000)).to_bits(), 0x3f5cc0ee, "cosf c2c80000");
        assert_eq!(cosf(f32::from_bits(0x447a0000)).to_bits(), 0x3f0ff813, "cosf 447a0000");
        assert_eq!(cosf(f32::from_bits(0x322bcc77)).to_bits(), 0x3f800000, "cosf 322bcc77");
        assert_eq!(cosf(f32::from_bits(0xb22bcc77)).to_bits(), 0x3f800000, "cosf b22bcc77");
        assert_eq!(cosf(f32::from_bits(0x3c000000)).to_bits(), 0x3f7ffe00, "cosf 3c000000");
        assert_eq!(cosf(f32::from_bits(0x39000000)).to_bits(), 0x3f800000, "cosf 39000000");
        assert_eq!(cosf(f32::from_bits(0x0da24260)).to_bits(), 0x3f800000, "cosf 0da24260");
        assert_eq!(cosf(f32::from_bits(0x47f12000)).to_bits(), 0xbf2c1b84, "cosf 47f12000");
        assert_eq!(cosf(f32::from_bits(0xbf490fdb)).to_bits(), 0x3f3504f3, "cosf bf490fdb");
        assert_eq!(cosf(f32::from_bits(0x3f490fdb)).to_bits(), 0x3f3504f3, "cosf 3f490fdb");
        assert_eq!(cosf(f32::from_bits(0x41200000)).to_bits(), 0xbf56cd64, "cosf 41200000");
        assert_eq!(cosf(f32::from_bits(0xc1200000)).to_bits(), 0xbf56cd64, "cosf c1200000");
        assert_eq!(cosf(f32::from_bits(0x3eaaaa9f)).to_bits(), 0x3f71e8b5, "cosf 3eaaaa9f");
        assert_eq!(cosf(f32::from_bits(0x42b00000)).to_bits(), 0x3f7fd6ed, "cosf 42b00000");
        assert_eq!(cosf(f32::from_bits(0xc2ae0000)).to_bits(), 0x3f11db28, "cosf c2ae0000");
        assert_eq!(cosf(f32::from_bits(0x40e00000)).to_bits(), 0x3f40ffbd, "cosf 40e00000");
        let (s, c) = sincosf(f32::from_bits(0x00000000)); assert_eq!((s.to_bits(), c.to_bits()), (0x00000000, 0x3f800000), "sincos 00000000");
        let (s, c) = sincosf(f32::from_bits(0x80000000)); assert_eq!((s.to_bits(), c.to_bits()), (0x80000000, 0x3f800000), "sincos 80000000");
        let (s, c) = sincosf(f32::from_bits(0x3f800000)); assert_eq!((s.to_bits(), c.to_bits()), (0x3f576aa4, 0x3f0a513f), "sincos 3f800000");
        let (s, c) = sincosf(f32::from_bits(0xbf800000)); assert_eq!((s.to_bits(), c.to_bits()), (0xbf576aa4, 0x3f0a513f), "sincos bf800000");
        let (s, c) = sincosf(f32::from_bits(0x3f000000)); assert_eq!((s.to_bits(), c.to_bits()), (0x3ef57744, 0x3f60a93e), "sincos 3f000000");
        let (s, c) = sincosf(f32::from_bits(0xbf000000)); assert_eq!((s.to_bits(), c.to_bits()), (0xbef57744, 0x3f60a93e), "sincos bf000000");
        let (s, c) = sincosf(f32::from_bits(0x3fc00000)); assert_eq!((s.to_bits(), c.to_bits()), (0x3f7f5bd4, 0x3d90de94), "sincos 3fc00000");
        let (s, c) = sincosf(f32::from_bits(0x40000000)); assert_eq!((s.to_bits(), c.to_bits()), (0x3f68c7b7, 0xbed51138), "sincos 40000000");
        let (s, c) = sincosf(f32::from_bits(0x40490fdb)); assert_eq!((s.to_bits(), c.to_bits()), (0xb3bbbd2e, 0xbf7fffff), "sincos 40490fdb");
        let (s, c) = sincosf(f32::from_bits(0x42c80000)); assert_eq!((s.to_bits(), c.to_bits()), (0xbf01a12e, 0x3f5cc0d2), "sincos 42c80000");
        let (s, c) = sincosf(f32::from_bits(0xc2c80000)); assert_eq!((s.to_bits(), c.to_bits()), (0x3f01a12e, 0x3f5cc0d2), "sincos c2c80000");
        let (s, c) = sincosf(f32::from_bits(0x447a0000)); assert_eq!((s.to_bits(), c.to_bits()), (0x3f53ae60, 0x3f0ff7d5), "sincos 447a0000");
        let (s, c) = sincosf(f32::from_bits(0x322bcc77)); assert_eq!((s.to_bits(), c.to_bits()), (0x322bcc77, 0x3f800000), "sincos 322bcc77");
        let (s, c) = sincosf(f32::from_bits(0xb22bcc77)); assert_eq!((s.to_bits(), c.to_bits()), (0xb22bcc77, 0x3f800000), "sincos b22bcc77");
        let (s, c) = sincosf(f32::from_bits(0x3c000000)); assert_eq!((s.to_bits(), c.to_bits()), (0x3bffff55, 0x3f7ffdff), "sincos 3c000000");
        let (s, c) = sincosf(f32::from_bits(0x39000000)); assert_eq!((s.to_bits(), c.to_bits()), (0x39000000, 0x3f7fffff), "sincos 39000000");
        let (s, c) = sincosf(f32::from_bits(0x0da24260)); assert_eq!((s.to_bits(), c.to_bits()), (0x0da24260, 0x3f800000), "sincos 0da24260");
        let (s, c) = sincosf(f32::from_bits(0x47f12000)); assert_eq!((s.to_bits(), c.to_bits()), (0xbf3d8328, 0xbf2c32f0), "sincos 47f12000");
        let (s, c) = sincosf(f32::from_bits(0xbf490fdb)); assert_eq!((s.to_bits(), c.to_bits()), (0xbf3504f3, 0x3f3504f3), "sincos bf490fdb");
        let (s, c) = sincosf(f32::from_bits(0x3f490fdb)); assert_eq!((s.to_bits(), c.to_bits()), (0x3f3504f3, 0x3f3504f3), "sincos 3f490fdb");
        let (s, c) = sincosf(f32::from_bits(0x41200000)); assert_eq!((s.to_bits(), c.to_bits()), (0xbf0b44f7, 0xbf56cd67), "sincos 41200000");
        let (s, c) = sincosf(f32::from_bits(0xc1200000)); assert_eq!((s.to_bits(), c.to_bits()), (0x3f0b44f7, 0xbf56cd67), "sincos c1200000");
        let (s, c) = sincosf(f32::from_bits(0x3eaaaa9f)); assert_eq!((s.to_bits(), c.to_bits()), (0x3ea78605, 0x3f71e8b4), "sincos 3eaaaa9f");
        let (s, c) = sincosf(f32::from_bits(0x42b00000)); assert_eq!((s.to_bits(), c.to_bits()), (0x3d10fdcf, 0x3f7fd6ef), "sincos 42b00000");
        let (s, c) = sincosf(f32::from_bits(0xc2ae0000)); assert_eq!((s.to_bits(), c.to_bits()), (0x3f5262a7, 0x3f11dafd), "sincos c2ae0000");
        let (s, c) = sincosf(f32::from_bits(0x40e00000)); assert_eq!((s.to_bits(), c.to_bits()), (0x3f283046, 0x3f40ffc1), "sincos 40e00000");
        assert_eq!(tanf(f32::from_bits(0x00000000)).to_bits(), 0x00000000, "tanf 00000000");
        assert_eq!(tanf(f32::from_bits(0x80000000)).to_bits(), 0x80000000, "tanf 80000000");
        assert_eq!(tanf(f32::from_bits(0x3f800000)).to_bits(), 0x3fc75923, "tanf 3f800000");
        assert_eq!(tanf(f32::from_bits(0xbf800000)).to_bits(), 0xbfc75923, "tanf bf800000");
        assert_eq!(tanf(f32::from_bits(0x3f000000)).to_bits(), 0x3f0bda7b, "tanf 3f000000");
        assert_eq!(tanf(f32::from_bits(0xbf000000)).to_bits(), 0xbf0bda7b, "tanf bf000000");
        assert_eq!(tanf(f32::from_bits(0x3fc00000)).to_bits(), 0x41619f6b, "tanf 3fc00000");
        assert_eq!(tanf(f32::from_bits(0x40000000)).to_bits(), 0xc00bd7b1, "tanf 40000000");
        assert_eq!(tanf(f32::from_bits(0x40490fdb)).to_bits(), 0x33bbbd2e, "tanf 40490fdb");
        assert_eq!(tanf(f32::from_bits(0x42c80000)).to_bits(), 0xbf1653a7, "tanf 42c80000");
        assert_eq!(tanf(f32::from_bits(0xc2c80000)).to_bits(), 0x3f1653a7, "tanf c2c80000");
        assert_eq!(tanf(f32::from_bits(0x447a0000)).to_bits(), 0x3fbc3395, "tanf 447a0000");
        assert_eq!(tanf(f32::from_bits(0x322bcc77)).to_bits(), 0x322bcc77, "tanf 322bcc77");
        assert_eq!(tanf(f32::from_bits(0xb22bcc77)).to_bits(), 0xb22bcc77, "tanf b22bcc77");
        assert_eq!(tanf(f32::from_bits(0x3c000000)).to_bits(), 0x3c0000ab, "tanf 3c000000");
        assert_eq!(tanf(f32::from_bits(0x39000000)).to_bits(), 0x39000000, "tanf 39000000");
        assert_eq!(tanf(f32::from_bits(0x0da24260)).to_bits(), 0x0da24260, "tanf 0da24260");
        assert_eq!(tanf(f32::from_bits(0x47f12000)).to_bits(), 0x3f8cf1cc, "tanf 47f12000");
        assert_eq!(tanf(f32::from_bits(0xbf490fdb)).to_bits(), 0xbf800000, "tanf bf490fdb");
        assert_eq!(tanf(f32::from_bits(0x3f490fdb)).to_bits(), 0x3f800000, "tanf 3f490fdb");
        assert_eq!(tanf(f32::from_bits(0x41200000)).to_bits(), 0x3f25fafa, "tanf 41200000");
        assert_eq!(tanf(f32::from_bits(0xc1200000)).to_bits(), 0xbf25fafa, "tanf c1200000");
        assert_eq!(tanf(f32::from_bits(0x3eaaaa9f)).to_bits(), 0x3eb14818, "tanf 3eaaaa9f");
        assert_eq!(tanf(f32::from_bits(0x42b00000)).to_bits(), 0x3d111516, "tanf 42b00000");
        assert_eq!(tanf(f32::from_bits(0xc2ae0000)).to_bits(), 0x3fb8a123, "tanf c2ae0000");
        assert_eq!(tanf(f32::from_bits(0x40e00000)).to_bits(), 0x3f5f1737, "tanf 40e00000");
        assert_eq!(exp_d(f64::from_bits(0x0000000000000000)).to_bits(), 0x3ff0000000000000, "exp_d 0000000000000000");
        assert_eq!(exp_d(f64::from_bits(0x8000000000000000)).to_bits(), 0x3ff0000000000000, "exp_d 8000000000000000");
        assert_eq!(exp_d(f64::from_bits(0x3ff0000000000000)).to_bits(), 0x4005bf0a8b145769, "exp_d 3ff0000000000000");
        assert_eq!(exp_d(f64::from_bits(0xbff0000000000000)).to_bits(), 0x3fd78b56362cef38, "exp_d bff0000000000000");
        assert_eq!(exp_d(f64::from_bits(0x3fe0000000000000)).to_bits(), 0x3ffa61298e1e069c, "exp_d 3fe0000000000000");
        assert_eq!(exp_d(f64::from_bits(0xbfe0000000000000)).to_bits(), 0x3fe368b2fc6f960a, "exp_d bfe0000000000000");
        assert_eq!(exp_d(f64::from_bits(0x4000000000000000)).to_bits(), 0x401d8e64b8d4ddae, "exp_d 4000000000000000");
        assert_eq!(exp_d(f64::from_bits(0xc000000000000000)).to_bits(), 0x3fc152aaa3bf81cc, "exp_d c000000000000000");
        assert_eq!(exp_d(f64::from_bits(0x3e112e0be826d695)).to_bits(), 0x3ff000000044b830, "exp_d 3e112e0be826d695");
        assert_eq!(exp_d(f64::from_bits(0x39b4484bfeebc2a0)).to_bits(), 0x3ff0000000000000, "exp_d 39b4484bfeebc2a0");
        assert_eq!(exp_d(f64::from_bits(0x4085e00000000000)).to_bits(), 0x7f0d945df4f8ec8e, "exp_d 4085e00000000000");
        assert_eq!(exp_d(f64::from_bits(0xc085e00000000000)).to_bits(), 0x00d14f2b0fb9307f, "exp_d c085e00000000000");
        assert_eq!(exp_d(f64::from_bits(0x40862e42fefa39ef)).to_bits(), 0x7fefffffffffff2a, "exp_d 40862e42fefa39ef");
        assert_eq!(exp_d(f64::from_bits(0xc0874046dfefd9d0)).to_bits(), 0x0000000000000002, "exp_d c0874046dfefd9d0");
        assert_eq!(exp_d(f64::from_bits(0xc0874910d52d3051)).to_bits(), 0x0000000000000000, "exp_d c0874910d52d3051");
        assert_eq!(exp_d(f64::from_bits(0x400921fb54442d18)).to_bits(), 0x403724046eb09339, "exp_d 400921fb54442d18");
        assert_eq!(exp_d(f64::from_bits(0x7e37e43c8800759c)).to_bits(), 0x7ff0000000000000, "exp_d 7e37e43c8800759c");
        assert_eq!(exp_d(f64::from_bits(0xfe37e43c8800759c)).to_bits(), 0x0000000000000000, "exp_d fe37e43c8800759c");
        assert_eq!(exp_d(f64::from_bits(0x3fd7ae147ae147ae)).to_bits(), 0x3ff729ebc574421d, "exp_d 3fd7ae147ae147ae");
        assert_eq!(exp_d(f64::from_bits(0x3ff00068db8bac71)).to_bits(), 0x4005bf9911109911, "exp_d 3ff00068db8bac71");
        assert_eq!(fmaxf(f32::from_bits(0x00000000), f32::from_bits(0x3f800000)).to_bits(), 0x3f800000, "fmax 00000000 3f800000");
        assert_eq!(fminf(f32::from_bits(0x00000000), f32::from_bits(0x3f800000)).to_bits(), 0x00000000, "fmin 00000000 3f800000");
        assert_eq!(fmaxf(f32::from_bits(0x80000000), f32::from_bits(0x3f800000)).to_bits(), 0x3f800000, "fmax 80000000 3f800000");
        assert_eq!(fminf(f32::from_bits(0x80000000), f32::from_bits(0x3f800000)).to_bits(), 0x80000000, "fmin 80000000 3f800000");
        assert_eq!(fmaxf(f32::from_bits(0x3f800000), f32::from_bits(0x3f800000)).to_bits(), 0x3f800000, "fmax 3f800000 3f800000");
        assert_eq!(fminf(f32::from_bits(0x3f800000), f32::from_bits(0x3f800000)).to_bits(), 0x3f800000, "fmin 3f800000 3f800000");
        assert_eq!(fmaxf(f32::from_bits(0xbf800000), f32::from_bits(0x3f800000)).to_bits(), 0x3f800000, "fmax bf800000 3f800000");
        assert_eq!(fminf(f32::from_bits(0xbf800000), f32::from_bits(0x3f800000)).to_bits(), 0xbf800000, "fmin bf800000 3f800000");
        assert_eq!(fmaxf(f32::from_bits(0x3f000000), f32::from_bits(0x3f800000)).to_bits(), 0x3f800000, "fmax 3f000000 3f800000");
        assert_eq!(fminf(f32::from_bits(0x3f000000), f32::from_bits(0x3f800000)).to_bits(), 0x3f000000, "fmin 3f000000 3f800000");
        assert_eq!(fmaxf(f32::from_bits(0xbf000000), f32::from_bits(0x3f800000)).to_bits(), 0x3f800000, "fmax bf000000 3f800000");
        assert_eq!(fminf(f32::from_bits(0xbf000000), f32::from_bits(0x3f800000)).to_bits(), 0xbf000000, "fmin bf000000 3f800000");
        assert_eq!(fmaxf(f32::from_bits(0x3fc00000), f32::from_bits(0x3f800000)).to_bits(), 0x3fc00000, "fmax 3fc00000 3f800000");
        assert_eq!(fminf(f32::from_bits(0x3fc00000), f32::from_bits(0x3f800000)).to_bits(), 0x3f800000, "fmin 3fc00000 3f800000");
        assert_eq!(fmaxf(f32::from_bits(0x40000000), f32::from_bits(0x3f800000)).to_bits(), 0x40000000, "fmax 40000000 3f800000");
        assert_eq!(fminf(f32::from_bits(0x40000000), f32::from_bits(0x3f800000)).to_bits(), 0x3f800000, "fmin 40000000 3f800000");
        assert_eq!(fmaxf(f32::from_bits(0x40490fdb), f32::from_bits(0x3f800000)).to_bits(), 0x40490fdb, "fmax 40490fdb 3f800000");
        assert_eq!(fminf(f32::from_bits(0x40490fdb), f32::from_bits(0x3f800000)).to_bits(), 0x3f800000, "fmin 40490fdb 3f800000");
        assert_eq!(fmaxf(f32::from_bits(0x42c80000), f32::from_bits(0x3f800000)).to_bits(), 0x42c80000, "fmax 42c80000 3f800000");
        assert_eq!(fminf(f32::from_bits(0x42c80000), f32::from_bits(0x3f800000)).to_bits(), 0x3f800000, "fmin 42c80000 3f800000");
        assert_eq!(fmaxf(f32::from_bits(0xc2c80000), f32::from_bits(0x3f800000)).to_bits(), 0x3f800000, "fmax c2c80000 3f800000");
        assert_eq!(fminf(f32::from_bits(0xc2c80000), f32::from_bits(0x3f800000)).to_bits(), 0xc2c80000, "fmin c2c80000 3f800000");
        assert_eq!(fmaxf(f32::from_bits(0x447a0000), f32::from_bits(0x3f800000)).to_bits(), 0x447a0000, "fmax 447a0000 3f800000");
        assert_eq!(fminf(f32::from_bits(0x447a0000), f32::from_bits(0x3f800000)).to_bits(), 0x3f800000, "fmin 447a0000 3f800000");
        assert_eq!(fmaxf(f32::from_bits(0x322bcc77), f32::from_bits(0x3f800000)).to_bits(), 0x3f800000, "fmax 322bcc77 3f800000");
        assert_eq!(fminf(f32::from_bits(0x322bcc77), f32::from_bits(0x3f800000)).to_bits(), 0x322bcc77, "fmin 322bcc77 3f800000");
        assert_eq!(fmaxf(f32::from_bits(0xb22bcc77), f32::from_bits(0x3f800000)).to_bits(), 0x3f800000, "fmax b22bcc77 3f800000");
        assert_eq!(fminf(f32::from_bits(0xb22bcc77), f32::from_bits(0x3f800000)).to_bits(), 0xb22bcc77, "fmin b22bcc77 3f800000");
        assert_eq!(fmaxf(f32::from_bits(0x3c000000), f32::from_bits(0x3f800000)).to_bits(), 0x3f800000, "fmax 3c000000 3f800000");
        assert_eq!(fminf(f32::from_bits(0x3c000000), f32::from_bits(0x3f800000)).to_bits(), 0x3c000000, "fmin 3c000000 3f800000");
        assert_eq!(fmaxf(f32::from_bits(0x39000000), f32::from_bits(0x3f800000)).to_bits(), 0x3f800000, "fmax 39000000 3f800000");
        assert_eq!(fminf(f32::from_bits(0x39000000), f32::from_bits(0x3f800000)).to_bits(), 0x39000000, "fmin 39000000 3f800000");
        assert_eq!(fmaxf(f32::from_bits(0x0da24260), f32::from_bits(0x3f800000)).to_bits(), 0x3f800000, "fmax 0da24260 3f800000");
        assert_eq!(fminf(f32::from_bits(0x0da24260), f32::from_bits(0x3f800000)).to_bits(), 0x0da24260, "fmin 0da24260 3f800000");
        assert_eq!(fmaxf(f32::from_bits(0x47f12000), f32::from_bits(0x3f800000)).to_bits(), 0x47f12000, "fmax 47f12000 3f800000");
        assert_eq!(fminf(f32::from_bits(0x47f12000), f32::from_bits(0x3f800000)).to_bits(), 0x3f800000, "fmin 47f12000 3f800000");
        assert_eq!(fmaxf(f32::from_bits(0xbf490fdb), f32::from_bits(0x3f800000)).to_bits(), 0x3f800000, "fmax bf490fdb 3f800000");
        assert_eq!(fminf(f32::from_bits(0xbf490fdb), f32::from_bits(0x3f800000)).to_bits(), 0xbf490fdb, "fmin bf490fdb 3f800000");
        assert_eq!(fmaxf(f32::from_bits(0x3f490fdb), f32::from_bits(0x3f800000)).to_bits(), 0x3f800000, "fmax 3f490fdb 3f800000");
        assert_eq!(fminf(f32::from_bits(0x3f490fdb), f32::from_bits(0x3f800000)).to_bits(), 0x3f490fdb, "fmin 3f490fdb 3f800000");
        assert_eq!(fmaxf(f32::from_bits(0x41200000), f32::from_bits(0x3f800000)).to_bits(), 0x41200000, "fmax 41200000 3f800000");
        assert_eq!(fminf(f32::from_bits(0x41200000), f32::from_bits(0x3f800000)).to_bits(), 0x3f800000, "fmin 41200000 3f800000");
        assert_eq!(fmaxf(f32::from_bits(0xc1200000), f32::from_bits(0x3f800000)).to_bits(), 0x3f800000, "fmax c1200000 3f800000");
        assert_eq!(fminf(f32::from_bits(0xc1200000), f32::from_bits(0x3f800000)).to_bits(), 0xc1200000, "fmin c1200000 3f800000");
        assert_eq!(fmaxf(f32::from_bits(0x3eaaaa9f), f32::from_bits(0x3f800000)).to_bits(), 0x3f800000, "fmax 3eaaaa9f 3f800000");
        assert_eq!(fminf(f32::from_bits(0x3eaaaa9f), f32::from_bits(0x3f800000)).to_bits(), 0x3eaaaa9f, "fmin 3eaaaa9f 3f800000");
        assert_eq!(fmaxf(f32::from_bits(0x42b00000), f32::from_bits(0x3f800000)).to_bits(), 0x42b00000, "fmax 42b00000 3f800000");
        assert_eq!(fminf(f32::from_bits(0x42b00000), f32::from_bits(0x3f800000)).to_bits(), 0x3f800000, "fmin 42b00000 3f800000");
        assert_eq!(fmaxf(f32::from_bits(0xc2ae0000), f32::from_bits(0x3f800000)).to_bits(), 0x3f800000, "fmax c2ae0000 3f800000");
        assert_eq!(fminf(f32::from_bits(0xc2ae0000), f32::from_bits(0x3f800000)).to_bits(), 0xc2ae0000, "fmin c2ae0000 3f800000");
        assert_eq!(fmaxf(f32::from_bits(0x40e00000), f32::from_bits(0x3f800000)).to_bits(), 0x40e00000, "fmax 40e00000 3f800000");
        assert_eq!(fminf(f32::from_bits(0x40e00000), f32::from_bits(0x3f800000)).to_bits(), 0x3f800000, "fmin 40e00000 3f800000");
        assert_eq!(pow_exp_tail(f64::from_bits(0x3fe0000000000000), false).to_bits(), 0x3ffa61298e1df9ee, "powtail 3fe0000000000000");
        assert_eq!(pow_exp_tail(f64::from_bits(0xbfe0000000000000), false).to_bits(), 0x3fe368b2fc6f8caf, "powtail bfe0000000000000");
        assert_eq!(pow_exp_tail(f64::from_bits(0x4008000000000000), false).to_bits(), 0x403415e5bf6fb106, "powtail 4008000000000000");
        assert_eq!(pow_exp_tail(f64::from_bits(0xc008000000000000), false).to_bits(), 0x3fa97db0ccceb0b0, "powtail c008000000000000");
    }

    #[test]
    fn ranges_and_specials() {
        set_force_no_fma(true);
        assert_eq!(expf(1000.0), f32::INFINITY);
        assert_eq!(expf(-1000.0), 0.0);
        assert!(expf(f32::NAN).is_nan());
        assert_eq!(log10f(0.0), f32::NEG_INFINITY);
        assert!(log10f(-1.0).is_nan());
        assert_eq!(tanf(0.0), 0.0);
        let (s, c) = sincosf(0.0);
        assert_eq!((s, c), (0.0, 1.0));
        assert_eq!(fmaxf(f32::NAN, 2.0), 2.0);
        assert_eq!(fminf(2.0, f32::NAN), 2.0);
        assert_eq!(fmaxf(0.0, -0.0).to_bits(), 0);
        assert_eq!(fminf(0.0, -0.0).to_bits(), (-0.0f32).to_bits());
    }
}
