//! Port of `src/core/FastMath.h`.
//!
//! Fast per-sample maths for LYNX's own devices, used from `EffectSlot::engineRev` 2 on.
//! The C library's tanhf / exp / log10 / pow are calls the compiler cannot inline or
//! vectorise; these are inline, branch-free and close to the C library's accuracy.
//!
//! The coefficients are LYNX's own. Rounding to an integer uses the 1.5 * 2^52 (2^23)
//! addition, so the default round-to-nearest mode is assumed.

fn float_from_bits(u: u32) -> f32 {
    f32::from_bits(u)
}

fn double_from_bits(u: u64) -> f64 {
    f64::from_bits(u)
}

fn bits_of_f64(d: f64) -> u64 {
    d.to_bits()
}

fn bits_of_f32(f: f32) -> u32 {
    f.to_bits()
}

/// e^y in float for y in [-87, 88] (2^k 2^f, f in [-1/2, 1/2], a degree-6 fit of 2^f: 1.9e-9 relative)
pub fn expf(y: f32) -> f32 {
    // std::min (std::max (y, -87.0f), 88.0f), NaN kept as in the C++
    let y = if y < -87.0 { -87.0 } else { y };
    let y = if y > 88.0 { 88.0 } else { y };
    let t = y * 1.44269504088896341f32;
    let k = (t + 12582912.0) - 12582912.0; // (t rounded to the nearest integer)
    let f = t - k;
    let mut p = 0.00015345808058040214f32;
    p = p * f + 0.0013399931188867002;
    p = p * f + 0.009618488971821895;
    p = p * f + 0.05550328777060705;
    p = p * f + 0.24022646890497418;
    p = p * f + 0.6931472057372039;
    p = p * f + 1.0000000005541934;
    p * float_from_bits((((k as i32) + 127) as u32) << 23)
}

/// tanh in float: an odd fit (x + x^3 P(x^2)) under |x| = 1/2, 1 - 2 / (e^(2|x|) + 1) above, the sign put back
pub fn tanh(x: f32) -> f32 {
    let a = x.abs().min(10.0); // (from 10 on the float tanh is 1)
    let e = expf(a + a);
    let big = 1.0f32 - 2.0f32 / (e + 1.0f32);
    let u = a * a;
    let mut p = -0.006943068987444083f32;
    p = p * u + 0.02147074808399354;
    p = p * u - 0.05393347970561276;
    p = p * u + 0.13333225832720852;
    p = p * u - 0.3333333279724467;
    let small = a + a * (u * p);
    // (the choice and the sign as bit masks: no branch, so a loop of these vectorises)
    let pick = 0u32.wrapping_sub((a < 0.5) as u32);
    let r = (bits_of_f32(small) & pick) | (bits_of_f32(big) & !pick);
    float_from_bits(r | (bits_of_f32(x) & 0x8000_0000))
}

/// 2^x in double (|x| < 1022)
pub fn exp2(x: f64) -> f64 {
    let x = if x < -1022.0 { -1022.0 } else { x };
    let x = if x > 1023.0 { 1023.0 } else { x };
    let k = (x + 6755399441055744.0) - 6755399441055744.0; // (x rounded to the nearest integer)
    let f = (x - k) * 0.6931471805599453094; // f ln 2, |.| <= 0.3466
    // e^f, Taylor to f^13 (the next term is under 4e-18)
    let mut p = 1.0 / 6227020800.0;
    p = p * f + 1.0 / 479001600.0;
    p = p * f + 1.0 / 39916800.0;
    p = p * f + 1.0 / 3628800.0;
    p = p * f + 1.0 / 362880.0;
    p = p * f + 1.0 / 40320.0;
    p = p * f + 1.0 / 5040.0;
    p = p * f + 1.0 / 720.0;
    p = p * f + 1.0 / 120.0;
    p = p * f + 1.0 / 24.0;
    p = p * f + 1.0 / 6.0;
    p = p * f + 0.5;
    p = p * f + 1.0;
    p = p * f + 1.0;
    p * double_from_bits((((k as i64) + 1023) as u64) << 52)
}

pub fn exp(x: f64) -> f64 {
    exp2(x * 1.4426950408889634074)
}

/// log2 in double for a positive, finite, normal x (anything else: the C library's answer)
pub fn log2(x: f64) -> f64 {
    if !(x >= 2.2250738585072014e-308) || !(x <= 1.7976931348623157e308) {
        return x.log2();
    }
    let bits = bits_of_f64(x);
    let mut e = ((bits >> 52) & 0x7ff) as i32 - 1023;
    let mut m = double_from_bits((bits & 0x000f_ffff_ffff_ffff) | 0x3ff0_0000_0000_0000); // [1, 2)
    if m > 1.4142135623730951 {
        m *= 0.5;
        e += 1;
    }
    // log2 (m) = (2 / ln 2) atanh (s), s = (m - 1) / (m + 1), |s| <= 0.1716
    let s = (m - 1.0) / (m + 1.0);
    let u = s * s;
    let mut p = 1.0 / 17.0;
    p = p * u + 1.0 / 15.0;
    p = p * u + 1.0 / 13.0;
    p = p * u + 1.0 / 11.0;
    p = p * u + 1.0 / 9.0;
    p = p * u + 1.0 / 7.0;
    p = p * u + 1.0 / 5.0;
    p = p * u + 1.0 / 3.0;
    p = p * u + 1.0;
    e as f64 + 2.8853900817779268147 * s * p // (2 / ln 2)
}

pub fn log10(x: f64) -> f64 {
    log2(x) * 0.30102999566398119521
}

pub fn log(x: f64) -> f64 {
    log2(x) * 0.69314718055994530942
}

