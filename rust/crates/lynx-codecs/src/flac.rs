//! FLAC decoding for MediaPack: a spec-compliant decoder for native FLAC
//! streams (frame headers, constant/verbatim/fixed/LPC subframes, Rice
//! residuals, stereo decorrelation, wasted bits, CRC-8/CRC-16 and the
//! STREAMINFO MD5).
//!
//! `dr_flac.h` is vendored under `third_party/ysfx/thirdparty/dr_libs` but no
//! Rust FLAC crate is available in the workspace; this module is written from
//! the FLAC format specification and tested against dr_flac.

/// Decoded FLAC audio: planar integer samples at the stream's native width.
#[derive(Clone, Debug, Default)]
pub struct Audio {
    pub sample_rate: u32,
    pub channels: usize,
    pub bits_per_sample: u32,
    pub samples: Vec<Vec<i32>>,
    /// True when the STREAMINFO MD5 was checked (or absent) and matched.
    pub md5_verified: bool,
}

/// Normalized planar float output, matching the other decoders in this crate.
#[derive(Clone, Debug, Default)]
pub struct Decoded {
    pub sample_rate: u32,
    pub channels: usize,
    pub bits_per_sample: u32,
    pub data: Vec<Vec<f32>>,
}

pub fn looks_like_flac(data: &[u8]) -> bool {
    data.len() >= 4 && &data[..4] == b"fLaC"
}

struct StreamInfo {
    min_block_size: u16,
    max_block_size: u16,
    sample_rate: u32,
    channels: usize,
    bits_per_sample: u32,
    total_samples: u64,
    md5: [u8; 16],
}

// ---------------------------------------------------------------------------
// Bit reader (FLAC is MSB-first)
// ---------------------------------------------------------------------------

struct BitReader<'a> {
    data: &'a [u8],
    pos: usize, // bits
}

impl<'a> BitReader<'a> {
    fn new(data: &'a [u8]) -> Self {
        BitReader { data, pos: 0 }
    }

    fn remaining(&self) -> usize {
        self.data.len() * 8 - self.pos.min(self.data.len() * 8)
    }

    fn byte_pos(&self) -> usize {
        self.pos / 8
    }

    fn read_bits(&mut self, n: usize) -> Option<u32> {
        if n > 32 || self.remaining() < n {
            return None;
        }
        let mut v: u32 = 0;
        for _ in 0..n {
            let byte = self.data[self.pos >> 3];
            let bit = (byte >> (7 - (self.pos & 7))) & 1;
            v = (v << 1) | bit as u32;
            self.pos += 1;
        }
        Some(v)
    }

    fn read_signed(&mut self, n: usize) -> Option<i32> {
        if n == 0 {
            return Some(0);
        }
        let v = self.read_bits(n)?;
        if n == 32 {
            return Some(v as i32);
        }
        let sign = 1u32 << (n - 1);
        Some(if v & sign != 0 { (v | !((1u32 << n) - 1)) as i32 } else { v as i32 })
    }

    fn read_bits64(&mut self, n: usize) -> Option<u64> {
        if n <= 32 {
            return self.read_bits(n).map(|v| v as u64);
        }
        if n > 64 {
            return None;
        }
        let hi = self.read_bits(n - 32)? as u64;
        let lo = self.read_bits(32)? as u64;
        Some((hi << 32) | lo)
    }

    fn read_signed64(&mut self, n: usize) -> Option<i64> {
        if n == 0 {
            return Some(0);
        }
        let v = self.read_bits64(n)?;
        if n == 64 {
            return Some(v as i64);
        }
        let sign = 1u64 << (n - 1);
        Some(if v & sign != 0 { (v | !((1u64 << n) - 1)) as i64 } else { v as i64 })
    }

    fn read_unary(&mut self) -> Option<u32> {
        let mut count = 0u32;
        loop {
            if self.remaining() == 0 {
                return None;
            }
            let byte = self.data[self.pos >> 3];
            let bit = (byte >> (7 - (self.pos & 7))) & 1;
            self.pos += 1;
            if bit != 0 {
                return Some(count);
            }
            count = count.checked_add(1)?;
            if count > 1 << 26 {
                return None; // implausible run: damaged stream
            }
        }
    }

