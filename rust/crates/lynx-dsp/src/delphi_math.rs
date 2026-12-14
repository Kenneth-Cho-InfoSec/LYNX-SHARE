//! Port of `src/core/DelphiMath.{h,cpp}`.
//!
//! The Delphi run time's Exp / Ln / SinCos / Sinh / Power as the plug-ins compute them, with the
//! operation order and roundings of the original kernels (round to nearest, no fused
//! multiply-add). Shared by the legacy effects, whose output is bit-identical on x86.

const fn f(bits: u64) -> f64 {
    f64::from_bits(bits)
}

// e^(j/64) - 1 for j = -45..45 as a double plus the rounding remainder
const EXP_TABLE: [(u64, u64); 91] = [
(0xbfe028aa7a8b63f2, 0x3c896b8384f1d3ee), // -45
    (0xbfdfd19b804dffbf, 0xbc63dcfaabcf5d2c), // -44
    (0xbfdf4fdf228eb2ad, 0x3c437f6cecd799a3), // -43
    (0xbfdecc17c0083500, 0x3c7be9229f8beebe), // -42
    (0xbfde463d1c396301, 0xbc43f3d38f393576), // -41
    (0xbfddbe46d96cd831, 0x3c75958a5d1795c7), // -40
    (0xbfdd342c7833133a, 0xbc6333023ef6f763), // -39
    (0xbfdca7e556da7e48, 0xbc7229736e5c8d3a), // -38
    (0xbfdc1968b0e55333, 0xbc7a21677c651b54), // -37
    (0xbfdb88ad9e7d52ea, 0xbbfb61343fc21a3b), // -36
    (0xbfdaf5ab13e5474f, 0x3c703c6e249a5882), // -35
    (0xbfda6057e0e846a4, 0xbc655b1912202da3), // -34
    (0xbfd9c8aab046af7a, 0xbc050456628532f0), // -33
    (0xbfd92e9a0720d3ec, 0xbc285314b9559e64), // -32
    (0xbfd8921c445f4add, 0x3c618bc865c78e3b), // -31
    (0xbfd7f327a018ddb2, 0xbc61a901b1ee2bd6), // -30
    (0xbfd751b22af608f0, 0xbc70a0249fec9629), // -29
    (0xbfd6adb1cd9205ee, 0xbc74edd8a92eb584), // -28
    (0xbfd6071c47d953b2, 0xbc7a771b057709c4), // -27
    (0xbfd55de73065b4df, 0x3c6572ec15fec83d), // -26
    (0xbfd4b207f3d79870, 0xbc6759d4ac130208), // -25
    (0xbfd40373d42ce2e3, 0x3c753d8db804c224), // -24
    (0xbfd3521fe8150d2b, 0xbc6b0648a5e34bb6), // -23
    (0xbfd29e011a428ec6, 0xbc6dabf5975c0c02), // -22
    (0xbfd1e70c28b987f3, 0x3c74e91dbb1734bd), // -21
    (0xbfd12d35a41ba104, 0x3c63445f7544e0ef), // -20
    (0xbfd07071eef11388, 0xbc309aa682553231), // -19
    (0xbfcf616a79dda3a8, 0xbc66b2eab63020c1), // -18
    (0xbfcddbe7247382af, 0xbc431eb13933e894), // -17
    (0xbfcc5041854df7d4, 0xbc6797d4686c5393), // -16
    (0xbfcabe60e1f21836, 0xbc36f8b82e653e2d), // -15
    (0xbfc9262c1c3430a1, 0xbc646ff6ec4a4251), // -14
    (0xbfc78789b0a5e0c0, 0x3c5e3a6bdaece8f9), // -13
    (0xbfc5e25fb4fde211, 0x3c064eec82915df3), // -12
    (0xbfc43693d679612d, 0xbc69da94a869862a), // -11
    (0xbfc2840b5836cf67, 0xbc685405051eb425), // -10
    (0xbfc0caab118a1278, 0x3c26ad4c353465b0), // -9
    (0xbfbe14aed893eef4, 0x3c4e1f58934f97af), // -8
    (0xbfba85e8c62d9c13, 0xbc5adf7745e77188), // -7
    (0xbfb6e8caff341fea, 0xbc59573ded7888b2), // -6
    (0xbfb33d1bb17df2e7, 0xbc4e19c873b1d6a8), // -5
    (0xbfaf0540438fd5c3, 0xbc2a1ce01f9f6ca7), // -4
    (0xbfa7723950130405, 0x3c2c677ad8fa478d), // -3
    (0xbf9f8152aee9450e, 0x3c24b00abf977627), // -2
    (0xbf8fc055004416db, 0xbc282ef422ab152a), // -1
    (0x0000000000000000, 0x0000000000000000), // 0
    (0x3f90202ad5778e46, 0xbc151e6d305beec6), // 1
    (0x3fa040ac0224fd93, 0x3c2c17a107575019), // 2
    (0x3fa89246d053d178, 0x3c44967f31eb2595), // 3
    (0x3fb082b577d34ed8, 0xbc45272ff30eed1b), // 4
    (0x3fb4cd4fc989cd64, 0x3c5557a8671b89e7), // 5
    (0x3fb92937074e0cd7, 0xbc5db0b9cc915fc5), // 6
    (0x3fbd96b0eff0e794, 0xbc475385b2cdf93d), // 7
    (0x3fc10b022db7ae68, 0xbc58c4a5df1ec7e5), // 8
    (0x3fc353bc9fb00b21, 0x3c66bae618011342), // 9
    (0x3fc5a5ac59b963cb, 0xbc6fd91307e74c50), // 10
    (0x3fc800f67b00d7b8, 0x3c27ab912c69ffeb), // 11
    (0x3fca65c0b85ac1a9, 0x3c6a9c189196f8cd), // 12
    (0x3fccd4315e9e0833, 0xbc2172c31a1781f1), // 13
    (0x3fcf4c6f5508ee5d, 0x3c646ef7b808180a), // 14
    (0x3fd0e7510fd7c564, 0xbc71c5b2e8735a43), // 15
    (0x3fd22d78f0fa061a, 0xbc789843c4964554), // 16
    (0x3fd378c3b0847980, 0x3c73b5223eca1712), // 17
    (0x3fd4c946033eb3de, 0xbc735d267d66dc96), // 18
    (0x3fd61f14f169ebc1, 0xbc789e2d87fd0d92), // 19
    (0x3fd77a45d8117fd5, 0xbc52bb36e6b3a2af), // 20
    (0x3fd8daee6a60c961, 0x3c6a4e618fb92468), // 21
    (0x3fda4124b2fe50cb, 0x3c6fb5f3020a46f5), // 22
    (0x3fdbacff156c79d7, 0xbc66c5366444681a), // 23
    (0x3fdd1e944f6fbdaa, 0xbc7dcb8749a64f6e), // 24
    (0x3fde95fb7a7a88f8, 0xbc7cc04a2491ed0a), // 25
    (0x3fe009a6068f6a8c, 0xbc8a29a322473bb6), // 26
    (0x3fe0cb4eee42c98b, 0xbc8f511ef22f5ad5), // 27
    (0x3fe190048ef60020, 0xbc81ed925f893d67), // 28
    (0x3fe257d334137dff, 0x3c8b99bfe7ce9f9e), // 29
    (0x3fe322c75a963b98, 0x3c73718f70534e8a), // 30
    (0x3fe3f0edb1d18acd, 0xbc87d3f40a146f34), // 31
    (0x3fe4c2531c3c0d38, 0xbc8b4690082a4906), // 32
    (0x3fe59704b03ddca9, 0xbc867241360f5dc1), // 33
    (0x3fe66f0fb901f2bd, 0x3c8176670eb83154), // 34
    (0x3fe74a81b74adcac, 0xbc7690fec61c7ca4), // 35
    (0x3fe82968624ac88d, 0xbc8de6aad7622def), // 36
    (0x3fe90bd1a87ef9a1, 0xbc5175cf7e67dfff), // 37
    (0x3fe9f1cbb08eb151, 0x3c8bf66c74a26ecd), // 38
    (0x3feadb64da2d9acf, 0xbc3c71005d68edd6), // 39
    (0x3febc8abbf01c781, 0xbc81abb427c68493), // 40
    (0x3fecb9af338d4a9c, 0x3c8912542fa88dd4), // 41
    (0x3fedae7e481b8284, 0xbc5e2a138ec80097), // 42
    (0x3feea72849b21ebd, 0xbc7a892e30b5188f), // 43
    (0x3fefa3bcc305f191, 0x3c7d2c3b6d08c659), // 44
    (0x3ff05225beb9ce55, 0xbc9d02df8ccf4707), // 45
];

