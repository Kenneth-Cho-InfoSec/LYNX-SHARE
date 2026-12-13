//! XXH3-64 (seed 0), ported from the vendored `third_party/xxhash` (BSD-2-Clause) for `CacheCheck`.
//!
//! Only the seedless 64-bit entry point is needed by the cache headers, so only that path is here: the short-key
//! paths (0…240 bytes) and the long-key accumulator loop. The scalar code is the reference C's, operation for
//! operation. Streaming [`Hasher`] buffers its input (the C++ state machine is not ported): the cache files are
//! verified whole in memory anyway, and text caches are small.

const PRIME32_1: u64 = 0x9E37_79B1;
const PRIME32_2: u64 = 0x85EB_CA77;
const PRIME32_3: u64 = 0xC2B2_AE3D;
const PRIME64_1: u64 = 0x9E37_79B1_85EB_CA87;
const PRIME64_2: u64 = 0xC2B2_AE3D_27D4_EB4F;
const PRIME64_3: u64 = 0x1656_67B1_9E37_79F9;
const PRIME64_4: u64 = 0x85EB_CA77_C2B2_AE63;
const PRIME64_5: u64 = 0x27D4_EB2F_1656_67C5;
const PRIME_MX1: u64 = 0x1656_6791_9E37_79F9;
const PRIME_MX2: u64 = 0x9FB2_1C65_1E98_DF25;

#[rustfmt::skip]
const SECRET: [u8; 192] = [
    0xb8, 0xfe, 0x6c, 0x39, 0x23, 0xa4, 0x4b, 0xbe, 0x7c, 0x01, 0x81, 0x2c, 0xf7, 0x21, 0xad, 0x1c,
    0xde, 0xd4, 0x6d, 0xe9, 0x83, 0x90, 0x97, 0xdb, 0x72, 0x40, 0xa4, 0xa4, 0xb7, 0xb3, 0x67, 0x1f,
    0xcb, 0x79, 0xe6, 0x4e, 0xcc, 0xc0, 0xe5, 0x78, 0x82, 0x5a, 0xd0, 0x7d, 0xcc, 0xff, 0x72, 0x21,
    0xb8, 0x08, 0x46, 0x74, 0xf7, 0x43, 0x24, 0x8e, 0xe0, 0x35, 0x90, 0xe6, 0x81, 0x3a, 0x26, 0x4c,
    0x3c, 0x28, 0x52, 0xbb, 0x91, 0xc3, 0x00, 0xcb, 0x88, 0xd0, 0x65, 0x8b, 0x1b, 0x53, 0x2e, 0xa3,
    0x71, 0x64, 0x48, 0x97, 0xa2, 0x0d, 0xf9, 0x4e, 0x38, 0x19, 0xef, 0x46, 0xa9, 0xde, 0xac, 0xd8,
    0xa8, 0xfa, 0x76, 0x3f, 0xe3, 0x9c, 0x34, 0x3f, 0xf9, 0xdc, 0xbb, 0xc7, 0xc7, 0x0b, 0x4f, 0x1d,
    0x8a, 0x51, 0xe0, 0x4b, 0xcd, 0xb4, 0x59, 0x31, 0xc8, 0x9f, 0x7e, 0xc9, 0xd9, 0x78, 0x73, 0x64,
    0xea, 0xc5, 0xac, 0x83, 0x34, 0xd3, 0xeb, 0xc3, 0xc5, 0x81, 0xa0, 0xff, 0xfa, 0x13, 0x63, 0xeb,
    0x17, 0x0d, 0xdd, 0x51, 0xb7, 0xf0, 0xda, 0x49, 0xd3, 0x16, 0x55, 0x26, 0x29, 0xd4, 0x68, 0x9e,
    0x2b, 0x16, 0xbe, 0x58, 0x7d, 0x47, 0xa1, 0xfc, 0x8f, 0xf8, 0xb8, 0xd1, 0x7a, 0xd0, 0x31, 0xce,
    0x45, 0xcb, 0x3a, 0x8f, 0x95, 0x16, 0x04, 0x28, 0xaf, 0xd7, 0xfb, 0xca, 0xbb, 0x4b, 0x40, 0x7e,
];

const SECRET_SIZE_MIN: usize = 136;
const STRIPE_LEN: usize = 64;
const SECRET_CONSUME_RATE: usize = 8;
const ACC_NB: usize = 8;

