//! A small zlib writer (RFC 1950 / 1951, one block of the fixed Huffman codes, greedy matches
//! through a hash of three bytes). The states of Sytrus and Ogun are zlib streams; they are
//! mostly repeated defaults, so this is enough to keep them small.
//!
//! Port of `core/ZlibPack.h` (header-only in the C++).

/// Compresses `data` as one zlib stream: the `78 01` header, a single final fixed-Huffman
/// DEFLATE block, and the Adler-32 of the data, big-endian.
pub fn zlib_pack(data: &[u8]) -> Vec<u8> {
    struct Packer {
        out: Vec<u8>,
        acc: u32,
        bits: i32,
    }

    impl Packer {
        // Least significant bit first.
        fn put(&mut self, v: u32, n: i32) {
            self.acc |= v << self.bits;
            self.bits += n;
            while self.bits >= 8 {
                self.out.push(self.acc as u8);
                self.acc >>= 8;
                self.bits -= 8;
            }
        }

        // A Huffman code: most significant bit first.
        fn code(&mut self, v: u32, n: i32) {
            let mut r = 0u32;
            for i in 0..n {
                r |= ((v >> i) & 1) << (n - 1 - i);
            }
            self.put(r, n);
        }

        fn symbol(&mut self, s: i32) {
            if s < 144 {
                self.code((0x30 + s) as u32, 8);
            } else if s < 256 {
                self.code((0x190 + s - 144) as u32, 9);
            } else if s < 280 {
                self.code((s - 256) as u32, 7);
            } else {
                self.code((0xC0 + s - 280) as u32, 8);
            }
        }
    }

    const LENGTH_BASE: [i32; 29] = [
        3, 4, 5, 6, 7, 8, 9, 10, 11, 13, 15, 17, 19, 23, 27, 31, 35, 43, 51, 59, 67, 83, 99, 115, 131, 163, 195, 227, 258,
    ];
    const LENGTH_BITS: [i32; 29] = [
        0, 0, 0, 0, 0, 0, 0, 0, 1, 1, 1, 1, 2, 2, 2, 2, 3, 3, 3, 3, 4, 4, 4, 4, 5, 5, 5, 5, 0,
    ];
    const DIST_BASE: [i32; 30] = [
        1, 2, 3, 4, 5, 7, 9, 13, 17, 25, 33, 49, 65, 97, 129, 193, 257, 385, 513, 769, 1025, 1537, 2049, 3073, 4097, 6145,
        8193, 12289, 16385, 24577,
    ];
    const DIST_BITS: [i32; 30] = [
        0, 0, 0, 0, 1, 1, 2, 2, 3, 3, 4, 4, 5, 5, 6, 6, 7, 7, 8, 8, 9, 9, 10, 10, 11, 11, 12, 12, 12, 12,
    ];

    let mut p = Packer { out: vec![0x78, 0x01], acc: 0, bits: 0 };
    p.put(1, 1);
    p.put(1, 2); // the last block, fixed codes
    let mut last = vec![-1i64; 1 << 15];
    let n = data.len() as i64;
    let hash = |i: i64| -> usize {
        let k = i as usize;
        let h = (data[k] as u32).wrapping_mul(506832829)
            ^ (data[k + 1] as u32).wrapping_mul(2654435761)
            ^ (data[k + 2] as u32).wrapping_mul(40503);
        ((h >> 4) & 0x7fff) as usize
    };

    let mut i: i64 = 0;
    while i < n {
        let mut length: i32 = 0;
        let mut from: i64 = -1;
        if i + 3 <= n {
            from = last[hash(i)];
            if from >= 0 && i - from <= 32768 {
                while length < 258
                    && i + (length as i64) < n
                    && data[(from + length as i64) as usize] == data[(i + length as i64) as usize]
                {
                    length += 1;
                }
            }
        }
        if length < 3 {
            if i + 3 <= n {
                last[hash(i)] = i;
            }
            let s = data[i as usize] as i32;
            i += 1;
            p.symbol(s);
            continue;
        }
        let mut l = 28;
        while LENGTH_BASE[l as usize] > length {
            l -= 1;
        }
        p.symbol(257 + l);
        p.put((length - LENGTH_BASE[l as usize]) as u32, LENGTH_BITS[l as usize]);
        let distance = (i - from) as i32;
        let mut d = 29;
        while DIST_BASE[d as usize] > distance {
            d -= 1;
        }
        p.code(d as u32, 5);
        p.put((distance - DIST_BASE[d as usize]) as u32, DIST_BITS[d as usize]);
        let end = i + length as i64;
        while i < end {
            if i + 3 <= n {
                last[hash(i)] = i;
            }
            i += 1;
        }
    }
    p.symbol(256);
    p.put(0, 7); // (flush to a byte)

    let (mut a, mut b) = (1u32, 0u32);
    for &v in data {
        a = (a + v as u32) % 65521;
        b = (b + a) % 65521;
    }
    let sum = (b << 16) | a;
    for shift in [24, 16, 8, 0] {
        p.out.push((sum >> shift) as u8);
    }
    p.out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn round_trip(data: &[u8]) -> Vec<u8> {
        let packed = zlib_pack(data);
        assert_eq!(&packed[..2], &[0x78, 0x01]);
        // The trailer is the Adler-32, big-endian, computed straight from the definition.
        let (mut a, mut b) = (1u32, 0u32);
        for &v in data {
            a = (a + v as u32) % 65521;
            b = (b + a) % 65521;
        }
        let sum = (b << 16) | a;
        assert_eq!(&packed[packed.len() - 4..], &sum.to_be_bytes());
        // An independent decoder (lynx-formats' inflate) must give the data back.
        let back = lynx_formats::inflate::inflate_zlib(&packed, false, data.len() + 16)
            .expect("the packed stream inflates");
        assert_eq!(back, data);
        packed
    }

    #[test]
    fn empty_stream_is_the_hand_computed_one() {
        // BFINAL=1, BTYPE=fixed, end-of-block (code 0 in 7 bits), flushed; Adler-32 of nothing is 1.
        assert_eq!(zlib_pack(&[]), vec![0x78, 0x01, 0x03, 0x00, 0x00, 0x00, 0x00, 0x01]);
        round_trip(&[]);
    }

    #[test]
    fn short_inputs_round_trip() {
        // Fewer than three bytes never enter the hash table.
        round_trip(&[0]);
        round_trip(&[255]);
        round_trip(&[1, 2]);
        round_trip(&[1, 2, 3]);
        round_trip(b"hello hello hello");
        round_trip(&[0, 255, 0, 255, 128, 64]);
    }

    #[test]
    fn repeated_data_uses_matches_and_round_trips() {
        round_trip(&[b'a'; 1000]);
        // A match is capped at 258, so a long run takes several of them.
        round_trip(&[b'a'; 5000]);
        let mut pattern = Vec::new();
        for _ in 0..200 {
            pattern.extend_from_slice(b"the quick brown fox ");
        }
        round_trip(&pattern);
        // Every byte value, twice over (the second pass can match the first).
        let all: Vec<u8> = (0..=255u8).chain(0..=255u8).collect();
        round_trip(&all);
    }

    #[test]
    fn incompressible_data_round_trips() {
        // A deterministic pseudo-random buffer (xorshift32): no matches to find.
        let mut state = 0x1234_5678u32;
        let mut data = Vec::new();
        for _ in 0..4096 {
            state ^= state << 13;
            state ^= state >> 17;
            state ^= state << 5;
            data.push((state >> 24) as u8);
        }
        let packed = round_trip(&data);
        // Fixed-Huffman literals are 8 or 9 bits, so this cannot shrink below the input by much.
        assert!(packed.len() > data.len());
    }

    #[test]
    fn a_repeat_beyond_the_window_is_not_matched() {
        // The same three bytes 40000 bytes apart: past the 32768 match window the second
        // occurrence must be written as literals, and the stream still round-trips.
        let mut data = vec![0u8; 40000];
        data[0..3].copy_from_slice(&[9, 8, 7]);
        data[39997..40000].copy_from_slice(&[9, 8, 7]);
        round_trip(&data);
    }
}