const LOG2E: f64 = f(0x3ff71547652b82fe);
const LN2HI: f64 = f(0x3fe62e42fefa4000);
const LN2LO: f64 = f(0x3d48432a1b0e2634);
const E3: f64 = f(0x3fc5555555554855);
const E4: f64 = f(0x3fa5555555553b54);
const E5: f64 = f(0x3f811112b12b282f);
const E6: f64 = f(0x3f56c16e86e89028);

const L0: f64 = f(0x3fb0c835bd538f8c);
const L1: f64 = f(0x3fa988ab1ef94f29);
const L2: f64 = f(0x3fae3c098f53b5ee);
const L3: f64 = f(0x3fb11053fca919d4);
const L4: f64 = f(0x3fb3b140d1e4050f);
const L5: f64 = f(0x3fb745d159460dd7);
const L6: f64 = f(0x3fbc71c71cbb0290);
const L7: f64 = f(0x3fc249249248f262);
const L8: f64 = f(0x3c602e384367005f);
const L9: f64 = f(0x3fc99999999999b4);
const L10: f64 = f(0x3c750aaac32dac90);
const L11: f64 = f(0x3fd5555555555555);
const LN_HI: f64 = f(0x3fe62e42fc000000);
const LN_LO: f64 = f(0x3e37d1cf79abc9e4);