    fn align(&mut self) {
        self.pos = (self.pos + 7) & !7;
    }
}

fn crc8(data: &[u8]) -> u8 {
    let mut crc = 0u8;
    for &b in data {
        crc ^= b;
        for _ in 0..8 {
            crc = if crc & 0x80 != 0 { (crc << 1) ^ 0x07 } else { crc << 1 };
        }
    }
    crc
}

fn crc16(data: &[u8]) -> u16 {
    let mut crc = 0u16;
    for &b in data {
        crc ^= (b as u16) << 8;
        for _ in 0..8 {
            crc = if crc & 0x8000 != 0 { (crc << 1) ^ 0x8005 } else { crc << 1 };
        }
    }
    crc
}

// ---------------------------------------------------------------------------
// MD5 (RFC 1321), for the STREAMINFO check
// ---------------------------------------------------------------------------

struct Md5 {
    state: [u32; 4],
    len: u64,
    buf: [u8; 64],
    buf_len: usize,
}

impl Md5 {
    fn new() -> Self {
        Md5 {
            state: [0x67452301, 0xEFCDAB89, 0x98BADCFE, 0x10325476],
            len: 0,
            buf: [0; 64],
            buf_len: 0,
        }
    }

    fn update(&mut self, mut data: &[u8]) {
        self.len += data.len() as u64;
        if self.buf_len != 0 {
            let take = (64 - self.buf_len).min(data.len());
            self.buf[self.buf_len..self.buf_len + take].copy_from_slice(&data[..take]);
            self.buf_len += take;
            data = &data[take..];
            if self.buf_len == 64 {
                let block = self.buf;
                self.process(&block);
                self.buf_len = 0;
            }
        }
        if data.is_empty() {
            return;
        }
        while data.len() >= 64 {
            let mut block = [0u8; 64];
            block.copy_from_slice(&data[..64]);
            self.process(&block);
            data = &data[64..];
        }
        self.buf[..data.len()].copy_from_slice(data);
        self.buf_len = data.len();
    }

    fn process(&mut self, block: &[u8; 64]) {
        let mut m = [0u32; 16];
        for i in 0..16 {
            m[i] = u32::from_le_bytes([block[4 * i], block[4 * i + 1], block[4 * i + 2], block[4 * i + 3]]);
        }
        let (mut a, mut b, mut c, mut d) = (self.state[0], self.state[1], self.state[2], self.state[3]);
        const S: [u32; 64] = [
            7, 12, 17, 22, 7, 12, 17, 22, 7, 12, 17, 22, 7, 12, 17, 22, 5, 9, 14, 20, 5, 9, 14, 20, 5, 9,
            14, 20, 5, 9, 14, 20, 4, 11, 16, 23, 4, 11, 16, 23, 4, 11, 16, 23, 4, 11, 16, 23, 6, 10, 15,
            21, 6, 10, 15, 21, 6, 10, 15, 21, 6, 10, 15, 21,
        ];
        const K: [u32; 64] = [
            0xd76aa478, 0xe8c7b756, 0x242070db, 0xc1bdceee, 0xf57c0faf, 0x4787c62a, 0xa8304613, 0xfd469501,
            0x698098d8, 0x8b44f7af, 0xffff5bb1, 0x895cd7be, 0x6b901122, 0xfd987193, 0xa679438e, 0x49b40821,
            0xf61e2562, 0xc040b340, 0x265e5a51, 0xe9b6c7aa, 0xd62f105d, 0x02441453, 0xd8a1e681, 0xe7d3fbc8,
            0x21e1cde6, 0xc33707d6, 0xf4d50d87, 0x455a14ed, 0xa9e3e905, 0xfcefa3f8, 0x676f02d9, 0x8d2a4c8a,
            0xfffa3942, 0x8771f681, 0x6d9d6122, 0xfde5380c, 0xa4beea44, 0x4bdecfa9, 0xf6bb4b60, 0xbebfbc70,
            0x289b7ec6, 0xeaa127fa, 0xd4ef3085, 0x04881d05, 0xd9d4d039, 0xe6db99e5, 0x1fa27cf8, 0xc4ac5665,
            0xf4292244, 0x432aff97, 0xab9423a7, 0xfc93a039, 0x655b59c3, 0x8f0ccc92, 0xffeff47d, 0x85845dd1,
            0x6fa87e4f, 0xfe2ce6e0, 0xa3014314, 0x4e0811a1, 0xf7537e82, 0xbd3af235, 0x2ad7d2bb, 0xeb86d391,
        ];
        for i in 0..64 {
            let (f, g) = match i / 16 {
                0 => ((b & c) | (!b & d), i),
                1 => ((d & b) | (!d & c), (5 * i + 1) % 16),
                2 => (b ^ c ^ d, (3 * i + 5) % 16),
                _ => (c ^ (b | !d), (7 * i) % 16),
            };
            let tmp = d;
            d = c;
            c = b;
            b = b.wrapping_add(
                a.wrapping_add(f)
                    .wrapping_add(K[i])
                    .wrapping_add(m[g])
                    .rotate_left(S[i]),
            );
            a = tmp;
        }
        self.state[0] = self.state[0].wrapping_add(a);
        self.state[1] = self.state[1].wrapping_add(b);
        self.state[2] = self.state[2].wrapping_add(c);
        self.state[3] = self.state[3].wrapping_add(d);
    }