/// sin (2 pi p) in double for any finite phase p (LFOs keep p in [0, 1)): p reduced to the
/// nearest quarter turn, then the Taylor series of sin / cos on |2 pi f| <= pi / 4.
pub fn sin2pi(p: f64) -> f64 {
    let q = p * 4.0;
    let k = (q + 6755399441055744.0) - 6755399441055744.0; // nearest quarter turn
    let x = (q - k) * 1.5707963267948966192; // |x| <= pi / 4
    let quadrant = ((k as i64) & 3) as i32;
    let u = x * x;
    let mut sn = -1.0 / 121645100408832000.0;
    sn = sn * u + 1.0 / 355687428096000.0;
    sn = sn * u - 1.0 / 1307674368000.0;
    sn = sn * u + 1.0 / 6227020800.0;
    sn = sn * u - 1.0 / 39916800.0;
    sn = sn * u + 1.0 / 362880.0;
    sn = sn * u - 1.0 / 5040.0;
    sn = sn * u + 1.0 / 120.0;
    sn = sn * u - 1.0 / 6.0;
    let sn = x + x * (u * sn);
    let mut cs = 1.0 / 6402373705728000.0;
    cs = cs * u - 1.0 / 20922789888000.0;
    cs = cs * u + 1.0 / 87178291200.0;
    cs = cs * u - 1.0 / 479001600.0;
    cs = cs * u + 1.0 / 3628800.0;
    cs = cs * u - 1.0 / 40320.0;
    cs = cs * u + 1.0 / 720.0;
    cs = cs * u - 1.0 / 24.0;
    cs = cs * u + 0.5;
    let cs = 1.0 - u * cs;
    match quadrant {
        0 => sn,
        1 => cs,
        2 => -sn,
        _ => -cs,
    }
}

/// x^y in double for x > 0 (x = 0: 0 for y > 0, as std::pow; anything else: the C library's answer)
pub fn pow(x: f64, y: f64) -> f64 {
    if x > 0.0 && x <= 1.7976931348623157e308 {
        exp2(y * log2(x))
    } else {
        x.powf(y)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn matches_the_cxx_header_bit_for_bit() {
        // hex of the values printed by a g++ build of src/core/FastMath.h
        for (y, bits) in [(-80.0f32, 0x05bfecb7u32), (-7.0, 0x3a6f0b5a), (2.0, 0x40ec7325), (6.0, 0x43c9b6e0), (22.5, 0x4fb025a2), (80.0, 0x792abbd0)] {
            assert_eq!(expf(y).to_bits(), bits, "expf({y})");
        }
        for (x, bits) in [(-3.0f32, 0xbf7ebbe9u32), (-0.4, 0xbec288ac), (0.4, 0x3ec288ac), (3.0, 0x3f7ebbe9)] {
            assert_eq!(tanh(x).to_bits(), bits, "tanh({x})");
        }
        for (x, bits) in [(-7.4f64, 0x3f78406003b2ae5bu64), (0.5, 0x3ff6a09e667f3bcc), (3.25, 0x402306fe0a31b715)] {
            assert_eq!(exp2(x).to_bits(), bits, "exp2({x})");
        }
        for (x, bits) in [(0.37f64, 0xbff6f350602ff033u64), (2.0, 0x3ff0000000000000), (1e-3, 0xc023ee7b471b3a95)] {
            assert_eq!(log2(x).to_bits(), bits, "log2({x})");
        }
        for (p, bits) in [(-0.3f64, 0xbfee6f0e13445500u64), (0.05, 0x3fd3c6ef372fe94f), (0.6, 0xbfe2cf2304755a5d)] {
            assert_eq!(sin2pi(p).to_bits(), bits, "sin2pi({p})");
        }
    }

    #[test]
    fn expf_close_to_libm() {
        for i in -80..80 {
            let y = i as f32 * 0.5;
            let e = expf(y);
            let r = y.exp();
            assert!((e - r).abs() <= 2e-6 * r.abs().max(1.0), "y={y} e={e} r={r}");
        }
    }

    #[test]
    fn tanh_matches() {
        for i in -400..400 {
            let x = i as f32 * 0.01;
            let t = tanh(x);
            let r = x.tanh();
            assert!((t - r).abs() < 3e-7, "x={x} t={t} r={r}");
            assert_eq!(tanh(-x), -tanh(x));
        }
        assert_eq!(tanh(0.0), 0.0);
        assert!((tanh(20.0) - 1.0).abs() < 1e-6);
    }

    #[test]
    fn exp2_and_exp() {
        for i in -20..20 {
            let x = i as f64 * 0.37;
            let a = exp2(x);
            let b = x.exp2();
            assert!((a - b).abs() < 1e-14 * b.abs().max(1.0), "x={x} {a} {b}");
            let c = exp(x);
            let d = x.exp();
            assert!((c - d).abs() < 1e-14 * d.abs().max(1.0));
        }
    }

    #[test]
    fn log2_and_pow() {
        for i in 1..2000 {
            let x = i as f64 * 0.37;
            let a = log2(x);
            let b = x.log2();
            assert!((a - b).abs() < 1e-14 * b.abs().max(1.0), "x={x} {a} {b}");
        }
        let p = pow(2.0, 0.5);
        assert!((p - 2.0f64.sqrt()).abs() < 1e-14);
        assert_eq!(pow(0.0, 2.0), 0.0);
    }

    #[test]
    fn sin2pi_matches() {
        let pi = std::f64::consts::PI;
        for i in -200..200 {
            let p = i as f64 * 0.01;
            let a = sin2pi(p);
            let b = (2.0 * pi * p).sin();
            assert!((a - b).abs() < 1e-14, "p={p} {a} {b}");
        }
    }
}