const S0: f64 = f(0x3de5e0a28e7fa626);
const S1: f64 = f(0xbe5ae60081aa5e86);
const S2: f64 = f(0x3ec71de37936614a);
const S3: f64 = f(0xbf2a01a019e80e58);
const S4: f64 = f(0xbc29d73d633765dd);
const S5: f64 = f(0x3f81111111110ba5);
const S6: f64 = f(0x3c6a74a934ad37d5);
const S7: f64 = f(0xbfc5555555555555);
const C0: f64 = f(0xbda8fa6a8a7d84df);
const C1: f64 = f(0x3e21ee9dc12c88ac);
const C2: f64 = f(0xbe927e4f7f1ee922);
const C3: f64 = f(0x3efa01a019c8f945);
const C4: f64 = f(0xbf56c16c16c15018);
const C5: f64 = f(0x3fa555555555554b);
const PIO2A: f64 = f(0x3ff921fb54442d18);
const PIO2B: f64 = f(0x3c91a62633145c04);
const PIO2C: f64 = f(0x396707344a409382);
const QUARTER_PI: f64 = f(0x3fe921fb54442d18);
const THREE_QUARTER_PI: f64 = 2.3561944901923448;
const FIVE_QUARTER_PI: f64 = 3.9269908169872414;

fn exp_core(x: f64, kd: f64, scale: f64) -> f64 {
    let mut hi = x - kd * LN2HI;
    let lo = kd * LN2LO;
    let mut r = hi + lo;
    let half = 0.5f64.copysign(r);
    let j = (r * 64.0 + half) as i32; // truncation
    hi -= j as f64 * 0.015625;
    r = hi + lo;
    let r2 = r * r;
    let p = (E3 + E5 * r2) + (E4 + E6 * r2) * r;
    let q = lo + r2 * (0.5 + r * p);
    let (t0, t1) = EXP_TABLE[(j + 45) as usize];
    let t0 = f(t0);
    let t1 = f(t1);
    let a = t0 + 1.0;
    let e = (t0 - (a - 1.0)) + t1;
    let b = a + e;
    let c = e - (b - a);
    let mut sum = q * c;
    sum += hi * c;
    sum += c;
    sum += q * b;
    sum += hi * b;
    sum += b;
    scale * sum
}

