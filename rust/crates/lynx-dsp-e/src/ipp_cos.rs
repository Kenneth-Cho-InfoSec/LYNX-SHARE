//! Port of `src/core/IppCos.h`: FL's float cosine from the Intel IPP build
//! (`ippsCos_32f_A11`) and the plugin framework's 10 ms end-fade table.
//!
//! Two code paths are restated, checked bit for bit against the DLL on every float in
//! |x| <= 10000 (REA_rodada74 §1):
//! - the FMA path, which IPP's dispatcher picks on AVX2 (and, by its code, AVX-512) CPUs;
//! - the path of older CPUs (SSE2 ... AVX): separate multiplies and adds and a three-part pi.
//!
//! Both: a quadrant count `n` from `(|x| + pi/2)/pi` through the 1.5·2^23 rounding trick,
//! `r = |x| - (n - 1/2)·pi`, the sign from `n`'s parity, then an odd degree-5 polynomial.
//! Arguments the DLL routes elsewhere (|x| > 10000, NaN) are not decoded; they fall back to
//! the C library's cosine. The float operation order matters, as in the C++.

/// Reinterpret a bit pattern as a float (C++ `bitsToFloat`).
pub fn bits_to_float(u: u32) -> f32 {
    f32::from_bits(u)
}

/// Reinterpret a float as its bit pattern (C++ `floatToBits`).
pub fn float_to_bits(f: f32) -> u32 {
    f.to_bits()
}

/// `a·b + c` with a single rounding, without a hardware FMA or the C library's `fmaf`:
/// the product is exact in double, the sum's error comes from a two-sum, and rounding the
/// double to odd before the float rounding gives the correctly rounded float.
pub fn fused_mul_add(a: f32, b: f32, c: f32) -> f32 {
    let p = a as f64 * b as f64;
    let cc = c as f64;
    let mut s = p + cc;
    let bb = s - p;
    let e = (p - (s - bb)) + (cc - bb);
    if e != 0.0 {
        let mut u = s.to_bits();
        if u & 1 == 0 {
            u = if (e > 0.0) == (s > 0.0) { u + 1 } else { u - 1 };
            s = f64::from_bits(u);
        }
    }
    s as f32
}

/// The FMA path of `ippsCos_32f_A11`.
pub fn cos_fma(x: f32) -> f32 {
    let a = x.abs();
    if !(a <= 10000.0) {
        return (x as f64).cos() as f32;
    }
    let half_pi = bits_to_float(0x3fc90fdb);
    let shifter = 12582912.0f32; // 1.5·2^23
    let s0 = a + half_pi;
    if s0 == half_pi {
        return 1.0;
    }
    let s = fused_mul_add(bits_to_float(0x3ea2f983), s0, shifter); // 1/pi
    let sign = float_to_bits(s) << 31;
    let n = (s - shifter) - 0.5;
    let mut r = fused_mul_add(-bits_to_float(0x40490fdb), n, a);
    r = fused_mul_add(-bits_to_float(0xb3bbbd2e), n, r);
    let r2 = r * r;
    let rs = bits_to_float(float_to_bits(r) ^ sign);
    let lin = rs * bits_to_float(0x3f7ff87c);
    let q = fused_mul_add(bits_to_float(0x3bf84524), r2, bits_to_float(0xbe29e73f));
    fused_mul_add(rs * r2, q, lin)
}

/// The SSE2 ... AVX path of `ippsCos_32f_A11`.
pub fn cos_no_fma(x: f32) -> f32 {
    let a = x.abs();
    if !(a <= 10000.0) {
        return (x as f64).cos() as f32;
    }
    let half_pi = bits_to_float(0x3fc90fdb);
    let shifter = 12582912.0f32;
    let s0 = a + half_pi;
    if s0 == half_pi {
        return 1.0;
    }
    let mut s = s0 * bits_to_float(0x3ea2f983);
    s += shifter;
    let sign = float_to_bits(s) << 31;
    let n = (s - shifter) - 0.5;
    let mut r = a - bits_to_float(0x40490000) * n;
    r -= bits_to_float(0x3a7da000) * n;
    r -= bits_to_float(0x34222169) * n;
    let r2 = r * r;
    let rs = bits_to_float(float_to_bits(r) ^ sign);
    let q = bits_to_float(0x3bf84524) * r2 + bits_to_float(0xbe29e73f);
    bits_to_float(0x3f7ff87c) * rs + q * (rs * r2)
}