    fn finish(mut self) -> [u8; 16] {
        let bit_len = self.len * 8;
        self.update(&[0x80]);
        while self.buf_len != 56 {
            self.update(&[0]);
        }
        self.update(&bit_len.to_le_bytes());
        let mut out = [0u8; 16];
        for i in 0..4 {
            out[4 * i..4 * i + 4].copy_from_slice(&self.state[i].to_le_bytes());
        }
        out
    }
}

// ---------------------------------------------------------------------------
// Stream parsing
// ---------------------------------------------------------------------------

fn read_streaminfo(data: &[u8]) -> Option<StreamInfo> {
    if data.len() < 34 {
        return None;
    }
    let min_block_size = u16::from_be_bytes([data[0], data[1]]);
    let max_block_size = u16::from_be_bytes([data[2], data[3]]);
    let rate = ((data[10] as u32) << 12) | ((data[11] as u32) << 4) | ((data[12] as u32) >> 4);
    let channels = (((data[12] >> 1) & 7) + 1) as usize;
    let bits = ((((data[12] & 1) as u32) << 4) | ((data[13] as u32) >> 4)) + 1;
    let total = (((data[13] & 0x0F) as u64) << 32)
        | ((data[14] as u64) << 24)
        | ((data[15] as u64) << 16)
        | ((data[16] as u64) << 8)
        | data[17] as u64;
    let mut md5 = [0u8; 16];
    md5.copy_from_slice(&data[18..34]);
    Some(StreamInfo {
        min_block_size,
        max_block_size,
        sample_rate: rate,
        channels,
        bits_per_sample: bits,
        total_samples: total,
        md5,
    })
}

fn read_metadata(data: &[u8]) -> Option<(StreamInfo, usize)> {
    if data.len() < 4 || &data[..4] != b"fLaC" {
        return None;
    }
    let mut pos = 4usize;
    let mut info: Option<StreamInfo> = None;
    loop {
        let header = *data.get(pos)?;
        let last = header & 0x80 != 0;
        let kind = header & 0x7F;
        if kind == 127 {
            return None;
        }
        let len = ((*data.get(pos + 1)? as usize) << 16)
            | ((*data.get(pos + 2)? as usize) << 8)
            | (*data.get(pos + 3)? as usize);
        let body = data.get(pos + 4..pos + 4 + len)?;
        if kind == 0 {
            if info.is_some() {
                return None;
            }
            info = Some(read_streaminfo(body)?);
        }
        pos += 4 + len;
        if last {
            break;
        }
    }
    let info = info?;
    if !(1..=8).contains(&info.channels)
        || !(4..=32).contains(&info.bits_per_sample)
        || info.sample_rate == 0
        || info.sample_rate > 655350
    {
        return None;
    }
    Some((info, pos))
}