fn ln_kernel(f: f64) -> f64 {
    let s = f / (f + 2.0);
    let h = f * 0.5;
    let hf = f * h; // f^2/2
    let q = hf * h; // f^3/4
    let z = s * s;
    let w = z * z;
    let mut a = L0 * w + L2;
    let mut b = L1 * w + L3;
    a = a * w + L4;
    b = b * w + L5;
    a = a * w + L6;
    b = b * w + L7;
    a = a * w + L8;
    a += L9;
    b = b * w + L10;
    let mut r = b + a * z;
    r += L11;
    r = r * 2.0 * z * s;
    ((r + q) - hf) - s * q + f
}

fn sin_kernel(x: f64, y: f64) -> f64 {
    let z = x * x;
    let w = z * z;
    let v = z * x;
    let mut a = S0 * w + S2;
    let mut b = S1 * w + S3;
    a = a * w + S4;
    a += S5;
    b = b * w + S6;
    let mut t = (a * z + b) + S7;
    t *= v;
    let u = (1.0 - z * 0.5) * y;
    x + (t + u)
}

fn cos_kernel(x: f64, y: f64) -> f64 {
    let z = x * x;
    let w = z * z;
    let mut a = C0 * w + C2;
    let mut b = C1 * w + C3;
    a = a * w + C4;
    b = b * w + C5;
    a *= z;
    let p = (b + a) * w;
    let hz = z * 0.5;
    let r = 1.0 - hz;
    let corr = hz + (r - 1.0);
    r + ((p - x * y) - corr)
}

/// x = n·π/2 + (y0 + y1); returns n & 3, or -1 beyond (C library)
fn rem_pio2(x: f64, ax: f64, y0: &mut f64, y1: &mut f64) -> i32 {
    let mut n: i64;
    if ax <= FIVE_QUARTER_PI {
        n = if ax <= THREE_QUARTER_PI { 1 } else { 2 };
        if x < 0.0 { n = -n; }
        let nd = n as f64;
        let t = x - nd * PIO2A;
        let pb = nd * PIO2B;
        *y0 = t - pb;
        *y1 = -pb - (*y0 - t);
        *y1 -= nd * PIO2C;
    } else if ax < 4194304.0 {
        n = ((ax - QUARTER_PI) * f(0x3fe45f306dc9c883)) as i64 + 1;
        if x < 0.0 { n = -n; }
        let nd = n as f64;
        let a = nd * -f(0x3ff921fb54400000);
        let b = nd * -f(0x3dd0b4611a600000);
        let c = nd * -f(0x3ba3198a2e037073);
        let s = x + a;
        let a0 = b + s;
        let mut bv = a0 - b;
        let err0 = (b - (a0 - bv)) + (s - bv);
        let hi = a0 + err0;
        let err1 = err0 - (hi - a0);
        let a1 = c + hi;
        bv = a1 - c;
        let mut err2 = (c - (a1 - bv)) + (hi - bv);
        err2 += err1;
        *y0 = a1 + err2;
        *y1 = err2 - (*y0 - a1);
    } else {
        return -1;
    }
    (n & 3) as i32
}

