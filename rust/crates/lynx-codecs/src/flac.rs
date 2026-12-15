//! FLAC decoding for MediaPack: a spec-compliant decoder for native FLAC
//! streams (frame headers, constant/verbatim/fixed/LPC subframes, Rice
//! residuals, stereo decorrelation, wasted bits, CRC-8/CRC-16 and the
//! STREAMINFO MD5), plus Ogg-encapsulated FLAC (RFC 5334: the mapping header
//! is unwrapped to the native stream first).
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

/// The packets of the first logical stream of an Ogg file, up to `max`
/// (0: all), stopping at its end-of-stream page. Other serials are ignored.
fn ogg_packets(data: &[u8], max: usize) -> Option<Vec<Vec<u8>>> {
    let mut out: Vec<Vec<u8>> = Vec::new();
    let mut pending: Vec<u8> = Vec::new();
    let mut pos = 0usize;
    let mut serial: Option<u32> = None;
    let mut eos = false;
    while !eos && (max == 0 || out.len() < max) {
        if pos + 27 > data.len() || &data[pos..pos + 4] != b"OggS" || data[pos + 4] != 0 {
            break;
        }
        let header_type = data[pos + 5];
        let page_serial = u32::from_le_bytes([data[pos + 14], data[pos + 15], data[pos + 16], data[pos + 17]]);
        let segments = data[pos + 26] as usize;
        if pos + 27 + segments > data.len() {
            break;
        }
        let laces = &data[pos + 27..pos + 27 + segments];
        let payload_start = pos + 27 + segments;
        let payload_len: usize = laces.iter().map(|&l| l as usize).sum();
        if payload_start + payload_len > data.len() {
            break;
        }
        let payload = &data[payload_start..payload_start + payload_len];
        pos = payload_start + payload_len;
        if serial.is_none() {
            serial = Some(page_serial);
        }
        if serial != Some(page_serial) {
            continue; // a multiplexed stream: not this one
        }
        let mut off = 0usize;
        for &lace in laces {
            pending.extend_from_slice(&payload[off..off + lace as usize]);
            off += lace as usize;
            if lace < 255 {
                out.push(std::mem::take(&mut pending));
                if max != 0 && out.len() >= max {
                    break;
                }
            }
        }
        if header_type & 4 != 0 {
            eos = true;
        }
    }
    if out.is_empty() { None } else { Some(out) }
}

/// The FLAC mapping header's first packet: 0x7F "FLAC", version 1.0, the
/// number of header packets, then the native stream.
fn is_ogg_flac_first_packet(p: &[u8]) -> bool {
    p.len() >= 9 && &p[..5] == b"\x7fFLAC" && p[5] == 1
}

/// Unwraps an Ogg-encapsulated FLAC stream (RFC 5334) into a native FLAC
/// stream: the mapping header's "fLaC" + STREAMINFO, the other header packets,
/// then the audio packets.
fn ogg_flac_to_native(data: &[u8]) -> Option<Vec<u8>> {
    let packets = ogg_packets(data, 0)?;
    let first = &packets[0];
    if !is_ogg_flac_first_packet(first) || &first[9..13.min(first.len())] != b"fLaC" {
        return None;
    }
    let headers = u16::from_be_bytes([first[7], first[8]]) as usize;
    if packets.len() < 1 + headers {
        return None;
    }
    let mut out = first[9..].to_vec();
    for p in &packets[1..1 + headers] {
        out.extend_from_slice(p);
    }
    for p in &packets[1 + headers..] {
        out.extend_from_slice(p);
    }
    Some(out)
}

/// Skips any ID3v2 tags at the start of the stream, as dr_flac's open does:
/// the synch-safe tag size, plus a 10-byte footer when flag 0x10 is set, in a
/// loop. `None` when a tag header or body runs past the end.
fn skip_id3v2_tags(data: &[u8]) -> Option<usize> {
    let mut pos = 0usize;
    while data.len() - pos >= 4 && &data[pos..pos + 3] == b"ID3" {
        let header = data.get(pos..pos + 10)?;
        let mut size = ((header[6] as usize & 0x7F) << 21)
            | ((header[7] as usize & 0x7F) << 14)
            | ((header[8] as usize & 0x7F) << 7)
            | (header[9] as usize & 0x7F);
        if header[5] & 0x10 != 0 {
            size += 10; // the footer
        }
        pos = pos.checked_add(10)?.checked_add(size)?;
        if pos > data.len() {
            return None;
        }
    }
    Some(pos)
}

