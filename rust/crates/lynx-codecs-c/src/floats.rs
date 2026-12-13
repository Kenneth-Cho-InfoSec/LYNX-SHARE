//! Floating-point restoration (`unpack_floats.c` and `WavpackFloatNormalize`
//! from `common_utils.c`).
//!
//! No floating-point math is involved: values are 32-bit IEEE-754 bit patterns
//! manipulated through their mantissa / exponent / sign fields.

use crate::bitstream::Bitstream;

pub const FLOAT_SHIFT_ONES: u8 = 1;
pub const FLOAT_SHIFT_SAME: u8 = 2;
pub const FLOAT_SHIFT_SENT: u8 = 4;
pub const FLOAT_ZEROS_SENT: u8 = 8;
pub const FLOAT_NEG_ZEROS: u8 = 0x10;
pub const FLOAT_EXCEPTIONS: u8 = 0x20;

#[derive(Clone, Copy, Default)]
pub struct FloatInfo {
    pub flags: u8,
    pub shift: u8,
    pub max_exp: u8,
    pub min_shifted_zeros: u8,
    pub max_shifted_ones: u8,
}

#[inline]
fn get_mantissa(f: u32) -> u32 {
    f & 0x7fffff
}
#[inline]
fn get_exponent(f: u32) -> u32 {
    (f >> 23) & 0xff
}
#[inline]
fn get_sign(f: u32) -> u32 {
    (f >> 31) & 1
}
#[inline]
fn set_mantissa(f: u32, v: u32) -> u32 {
    f ^ ((f ^ v) & 0x7fffff)
}
#[inline]
fn set_exponent(f: u32, v: u32) -> u32 {
    f ^ ((f ^ (v << 23)) & 0x7f80_0000)
}
#[inline]
fn set_sign(f: u32, v: u32) -> u32 {
    f ^ ((f ^ (v << 31)) & 0x8000_0000)
}

/// `float_values()`: restore floats from the main values plus the optional
/// `wvx` bitstream. `crc_x` is updated in place.
pub fn float_values(
    info: &FloatInfo,
    wvx: &mut Bitstream,
    values: &mut [i32],
    crc_x: &mut u32,
) {
    if !wvx.is_open() {
        float_values_nowvx(info, values);
        return;
    }

    let min_shifted_zeros = info.min_shifted_zeros as i32;
    let max_shifted_ones = info.max_shifted_ones as i32;
    let mut crc = *crc_x;

    for v in values.iter_mut() {
        let mut shift_count: i32 = 0;
        let mut exp: i32 = info.max_exp as i32;
        let mut outval: u32 = 0;
        let mut sval = *v;

        if sval == 0 {
            if info.flags & FLOAT_ZEROS_SENT != 0 {
                if wvx.getbit() != 0 {
                    let temp = wvx.getbits(23);
                    outval = set_mantissa(outval, temp);

                    if exp >= 25 {
                        let temp = wvx.getbits(8);
                        outval = set_exponent(outval, temp);
                    }

                    outval = set_sign(outval, wvx.getbit());
                } else if info.flags & FLOAT_NEG_ZEROS != 0 {
                    outval = set_sign(outval, wvx.getbit());
                }
            }
        } else {
            sval = ((sval as u32) << (info.shift & 0x1f)) as i32;

            if sval < 0 {
                sval = sval.wrapping_neg();
                outval = set_sign(outval, 1);
            }

            if sval == 0x1000000 {
                if wvx.getbit() != 0 {
                    let temp = wvx.getbits(23);
                    outval = set_mantissa(outval, temp);
                }
                outval = set_exponent(outval, 255);
            } else {
                if exp != 0 {
                    while sval & 0x800000 == 0 {
                        exp -= 1;
                        if exp == 0 {
                            break;
                        }
                        shift_count += 1;
                        sval = ((sval as u32) << 1) as i32;
                    }
                }

                shift_count &= 0x1f;

                if shift_count != 0 {
                    if info.flags & FLOAT_SHIFT_ONES != 0
                        || (info.flags & FLOAT_SHIFT_SAME != 0 && wvx.getbit() != 0)
                    {
                        sval |= ((1u32 << shift_count) - 1) as i32;
                    } else if info.flags & FLOAT_SHIFT_SENT != 0 {
                        let mask = (1u32 << shift_count) - 1;
                        let mut num_zeros = 0i32;

                        if max_shifted_ones != 0 && shift_count > max_shifted_ones {
                            num_zeros = shift_count - max_shifted_ones;
                        }

                        if min_shifted_zeros > num_zeros {
                            num_zeros = if min_shifted_zeros > shift_count {
                                shift_count
                            } else {
                                min_shifted_zeros
                            };
                        }

                        shift_count -= num_zeros;

                        if shift_count > 0 {
                            let temp = wvx.getbits(shift_count as u32);
                            sval |= ((temp << num_zeros) & mask) as i32;
                        }
                    }
                }

                outval = set_mantissa(outval, sval as u32);
                outval = set_exponent(outval, exp as u32);
            }
        }

        crc = crc
            .wrapping_mul(27)
            .wrapping_add(get_mantissa(outval).wrapping_mul(9))
            .wrapping_add(get_exponent(outval).wrapping_mul(3))
            .wrapping_add(get_sign(outval));
        *v = outval as i32;
    }

    *crc_x = crc;
}

fn float_values_nowvx(info: &FloatInfo, values: &mut [i32]) {
    for v in values.iter_mut() {
        let mut shift_count: i32 = 0;
        let mut exp: i32 = info.max_exp as i32;
        let mut outval: u32 = 0;
        let mut sval = *v;

        if sval != 0 {
            sval = ((sval as u32) << (info.shift & 0x1f)) as i32;

            if sval < 0 {
                sval = sval.wrapping_neg();
                outval = set_sign(outval, 1);
            }

            if sval >= 0x1000000 {
                while sval & 0xf000000 != 0 {
                    sval >>= 1;
                    exp += 1;
                }
            } else if exp != 0 {
                while sval & 0x800000 == 0 {
                    exp -= 1;
                    if exp == 0 {
                        break;
                    }
                    shift_count += 1;
                    sval = ((sval as u32) << 1) as i32;
                }

                shift_count &= 0x1f;

                if shift_count != 0 && info.flags & FLOAT_SHIFT_ONES != 0 {
                    sval |= ((1u32 << shift_count) - 1) as i32;
                }
            }

            outval = set_mantissa(outval, sval as u32);
            outval = set_exponent(outval, exp as u32);
        }

        *v = outval as i32;
    }
}

/// `WavpackFloatNormalize()`: shift exponents by `delta_exp`, clamping.
pub fn float_normalize(values: &mut [i32], delta_exp: i32) {
    if delta_exp == 0 {
        return;
    }

    for v in values.iter_mut() {
        let mut f = *v as u32;
        let exp = get_exponent(f) as i32;

        if exp == 0 || exp + delta_exp <= 0 {
            f = 0;
        } else if exp == 255 || exp + delta_exp >= 255 {
            f = set_exponent(f, 255);
            f = set_mantissa(f, 0);
        } else {
            f = set_exponent(f, (exp + delta_exp) as u32);
        }

        *v = f as i32;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn normalize_noop_on_zero_delta() {
        let mut v = [1i32, 2, 3];
        float_normalize(&mut v, 0);
        assert_eq!(v, [1, 2, 3]);
    }

    #[test]
    fn normalize_zeroes_underflow() {
        // exponent 0 means zero
        let mut v = [0i32];
        float_normalize(&mut v, 5);
        assert_eq!(v, [0]);
    }
}