fn read32(b: &[u8], at: usize) -> u32 {
    u32::from_le_bytes([b[at], b[at + 1], b[at + 2], b[at + 3]])
}
fn read64(b: &[u8], at: usize) -> u64 {
    u64::from_le_bytes([b[at], b[at + 1], b[at + 2], b[at + 3], b[at + 4], b[at + 5], b[at + 6], b[at + 7]])
}
fn rotl64(v: u64, n: u32) -> u64 {
    v.rotate_left(n)
}
fn xorshift(v: u64, shift: u32) -> u64 {
    v ^ (v >> shift)
}
fn mul128_fold64(a: u64, b: u64) -> u64 {
    let p = (a as u128) * (b as u128);
    (p as u64) ^ ((p >> 64) as u64)
}
fn xxh64_avalanche(mut h: u64) -> u64 {
    h ^= h >> 33;
    h = h.wrapping_mul(PRIME64_2);
    h ^= h >> 29;
    h = h.wrapping_mul(PRIME64_3);
    h ^= h >> 32;
    h
}
fn avalanche(mut h: u64) -> u64 {
    h = xorshift(h, 37);
    h = h.wrapping_mul(PRIME_MX1);
    xorshift(h, 32)
}
fn rrmxmx(mut h: u64, len: usize) -> u64 {
    h ^= rotl64(h, 49) ^ rotl64(h, 24);
    h = h.wrapping_mul(PRIME_MX2);
    h ^= (h >> 35).wrapping_add(len as u64);
    h = h.wrapping_mul(PRIME_MX2);
    xorshift(h, 28)
}

fn mix16b(input: &[u8], secret: &[u8], seed: u64) -> u64 {
    let lo = read64(input, 0) ^ (read64(secret, 0).wrapping_add(seed));
    let hi = read64(input, 8) ^ (read64(secret, 8).wrapping_sub(seed));
    mul128_fold64(lo, hi)
}

fn len_0to16(input: &[u8], secret: &[u8], seed: u64) -> u64 {
    let len = input.len();
    if len > 8 {
        // 9..16
        let bitflip1 = (read64(secret, 24) ^ read64(secret, 32)).wrapping_add(seed);
        let bitflip2 = (read64(secret, 40) ^ read64(secret, 48)).wrapping_sub(seed);
        let lo = read64(input, 0) ^ bitflip1;
        let hi = read64(input, len - 8) ^ bitflip2;
        let acc = (len as u64)
            .wrapping_add(lo.swap_bytes())
            .wrapping_add(hi)
            .wrapping_add(mul128_fold64(lo, hi));
        return avalanche(acc);
    }
    if len >= 4 {
        // 4..8
        let seed = seed ^ ((seed as u32).swap_bytes() as u64) << 32;
        let input1 = read32(input, 0);
        let input2 = read32(input, len - 4);
        let bitflip = (read64(secret, 8) ^ read64(secret, 16)).wrapping_sub(seed);
        let input64 = (input2 as u64).wrapping_add((input1 as u64) << 32);
        return rrmxmx(input64 ^ bitflip, len);
    }
    if len > 0 {
        // 1..3
        let c1 = input[0] as u32;
        let c2 = input[len >> 1] as u32;
        let c3 = input[len - 1] as u32;
        let combined = (c1 << 16) | (c2 << 24) | c3 | ((len as u32) << 8);
        let bitflip = ((read32(secret, 0) ^ read32(secret, 4)) as u64).wrapping_add(seed);
        return xxh64_avalanche((combined as u64) ^ bitflip);
    }
    xxh64_avalanche(seed ^ (read64(secret, 56) ^ read64(secret, 64)))
}

fn len_17to128(input: &[u8], secret: &[u8], seed: u64) -> u64 {
    let len = input.len();
    let mut acc = (len as u64).wrapping_mul(PRIME64_1);
    if len > 32 {
        if len > 64 {
            if len > 96 {
                acc = acc.wrapping_add(mix16b(&input[48..], &secret[96..], seed));
                acc = acc.wrapping_add(mix16b(&input[len - 64..], &secret[112..], seed));
            }
            acc = acc.wrapping_add(mix16b(&input[32..], &secret[64..], seed));
            acc = acc.wrapping_add(mix16b(&input[len - 48..], &secret[80..], seed));
        }
        acc = acc.wrapping_add(mix16b(&input[16..], &secret[32..], seed));
        acc = acc.wrapping_add(mix16b(&input[len - 32..], &secret[48..], seed));
    }
    acc = acc.wrapping_add(mix16b(input, secret, seed));
    acc = acc.wrapping_add(mix16b(&input[len - 16..], &secret[16..], seed));
    avalanche(acc)
}

fn len_129to240(input: &[u8], secret: &[u8], seed: u64) -> u64 {
    const STARTOFFSET: usize = 3;
    const LASTOFFSET: usize = 17;
    let len = input.len();
    let mut acc = (len as u64).wrapping_mul(PRIME64_1);
    for i in 0..8 {
        acc = acc.wrapping_add(mix16b(&input[16 * i..], &secret[16 * i..], seed));
    }
    let mut acc_end = mix16b(&input[len - 16..], &secret[SECRET_SIZE_MIN - LASTOFFSET..], seed);
    acc = avalanche(acc);
    let rounds = len / 16;
    for i in 8..rounds {
        acc_end = acc_end.wrapping_add(mix16b(&input[16 * i..], &secret[16 * (i - 8) + STARTOFFSET..], seed));
    }
    avalanche(acc.wrapping_add(acc_end))
}