/// IPP's dispatcher takes the FMA path when the CPU reports AVX2 (and the OS saves the AVX
/// state, which the Rust feature detection also requires).
pub fn cpu_takes_fma_path() -> bool {
    #[cfg(any(target_arch = "x86", target_arch = "x86_64"))]
    {
        std::arch::is_x86_feature_detected!("avx2")
    }
    #[cfg(not(any(target_arch = "x86", target_arch = "x86_64")))]
    {
        true
    }
}

/// `ippsCos_32f_A11` as FL gets it on this machine's CPU.
pub fn cos32f_a11(x: f32) -> f32 {
    if cpu_takes_fma_path() {
        cos_fma(x)
    } else {
        cos_no_fma(x)
    }
}

/// The plugin framework's 10 ms end fade (FUN_0071e060 mode 3; REA_rodada42 §3.8):
/// `0.5·(1 + cos((i + 1)·pi/(n + 1)))` for `i < n`, with the slope, scale, IPP cosine,
/// offset and scale steps in float.
pub fn end_fade_table(t: &mut [f32]) {
    let n = t.len();
    let k = (1.0 / (n as f64 + 1.0) * std::f64::consts::PI) as f32;
    for (i, v) in t.iter_mut().enumerate() {
        *v = (cos32f_a11((i as f32 + 1.0) * k) + 1.0) * 0.5;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// C++ `cosFma` / `cosNoFma` bit patterns for the inputs, from IppCos.h compiled with g++.
    /// Each row: input, FMA path, no-FMA path.
    const GOLDEN: &[(u32, u32, u32)] = &[
        (0x00000000, 0x3f800000, 0x3f800000),
        (0x3f000000, 0x3f60ac08, 0x3f60ac08),
        (0x3f800000, 0x3f0a534c, 0x3f0a534c),
        (0x3fc90fdb, 0xb33bb7ab, 0xb33bb7ab),
        (0x40000000, 0xbed51118, 0xbed51118),
        (0x40490fdb, 0xbf7fffd3, 0xbf7fffd2),
        (0x40c90fdb, 0x3f7fffd2, 0x3f7fffd3),
        (0xbf800000, 0x3f0a534c, 0x3f0a534c),
        (0xc0200000, 0xbf4d1d4b, 0xbf4d1d4a),
        (0x42c80000, 0x3f5cc498, 0x3f5cc498),
        (0x447a0000, 0x3f0ffa94, 0x3f0ffa94),
        (0x461c3c00, 0xbf458e7b, 0xbf458e7b),
        (0xc61c3e00, 0xbf7b6258, 0xbf7b6258),
        (0x461c4000, 0xbf73bb58, 0xbf73bb58),
    ];

    #[test]
    fn cos_paths_match_the_dll() {
        for &(x, fma, no_fma) in GOLDEN {
            let v = bits_to_float(x);
            assert_eq!(float_to_bits(cos_fma(v)), fma, "cosFma({v})");
            assert_eq!(float_to_bits(cos_no_fma(v)), no_fma, "cosNoFma({v})");
        }
    }

    #[test]
    fn dispatcher_picks_a_checked_path() {
        let v = std::f32::consts::PI;
        let y = cos32f_a11(v);
        let expected = if cpu_takes_fma_path() { cos_fma(v) } else { cos_no_fma(v) };
        assert_eq!(y.to_bits(), expected.to_bits());
        assert!((y + 1.0).abs() < 1e-5, "{y}");
    }

    #[test]
    fn arguments_outside_the_dll_range_fall_back() {
        for x in [10001.0f32, -1.0e6, f32::NAN, f32::INFINITY] {
            assert_eq!(cos_fma(x).to_bits(), ((x as f64).cos() as f32).to_bits());
            assert_eq!(cos_no_fma(x).to_bits(), ((x as f64).cos() as f32).to_bits());
        }
    }

    /// FNV-1a 32 of the table's bit patterns (little endian), from a C++ run of the same
    /// formula with each path fixed: FMA path, no-FMA path.
    const TABLE_HASH: [u32; 2] = [0x0f44_242a, 0x726c_4e3b];

    #[test]
    fn end_fade_table_matches_the_cpp() {
        let mut t = [0.0f32; 441];
        end_fade_table(&mut t);
        let mut h = 2166136261u32;
        for v in t {
            for k in 0..4 {
                h ^= (v.to_bits() >> (8 * k)) & 0xff;
                h = h.wrapping_mul(16777619);
            }
        }
        let path = usize::from(!cpu_takes_fma_path());
        assert_eq!(h, TABLE_HASH[path]);
    }
}
