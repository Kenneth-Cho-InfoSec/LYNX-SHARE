//! Port of src/core/Inflate.cpp: a small DEFLATE decoder and a stored-block zlib writer.

struct BitReader<'a> {
    data: &'a [u8],
    size: usize,
    pos: usize,
    bit_buf: u32,
    bit_count: i32,
    overrun: bool,
}

impl<'a> BitReader<'a> {
    fn new(data: &'a [u8]) -> Self {
        Self { data, size: data.len(), pos: 0, bit_buf: 0, bit_count: 0, overrun: false }
    }

    fn bit(&mut self) -> i32 {
        if self.bit_count == 0 {
            if self.pos >= self.size {
                self.overrun = true;
                return 0;
            }
            self.bit_buf = self.data[self.pos] as u32;
            self.pos += 1;
            self.bit_count = 8;
        }
        let b = (self.bit_buf & 1) as i32;
        self.bit_buf >>= 1;
        self.bit_count -= 1;
        b
    }

    // n <= 16, LSB first
    fn bits(&mut self, n: i32) -> i32 {
        let mut v = 0;
        for i in 0..n {
            v |= self.bit() << i;
        }
        v
    }
}

// canonical Huffman: count per length + symbols in order
struct Huffman {
    count: [u16; 16],
    symbol: [u16; 320],
}

impl Huffman {
    fn new() -> Self {
        Self { count: [0; 16], symbol: [0; 320] }
    }

    fn build(&mut self, lengths: &[u8]) -> bool {
        self.count = [0; 16];
        for &l in lengths {
            self.count[l as usize] += 1;
        }
        self.count[0] = 0;

        let mut left: i32 = 1;
        for len in 1..16 {
            left = (left << 1) - self.count[len] as i32;
            if left < 0 {
                return false; // too many codes
            }
        }

        let mut offs = [0u16; 16];
        for len in 1..15 {
            offs[len + 1] = offs[len] + self.count[len];
        }
        for (i, &l) in lengths.iter().enumerate() {
            if l != 0 {
                self.symbol[offs[l as usize] as usize] = i as u16;
                offs[l as usize] += 1;
            }
        }
        true
    }

    fn decode(&self, input: &mut BitReader) -> i32 {
        let mut code: i32 = 0;
        let mut first: i32 = 0;
        let mut index: i32 = 0;
        for len in 1..16 {
            code |= input.bit();
            let c = self.count[len] as i32;
            if code - c < first {
                let at = index + (code - first);
                // the C++ indexes a fixed 320-entry table here; guard corrupt input instead of panicking
                if at < 0 || at >= 320 {
                    return -1;
                }
                return self.symbol[at as usize] as i32;
            }
            index += c;
            first = (first + c) << 1;
            code <<= 1;
            if input.overrun {
                return -1;
            }
        }
        -1
    }
}

const LENGTH_BASE: [u16; 29] = [
    3, 4, 5, 6, 7, 8, 9, 10, 11, 13, 15, 17, 19, 23, 27, 31, 35, 43, 51, 59, 67, 83, 99, 115, 131, 163, 195, 227, 258,
];
const LENGTH_EXTRA: [u8; 29] = [0, 0, 0, 0, 0, 0, 0, 0, 1, 1, 1, 1, 2, 2, 2, 2, 3, 3, 3, 3, 4, 4, 4, 4, 5, 5, 5, 5, 0];
const DIST_BASE: [u16; 30] = [
    1, 2, 3, 4, 5, 7, 9, 13, 17, 25, 33, 49, 65, 97, 129, 193, 257, 385, 513, 769, 1025, 1537, 2049, 3073, 4097, 6145,
    8193, 12289, 16385, 24577,
];
const DIST_EXTRA: [u8; 30] = [0, 0, 0, 0, 1, 1, 2, 2, 3, 3, 4, 4, 5, 5, 6, 6, 7, 7, 8, 8, 9, 9, 10, 10, 11, 11, 12, 12, 13, 13];

fn inflate_block(input: &mut BitReader, out: &mut Vec<u8>, lit: &Huffman, dist: &Huffman, max_size: usize) -> bool {
    loop {
        let sym = lit.decode(input);
        if sym < 0 || input.overrun {
            return false;
        }
        if sym < 256 {
            if out.len() >= max_size {
                return false;
            }
            out.push(sym as u8);
            continue;
        }
        if sym == 256 {
            return true;
        }

        let li = (sym - 257) as usize;
        if li >= 29 {
            return false;
        }
        let length = LENGTH_BASE[li] as usize + input.bits(LENGTH_EXTRA[li] as i32) as usize;
        let di = dist.decode(input);
        if di < 0 || di >= 30 {
            return false;
        }
        let distance = DIST_BASE[di as usize] as usize + input.bits(DIST_EXTRA[di as usize] as i32) as usize;
        if distance > out.len() || out.len() + length > max_size || input.overrun {
            return false;
        }
        let from = out.len() - distance;
        for i in 0..length {
            let b = out[from + i];
            out.push(b);
        }
    }
}

