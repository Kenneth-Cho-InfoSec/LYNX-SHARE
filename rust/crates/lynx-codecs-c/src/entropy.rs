//! Entropy decoding (`read_words.c`, `entropy_utils.c`): median-coded words,
//! the lossless fast path, and the log2/exp2 helpers.

use crate::bitstream::Bitstream;
use crate::header::{HYBRID_BALANCE, HYBRID_BITRATE, HYBRID_FLAG, MONO_DATA};
use crate::tables::{EXP2_TABLE, LOG2_TABLE, NBITS_TABLE};

pub const SLS: u32 = 8;
pub const SLO: u32 = 1 << (SLS - 1);
pub const LIMIT_ONES: u32 = 16;
pub const DIV0: u32 = 128;
pub const DIV1: u32 = 64;
pub const DIV2: u32 = 32;

pub const WORD_EOF: i32 = i32::MIN;

#[derive(Clone, Copy, Default)]
pub struct EntropyData {
    pub median: [u32; 3],
    pub slow_level: u32,
    pub error_limit: u32,
}

#[allow(dead_code)]
#[derive(Clone, Copy, Default)]
pub struct WordsData {
    pub bitrate_delta: [u32; 2],
    pub bitrate_acc: [u32; 2],
    pub pend_data: u32,
    pub holding_one: u32,
    pub zeros_acc: u32,
    pub holding_zero: u32,
    pub pend_count: i32,
    pub c: [EntropyData; 2],
}

#[inline]
fn get_med(c: &EntropyData, med: usize) -> u32 {
    (c.median[med] >> 4) + 1
}

#[inline]
fn inc_med(c: &mut EntropyData, med: usize) {
    let div = [DIV0, DIV1, DIV2][med];
    c.median[med] = c.median[med].wrapping_add(
        (c.median[med].wrapping_add(div) / div).wrapping_mul(5),
    );
}

#[inline]
fn dec_med(c: &mut EntropyData, med: usize) {
    let div = [DIV0, DIV1, DIV2][med];
    c.median[med] = c.median[med].wrapping_sub(
        (c.median[med].wrapping_add(div - 2) / div).wrapping_mul(2),
    );
}

/// `wp_log2()`.
pub fn wp_log2(avalue: u32) -> i32 {
    let avalue = avalue.wrapping_add(avalue >> 9);

    if avalue < (1 << 8) {
        let dbits = NBITS_TABLE[avalue as usize] as u32;
        ((dbits << 8) + LOG2_TABLE[((avalue << (9 - dbits)) & 0xff) as usize] as u32) as i32
    } else {
        let dbits = if avalue < (1 << 16) {
            NBITS_TABLE[(avalue >> 8) as usize] as u32 + 8
        } else if avalue < (1 << 24) {
            NBITS_TABLE[(avalue >> 16) as usize] as u32 + 16
        } else {
            NBITS_TABLE[(avalue >> 24) as usize] as u32 + 24
        };

        ((dbits << 8) + LOG2_TABLE[((avalue >> (dbits - 9)) & 0xff) as usize] as u32) as i32
    }
}

/// `log2buffer()`: total `wp_log2()` of a sample buffer, the bit estimate the
/// encoder uses for compression. A non-zero `limit` returns `u32::MAX` as soon
/// as one sample reaches it; as in C, the check only runs for scaled values
/// above 255, so small samples never trigger it.
// The vendored tree has no caller (the encoder is not vendored); ported for
// completeness of entropy_utils.c.
#[allow(dead_code)]
pub fn log2buffer(samples: &[i32], limit: i32) -> u32 {
    let mut result = 0u32;

    for &sample in samples {
        let mut avalue = sample.wrapping_abs() as u32;
        avalue = avalue.wrapping_add(avalue >> 9);

        if avalue < (1 << 8) {
            let dbits = NBITS_TABLE[avalue as usize] as u32;
            result = result.wrapping_add(
                (dbits << 8) + LOG2_TABLE[((avalue << (9 - dbits)) & 0xff) as usize] as u32,
            );
        } else {
            let dbits = if avalue < (1 << 16) {
                NBITS_TABLE[(avalue >> 8) as usize] as u32 + 8
            } else if avalue < (1 << 24) {
                NBITS_TABLE[(avalue >> 16) as usize] as u32 + 16
            } else {
                NBITS_TABLE[(avalue >> 24) as usize] as u32 + 24
            };
            let dbits =
                (dbits << 8) + LOG2_TABLE[((avalue >> (dbits - 9)) & 0xff) as usize] as u32;
            result = result.wrapping_add(dbits);

            if limit != 0 && dbits as i32 >= limit {
                return u32::MAX;
            }
        }
    }

    result
}