pub fn looks_like_flac(data: &[u8]) -> bool {
    let Some(start) = skip_id3v2_tags(data) else {
        return false;
    };
    let data = &data[start..];
    if data.len() >= 4 && &data[..4] == b"fLaC" {
        return true;
    }
    data.len() >= 4
        && &data[..4] == b"OggS"
        && ogg_packets(data, 1).is_some_and(|p| is_ogg_flac_first_packet(&p[0]))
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
    let mut first = true;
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
        // Strict mode (dr_flac's open from an unknown container, as ysfx does):
        // the first block must be STREAMINFO, of exactly 34 bytes.
        if first && (kind != 0 || len != 34) {
            return None;
        }
        first = false;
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
    // From the FLAC spec (dr_flac enforces it): the Rice partition order
    // must be less than or equal to 8.
    if partition_order > 8 {
        return None;
    }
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

/// Why a frame could not be decoded, split the way dr_flac splits it
/// (`drflac__read_next_flac_frame_header` vs `drflac__decode_flac_frame`):
/// an invalid header is skipped by searching for the next sync code, while a
/// frame whose header was valid but whose contents are damaged is an error.
enum FrameError {
    /// Invalid header (reserved bit, block-size code 0, channel assignment
    /// above 10, reserved sample-size code, rate code 15, a malformed
    /// frame/sample number or a CRC-8 mismatch): resume the sync search
    /// this many bytes after the frame start (at least 1).
    Resync(usize),
    /// The header passed but the frame is damaged (a channel count that
    /// disagrees with STREAMINFO, a subframe error, a CRC-16 mismatch, or
    /// the stream ends inside the frame).
    Fatal,
}

fn decode_frame(
    data: &[u8],
    start: usize,
    info: &StreamInfo,
    channels: &mut [Vec<i64>],
) -> Result<(usize, usize), FrameError> {
    let mut br = BitReader::new(&data[start..]);
    // Every header failure until the CRC-8 has passed is a dr_flac `continue`:
    // the search for the next sync resumes at the byte alignment after the
    // fields read so far.
    let resync = |br: &BitReader| FrameError::Resync(br.byte_pos().max(1));
    let b0 = br.read_bits(8).ok_or_else(|| resync(&br))?;
    let b1 = br.read_bits(8).ok_or_else(|| resync(&br))?;
    if b0 != 0xFF || (b1 & 0xFE) != 0xF8 {
        return Err(FrameError::Resync(1));
    }
    let _blocking = b1 & 1;
    let b2 = br.read_bits(8).ok_or_else(|| resync(&br))?;
    let b3 = br.read_bits(8).ok_or_else(|| resync(&br))?;
    if b3 & 1 != 0 {
        return Err(resync(&br));
    }
    let block_code = (b2 >> 4) as usize;
    let rate_code = (b2 & 0x0F) as usize;
    let assignment = (b3 >> 4) as usize;
    let size_code = ((b3 >> 1) & 7) as usize;
    if block_code == 0 || assignment > 10 || size_code == 3 || size_code == 7 {
        return Err(resync(&br));
    }

    // The frame/sample number (UTF-8) comes before the optional block-size
    // and sample-rate fields.
    let _number = read_utf8(&mut br).ok_or_else(|| resync(&br))?;

    let block_size = match block_code {
        1 => 192,
        2..=5 => 576 << (block_code - 2),
        6 => br.read_bits(8).ok_or_else(|| resync(&br))? as usize + 1,
        7 => br.read_bits(16).ok_or_else(|| resync(&br))? as usize + 1,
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
        12 => br.read_bits(8).ok_or_else(|| resync(&br))? * 1000,
        13 => br.read_bits(16).ok_or_else(|| resync(&br))?,
        14 => br.read_bits(16).ok_or_else(|| resync(&br))? * 10,
        11 => 96000,
        _ => return Err(resync(&br)), // 15 is reserved
    };
    if sample_rate == 0 {
        return Err(FrameError::Fatal);
    }
    let bits = match size_code {
        0 => info.bits_per_sample,
        1 => 8,
        2 => 12,
        4 => 16,
        5 => 20,
        6 => 24,
        _ => unreachable!(), // 3 and 7 were refused above, as dr_flac refuses them
    };
    if !(4..=32).contains(&bits) {
        return Err(FrameError::Fatal);
    }
    let frame_channels = if assignment < 8 { assignment + 1 } else { 2 };
    if frame_channels != info.channels {
        return Err(FrameError::Fatal);
    }

    let header_end = br.byte_pos();
    let crc = br.read_bits(8).ok_or_else(|| resync(&br))? as u8;
    if crc8(&data[start..start + header_end]) != crc {
        return Err(FrameError::Resync(header_end + 1));
    }

    for ch in 0..frame_channels {
        let sub_bps = match (assignment, ch) {
            (8, 1) | (9, 0) | (10, 1) => bits + 1,
            _ => bits,
        };
        if block_size > channels[ch].len() {
            return Err(FrameError::Fatal);
        }
        if decode_subframe(&mut br, block_size, sub_bps, &mut channels[ch][..block_size]).is_none() {
            return Err(FrameError::Fatal);
        }
    }
    br.align();
    let crc_pos = br.byte_pos();
    let crc = br.read_bits(16).ok_or(FrameError::Fatal)? as u16;
    if crc16(&data[start..start + crc_pos]) != crc {
        return Err(FrameError::Fatal);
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

    Ok((br.byte_pos(), block_size))
}

/// The next byte-aligned 14-bit FLAC sync code at or after `from`, as in
/// dr_flac's `drflac__find_and_seek_to_next_sync_code`.
fn find_frame_sync(data: &[u8], from: usize) -> Option<usize> {
    (from..data.len().saturating_sub(1)).find(|&i| data[i] == 0xFF && (data[i + 1] & 0xFE) == 0xF8)
}

/// Decodes a complete native FLAC stream, checking frame CRCs and the
/// STREAMINFO MD5.
pub fn decode(data: &[u8]) -> Option<Audio> {
    // ID3v2 tags before the stream are skipped, as dr_flac's open does.
    let data = &data[skip_id3v2_tags(data)?..];
    // Ogg-encapsulated FLAC: unwrap to the native stream first.
    let ogg;
    let data = if data.len() >= 4 && &data[..4] == b"OggS" {
        ogg = ogg_flac_to_native(data)?;
        ogg.as_slice()
    } else {
        data
    };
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
        // Frames start on a byte boundary with the 14-bit sync; like dr_flac,
        // junk between frames and frames with an invalid header are skipped
        // by searching for the next sync, while a damaged frame whose header
        // was valid fails the whole decode.
        let Some(sync) = find_frame_sync(data, pos) else {
            break;
        };
        pos = sync;
        let (used, block) = match decode_frame(data, pos, &info, &mut frame_buf) {
            Ok(ok) => ok,
            Err(FrameError::Resync(at)) => {
                pos += at.max(1);
                continue;
            }
            Err(FrameError::Fatal) => return None,
        };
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

    // MSB-first bit writer for hand-built subframes.
    struct BitWriter {
        bytes: Vec<u8>,
        bit: usize,
    }

    impl BitWriter {
        fn new() -> Self {
            BitWriter { bytes: Vec::new(), bit: 0 }
        }
        fn put(&mut self, value: u64, n: usize) {
            for i in (0..n).rev() {
                if self.bit == 0 {
                    self.bytes.push(0);
                }
                if (value >> i) & 1 != 0 {
                    let last = self.bytes.len() - 1;
                    self.bytes[last] |= 0x80 >> self.bit;
                }
                self.bit = (self.bit + 1) % 8;
            }
        }
        fn unary(&mut self, q: u32) {
            self.put(0, q as usize);
            self.put(1, 1);
        }
        fn signed(&mut self, v: i64, n: usize) {
            let mask = if n == 64 { u64::MAX } else { (1u64 << n) - 1 };
            self.put(v as u64 & mask, n);
        }
        fn into_bytes(self) -> Vec<u8> {
            self.bytes
        }
    }

    // One FLAC frame of constant subframes: header (with CRC-8), subframes, pad, CRC-16.
    // `stored` is per channel; the side channel of assignments 8/9/10 is one bit wider.
    fn constant_frame(
        assignment: u8,
        block_code: u8,
        rate_code: u8,
        block: usize,
        stored: &[i64],
        bits: u32,
        size_code: u8,
    ) -> Vec<u8> {
        let mut h = BitWriter::new();
        h.put(0x3FFE, 14); // sync
        h.put(0, 1); // reserved
        h.put(0, 1); // fixed block size (frame number)
        h.put(block_code as u64, 4);
        h.put(rate_code as u64, 4);
        h.put(assignment as u64, 4);
        h.put(size_code as u64, 3);
        h.put(0, 1); // reserved
        h.put(7, 8); // frame number 7
        if block_code == 6 {
            h.put(block as u64 - 1, 8);
        } else if block_code == 7 {
            h.put(block as u64 - 1, 16);
        }
        if rate_code == 12 {
            h.put(44, 8);
        } else if rate_code == 13 {
            h.put(44100, 16);
        } else if rate_code == 14 {
            h.put(4410, 16);
        }
        let header = h.into_bytes();
        let c8 = crc8(&header);

        let mut w = BitWriter::new();
        for b in header {
            w.put(b as u64, 8);
        }
        w.put(c8 as u64, 8);
        for (ch, &v) in stored.iter().enumerate() {
            w.put(0, 1); // zero padding
            w.put(0, 6); // constant subframe
            w.put(0, 1); // no wasted bits
            let side = assignment >= 8
                && ((assignment == 8 && ch == 1)
                    || (assignment == 9 && ch == 0)
                    || (assignment == 10 && ch == 1));
            w.signed(v, if side { bits as usize + 1 } else { bits as usize });
        }
        while w.bit != 0 {
            w.put(0, 1);
        }
        let mut out = w.into_bytes();
        let c16 = crc16(&out);
        out.extend_from_slice(&c16.to_be_bytes());
        out
    }

    fn size_code(bits: u32) -> u8 {
        match bits {
            8 => 1,
            12 => 2,
            16 => 4,
            20 => 5,
            24 => 6,
            32 => 0, // 32-bit frames carry no size code: it comes from STREAMINFO
            _ => panic!("no size code"),
        }
    }

    // A complete native FLAC stream: STREAMINFO (last, no MD5) + one constant frame.
    fn flac_stream(channels: usize, bits: u32, block: usize) -> Vec<u8> {
        let frame = constant_frame(
            (channels - 1) as u8,
            1, // block code 1: 192 samples
            0, // rate from STREAMINFO
            block,
            &[-3i64; 8][..channels],
            bits,
            size_code(bits),
        );
        let mut si = [0u8; 34];
        si[0..2].copy_from_slice(&(block as u16).to_be_bytes());
        si[2..4].copy_from_slice(&(block as u16).to_be_bytes());
        let rate = 44100u32;
        si[10] = (rate >> 12) as u8;
        si[11] = (rate >> 4) as u8;
        si[12] = ((rate & 0xF) as u8) << 4
            | ((channels as u8 - 1) << 1)
            | (((bits - 1) >> 4) as u8);
        si[13] = (((bits - 1) & 0xF) as u8) << 4 | ((block as u64 >> 32) as u8 & 0xF);
        si[14..18].copy_from_slice(&(block as u32).to_be_bytes());
        let mut out = b"fLaC".to_vec();
        out.extend_from_slice(&[0x80, 0, 0, 34]);
        out.extend_from_slice(&si);
        out.extend_from_slice(&frame);
        out
    }

    fn info(channels: usize) -> StreamInfo {
        StreamInfo {
            min_block_size: 16,
            max_block_size: 4096,
            sample_rate: 44100,
            channels,
            bits_per_sample: 16,
            total_samples: 0,
            md5: [0u8; 16],
        }
    }

    fn subframe(bits: &[u8], block: usize, bps: u32) -> Option<Vec<i64>> {
        let mut br = BitReader::new(bits);
        let mut out = vec![0i64; block];
        decode_subframe(&mut br, block, bps, &mut out).map(|()| out)
    }

    #[test]
    fn subframe_types_and_wasted_bits_match_dr_flac() {
        // constant, no wasted bits: value −3 at 8 bits
        let mut w = BitWriter::new();
        w.put(0, 1);
        w.put(0, 6);
        w.put(0, 1);
        w.signed(-3, 8);
        assert_eq!(subframe(&w.bytes, 4, 8), Some(vec![-3; 4]));

        // constant with 2 wasted bits: value −3 at 6 bits, restored as −12
        let mut w = BitWriter::new();
        w.put(0, 1);
        w.put(0, 6);
        w.put(1, 1);
        w.unary(1); // wasted = unary + 1 = 2
        w.signed(-3, 6);
        assert_eq!(subframe(&w.bytes, 3, 8), Some(vec![-12; 3]));

        // verbatim
        let mut w = BitWriter::new();
        w.put(0, 1);
        w.put(1, 6);
        w.put(0, 1);
        for v in [1i64, -2, 3, -4] {
            w.signed(v, 8);
        }
        assert_eq!(subframe(&w.bytes, 4, 8), Some(vec![1, -2, 3, -4]));

        // fixed order 0: the residual is the signal (Rice parameter 0)
        let mut w = BitWriter::new();
        w.put(0, 1);
        w.put(8, 6);
        w.put(0, 1);
        w.put(0, 2); // residual method 0
        w.put(0, 4); // partition order 0
        w.put(0, 4); // Rice parameter 0
        for q in [0u32, 2, 1, 4] {
            w.unary(q);
        }
        assert_eq!(subframe(&w.bytes, 4, 8), Some(vec![0, 1, -1, 2]));

        // fixed order 1: one warm-up sample, then the first-order difference
        let mut w = BitWriter::new();
        w.put(0, 1);
        w.put(9, 6);
        w.put(0, 1);
        w.signed(10, 8);
        w.put(0, 2);
        w.put(0, 4);
        w.put(0, 4);
        for q in [0u32, 2, 1] {
            w.unary(q);
        }
        assert_eq!(subframe(&w.bytes, 4, 8), Some(vec![10, 10, 11, 10]));

        // LPC order 1: precision 4, shift 1, coefficient 2
        let mut w = BitWriter::new();
        w.put(0, 1);
        w.put(32, 6);
        w.put(0, 1);
        w.signed(5, 8);
        w.put(3, 4); // precision − 1
        w.signed(1, 5); // shift
        w.signed(2, 4); // coefficient
        w.put(0, 2);
        w.put(0, 4);
        w.put(0, 4);
        for q in [0u32, 2, 1] {
            w.unary(q);
        }
        assert_eq!(subframe(&w.bytes, 4, 8), Some(vec![5, 5, 6, 5]));

        // refusals: padding bit, wasted >= bps, reserved kind, method 2,
        // LPC precision 15 and a negative shift
        let mut w = BitWriter::new();
        w.put(1, 1);
        assert_eq!(subframe(&w.bytes, 1, 8), None);
        let mut w = BitWriter::new();
        w.put(0, 1);
        w.put(0, 6);
        w.put(1, 1);
        w.unary(3); // wasted 4 == bps
        assert_eq!(subframe(&w.bytes, 1, 4), None);
        let mut w = BitWriter::new();
        w.put(0, 1);
        w.put(2, 6);
        w.put(0, 1);
        assert_eq!(subframe(&w.bytes, 1, 8), None);
        let mut w = BitWriter::new();
        w.put(0, 1);
        w.put(8, 6);
        w.put(0, 1);
        w.put(2, 2); // method 2
        assert_eq!(subframe(&w.bytes, 1, 8), None);
        let mut w = BitWriter::new();
        w.put(0, 1);
        w.put(32, 6);
        w.put(0, 1);
        w.signed(5, 8);
        w.put(15, 4); // precision 16: the reserved value
        assert_eq!(subframe(&w.bytes, 2, 8), None);
        let mut w = BitWriter::new();
        w.put(0, 1);
        w.put(32, 6);
        w.put(0, 1);
        w.signed(5, 8);
        w.put(0, 4);
        w.signed(-1, 5); // negative shift
        assert_eq!(subframe(&w.bytes, 2, 8), None);
    }

    #[test]
    fn frame_header_codes_and_channel_assignments_match_dr_flac() {
        // (assignment, block code, rate code, block, stored channels, decoded left/right)
        let cases: &[(u8, u8, u8, usize, &[i64], &[i64], &[i64])] = &[
            (0, 1, 0, 192, &[123], &[123], &[]),
            (1, 2, 9, 576, &[100, 70], &[100], &[70]),
            (8, 6, 13, 16, &[100, 30], &[100], &[70]),  // left + side
            (9, 7, 14, 300, &[30, 70], &[100], &[70]),  // side + right
            (10, 8, 12, 256, &[85, 30], &[100], &[70]), // mid + side
        ];
        for &(assignment, block_code, rate_code, block, stored, left, right) in cases {
            let frame = constant_frame(assignment, block_code, rate_code, block, stored, 16, 4);
            let info = info(if assignment < 8 { assignment as usize + 1 } else { 2 });
            let mut channels: Vec<Vec<i64>> = (0..info.channels).map(|_| vec![0i64; block]).collect();
            let (used, decoded_block) =
                decode_frame(&frame, 0, &info, &mut channels).unwrap_or_else(|_| panic!("assignment {assignment}"));
            assert_eq!((used, decoded_block), (frame.len(), block), "assignment {assignment}");
            assert_eq!(channels[0].len(), block);
            assert!(channels[0].iter().all(|&v| v == left[0]), "assignment {assignment} left");
            if info.channels > 1 {
                assert!(channels[1].iter().all(|&v| v == right[0]), "assignment {assignment} right");
            }
        }

        // sample size codes 3 and 7 are reserved (dr_flac refuses them)
        for size_code in [3u8, 7] {
            let frame = constant_frame(1, 1, 0, 192, &[100, 70], 32, size_code);
            let mut channels = vec![vec![0i64; 192], vec![0i64; 192]];
            assert!(
                matches!(decode_frame(&frame, 0, &info(2), &mut channels), Err(FrameError::Resync(_))),
                "size code {size_code}"
            );
        }
    }

    // A mono stream with an unknown sample count and no MD5, so a skipped
    // frame changes the decoded samples instead of failing the count/MD5 check.
    fn resync_stream(parts: &[&[u8]]) -> Vec<u8> {
        let mut stream = flac_stream(1, 16, 192);
        stream[8 + 13] &= 0xF0;
        stream[8 + 14..8 + 18].fill(0);
        stream.truncate(42);
        for part in parts {
            stream.extend_from_slice(part);
        }
        stream
    }

    #[test]
    fn junk_and_invalid_headers_resync_like_dr_flac() {
        // dr_flac's header reader loops on an invalid header and its sync
        // search skips bytes that are not a frame: junk before/between frames
        // and a frame with a bad header (here: block-size code 0) are passed
        // over, and the following frames still decode.
        let f5 = constant_frame(0, 1, 0, 192, &[5], 16, 4);
        let f7 = constant_frame(0, 1, 0, 192, &[7], 16, 4);
        let junk: &[u8] = &[0x00, 0xFF, 0x00, 0x13, 0xFF, 0xF9, 0x00, 0x00, 0xFF, 0xFB];
        let expected = [vec![5i32; 192], vec![7i32; 192]].concat();
        for stream in [
            resync_stream(&[&junk, &f5, &f7]),
            resync_stream(&[&f5, &junk, &f7]),
            resync_stream(&[&f5, &f7, &junk]),
        ] {
            assert_eq!(decode(&stream).expect("resyncs").samples, vec![expected.clone()]);
        }

        // A header whose CRC-8 was damaged (frame number byte flipped, fields
        // otherwise valid) is skipped, not fatal.
        let mut bad_crc8 = constant_frame(0, 1, 0, 192, &[6], 16, 4);
        bad_crc8[4] ^= 0x01;
        assert_eq!(
            decode(&resync_stream(&[&f5, &bad_crc8, &f7])).expect("crc8 skip").samples,
            vec![expected.clone()]
        );

        // Reserved sample-size codes (3, 7) and a channel assignment above 10
        // are header failures in dr_flac: skipped the same way.
        for bad in [
            constant_frame(0, 1, 0, 192, &[6], 16, 3),
            constant_frame(0, 1, 0, 192, &[6], 16, 7),
            constant_frame(11, 1, 0, 192, &[6, 6], 16, 4),
        ] {
            assert_eq!(
                decode(&resync_stream(&[&f5, &bad, &f7])).expect("header skip").samples,
                vec![expected.clone()]
            );
        }

        // A truncated would-be header at the end is passed over like junk:
        // the frames before it are the whole (unknown-length) stream.
        let tail: &[u8] = &[0xFF, 0xF9, 0x10];
        assert_eq!(
            decode(&resync_stream(&[&f5, tail])).expect("tail").samples,
            vec![vec![5i32; 192]]
        );
    }

    #[test]
    fn damaged_frame_contents_stay_fatal_like_dr_flac() {
        // The header passes (so no resync), but a flipped payload byte breaks
        // the frame CRC-16: dr_flac's frame decode errors, and so does this
        // decoder, even with an unknown sample count.
        let f5 = constant_frame(0, 1, 0, 192, &[5], 16, 4);
        let f7 = constant_frame(0, 1, 0, 192, &[7], 16, 4);
        let mut bad_crc16 = constant_frame(0, 1, 0, 192, &[6], 16, 4);
        let last_payload = bad_crc16.len() - 3;
        bad_crc16[last_payload] ^= 0x01;
        assert!(decode(&resync_stream(&[&f5, &bad_crc16, &f7])).is_none());
    }

    #[test]
    fn bit_depths_and_eight_channels_match_dr_flac() {
        // dr_flac decodes every FLAC bit depth and up to 8 channels: 8/12/16/20/24/32 bits, 1/2/8 channels
        for bits in [8u32, 12, 16, 20, 24, 32] {
            for channels in [1usize, 2, 8] {
                let stream = flac_stream(channels, bits, 192);
                let d = decode(&stream).unwrap_or_else(|| panic!("bits {bits} channels {channels}"));
                assert_eq!(d.bits_per_sample, bits);
                assert_eq!(d.channels, channels);
                assert_eq!(d.sample_rate, 44100);
                assert!(d.samples.iter().all(|ch| ch.iter().all(|&v| v == -3)), "bits {bits} channels {channels}");
            }
        }
        // a frame whose channel count disagrees with STREAMINFO is refused
        // (CRCs recomputed so only the mismatch can refuse it)
        let mut bad = flac_stream(2, 16, 192);
        {
            let frame = &mut bad[42..];
            frame[3] = 7 << 4 | 4 << 1; // 8 independent channels
            frame[5] = crc8(&frame[..5]);
            let n = frame.len();
            let c = crc16(&frame[..n - 2]);
            frame[n - 2..].copy_from_slice(&c.to_be_bytes());
        }
        assert!(decode(&bad).is_none());
    }

    #[test]
    fn rice_parameters_and_partitions_match_dr_flac() {
        // method 0, parameter 2: q = v >> 2, r = v & 3 decodes v = 0..7 to this zig-zag
        let mut w = BitWriter::new();
        w.put(0, 2); // method 0
        w.put(0, 4); // partition order 0
        w.put(2, 4); // parameter 2
        for v in 0u32..8 {
            w.unary(v >> 2);
            w.put((v & 3) as u64, 2);
        }
        let mut out = [0i64; 8];
        decode_residual(&mut BitReader::new(&w.bytes), 8, 0, &mut out).expect("rice 2");
        assert_eq!(out, [0, -1, 1, -2, 2, -3, 3, -4]);

        // method 1 (5-bit parameters), escape parameter 31: raw 5-bit values
        let mut w = BitWriter::new();
        w.put(1, 2);
        w.put(0, 4);
        w.put(31, 5);
        w.put(3, 5); // raw width
        for v in [-1i64, 2] {
            w.signed(v, 3);
        }
        let mut out = [0i64; 2];
        decode_residual(&mut BitReader::new(&w.bytes), 2, 0, &mut out).expect("escape");
        assert_eq!(out, [-1, 2]);

        // two partitions (order 1, block 8): the first has block/2 − order samples
        let mut w = BitWriter::new();
        w.put(0, 2);
        w.put(1, 4);
        for _ in 0..2 {
            w.put(0, 4);
            for _ in 0..4 {
                w.unary(0);
            }
        }
        let mut out = [0i64; 8];
        decode_residual(&mut BitReader::new(&w.bytes), 8, 0, &mut out).expect("partitions");
        assert_eq!(out, [0; 8]);

        // refusals: method 2, a partition count that does not divide the block,
        // and an order larger than the first partition
        let mut w = BitWriter::new();
        w.put(2, 2);
        assert!(decode_residual(&mut BitReader::new(&w.bytes), 8, 0, &mut [0; 8]).is_none());
        let mut w = BitWriter::new();
        w.put(0, 2);
        w.put(3, 4); // 8 partitions of a 10-sample block
        assert!(decode_residual(&mut BitReader::new(&w.bytes), 10, 0, &mut [0; 10]).is_none());
        let mut w = BitWriter::new();
        w.put(0, 2);
        w.put(1, 4); // 2 partitions; order 3 > the first partition's 2 samples
        assert!(decode_residual(&mut BitReader::new(&w.bytes), 4, 3, &mut [0; 4]).is_none());
    }

    #[test]
    fn utf8_frame_numbers_match_dr_flac() {
        fn read(bytes: &[u8]) -> Option<u64> {
            read_utf8(&mut BitReader::new(bytes))
        }
        assert_eq!(read(&[0x00]), Some(0));
        assert_eq!(read(&[0x7F]), Some(127));
        assert_eq!(read(&[0xC2, 0x80]), Some(0x80));
        assert_eq!(read(&[0xE0, 0xA0, 0x80]), Some(0x800));
        assert_eq!(read(&[0xF0, 0x90, 0x80, 0x80]), Some(0x10000));
        // 7 bytes: the first contributes no bits
        assert_eq!(read(&[0xFE, 0x80, 0x80, 0x80, 0x80, 0x80, 0x80]), Some(0));
        // malformed: bare continuation, 8-byte lead, bad continuation, truncated
        assert_eq!(read(&[0x80]), None);
        assert_eq!(read(&[0xFF, 0x80]), None);
        assert_eq!(read(&[0xC2, 0x00]), None);
        assert_eq!(read(&[0xF0, 0x90]), None);
    }

    #[test]
    fn other_metadata_blocks_are_skipped_like_dr_flac() {
        const FLAC: &[u8] = include_bytes!("../tests/fixtures/flac_s16_l5.flac");
        let base = decode(FLAC).expect("base decodes");
        let mut v = FLAC.to_vec();
        // SEEKTABLE (2 points, one a placeholder), APPLICATION, CUE SHEET and
        // an unknown type: all skipped, the frames unchanged
        let mut blocks = vec![0x03u8, 0, 0, 36];
        blocks.extend_from_slice(&1u64.to_be_bytes());
        blocks.extend_from_slice(&2u64.to_be_bytes());
        blocks.extend_from_slice(&3u16.to_be_bytes());
        blocks.extend_from_slice(&[0xFFu8; 18]);
        blocks.extend_from_slice(&[0x02, 0, 0, 4, b'a', b'b', b'c', b'd']);
        blocks.extend_from_slice(&[0x05, 0, 0, 2, 0, 0]);
        blocks.extend_from_slice(&[0x09, 0, 0, 1, 0]);
        v.splice(42..42, blocks);
        assert_eq!(decode(&v).expect("extra metadata decodes").samples, base.samples);
    }

    fn ogg_crc(data: &[u8]) -> u32 {
        let mut crc = 0u32;
        for &b in data {
            crc ^= (b as u32) << 24;
            for _ in 0..8 {
                crc = if crc & 0x8000_0000 != 0 {
                    (crc << 1) ^ 0x04C1_1DB7
                } else {
                    crc << 1
                };
            }
        }
        crc
    }

    fn ogg_page(packet: &[u8], header_type: u8, serial: u32, seq: u32) -> Vec<u8> {
        let mut laces = Vec::new();
        let mut left = packet.len();
        while left >= 255 {
            laces.push(255u8);
            left -= 255;
        }
        laces.push(left as u8);
        assert!(laces.len() <= 255);
        let mut page = b"OggS".to_vec();
        page.push(0); // version
        page.push(header_type);
        page.extend_from_slice(&0u64.to_le_bytes()); // granule
        page.extend_from_slice(&serial.to_le_bytes());
        page.extend_from_slice(&seq.to_le_bytes());
        page.extend_from_slice(&0u32.to_le_bytes()); // checksum, filled below
        page.push(laces.len() as u8);
        page.extend_from_slice(&laces);
        page.extend_from_slice(packet);
        let crc = ogg_crc(&page);
        page[22..26].copy_from_slice(&crc.to_le_bytes());
        page
    }

    // Ogg-encapsulated FLAC (RFC 5334): mapping header + STREAMINFO, the other
    // metadata packets, then one audio packet.
    fn ogg_flac(flac: &[u8]) -> Vec<u8> {
        let mut blocks = Vec::new();
        let mut off = 4;
        loop {
            let last = flac[off] & 0x80 != 0;
            let len = ((flac[off + 1] as usize) << 16) | ((flac[off + 2] as usize) << 8) | flac[off + 3] as usize;
            blocks.push(flac[off..off + 4 + len].to_vec());
            off += 4 + len;
            if last {
                break;
            }
        }
        let mut first = vec![0x7F, b'F', b'L', b'A', b'C', 1, 0];
        first.extend_from_slice(&((blocks.len() - 1) as u16).to_be_bytes());
        first.extend_from_slice(b"fLaC");
        first.extend_from_slice(&blocks[0]);
        let mut packets = vec![first];
        packets.extend(blocks[1..].iter().cloned());
        packets.push(flac[off..].to_vec());
        let mut out = Vec::new();
        for (i, p) in packets.iter().enumerate() {
            let htype = if i == 0 { 2 } else if i == packets.len() - 1 { 4 } else { 0 };
            out.extend(ogg_page(p, htype, 0x1234, i as u32));
        }
        out
    }

    #[test]
    fn ogg_encapsulated_flac_decodes_like_native() {
        const FLAC: &[u8] = include_bytes!("../tests/fixtures/flac_s16_l5.flac");
        let base = decode(FLAC).expect("native decodes");
        let ogg = ogg_flac(FLAC);
        assert!(looks_like_flac(&ogg));
        assert_eq!(ogg_flac_to_native(&ogg).expect("unwraps"), FLAC.to_vec());
        let d = decode(&ogg).expect("ogg flac decodes");
        assert_eq!(d.samples, base.samples);
        assert_eq!(d.md5_verified, base.md5_verified);
        assert_eq!(decode_f32(&ogg).expect("f32").data, decode_f32(FLAC).expect("f32 native").data);

        // not FLAC: Ogg Vorbis, a corrupted mapping header, a cut file
        const OGG_VORBIS: &[u8] = include_bytes!("../tests/fixtures/tone.ogg");
        assert!(!looks_like_flac(OGG_VORBIS));
        assert!(decode(OGG_VORBIS).is_none());
        let mut bad = ogg.clone();
        let payload = 27 + bad[26] as usize;
        bad[payload + 1] = b'X';
        assert!(!looks_like_flac(&bad));
        assert!(decode(&bad).is_none());
        for cut in (0..ogg.len()).step_by(97) {
            let _ = looks_like_flac(&ogg[..cut]);
            let _ = decode(&ogg[..cut]);
        }
    }

    #[test]
    fn metadata_and_count_edges_match_dr_flac() {
        // The dr_flac oracle gives the same PCM and accepts these variants; the
        // fixture's STREAMINFO is not the last metadata block (a comment follows).
        const FLAC: &[u8] = include_bytes!("../tests/fixtures/flac_s16_l5.flac");
        assert_eq!(FLAC[4] & 0x80, 0);
        let base = decode(FLAC).expect("base decodes");

        // a padding block before the frames is skipped
        let mut pad = vec![0x01u8, 0, 0, 16];
        pad.extend_from_slice(&[0u8; 16]);
        let mut v = FLAC.to_vec();
        v.splice(42..42, pad);
        let d = decode(&v).expect("padding decodes");
        assert_eq!(d.samples, base.samples);

        // total samples 0 means unknown: decode to the end (the MD5 still checks)
        let mut v = FLAC.to_vec();
        v[8 + 13] &= 0xF0;
        v[8 + 14..8 + 18].fill(0);
        let d = decode(&v).expect("unknown total decodes");
        assert_eq!(d.samples, base.samples);
        assert!(d.md5_verified);

        // a zero MD5 is unknown, not a mismatch
        let mut v = FLAC.to_vec();
        v[8 + 18..8 + 34].fill(0);
        let d = decode(&v).expect("zero md5 decodes");
        assert_eq!(d.samples, base.samples);
        assert!(d.md5_verified);

        // both at once
        let mut v = FLAC.to_vec();
        v[8 + 13] &= 0xF0;
        v[8 + 14..8 + 18].fill(0);
        v[8 + 18..8 + 34].fill(0);
        assert_eq!(decode(&v).expect("both decode").samples, base.samples);

        // trailing tags after the last frame are ignored once the count matches
        let mut v = FLAC.to_vec();
        v.extend_from_slice(b"ID3\x03\x00\x00\x00\x00\x00\x00");
        v.extend_from_slice(&[0u8; 20]);
        assert_eq!(decode(&v).expect("trailing decodes").samples, base.samples);

        // a sample rate of 0 and an invalid metadata type are refused
        let mut v = FLAC.to_vec();
        v[8 + 10] = 0;
        v[8 + 11] = 0;
        v[8 + 12] &= 0x0F;
        assert!(decode(&v).is_none());
        let mut v = FLAC.to_vec();
        v.splice(42..42, [127u8, 0, 0, 0]);
        assert!(decode(&v).is_none());

        // signature
        assert!(looks_like_flac(b"fLaC"));
        assert!(looks_like_flac(b"fLaCgarbage"));
        assert!(!looks_like_flac(b"fLa"));
        assert!(!looks_like_flac(b"OggS"));
    }

    fn id3v2_tag(payload: &[u8], footer: bool) -> Vec<u8> {
        let mut tag = vec![b'I', b'D', b'3', 3, 0, if footer { 0x10 } else { 0 }];
        let n = payload.len();
        tag.extend_from_slice(&[
            ((n >> 21) & 0x7F) as u8,
            ((n >> 14) & 0x7F) as u8,
            ((n >> 7) & 0x7F) as u8,
            (n & 0x7F) as u8,
        ]);
        tag.extend_from_slice(payload);
        if footer {
            tag.extend_from_slice(b"3DI\x03\x00\x10\x00\x00\x00\x00");
        }
        tag
    }

    #[test]
    fn id3v2_prefix_is_skipped_like_dr_flac() {
        // dr_flac's open skips ID3v2 tags (synch-safe size, +10 for a footer,
        // in a loop) before looking for the fLaC/OggS signature.
        const FLAC: &[u8] = include_bytes!("../tests/fixtures/flac_s16_l5.flac");
        let base = decode(FLAC).expect("base decodes");
        for prefix in [
            id3v2_tag(&[0u8; 20], false),
            id3v2_tag(&[7u8; 300], true),
            [
                id3v2_tag(&[1u8; 10], true),
                id3v2_tag(&[2u8; 5], false),
            ]
            .concat(),
        ] {
            let mut v = prefix.clone();
            v.extend_from_slice(FLAC);
            assert!(looks_like_flac(&v), "tag of {} bytes", prefix.len());
            assert_eq!(decode(&v).expect("tagged decodes").samples, base.samples);
        }
        // the same skip applies before an Ogg FLAC stream
        let ogg = ogg_flac(FLAC);
        let mut v = id3v2_tag(&[9u8; 40], false);
        v.extend_from_slice(&ogg);
        assert!(looks_like_flac(&v));
        assert_eq!(decode(&v).expect("tagged ogg decodes").samples, base.samples);

        // a truncated tag, a tag whose size overruns the data, and a tag
        // followed by something that is not FLAC are all refusals
        assert!(!looks_like_flac(b"ID3\x03"));
        assert!(decode(b"ID3\x03").is_none());
        let mut overrun = id3v2_tag(&[0u8; 20], false);
        overrun.truncate(15);
        assert!(!looks_like_flac(&overrun));
        assert!(decode(&overrun).is_none());
        let mut junk = id3v2_tag(&[0u8; 4], false);
        junk.extend_from_slice(b"fLaX");
        assert!(!looks_like_flac(&junk));
        assert!(decode(&junk).is_none());
    }

    #[test]
    fn first_metadata_block_must_be_streaminfo_of_34_bytes() {
        // Strict mode: a block before STREAMINFO, or a STREAMINFO of any
        // other length, refuses the stream (dr_flac's native/Ogg init).
        const FLAC: &[u8] = include_bytes!("../tests/fixtures/flac_s16_l5.flac");
        assert!(decode(FLAC).is_some());

        let mut padded = FLAC.to_vec();
        padded.splice(4..4, [0x01u8, 0, 0, 4, 0, 0, 0, 0]);
        assert!(decode(&padded).is_none());

        let mut long = FLAC.to_vec();
        long.splice(42..42, [0u8]);
        long[7] = 35;
        assert!(decode(&long).is_none());
    }

    #[test]
    fn rice_partition_order_above_8_is_refused_like_dr_flac() {
        let mut w = BitWriter::new();
        w.put(0, 2); // method 0
        w.put(9, 4); // partition order 9: above the spec/dr_flac maximum of 8
        assert!(decode_residual(&mut BitReader::new(&w.bytes), 512, 0, &mut vec![0; 512]).is_none());
        let mut w = BitWriter::new();
        w.put(0, 2);
        w.put(15, 4);
        assert!(decode_residual(&mut BitReader::new(&w.bytes), 32768, 0, &mut vec![0; 32768]).is_none());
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