/// Inflates a zlib stream (`raw` = a bare DEFLATE stream). `None` on corrupt input or more than `max_size` bytes.
pub fn inflate_zlib(data: &[u8], raw: bool, max_size: usize) -> Option<Vec<u8>> {
    let mut data = data;
    if !raw {
        if data.len() < 2
            || (data[0] & 0x0f) != 8
            || (((data[0] as u32) << 8) | data[1] as u32) % 31 != 0
            || (data[1] & 0x20) != 0
        {
            return None;
        }
        data = &data[2..];
    }

    let mut input = BitReader::new(data);
    let mut out: Vec<u8> = Vec::new();

    let mut last = false;
    while !last {
        last = input.bit() != 0;
        let block_type = input.bits(2);

        match block_type {
            0 => {
                // uncompressed
                input.bit_count = 0;
                if input.pos + 4 > input.size {
                    return None;
                }
                let len = (data[input.pos] as usize) | ((data[input.pos + 1] as usize) << 8);
                let nlen = (data[input.pos + 2] as usize) | ((data[input.pos + 3] as usize) << 8);
                input.pos += 4;
                if (len ^ 0xffff) != nlen || input.pos + len > input.size || out.len() + len > max_size {
                    return None;
                }
                out.extend_from_slice(&data[input.pos..input.pos + len]);
                input.pos += len;
            }
            1 => {
                // fixed Huffman
                let mut l = [0u8; 288];
                for (i, v) in l.iter_mut().enumerate() {
                    *v = if i < 144 {
                        8
                    } else if i < 256 {
                        9
                    } else if i < 280 {
                        7
                    } else {
                        8
                    };
                }
                let d = [5u8; 30];
                let mut lit = Huffman::new();
                let mut dist = Huffman::new();
                lit.build(&l);
                dist.build(&d);
                if !inflate_block(&mut input, &mut out, &lit, &dist, max_size) {
                    return None;
                }
            }
            2 => {
                // dynamic Huffman
                let hlit = input.bits(5) as usize + 257;
                let hdist = input.bits(5) as usize + 1;
                let hclen = input.bits(4) as usize + 4;
                if hlit > 286 || hdist > 30 {
                    return None;
                }
                const ORDER: [usize; 19] = [16, 17, 18, 0, 8, 7, 9, 6, 10, 5, 11, 4, 12, 3, 13, 2, 14, 1, 15];
                let mut cl = [0u8; 19];
                for &o in ORDER.iter().take(hclen) {
                    cl[o] = input.bits(3) as u8;
                }
                let mut clh = Huffman::new();
                if !clh.build(&cl) {
                    return None;
                }

                let mut lengths = [0u8; 320];
                let mut n = 0usize;
                while n < hlit + hdist {
                    let sym = clh.decode(&mut input);
                    if sym < 0 || input.overrun {
                        return None;
                    }
                    if sym < 16 {
                        lengths[n] = sym as u8;
                        n += 1;
                        continue;
                    }
                    let mut repeat;
                    let value;
                    if sym == 16 {
                        if n == 0 {
                            return None;
                        }
                        value = lengths[n - 1];
                        repeat = 3 + input.bits(2) as usize;
                    } else if sym == 17 {
                        value = 0;
                        repeat = 3 + input.bits(3) as usize;
                    } else {
                        value = 0;
                        repeat = 11 + input.bits(7) as usize;
                    }
                    if n + repeat > hlit + hdist {
                        return None;
                    }
                    while repeat > 0 {
                        lengths[n] = value;
                        n += 1;
                        repeat -= 1;
                    }
                }

                let mut lit = Huffman::new();
                let mut dist = Huffman::new();
                if lengths[256] == 0 || !lit.build(&lengths[..hlit]) || !dist.build(&lengths[hlit..hlit + hdist]) {
                    return None;
                }
                if !inflate_block(&mut input, &mut out, &lit, &dist, max_size) {
                    return None;
                }
            }
            _ => return None,
        }

        if input.overrun {
            return None;
        }
    }

    Some(out)
}

/// zlib stream with stored (uncompressed) blocks.
pub fn zlib_stored(data: &[u8]) -> Vec<u8> {
    let mut out = vec![0x78, 0x01];
    let mut i = 0usize;
    loop {
        let len = std::cmp::min(65535, data.len() - i);
        let last = i + len >= data.len();
        out.push(if last { 1 } else { 0 });
        out.push((len & 0xff) as u8);
        out.push((len >> 8) as u8);
        out.push((!len & 0xff) as u8);
        out.push(((!len >> 8) & 0xff) as u8);
        out.extend_from_slice(&data[i..i + len]);
        i += len;
        if i >= data.len() {
            break;
        }
    }
    let mut a: u32 = 1;
    let mut b: u32 = 0;
    for &c in data {
        a = (a + c as u32) % 65521;
        b = (b + a) % 65521;
    }
    let ad = (b << 16) | a;
    for s in (0..=24).rev().step_by(8) {
        out.push((ad >> s) as u8);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn stored_round_trip() {
        let data: Vec<u8> = (0..200000u32).map(|i| (i * 7919 % 256) as u8).collect();
        let packed = zlib_stored(&data);
        assert_eq!(inflate_zlib(&packed, false, usize::MAX).unwrap(), data);
    }

    #[test]
    fn max_size_is_enforced() {
        let packed = zlib_stored(b"hello world");
        assert!(inflate_zlib(&packed, false, 5).is_none());
        assert_eq!(inflate_zlib(&packed, false, 11).unwrap(), b"hello world");
    }

    #[test]
    fn bad_header_is_rejected() {
        assert!(inflate_zlib(&[0, 0], false, usize::MAX).is_none());
    }
}