/// `wp_log2s()`: the signed form of [`wp_log2`], the log of the magnitude with
/// the sign kept.
// No decoder caller in the vendored tree (see `log2buffer`).
#[allow(dead_code)]
pub fn wp_log2s(value: i32) -> i32 {
    let log = wp_log2(value.unsigned_abs());
    if value < 0 { -log } else { log }
}

fn wp_exp2s_unsigned(log: u32) -> u32 {
    let mut l = log;
    let value = EXP2_TABLE[(l & 0xff) as usize] as u32 | 0x100;
    l >>= 8;

    if l <= 9 {
        value >> (9 - l)
    } else {
        value << ((l - 9) & 0x1f)
    }
}

/// `wp_exp2s()`: the inverse of `wp_log2()`, signed.
pub fn wp_exp2s(log: i32) -> i32 {
    if log < 0 {
        let v = wp_exp2s_unsigned(log.unsigned_abs());
        (!v.wrapping_sub(1)) as i32
    } else {
        wp_exp2s_unsigned(log as u32) as i32
    }
}

/// `update_error_limit()` for hybrid streams.
pub fn update_error_limit(w: &mut WordsData, flags: u32) {
    let mut bitrate_0 = {
        w.bitrate_acc[0] = w.bitrate_acc[0].wrapping_add(w.bitrate_delta[0]);
        (w.bitrate_acc[0] >> 16) as i32
    };

    if flags & MONO_DATA != 0 {
        if flags & HYBRID_BITRATE != 0 {
            let slow_log_0 = ((w.c[0].slow_level + SLO) >> SLS) as i32;

            if slow_log_0 - bitrate_0 > -0x100 {
                w.c[0].error_limit = wp_exp2s(slow_log_0 - bitrate_0 + 0x100) as u32;
            } else {
                w.c[0].error_limit = 0;
            }
        } else {
            w.c[0].error_limit = wp_exp2s(bitrate_0) as u32;
        }
    } else {
        let mut bitrate_1 = {
            w.bitrate_acc[1] = w.bitrate_acc[1].wrapping_add(w.bitrate_delta[1]);
            (w.bitrate_acc[1] >> 16) as i32
        };

        if flags & HYBRID_BITRATE != 0 {
            let slow_log_0 = ((w.c[0].slow_level + SLO) >> SLS) as i32;
            let slow_log_1 = ((w.c[1].slow_level + SLO) >> SLS) as i32;

            if flags & HYBRID_BALANCE != 0 {
                let balance = (slow_log_1 - slow_log_0 + bitrate_1 + 1) >> 1;

                if balance > bitrate_0 {
                    bitrate_1 = bitrate_0 * 2;
                    bitrate_0 = 0;
                } else if -balance > bitrate_0 {
                    bitrate_0 *= 2;
                    bitrate_1 = 0;
                } else {
                    bitrate_1 = bitrate_0 + balance;
                    bitrate_0 -= balance;
                }
            }

            if slow_log_0 - bitrate_0 > -0x100 {
                w.c[0].error_limit = wp_exp2s(slow_log_0 - bitrate_0 + 0x100) as u32;
            } else {
                w.c[0].error_limit = 0;
            }

            if slow_log_1 - bitrate_1 > -0x100 {
                w.c[1].error_limit = wp_exp2s(slow_log_1 - bitrate_1 + 0x100) as u32;
            } else {
                w.c[1].error_limit = 0;
            }
        } else {
            w.c[0].error_limit = wp_exp2s(bitrate_0) as u32;
            w.c[1].error_limit = wp_exp2s(bitrate_1) as u32;
        }
    }
}