fn accumulate_512(acc: &mut [u64; ACC_NB], input: &[u8], secret: &[u8]) {
    for lane in 0..ACC_NB {
        let data_val = read64(input, lane * 8);
        let data_key = data_val ^ read64(secret, lane * 8);
        acc[lane ^ 1] = acc[lane ^ 1].wrapping_add(data_val); // swap adjacent lanes
        acc[lane] = (data_key & 0xffff_ffff)
            .wrapping_mul(data_key >> 32)
            .wrapping_add(acc[lane]);
    }
}

fn accumulate(acc: &mut [u64; ACC_NB], input: &[u8], secret: &[u8], stripes: usize) {
    for n in 0..stripes {
        accumulate_512(acc, &input[n * STRIPE_LEN..], &secret[n * SECRET_CONSUME_RATE..]);
    }
}

fn scramble(acc: &mut [u64; ACC_NB], secret: &[u8]) {
    for lane in 0..ACC_NB {
        let key = read64(secret, lane * 8);
        let mut a = xorshift(acc[lane], 47);
        a ^= key;
        a = a.wrapping_mul(PRIME32_1);
        acc[lane] = a;
    }
}

fn hash_long(input: &[u8]) -> u64 {
    let len = input.len();
    let mut acc: [u64; ACC_NB] =
        [PRIME32_3, PRIME64_1, PRIME64_2, PRIME64_3, PRIME64_4, PRIME32_2, PRIME64_5, PRIME32_1];
    let stripes_per_block = (SECRET.len() - STRIPE_LEN) / SECRET_CONSUME_RATE;
    let block_len = STRIPE_LEN * stripes_per_block;
    let blocks = (len - 1) / block_len;
    for n in 0..blocks {
        accumulate(&mut acc, &input[n * block_len..], &SECRET, stripes_per_block);
        scramble(&mut acc, &SECRET[SECRET.len() - STRIPE_LEN..]);
    }
    let stripes = ((len - 1) - block_len * blocks) / STRIPE_LEN;
    accumulate(&mut acc, &input[blocks * block_len..], &SECRET, stripes);
    // last stripe, not aligned on 8
    accumulate_512(&mut acc, &input[len - STRIPE_LEN..], &SECRET[SECRET.len() - STRIPE_LEN - 7..]);
    let mut result = (len as u64).wrapping_mul(PRIME64_1);
    for i in 0..4 {
        result = result.wrapping_add(mul128_fold64(acc[2 * i] ^ read64(&SECRET, 11 + 16 * i), acc[2 * i + 1] ^ read64(&SECRET, 19 + 16 * i)));
    }
    avalanche(result)
}

/// XXH3-64 of `input` (seed 0), as `XXH3_64bits`.
pub fn hash(input: &[u8]) -> u64 {
    match input.len() {
        0..=16 => len_0to16(input, &SECRET, 0),
        17..=128 => len_17to128(input, &SECRET, 0),
        129..=240 => len_129to240(input, &SECRET, 0),
        _ => hash_long(input),
    }
}

/// XXH3-64 over several blocks, the same value as [`hash`] of their concatenation.
#[derive(Default)]
pub struct Hasher {
    bytes: Vec<u8>,
}

impl Hasher {
    pub fn new() -> Self {
        Self::default()
    }
    pub fn add(&mut self, data: &[u8]) {
        self.bytes.extend_from_slice(data);
    }
    pub fn value(&self) -> u64 {
        hash(&self.bytes)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    // Vectors printed by the vendored C XXH3_64bits (third_party/xxhash).
    #[test]
    fn xxh3_matches_the_reference_vectors() {
        assert_eq!(hash(b""), 0x2D06_8005_38D3_94C2);
        assert_eq!(hash(b"a"), 0xE6C6_32B6_1E96_4E1F);
        assert_eq!(hash(b"abc"), 0x78AF_5F94_892F_3950);
        assert_eq!(hash(b"message digest"), 0x160D_8E93_29BE_94F9);
        assert_eq!(hash(&[0x5au8; 100]), 0x1444_7E99_387A_E31A);
        let long: Vec<u8> = (0..5000).map(|i| (i % 251) as u8).collect();
        assert_eq!(hash(&long), 0xB418_500F_C423_20EE);

        let mut h = Hasher::new();
        h.add(&long[..1]);
        h.add(&long[1..240]);
        h.add(&long[240..]);
        assert_eq!(h.value(), hash(&long));
    }
}