fn read_utf8(br: &mut BitReader) -> Option<u64> {
    let b0 = br.read_bits(8)? as u8;
    if b0 & 0x80 == 0 {
        return Some(b0 as u64);
    }
    let n = b0.leading_ones() as usize;
    if n < 2 || n > 7 {
        return None;
    }
    let mut v = if n == 7 { 0u64 } else { (b0 & ((1 << (7 - n)) - 1)) as u64 };
    for _ in 1..n {
        let b = br.read_bits(8)? as u8;
        if b & 0xC0 != 0x80 {
            return None;
        }
        v = (v << 6) | (b & 0x3F) as u64;
    }
    Some(v)
}

fn decode_residual(
    br: &mut BitReader,
    block_size: usize,
    order: usize,
    out: &mut [i64],
) -> Option<()> {
    let method = br.read_bits(2)? as usize;
    if method > 1 {
        return None;
    }
    let param_bits = if method == 0 { 4 } else { 5 };
    let partition_order = br.read_bits(4)? as usize;
    let partitions = 1usize << partition_order;
    if block_size % partitions != 0 {
        return None;
    }
    let partition_samples = block_size / partitions;
    let escape = (1u32 << param_bits) - 1;
    let mut idx = order;
    for p in 0..partitions {
        let count = if p == 0 {
            partition_samples.checked_sub(order)?
        } else {
            partition_samples
        };
        if idx + count > block_size {
            return None;
        }
        let param = br.read_bits(param_bits)?;
        if param == escape {
            let raw = br.read_bits(5)?;
            for _ in 0..count {
                out[idx] = br.read_signed64(raw as usize)?;
                idx += 1;
            }
        } else {
            for _ in 0..count {
                let q = br.read_unary()? as u64;
                let r = if param > 0 { br.read_bits(param as usize)? as u64 } else { 0 };
                if q > (u64::MAX >> 1) >> param {
                    return None;
                }
                let v = (q << param) | r;
                out[idx] = ((v >> 1) as i64) ^ -((v & 1) as i64);
                idx += 1;
            }
        }
    }
    Some(())
}

fn decode_subframe(
    br: &mut BitReader,
    block_size: usize,
    bps: u32,
    out: &mut [i64],
) -> Option<()> {
    if br.read_bits(1)? != 0 {
        return None; // zero padding
    }
    let kind = br.read_bits(6)?;
    let wasted_flag = br.read_bits(1)?;
    let mut wasted = 0u32;
    if wasted_flag != 0 {
        wasted = br.read_unary()? + 1;
    }
    if wasted >= bps {
        return None;
    }
    let bps = (bps - wasted) as usize;

    match kind {
        0 => {
            let v = br.read_signed64(bps)?;
            for s in out.iter_mut() {
                *s = v << wasted;
            }
        }
        1 => {
            for s in out.iter_mut() {
                *s = br.read_signed64(bps)? << wasted;
            }
        }
        8..=12 => {
            let order = (kind - 8) as usize;
            if order > block_size {
                return None;
            }
            for s in out.iter_mut().take(order) {
                *s = br.read_signed64(bps)?;
            }
            decode_residual(br, block_size, order, out)?;
            for i in order..block_size {
                let p: i64 = match order {
                    0 => 0,
                    1 => out[i - 1],
                    2 => out[i - 1].wrapping_mul(2).wrapping_sub(out[i - 2]),
                    3 => out[i - 1]
                        .wrapping_mul(3)
                        .wrapping_sub(out[i - 2].wrapping_mul(3))
                        .wrapping_add(out[i - 3]),
                    _ => out[i - 1]
                        .wrapping_mul(4)
                        .wrapping_sub(out[i - 2].wrapping_mul(6))
                        .wrapping_add(out[i - 3].wrapping_mul(4))
                        .wrapping_sub(out[i - 4]),
                };
                out[i] = out[i].wrapping_add(p);
            }
            if wasted != 0 {
                for s in out.iter_mut() {
                    *s <<= wasted;
                }
            }
        }
        32..=63 => {
            let order = (kind - 31) as usize;
            if order > block_size {
                return None;
            }
            for s in out.iter_mut().take(order) {
                *s = br.read_signed64(bps)?;
            }
            let precision = br.read_bits(4)? as usize;
            if precision == 15 {
                return None;
            }
            let precision = precision + 1;
            let shift = br.read_signed(5)?;
            if shift < 0 {
                return None; // not supported by FLAC decoders; dr_flac rejects it too
            }
            let mut coef = [0i32; 32];
            for c in coef.iter_mut().take(order) {
                *c = br.read_signed(precision)?;
            }
            decode_residual(br, block_size, order, out)?;
            for i in order..block_size {
                let mut sum = 0i64;
                for j in 0..order {
                    sum = sum.wrapping_add((coef[j] as i64).wrapping_mul(out[i - 1 - j]));
                }
                out[i] = out[i].wrapping_add(sum >> shift);
            }
            if wasted != 0 {
                for s in out.iter_mut() {
                    *s <<= wasted;
                }
            }
        }
        _ => return None,
    }
    Some(())
}