/// Read the unary-coded `ones` count, including the `LIMIT_ONES` escape.
/// Returns `None` on end-of-stream (all ones).
fn read_ones(bs: &mut Bitstream) -> Option<u32> {
    let mut ones = 0u32;

    while ones < LIMIT_ONES + 1 {
        if bs.getbit() == 0 {
            break;
        }
        ones += 1;
    }

    if ones >= LIMIT_ONES {
        if ones == LIMIT_ONES + 1 {
            return None;
        }

        let mut cbits = 0u32;
        while cbits < 33 && bs.getbit() != 0 {
            cbits += 1;
        }

        if cbits == 33 {
            return None;
        }

        if cbits < 2 {
            ones = cbits;
        } else {
            let mut mask = 1u32;
            ones = 0;
            cbits -= 1;
            while cbits > 0 {
                if bs.getbit() != 0 {
                    ones |= mask;
                }
                mask <<= 1;
                cbits -= 1;
            }
            ones |= mask;
        }

        ones += LIMIT_ONES;
    }

    Some(ones)
}

/// `get_word()`: one entropy-coded word, hybrid or lossless.
pub fn get_word(
    w: &mut WordsData,
    flags: u32,
    bs: &mut Bitstream,
    wvc: &mut Bitstream,
    chan: usize,
    mut correction: Option<&mut i32>,
) -> i32 {
    if !bs.is_open() {
        return WORD_EOF;
    }

    if let Some(c) = correction.as_deref_mut() {
        *c = 0;
    }

    if (w.c[0].median[0] & !1) == 0 && w.holding_zero == 0 && w.holding_one == 0
        && (w.c[1].median[0] & !1) == 0
    {
        if w.zeros_acc != 0 {
            w.zeros_acc -= 1;
            if w.zeros_acc != 0 {
                let c = &mut w.c[chan];
                c.slow_level = c.slow_level.wrapping_sub((c.slow_level + SLO) >> SLS);
                return 0;
            }
        } else {
            let mut cbits = 0u32;
            while cbits < 33 && bs.getbit() != 0 {
                cbits += 1;
            }

            if cbits == 33 {
                return WORD_EOF;
            }

            if cbits < 2 {
                w.zeros_acc = cbits;
            } else {
                let mut mask = 1u32;
                w.zeros_acc = 0;
                cbits -= 1;
                while cbits > 0 {
                    if bs.getbit() != 0 {
                        w.zeros_acc |= mask;
                    }
                    mask <<= 1;
                    cbits -= 1;
                }
                w.zeros_acc |= mask;
            }

            if w.zeros_acc != 0 {
                let c = &mut w.c[chan];
                c.slow_level = c.slow_level.wrapping_sub((c.slow_level + SLO) >> SLS);
                w.c[0].median = [0; 3];
                w.c[1].median = [0; 3];
                return 0;
            }
        }
    }

    let ones_count;

    if w.holding_zero != 0 {
        w.holding_zero = 0;
        ones_count = 0;
    } else {
        let mut oc = match read_ones(bs) {
            Some(v) => v,
            None => return WORD_EOF,
        };

        if w.holding_one != 0 {
            w.holding_one = oc & 1;
            oc = (oc >> 1) + 1;
        } else {
            w.holding_one = oc & 1;
            oc >>= 1;
        }

        w.holding_zero = (!w.holding_one) & 1;
        ones_count = oc;
    }

    if flags & HYBRID_FLAG != 0 && chan == 0 {
        update_error_limit(w, flags);
    }

    let mut low;
    let mut high;

    if ones_count == 0 {
        low = 0;
        high = get_med(&w.c[chan], 0) - 1;
        dec_med(&mut w.c[chan], 0);
    } else {
        low = get_med(&w.c[chan], 0);
        inc_med(&mut w.c[chan], 0);

        if ones_count == 1 {
            high = low.wrapping_add(get_med(&w.c[chan], 1)).wrapping_sub(1);
            dec_med(&mut w.c[chan], 1);
        } else {
            low = low.wrapping_add(get_med(&w.c[chan], 1));
            inc_med(&mut w.c[chan], 1);

            if ones_count == 2 {
                high = low.wrapping_add(get_med(&w.c[chan], 2)).wrapping_sub(1);
                dec_med(&mut w.c[chan], 2);
            } else {
                low = low.wrapping_add(
                    (ones_count - 2).wrapping_mul(get_med(&w.c[chan], 2)),
                );
                high = low.wrapping_add(get_med(&w.c[chan], 2)).wrapping_sub(1);
                inc_med(&mut w.c[chan], 2);
            }
        }
    }

    low &= 0x7fff_ffff;
    high &= 0x7fff_ffff;

    if low > high {
        high = low;
    }

    let mut mid = (high.wrapping_add(low).wrapping_add(1)) >> 1;

    if w.c[chan].error_limit == 0 {
        mid = bs.read_code(high.wrapping_sub(low)).wrapping_add(low);
    } else {
        while high - low > w.c[chan].error_limit {
            if bs.getbit() != 0 {
                low = mid;
                mid = (high.wrapping_add(low).wrapping_add(1)) >> 1;
            } else {
                high = mid.wrapping_sub(1);
                mid = (high.wrapping_add(low).wrapping_add(1)) >> 1;
            }
        }
    }

    let sign = bs.getbit();

    if wvc.is_open() && w.c[chan].error_limit != 0 {
        let value = wvc.read_code(high - low).wrapping_add(low);

        if let Some(c) = correction {
            *c = if sign != 0 {
                mid.wrapping_sub(value) as i32
            } else {
                value.wrapping_sub(mid) as i32
            };
        }
    }

    if flags & HYBRID_BITRATE != 0 {
        let c = &mut w.c[chan];
        c.slow_level = c.slow_level.wrapping_sub((c.slow_level + SLO) >> SLS);
        c.slow_level = c.slow_level.wrapping_add(wp_log2(mid) as u32);
    }

    if sign != 0 {
        (!mid) as i32
    } else {
        mid as i32
    }
}

