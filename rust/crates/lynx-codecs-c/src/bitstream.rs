//! Bitstream reader (`bs_open_read`, `getbit`, `getbits` from `wavpack_local.h`
//! and `open_utils.c`).
//!
//! The C decoder is normally compiled with `BITSTREAM_SHORTS` on little-endian
//! machines, so units are 16-bit little-endian words. We keep the same unit
//! size and bit order (least-significant bit first). The accumulator is 64-bit
//! and always tracks exactly the number of valid bits in `bc`, which produces
//! the same bit sequence as the C macros for valid streams while removing the
//! undefined-behaviour corner cases on truncated input.

#[derive(Clone, Default)]
pub struct Bitstream {
    buf: Vec<u8>,
    end: usize, // number of 16-bit units
    ptr: isize,
    sr: u64,
    bc: u32,
    pub error: bool,
    open: bool,
}

impl Bitstream {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn open_read(data: &[u8]) -> Self {
        Self {
            buf: data.to_vec(),
            end: data.len() / 2,
            ptr: -1,
            sr: 0,
            bc: 0,
            error: false,
            open: true,
        }
    }

    pub fn is_open(&self) -> bool {
        self.open
    }

    /// `bs_close_read()`: close the stream and return C's byte count (whole
    /// bytes touched as bits, rounded up to an odd count). The only C caller
    /// ignores the value.
    pub fn close_read(&mut self) -> u32 {
        if self.bc < 16 {
            self.ptr += 1;
        }
        let mut bytes_read = self.ptr as u32 * 2;
        if bytes_read & 1 == 0 {
            bytes_read += 1;
        }

        self.open = false;
        self.buf.clear();
        self.end = 0;
        self.ptr = -1;
        self.sr = 0;
        self.bc = 0;
        bytes_read
    }

    fn unit(&self, idx: isize) -> u16 {
        let i = idx.max(0) as usize;
        let p = i * 2;
        if p + 1 < self.buf.len() {
            u16::from_le_bytes([self.buf[p], self.buf[p + 1]])
        } else {
            0
        }
    }

    fn wrap(&mut self) {
        self.ptr = 0;
        self.error = true;
    }

    fn next_unit(&mut self) {
        self.ptr += 1;
        if self.ptr as usize == self.end {
            self.wrap();
        }
    }

    fn fill(&mut self, nbits: u32) {
        while self.bc < nbits {
            self.next_unit();
            self.sr |= (self.unit(self.ptr) as u64) << self.bc;
            self.bc += 16;
        }
    }

    pub fn getbit(&mut self) -> u32 {
        self.fill(1);
        let bit = (self.sr & 1) as u32;
        self.sr >>= 1;
        self.bc -= 1;
        bit
    }

    pub fn getbits(&mut self, nbits: u32) -> u32 {
        if nbits == 0 {
            return 0;
        }
        self.fill(nbits);
        let value = (self.sr & ((1u64 << nbits) - 1)) as u32;
        self.sr >>= nbits;
        self.bc -= nbits;
        value
    }

    fn peek(&mut self, nbits: u32) -> u32 {
        self.fill(nbits);
        (self.sr & ((1u64 << nbits) - 1)) as u32
    }

    fn consume(&mut self, nbits: u32) {
        self.sr >>= nbits;
        self.bc -= nbits;
    }

    /// `read_code()` from `read_words.c`: read a value in `0..=maxcode`.
    pub fn read_code(&mut self, maxcode: u32) -> u32 {
        if maxcode < 2 {
            return if maxcode != 0 { self.getbit() } else { 0 };
        }

        let bitcount = 32 - maxcode.leading_zeros();
        // u64 shift so bitcount == 32 (possible only on corrupt input) cannot overflow
        let extras = ((1u64 << bitcount) as u32)
            .wrapping_sub(maxcode)
            .wrapping_sub(1);
        let raw = self.peek(bitcount);
        let mut code = raw & ((1u32 << (bitcount - 1)) - 1);

        if code >= extras {
            code = (code << 1)
                .wrapping_sub(extras)
                .wrapping_add((raw >> (bitcount - 1)) & 1);
            self.consume(bitcount);
        } else {
            self.consume(bitcount - 1);
        }

        code
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_lsb_first_bits() {
        // 0b1010_1100 = 0xac, then 0x01
        let mut bs = Bitstream::open_read(&[0xac, 0x01]);
        let mut bits = Vec::new();
        for _ in 0..8 {
            bits.push(bs.getbit());
        }
        assert_eq!(bits, vec![0, 0, 1, 1, 0, 1, 0, 1]);
    }

    #[test]
    fn read_code_roundtrip_small() {
        // maxcode 0 reads nothing; maxcode 1 reads one bit.
        let mut bs = Bitstream::open_read(&[0xff, 0xff]);
        assert_eq!(bs.read_code(0), 0);
        assert_eq!(bs.read_code(1), 1);
    }

    #[test]
    fn truncated_stream_does_not_panic() {
        let mut bs = Bitstream::open_read(&[0xff]);
        for _ in 0..1000 {
            let _ = bs.getbit();
            let _ = bs.getbits(31);
            let _ = bs.read_code(0x7fff_ffff);
        }
    }

    #[test]
    fn read_code_handles_max_u32() {
        let mut bs = Bitstream::open_read(&[0xff, 0xff, 0xff, 0xff]);
        let _ = bs.read_code(u32::MAX);
    }

    #[test]
    fn close_read_matches_the_c_implementation() {
        // Byte counts from the vendored open_utils.c `bs_close_read()`
        // (gcc, -O2) after consuming the given number of bits.
        let data = [0x12u8, 0x34, 0x56, 0x78, 0x9a, 0xbc, 0xde, 0xf0];
        let cases = [
            (0u32, 1u32),
            (1, 3),
            (6, 3),
            (11, 3),
            (16, 3),
            (21, 5),
            (26, 5),
            (31, 5),
            (36, 7),
            (41, 7),
            (46, 7),
            (63, 9),
            (64, 9),
            (65, 3), // past the end: the C bitstream wraps back to unit 0
            (80, 3),
        ];
        for (consumed, expected) in cases {
            let mut bs = Bitstream::open_read(&data);
            let mut left = consumed;
            while left > 0 {
                let take = left.min(16);
                bs.getbits(take);
                left -= take;
            }
            assert_eq!(bs.close_read(), expected, "after {consumed} bits");
            assert!(!bs.is_open());
        }
    }
}