fn decode_frame(
    data: &[u8],
    start: usize,
    info: &StreamInfo,
    channels: &mut [Vec<i64>],
) -> Option<(usize, usize)> {
    let mut br = BitReader::new(&data[start..]);
    let b0 = br.read_bits(8)?;
    let b1 = br.read_bits(8)?;
    if b0 != 0xFF || (b1 & 0xFE) != 0xF8 {
        return None;
    }
    let _blocking = b1 & 1;
    let b2 = br.read_bits(8)?;
    let b3 = br.read_bits(8)?;
    if b3 & 1 != 0 {
        return None;
    }
    let block_code = (b2 >> 4) as usize;
    let rate_code = (b2 & 0x0F) as usize;
    let assignment = (b3 >> 4) as usize;
    let size_code = ((b3 >> 1) & 7) as usize;

    // The frame/sample number (UTF-8) comes before the optional block-size
    // and sample-rate fields.
    let _number = read_utf8(&mut br)?;

    let block_size = match block_code {
        0 => return None,
        1 => 192,
        2..=5 => 576 << (block_code - 2),
        6 => br.read_bits(8)? as usize + 1,
        7 => br.read_bits(16)? as usize + 1,
        _ => 256 << (block_code - 8),
    };
    let sample_rate = match rate_code {
        0 => info.sample_rate,
        1 => 88200,
        2 => 176400,
        3 => 192000,
        4 => 8000,
        5 => 16000,
        6 => 22050,
        7 => 24000,
        8 => 32000,
        9 => 44100,
        10 => 48000,
        12 => br.read_bits(8)? * 1000,
        13 => br.read_bits(16)?,
        14 => br.read_bits(16)? * 10,
        11 => 96000,
        _ => return None,
    };
    if sample_rate == 0 {
        return None;
    }
    let bits = match size_code {
        0 => info.bits_per_sample,
        1 => 8,
        2 => 12,
        4 => 16,
        5 => 20,
        6 => 24,
        7 => 32,
        _ => return None,
    };
    if !(4..=32).contains(&bits) {
        return None;
    }
    if assignment > 10 {
        return None;
    }
    let frame_channels = if assignment < 8 { assignment + 1 } else { 2 };
    if frame_channels != info.channels {
        return None;
    }

    let header_end = br.byte_pos();
    let crc = br.read_bits(8)? as u8;
    if crc8(&data[start..start + header_end]) != crc {
        return None;
    }

    for ch in 0..frame_channels {
        let sub_bps = match (assignment, ch) {
            (8, 1) | (9, 0) | (10, 1) => bits + 1,
            _ => bits,
        };
        if block_size > channels[ch].len() {
            return None;
        }
        if decode_subframe(&mut br, block_size, sub_bps, &mut channels[ch][..block_size]).is_none() {
            return None;
        }
    }
    br.align();
    let crc_pos = br.byte_pos();
    let crc = br.read_bits(16)? as u16;
    if crc16(&data[start..start + crc_pos]) != crc {
        return None;
    }

    // stereo decorrelation (only the three 2-channel assignments)
    if assignment >= 8 {
    let (l, r) = channels.split_at_mut(1);
    let left = &mut l[0][..block_size];
    let right = &mut r[0][..block_size];
    match assignment {
        8 => {
            // left + side
            for i in 0..block_size {
                right[i] = left[i].wrapping_sub(right[i]);
            }
        }
        9 => {
            // right + side
            for i in 0..block_size {
                left[i] = right[i].wrapping_add(left[i]);
            }
        }
        10 => {
            // mid + side
            for i in 0..block_size {
                let mid = left[i].wrapping_shl(1) | (right[i] & 1);
                let side = right[i];
                left[i] = mid.wrapping_add(side) >> 1;
                right[i] = mid.wrapping_sub(side) >> 1;
            }
        }
        _ => {}
    }
    }

    Some((br.byte_pos(), block_size))
}