/// `get_words_lossless()`: the fast path used when `error_limit == 0`.
pub fn get_words_lossless(
    w: &mut WordsData,
    flags: u32,
    bs: &mut Bitstream,
    buffer: &mut [i32],
    nsamples: usize,
) -> usize {
    if nsamples != 0 && !bs.is_open() {
        for b in buffer.iter_mut().take(if flags & MONO_DATA != 0 {
            nsamples
        } else {
            nsamples * 2
        }) {
            *b = 0;
        }
        return nsamples;
    }

    let stereo = flags & MONO_DATA == 0;
    let total = if stereo { nsamples * 2 } else { nsamples };
    let mut csamples = 0usize;

    while csamples < total {
        if w.holding_zero != 0 {
            w.holding_zero = 0;
            let chan = if stereo { csamples & 1 } else { 0 };
            let mut low = bs.read_code(get_med(&w.c[chan], 0) - 1);
            dec_med(&mut w.c[chan], 0);
            buffer[csamples] = if bs.getbit() != 0 {
                (!low) as i32
            } else {
                low as i32
            };

            csamples += 1;
            if csamples == total {
                break;
            }
            let _ = &mut low;
        }

        let chan = if stereo { csamples & 1 } else { 0 };

        if w.c[0].median[0] < 2 && w.holding_one == 0 && w.c[1].median[0] < 2 {
            if w.zeros_acc != 0 {
                w.zeros_acc -= 1;
                if w.zeros_acc != 0 {
                    buffer[csamples] = 0;
                    csamples += 1;
                    continue;
                }
            } else {
                let mut cbits = 0u32;
                while cbits < 33 && bs.getbit() != 0 {
                    cbits += 1;
                }

                if cbits == 33 {
                    break;
                }

                if cbits < 2 {
                    w.zeros_acc = cbits;
                } else {
                    let mut mask = 1u32;
                    w.zeros_acc = 0;
                    cbits -= 1;
                    while cbits > 0 {
                        if bs.getbit() != 0 {
                            w.zeros_acc |= mask;
                        }
                        mask <<= 1;
                        cbits -= 1;
                    }
                    w.zeros_acc |= mask;
                }

                if w.zeros_acc != 0 {
                    w.c[0].median = [0; 3];
                    w.c[1].median = [0; 3];
                    buffer[csamples] = 0;
                    csamples += 1;
                    continue;
                }
            }
        }

        let ones = match read_ones(bs) {
            Some(v) => v,
            None => break,
        };

        let low = w.holding_one;
        w.holding_one = ones & 1;
        w.holding_zero = (!ones) & 1;
        let ones_count = (ones >> 1) + low;

        let mut low;
        let high;

        if ones_count == 0 {
            low = 0;
            high = get_med(&w.c[chan], 0) - 1;
            dec_med(&mut w.c[chan], 0);
        } else {
            low = get_med(&w.c[chan], 0);
            inc_med(&mut w.c[chan], 0);

            if ones_count == 1 {
                high = low.wrapping_add(get_med(&w.c[chan], 1)).wrapping_sub(1);
                dec_med(&mut w.c[chan], 1);
            } else {
                low = low.wrapping_add(get_med(&w.c[chan], 1));
                inc_med(&mut w.c[chan], 1);

                if ones_count == 2 {
                    high = low.wrapping_add(get_med(&w.c[chan], 2)).wrapping_sub(1);
                    dec_med(&mut w.c[chan], 2);
                } else {
                    low = low.wrapping_add(
                        (ones_count - 2).wrapping_mul(get_med(&w.c[chan], 2)),
                    );
                    high = low.wrapping_add(get_med(&w.c[chan], 2)).wrapping_sub(1);
                    inc_med(&mut w.c[chan], 2);
                }
            }
        }

        low = low.wrapping_add(bs.read_code(high.wrapping_sub(low)));
        buffer[csamples] = if bs.getbit() != 0 {
            (!low) as i32
        } else {
            low as i32
        };
        csamples += 1;
    }

    if stereo { csamples / 2 } else { csamples }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn log2_exp2_roundtrip() {
        for v in [1u32, 2, 3, 10, 255, 256, 1000, 1 << 20] {
            let l = wp_log2(v);
            let back = wp_exp2s(l);
            // documented accuracy: within ~1 part in 225
            let diff = (back as i64 - v as i64).abs();
            assert!(diff <= (v as i64 / 100).max(2), "v={v} back={back}");
        }
    }

    #[test]
    fn exp2_negative_is_symmetric() {
        assert_eq!(wp_exp2s(-wp_log2(1000)), -wp_exp2s(wp_log2(1000)));
    }

    #[test]
    fn log2s_matches_the_c_implementation() {
        // Values from the vendored entropy_utils.c (gcc, -O2) for each input.
        let cases = [
            (0i32, 0i32),
            (1, 256),
            (-1, -256),
            (3, 662),
            (-7, -975),
            (255, 2303),
            (256, 2304),
            (1000, 2807),
            (-1000, -2807),
            (65536, 4352),
            (1 << 20, 5376),
            (i32::MAX, 8192),
            (i32::MIN, -8192), // abs() wraps, as the C build's abs does
        ];
        for (v, expected) in cases {
            assert_eq!(wp_log2s(v), expected, "wp_log2s({v})");
        }
    }

    #[test]
    fn log2buffer_matches_the_c_implementation() {
        let buf = [
            0i32, 1, -1, 2, -2, 100, -100, 1000, -1000, 32767, -32768, 1 << 20, -(1 << 20),
        ];
        // Totals and limits from the vendored entropy_utils.c.
        assert_eq!(log2buffer(&buf, 0), 30008);
        assert_eq!(log2buffer(&buf, 6000), 30008);
        assert_eq!(log2buffer(&buf, 5377), 30008);
        assert_eq!(log2buffer(&buf, 5376), u32::MAX);
        assert_eq!(log2buffer(&buf, 2000), u32::MAX);
        assert_eq!(log2buffer(&buf, 100), u32::MAX);
        assert_eq!(log2buffer(&buf, 1), u32::MAX);
        assert_eq!(log2buffer(&[0; 4], 0), 0);
        assert_eq!(log2buffer(&[], 0), 0);
        assert_eq!(log2buffer(&[i32::MIN], 0), 8192);

        // The limit is only checked above 255: small samples ignore it.
        let small = [1i32, 2, 3, 255];
        assert_eq!(log2buffer(&small, 1), 3733);
        assert_eq!(log2buffer(&small, 256), 3733);
    }

    #[test]
    fn lossless_all_zero_stream_terminates() {
        // A short all-ones stream must terminate without panicking.
        let mut bs = Bitstream::open_read(&[0xff, 0xff, 0xff, 0xff]);
        let mut w = WordsData::default();
        let mut buf = [0i32; 16];
        let n = get_words_lossless(&mut w, MONO_DATA, &mut bs, &mut buf, 8);
        assert!(n <= 8);
    }
}