/// The Delphi run time's `Exp`
pub fn exp(x: f64) -> f64 {
    let bits = x.to_bits();
    let top = (bits >> 48) as u32;
    if (bits & 0x7ff0_0000_0000_0000) == 0 {
        return 1.0;
    }
    if (top & 0x7ff0) == 0x7ff0 {
        // inf or NaN
        return if x == f64::NEG_INFINITY {
            0.0
        } else if x.is_nan() {
            x
        } else {
            f64::INFINITY
        };
    }
    if (bits as i64) >= 0 {
        if top >= 0x4087 || bits > 0x4086_2e42_fefa_39ef {
            return f64::INFINITY;
        }
        let k = (x * LOG2E + 0.5) as i32;
        if k > 0x3ff {
            return exp_core(x, 1023.5, f(0x7fe6a09e667f3bcd));
        }
        return exp_core(x, k as f64, f(((k as u64) + 0x3ff) << 52));
    }
    if top >= 0xc090 || bits > 0xc087_4910_d52d_3051 {
        return 0.0;
    }
    let t = x * LOG2E;
    let k = (t - 0.5) as i32;
    if k >= -0x3fe {
        return exp_core(x, k as f64, f(((k as u64).wrapping_add(0x3ff)) << 52));
    }
    if -1075.0 >= t {
        return 0.0;
    }
    if -1074.5 >= t {
        return exp_core(x, -1074.5, f(1));
    }
    exp_core(x, k as f64, f(0x0010_0000_0000_0000u64 >> ((-0x3fe - k) as u32)))
}

/// The Delphi run time's `Ln`
pub fn ln(x: f64) -> f64 {
    let bits = x.to_bits();
    if (bits >> 63) != 0 {
        return if bits == 0x8000_0000_0000_0000 {
            f64::NEG_INFINITY
        } else {
            f64::NAN
        };
    }
    if bits == 0 {
        return f64::NEG_INFINITY;
    }
    if bits >= 0x7ff0_0000_0000_0000 {
        return if bits == 0x7ff0_0000_0000_0000 { x } else { f64::NAN };
    }
    let mut e = (bits >> 52) as i32;
    let mut m = bits & 0x000f_ffff_ffff_ffff;
    if e == 0 {
        // subnormal: normalise the mantissa
        e = -0x3fe;
        if (m & 0x1fff_ffe0_0000) == 0 {
            m <<= 32;
            e -= 32;
        }
        if (m & 0x001f_ffe0_0000_0000) == 0 {
            m <<= 16;
            e -= 16;
        }
        if (m & 0x001f_e000_0000_0000) == 0 {
            m <<= 8;
            e -= 8;
        }
        if (m & 0x001e_0000_0000_0000) == 0 {
            m <<= 4;
            e -= 4;
        }
        if (m & 0x0018_0000_0000_0000) == 0 {
            m <<= 2;
            e -= 2;
        }
        if (m & 0x0010_0000_0000_0000) == 0 {
            m <<= 1;
            e -= 1;
        }
        m &= 0x000f_ffff_ffff_ffff;
    } else {
        e -= 0x3ff;
    }
    let y;
    if m <= 0x6a09_e667_f3bc_c {
        y = f(0x3ff0_0000_0000_0000 + m);
    } else {
        y = f(0x3fe0_0000_0000_0000 + m);
        e += 1;
    }
    let mut r = ln_kernel(y - 1.0);
    r += e as f64 * LN_LO;
    r + e as f64 * LN_HI
}

/// The Delphi run time's `SinCos`
pub fn sin_cos(x: f64) -> (f64, f64) {
    let ax = x.abs();
    if ax <= QUARTER_PI {
        return (sin_kernel(x, 0.0), cos_kernel(x, 0.0));
    }
    let mut a = 0.0;
    let mut y = 0.0;
    match if x.is_nan() { -1 } else { rem_pio2(x, ax, &mut a, &mut y) } {
        0 => (sin_kernel(a, y), cos_kernel(a, y)),
        1 => (cos_kernel(a, y), -sin_kernel(a, y)),
        2 => (-sin_kernel(a, y), -cos_kernel(a, y)),
        3 => (-cos_kernel(a, y), sin_kernel(a, y)),
        _ => (x.sin(), x.cos()),
    }
}