/// Decodes a complete native FLAC stream, checking frame CRCs and the
/// STREAMINFO MD5.
pub fn decode(data: &[u8]) -> Option<Audio> {
    let (info, mut pos) = read_metadata(data)?;
    let frame_capacity = (info.max_block_size as usize).max(info.min_block_size as usize).max(1);
    let mut frame_buf: Vec<Vec<i64>> = (0..info.channels)
        .map(|_| vec![0; frame_capacity])
        .collect();
    let mut out_samples: Vec<Vec<i32>> = (0..info.channels).map(|_| Vec::new()).collect();
    let mut md5 = Md5::new();
    let mut total = 0u64;
    let bytes_per_sample = ((info.bits_per_sample + 7) / 8) as usize;

    while pos < data.len() {
        // A FLAC frame starts on a byte boundary and with the 14-bit sync.
        if data.len() - pos < 2 || data[pos] != 0xFF || (data[pos + 1] & 0xFE) != 0xF8 {
            break;
        }
        let (used, block) = decode_frame(data, pos, &info, &mut frame_buf)?;
        if used == 0 || block == 0 {
            return None;
        }
        for i in 0..block {
            for ch in &frame_buf {
                let v = ch[i] as i32;
                let bytes = v.to_le_bytes();
                md5.update(&bytes[..bytes_per_sample]);
            }
        }
        for (out, frame) in out_samples.iter_mut().zip(&frame_buf) {
            out.extend(frame[..block].iter().map(|&v| v as i32));
        }
        total += block as u64;
        pos += used;
        if info.total_samples != 0 && total >= info.total_samples {
            break;
        }
    }

    if total == 0 || (info.total_samples != 0 && total != info.total_samples) {
        return None;
    }
    let md5_verified = if info.md5 == [0u8; 16] {
        true
    } else {
        md5.finish() == info.md5
    };
    if !md5_verified {
        return None;
    }
    Some(Audio {
        sample_rate: info.sample_rate,
        channels: info.channels,
        bits_per_sample: info.bits_per_sample,
        samples: out_samples,
        md5_verified,
    })
}

/// Decodes and normalizes to −1..1 floats (the layout used by the other
/// decoders in this crate).
pub fn decode_f32(data: &[u8]) -> Option<Decoded> {
    let audio = decode(data)?;
    let scale = 1.0f32 / (1u64 << (audio.bits_per_sample - 1)) as f32;
    Some(Decoded {
        sample_rate: audio.sample_rate,
        channels: audio.channels,
        bits_per_sample: audio.bits_per_sample,
        data: audio
            .samples
            .iter()
            .map(|ch| ch.iter().map(|&s| s as f32 * scale).collect())
            .collect(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn hash_i32(ch: &[i32]) -> u64 {
        let mut h: u64 = 1469598103934665603;
        for v in ch {
            for b in v.to_le_bytes() {
                h ^= b as u64;
                h = h.wrapping_mul(1099511628211);
            }
        }
        h
    }

    struct Case {
        name: &'static str,
        data: &'static [u8],
        rate: u32,
        channels: usize,
        bits: u32,
        frames: usize,
        hashes: &'static [u64],
    }

    // Expected hashes: dr_flac (the vendored C decoder) on the same files,
    // shifted down to the stream's native bit width.
    const CASES: &[Case] = &[
        Case {
            name: "flac_s16_l0",
            data: include_bytes!("../tests/fixtures/flac_s16_l0.flac"),
            rate: 44100, channels: 2, bits: 16, frames: 11025,
            hashes: &[0x7632acfd47fe4833, 0x549a954be6335e3d],
        },
        Case {
            name: "flac_s16_l5",
            data: include_bytes!("../tests/fixtures/flac_s16_l5.flac"),
            rate: 44100, channels: 2, bits: 16, frames: 11025,
            hashes: &[0x7632acfd47fe4833, 0x549a954be6335e3d],
        },
        Case {
            name: "flac_s16_l12",
            data: include_bytes!("../tests/fixtures/flac_s16_l12.flac"),
            rate: 44100, channels: 2, bits: 16, frames: 11025,
            hashes: &[0x7632acfd47fe4833, 0x549a954be6335e3d],
        },
        Case {
            name: "flac_mono",
            data: include_bytes!("../tests/fixtures/flac_mono.flac"),
            rate: 44100, channels: 1, bits: 16, frames: 11025,
            hashes: &[0x330df28333e1d7f1],
        },
        Case {
            name: "flac_s24",
            data: include_bytes!("../tests/fixtures/flac_s24.flac"),
            rate: 44100, channels: 1, bits: 24, frames: 8000,
            hashes: &[0xda934318fbfbe93d],
        },
    ];

    #[test]
    fn md5_known_vectors() {
        let mut m = Md5::new();
        m.update(b"abc");
        let d = m.finish();
        assert_eq!(d.iter().map(|b| format!("{:02x}", b)).collect::<String>(), "900150983cd24fb0d6963f7d28e17f72");
        let mut m = Md5::new();
        m.update(b"");
        assert_eq!(m.finish().iter().map(|b| format!("{:02x}", b)).collect::<String>(), "d41d8cd98f00b204e9800998ecf8427e");
    }

    #[test]
    fn exact_pcm_matches_the_c_decoder() {
        for c in CASES {
            assert!(looks_like_flac(c.data), "{}", c.name);
            let a = decode(c.data).unwrap_or_else(|| panic!("{}: decodes", c.name));
            assert_eq!((a.sample_rate, a.channels, a.bits_per_sample), (c.rate, c.channels, c.bits), "{}", c.name);
            assert_eq!(a.samples[0].len(), c.frames, "{}", c.name);
            assert!(a.md5_verified, "{}", c.name);
            for (ch, expected) in c.hashes.iter().enumerate() {
                assert_eq!(hash_i32(&a.samples[ch]), *expected, "{} channel {}", c.name, ch);
            }
        }
    }

    #[test]
    fn float_output_is_normalized() {
        let c = &CASES[0];
        let d = decode_f32(c.data).unwrap();
        let a = decode(c.data).unwrap();
        assert_eq!(d.data.len(), a.channels);
        let scale = 1.0f32 / (1u64 << (a.bits_per_sample - 1)) as f32;
        for (ch, src) in a.samples.iter().enumerate() {
            for (i, &v) in src.iter().enumerate() {
                assert_eq!(d.data[ch][i], v as f32 * scale);
            }
        }
    }

    #[test]
    fn rejects_invalid_input() {
        assert!(decode(&[]).is_none());
        assert!(decode(b"fLaC").is_none());
        assert!(decode(&[0u8; 64]).is_none());
        assert!(!looks_like_flac(b"RIFF"));
    }

    #[test]
    fn md5_mismatch_is_rejected() {
        // STREAMINFO starts after "fLaC" + 4 metadata header bytes; the MD5 is
        // at +18..+34 of its body.
        let mut bad = CASES[0].data.to_vec();
        for b in &mut bad[4 + 4 + 18..4 + 4 + 34] {
            *b = 0xAB;
        }
        assert!(decode(&bad).is_none());
    }

    #[test]
    fn truncated_and_corrupted_never_panic() {
        for c in CASES.iter().take(2) {
            for cut in (0..c.data.len()).step_by(97) {
                let _ = decode(&c.data[..cut]);
                let _ = decode_f32(&c.data[..cut]);
            }
            for pos in (0..c.data.len()).step_by(113) {
                let mut bad = c.data.to_vec();
                bad[pos] ^= 0xff;
                let _ = decode(&bad);
            }
        }
    }
}