pub fn sin(x: f64) -> f64 {
    sin_cos(x).0
}

pub fn cos(x: f64) -> f64 {
    sin_cos(x).1
}

/// The Delphi run time's `Exp` minus one
pub fn expm1(x: f64) -> f64 {
    if x == 0.0 {
        return 0.0;
    }
    let e = ((x.to_bits() >> 48) as u32) & 0x7ff0;
    if e == 0 {
        return x;
    }
    if e == 0x7ff0 || x.abs() >= f(0x3fe62e42fefa39ef) {
        return exp(x) - 1.0;
    }
    let j = (x * 64.0 + 0.5f64.copysign(x)) as i32; // truncation
    let r = x - j as f64 * 0.015625;
    let z = r * r;
    let mut a = E6 * z + E4;
    let mut b = E5 * z + E3;
    a *= z;
    b *= r;
    a += b;
    a += 0.5;
    a *= z;
    let (t0, t1) = EXP_TABLE[(j + 45) as usize];
    let t0 = f(t0);
    let t1 = f(t1);
    let lo = t1 + a;
    let rr = r + a;
    ((t0 * rr + lo) + r) + t0
}

/// The Delphi run time's `Power` for an integral exponent
pub fn int_power(x: f64, n: i64) -> f64 {
    let mut r = 1.0;
    let mut b = x;
    let mut k = if n < 0 { -n } else { n };
    while k > 0 {
        if k & 1 != 0 {
            r *= b;
        }
        b *= b;
        k >>= 1;
    }
    if n < 0 { 1.0 / r } else { r }
}

/// The Delphi run time's `Power`
pub fn power(x: f64, y: f64) -> f64 {
    if y == 0.0 {
        return 1.0;
    }
    if x == 0.0 && y > 0.0 {
        return 0.0;
    }
    if y.trunc() == y && y.abs() <= 2147483647.0 {
        return int_power(x, y as i64);
    }
    exp(y * ln(x))
}

/// The Delphi run time's `Sinh`
pub fn sinh(x: f64) -> f64 {
    if x.abs() <= 1e-12 {
        return 0.0;
    }
    (exp(x) - exp(-x)) / 2.0
}

/// The Delphi run time's `Tanh`
pub fn tanh(x: f64) -> f64 {
    let neg = x < 0.0;
    let a = if neg { -x } else { x };
    let mut r = 1.0;
    if a <= 23.0 {
        if a < 1.81458605194507e-05 {
            r = a - a * a * a * 0.3333333333333333;
        } else if 0.34657359027997264 <= a {
            r = 1.0 - 2.0 / (exp(a * 2.0) + 1.0);
        } else {
            let e = expm1(a * 2.0);
            r = e / (e + 2.0);
        }
    }
    if neg { -r } else { r }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn exp_and_ln_round_trip() {
        for x in [-5.0, -1.0, 0.0, 0.5, 1.0, 2.5, 10.0] {
            let y = exp(x);
            assert!((ln(y) - x).abs() < 1e-15, "ln(exp({x})) = {}", ln(y));
        }
    }

    #[test]
    fn sin_cos_known_values() {
        let (s, c) = sin_cos(0.0);
        assert_eq!((s, c), (0.0, 1.0));
        let (s, c) = sin_cos(std::f64::consts::FRAC_PI_2);
        assert!((s - 1.0).abs() < 1e-15 && c.abs() < 1e-15);
    }

    #[test]
    fn power_matches_repeated_multiplication() {
        assert_eq!(power(2.0, 10.0), 1024.0);
        assert_eq!(int_power(3.0, 3), 27.0);
        assert_eq!(power(2.0, -2.0), 0.25);
    }
}

