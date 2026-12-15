//! FLAC reader for the sample library, ported from the FLAC format as implemented by the vendored
//! `third_party/ysfx/thirdparty/dr_libs/dr_flac.h`: stream metadata, frame headers, constant /
//! verbatim / fixed / LPC subframes, Rice-coded residuals, and the left / right / mid-side stereo
//! decorrelation. Integer samples become floats in −1 … 1.

use crate::audio::DecodedAudio;

/// Whether the bytes start with FLAC's stream marker.
pub fn is_flac(d: &[u8]) -> bool {
    d.len() >= 4 && &d[0..4] == b"fLaC"
}

struct Bits<'a> {
    data: &'a [u8],
    pos: usize, // in bits
}

impl<'a> Bits<'a> {
    fn new(data: &'a [u8]) -> Self {
        Self { data, pos: 0 }
    }

    fn remaining(&self) -> usize {
        (self.data.len() * 8).saturating_sub(self.pos)
    }

    fn read_u64(&mut self, n: u32) -> Option<u64> {
        if n == 0 {
            return Some(0);
        }
        if self.remaining() < n as usize {
            return None;
        }
        let mut out = 0u64;
        let mut left = n;
        while left > 0 {
            let byte = self.data[self.pos / 8];
            let bit_off = self.pos % 8;
            let avail = 8 - bit_off;
            let take = avail.min(left as usize);
            let bits = (byte as u64 >> (avail - take)) & ((1u64 << take) - 1);
            out = (out << take) | bits;
            self.pos += take;
            left -= take as u32;
        }
        Some(out)
    }

    fn read(&mut self, n: u32) -> Option<u32> {
        self.read_u64(n).map(|v| v as u32)
    }

    /// A big-endian signed value of `n` bits (two's complement), up to 33.
    fn read_signed(&mut self, n: u32) -> Option<i64> {
        if n == 0 {
            return Some(0);
        }
        let raw = self.read_u64(n)?;
        let shift = 64 - n;
        Some(((raw << shift) as i64) >> shift)
    }

    /// The number of zero bits before the next one bit.
    fn read_unary(&mut self) -> Option<u32> {
        let mut n = 0u32;
        loop {
            if self.pos >= self.data.len() * 8 {
                return None;
            }
            let byte = self.data[self.pos / 8];
            let bit = 7 - (self.pos % 8);
            self.pos += 1;
            if (byte >> bit) & 1 == 1 {
                return Some(n);
            }
            n = n.checked_add(1)?;
        }
    }

    fn align(&mut self) {
        self.pos = (self.pos + 7) & !7;
    }
}

#[derive(Clone, Copy, Debug)]
struct StreamInfo {
    sample_rate: u32,
    channels: usize,
    bits: u32,
    total_samples: u64,
    md5: [u8; 16],
}

fn parse_stream_info(body: &[u8]) -> Option<StreamInfo> {
    if body.len() < 34 {
        return None;
    }
    let mut b = Bits::new(body);
    let min_block = b.read(16)?;
    let max_block = b.read(16)?;
    let _min_frame = b.read(24)?;
    let _max_frame = b.read(24)?;
    let sample_rate = b.read(20)?;
    let channels = b.read(3)? as usize + 1;
    let bits = b.read(5)? + 1;
    let total_samples = ((b.read(4)? as u64) << 32) | b.read(32)? as u64;
    let mut md5 = [0u8; 16];
    for byte in md5.iter_mut() {
        *byte = b.read(8)? as u8;
    }
    if sample_rate == 0 || !(4..=32).contains(&bits) || min_block < 16 || max_block < min_block {
        return None;
    }
    Some(StreamInfo { sample_rate, channels, bits, total_samples, md5 })
}

/// Reads FLAC's UTF-8-like coded number (frame or sample number), returning its value.
fn coded_number(b: &mut Bits) -> Option<u64> {
    let first = b.read(8)? as u8;
    if first & 0x80 == 0 {
        return Some(first as u64);
    }
    let mut extra = 0;
    let mut mask = 0x80u8;
    while first & mask != 0 {
        extra += 1;
        mask >>= 1;
    }
    if extra < 2 || extra > 7 {
        return None;
    }
    let mut value = (first & (mask - 1)) as u64;
    for _ in 1..extra {
        let next = b.read(8)? as u8;
        if next & 0xC0 != 0x80 {
            return None;
        }
        value = (value << 6) | (next & 0x3F) as u64;
    }
    Some(value)
}

fn residual(b: &mut Bits, block_size: usize, order: usize, out: &mut [i64]) -> Option<()> {
    let method = b.read(2)?;
    if method > 1 {
        return None;
    }
    let param_bits = if method == 0 { 4 } else { 5 };
    let escape = (1u32 << param_bits) - 1;
    let partition_order = b.read(4)?;
    let partitions = 1usize << partition_order;
    if block_size % partitions != 0 {
        return None;
    }
    let partition_samples = block_size >> partition_order;
    if partition_samples < order {
        return None;
    }
    let mut at = order;
    for p in 0..partitions {
        let n = partition_samples - if p == 0 { order } else { 0 };
        let param = b.read(param_bits)?;
        if param == escape {
            let raw = b.read(5)?;
            for _ in 0..n {
                *out.get_mut(at)? = b.read_signed(raw)?;
                at += 1;
            }
        } else {
            for _ in 0..n {
                let q = b.read_unary()? as u64;
                let r = if param > 0 { b.read(param)? as u64 } else { 0 };
                let u = (q << param) | r;
                *out.get_mut(at)? = if u & 1 != 0 { -(((u >> 1) as i64) + 1) } else { (u >> 1) as i64 };
                at += 1;
            }
        }
    }
    Some(())
}

fn subframe(b: &mut Bits, block_size: usize, bits: u32, out: &mut [i64]) -> Option<()> {
    if b.read(1)? != 0 {
        return None;
    }
    let kind = b.read(6)?;
    let wasted = if b.read(1)? != 0 { b.read_unary()? + 1 } else { 0 };
    if wasted >= bits {
        return None;
    }
    let bits = bits - wasted;
    match kind {
        0 => {
            let v = b.read_signed(bits)?;
            for s in out.iter_mut().take(block_size) {
                *s = v;
            }
        }
        1 => {
            for s in out.iter_mut().take(block_size) {
                *s = b.read_signed(bits)?;
            }
        }
        8..=12 => {
            let order = (kind & 7) as usize;
            if order > 4 || order > block_size {
                return None;
            }
            for s in out.iter_mut().take(order) {
                *s = b.read_signed(bits)?;
            }
            residual(b, block_size, order, out)?;
            for i in order..block_size {
                let v = match order {
                    0 => out[i],
                    1 => out[i - 1].wrapping_add(out[i]),
                    2 => (2i64.wrapping_mul(out[i - 1])).wrapping_sub(out[i - 2]).wrapping_add(out[i]),
                    3 => (3i64.wrapping_mul(out[i - 1]))
                        .wrapping_sub(3i64.wrapping_mul(out[i - 2]))
                        .wrapping_add(out[i - 3])
                        .wrapping_add(out[i]),
                    _ => (4i64.wrapping_mul(out[i - 1]))
                        .wrapping_sub(6i64.wrapping_mul(out[i - 2]))
                        .wrapping_add(4i64.wrapping_mul(out[i - 3]))
                        .wrapping_sub(out[i - 4])
                        .wrapping_add(out[i]),
                };
                out[i] = v;
            }
        }
        32..=63 => {
            let order = (kind & 0x1F) as usize + 1;
            if order > block_size {
                return None;
            }
            for s in out.iter_mut().take(order) {
                *s = b.read_signed(bits)?;
            }
            let precision = b.read(4)?;
            if precision == 15 {
                return None; // (0b1111 is invalid: precision is stored as value − 1)
            }
            let precision = precision + 1;
            let shift = b.read_signed(5)?;
            let mut coeffs = [0i64; 32];
            for c in coeffs.iter_mut().take(order) {
                *c = b.read_signed(precision)?;
            }
            residual(b, block_size, order, out)?;
            for i in order..block_size {
                let mut sum: i64 = 0;
                for (j, c) in coeffs.iter().take(order).enumerate() {
                    sum = sum.wrapping_add(c.wrapping_mul(out[i - j - 1]));
                }
                out[i] = out[i].wrapping_add(if shift >= 0 { sum >> shift } else { sum << (-shift) });
            }
        }
        _ => return None,
    }
    if wasted > 0 {
        for s in out.iter_mut().take(block_size) {
            *s <<= wasted;
        }
    }
    Some(())
}


// ----------------------------------------------------------------------------------- checksums

/// FLAC's CRC-8 (poly 0x07, initial 0) over a frame header.
fn crc8(data: &[u8]) -> u8 {
    let mut crc = 0u8;
    for &byte in data {
        crc ^= byte;
        for _ in 0..8 {
            crc = if crc & 0x80 != 0 { (crc << 1) ^ 0x07 } else { crc << 1 };
        }
    }
    crc
}

/// FLAC's CRC-16 (poly 0x8005, initial 0) over a whole frame.
fn crc16(data: &[u8]) -> u16 {
    let mut crc = 0u16;
    for &byte in data {
        crc ^= (byte as u16) << 8;
        for _ in 0..8 {
            crc = if crc & 0x8000 != 0 { (crc << 1) ^ 0x8005 } else { crc << 1 };
        }
    }
    crc
}

/// MD5 (RFC 1321) for the stream's sample checksum.
struct Md5 {
    state: [u32; 4],
    len: u64,
    block: [u8; 64],
    fill: usize,
}

impl Md5 {
    fn new() -> Self {
        Self { state: [0x6745_2301, 0xefcd_ab89, 0x98ba_dcfe, 0x1032_5476], len: 0, block: [0; 64], fill: 0 }
    }

    fn update(&mut self, data: &[u8]) {
        self.len = self.len.wrapping_add(data.len() as u64);
        for &byte in data {
            self.block[self.fill] = byte;
            self.fill += 1;
            if self.fill == 64 {
                let block = self.block;
                self.compress(&block);
                self.fill = 0;
            }
        }
    }

    fn finish(mut self) -> [u8; 16] {
        let bits = self.len.wrapping_mul(8);
        self.block[self.fill] = 0x80;
        self.fill += 1;
        if self.fill > 56 {
            self.block[self.fill..].fill(0);
            let block = self.block;
            self.compress(&block);
            self.fill = 0;
        }
        self.block[self.fill..56].fill(0);
        self.block[56..64].copy_from_slice(&bits.to_le_bytes());
        let block = self.block;
        self.compress(&block);
        let mut out = [0u8; 16];
        for (i, word) in self.state.iter().enumerate() {
            out[i * 4..i * 4 + 4].copy_from_slice(&word.to_le_bytes());
        }
        out
    }

    fn compress(&mut self, block: &[u8; 64]) {
        const S: [u32; 64] = [
            7, 12, 17, 22, 7, 12, 17, 22, 7, 12, 17, 22, 7, 12, 17, 22, 5, 9, 14, 20, 5, 9, 14, 20, 5, 9, 14, 20, 5, 9,
            14, 20, 4, 11, 16, 23, 4, 11, 16, 23, 4, 11, 16, 23, 4, 11, 16, 23, 6, 10, 15, 21, 6, 10, 15, 21, 6, 10, 15,
            21, 6, 10, 15, 21,
        ];
        const K: [u32; 64] = [
            0xd76a_a478, 0xe8c7_b756, 0x2420_70db, 0xc1bd_ceee, 0xf57c_0faf, 0x4787_c62a, 0xa830_4613, 0xfd46_9501,
            0x6980_98d8, 0x8b44_f7af, 0xffff_5bb1, 0x895c_d7be, 0x6b90_1122, 0xfd98_7193, 0xa679_438e, 0x49b4_0821,
            0xf61e_2562, 0xc040_b340, 0x265e_5a51, 0xe9b6_c7aa, 0xd62f_105d, 0x0244_1453, 0xd8a1_e681, 0xe7d3_fbc8,
            0x21e1_cde6, 0xc337_07d6, 0xf4d5_0d87, 0x455a_14ed, 0xa9e3_e905, 0xfcef_a3f8, 0x676f_02d9, 0x8d2a_4c8a,
            0xfffa_3942, 0x8771_f681, 0x6d9d_6122, 0xfde5_380c, 0xa4be_ea44, 0x4bde_cfa9, 0xf6bb_4b60, 0xbebf_bc70,
            0x289b_7ec6, 0xeaa1_27fa, 0xd4ef_3085, 0x0488_1d05, 0xd9d4_d039, 0xe6db_99e5, 0x1fa2_7cf8, 0xc4ac_5665,
            0xf429_2244, 0x432a_ff97, 0xab94_23a7, 0xfc93_a039, 0x655b_59c3, 0x8f0c_cc92, 0xffef_f47d, 0x8584_5dd1,
            0x6fa8_7e4f, 0xfe2c_e6e0, 0xa301_4314, 0x4e08_11a1, 0xf753_7e82, 0xbd3a_f235, 0x2ad7_d2bb, 0xeb86_d391,
        ];
        let mut m = [0u32; 16];
        for (i, word) in m.iter_mut().enumerate() {
            *word = u32::from_le_bytes([block[i * 4], block[i * 4 + 1], block[i * 4 + 2], block[i * 4 + 3]]);
        }
        let [mut a, mut b, mut c, mut d] = self.state;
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
}

/// The stream MD5: the samples interleaved, signed, little-endian, (bits + 7) / 8 bytes each.
fn samples_md5(info: &StreamInfo, channels: &[Vec<i64>], frames: usize) -> [u8; 16] {
    let bytes = (info.bits as usize + 7) / 8;
    let mut md5 = Md5::new();
    let mut buffer = Vec::with_capacity(frames * channels.len() * bytes);
    for i in 0..frames {
        for channel in channels {
            let v = channel[i];
            for k in 0..bytes {
                buffer.push((v >> (8 * k)) as u8);
            }
        }
        if buffer.len() >= 1 << 16 {
            md5.update(&buffer);
            buffer.clear();
        }
    }
    md5.update(&buffer);
    md5.finish()
}

fn decode_frame(b: &mut Bits, info: &StreamInfo, out: &mut [Vec<i64>], corrupt: &mut bool) -> Option<usize> {
    let frame_start = b.pos;
    if b.read(14)? != 0x3FFE {
        return None;
    }
    if b.read(1)? != 0 {
        return None;
    }
    let blocking = b.read(1)?;
    let block_code = b.read(4)?;
    let rate_code = b.read(4)?;
    let assignment = b.read(4)?;
    let size_code = b.read(3)?;
    if b.read(1)? != 0 {
        return None;
    }
    let _number = coded_number(b)?;
    let block_size = match block_code {
        1 => 192,
        2..=5 => 576 << (block_code - 2),
        6 => b.read(8)? as usize + 1,
        7 => b.read(16)? as usize + 1,
        8..=15 => 256 << (block_code - 8),
        _ => return None,
    };
    // 15 is reserved (dr_flac's table has no rate for it either)
    if rate_code == 15 {
        return None;
    }
    match rate_code {
        12 => {
            b.read(8)?;
        }
        13 | 14 => {
            b.read(16)?;
        }
        _ => {}
    }
    // (dr_flac's bits-per-sample table: 3 and 7 are reserved; a 32-bit stream says so in
    // STREAMINFO and uses code 0 here)
    let bits = match size_code {
        0 => info.bits,
        1 => 8,
        2 => 12,
        4 => 16,
        5 => 20,
        6 => 24,
        _ => return None,
    };
    let _ = blocking;
    let stored8 = b.read(8)? as u8; // CRC-8
    if crc8(&b.data[frame_start / 8..(b.pos - 8) / 8]) != stored8 {
        *corrupt = true;
        return None;
    }

    let channels = match assignment {
        0..=7 => assignment as usize + 1,
        8..=10 => 2,
        _ => return None,
    };
    if channels != info.channels {
        return None;
    }
    let mut samples = vec![vec![0i64; block_size]; channels];
    for c in 0..channels {
        let side = match assignment {
            8 => c == 1,                          // left + side
            9 => c == 0,                          // side + right
            10 => c == 1,                         // mid + side
            _ => false,
        };
        subframe(b, block_size, bits + side as u32, &mut samples[c])?;
    }
    match assignment {
        8 => {
            // left, side
            for i in 0..block_size {
                samples[1][i] = samples[0][i].wrapping_sub(samples[1][i]);
            }
        }
        9 => {
            // side, right
            for i in 0..block_size {
                samples[0][i] = samples[0][i].wrapping_add(samples[1][i]);
            }
        }
        10 => {
            // mid, side
            for i in 0..block_size {
                let side = samples[1][i];
                let mid = (samples[0][i] << 1) | (side & 1);
                samples[0][i] = mid.wrapping_add(side) >> 1;
                samples[1][i] = mid.wrapping_sub(side) >> 1;
            }
        }
        _ => {}
    }
    b.align();
    let crc_at = b.pos / 8;
    let stored16 = b.read(16)? as u16; // CRC-16
    if crc16(&b.data[frame_start / 8..crc_at]) != stored16 {
        *corrupt = true;
        return None;
    }
    for (c, channel) in samples.iter().enumerate() {
        out[c].extend_from_slice(channel);
    }
    Some(block_size)
}

/// Decodes a FLAC file. `None` when it has no valid STREAMINFO or not a single frame decodes.
pub fn decode(d: &[u8]) -> Option<DecodedAudio> {
    if !is_flac(d) {
        return None;
    }
    let mut pos = 4usize;
    let mut info: Option<StreamInfo> = None;
    loop {
        let header = *d.get(pos)?;
        pos += 1;
        let last = header & 0x80 != 0;
        let kind = header & 0x7F;
        let len = ((*d.get(pos)? as usize) << 16) | ((*d.get(pos + 1)? as usize) << 8) | *d.get(pos + 2)? as usize;
        pos += 3;
        let body = d.get(pos..pos.checked_add(len)?)?;
        pos += len;
        if kind == 0 {
            info = parse_stream_info(body);
        }
        if last {
            break;
        }
    }
    let info = info?;
    let mut out = vec![Vec::<i64>::new(); info.channels];
    let mut b = Bits::new(&d[pos..]);
    while info.total_samples == 0 || (out[0].len() as u64) < info.total_samples {
        if b.remaining() < 16 {
            break;
        }
        let mut corrupt = false;
        if decode_frame(&mut b, &info, &mut out, &mut corrupt).is_none() {
            if corrupt {
                return None; // a bad checksum: the file cannot be trusted
            }
            break;
        }
    }
    if out.is_empty() || out[0].is_empty() {
        return None;
    }
    if info.total_samples > 0 {
        let total = info.total_samples as usize;
        for c in out.iter_mut() {
            c.truncate(total);
        }
    }
    // the stream's own MD5 (all zero when the encoder did not write one)
    if info.md5 != [0u8; 16] && info.total_samples > 0 && out[0].len() as u64 == info.total_samples {
        if samples_md5(&info, &out, out[0].len()) != info.md5 {
            return None;
        }
    }
    let scale = 1.0 / (1u64 << (info.bits - 1)) as f64;
    Some(DecodedAudio {
        sample_rate: info.sample_rate as f64,
        bits_per_sample: info.bits as u16,
        uses_floating_point_data: false,
        channels: out
            .into_iter()
            .map(|c| c.into_iter().map(|v| (v as f64 * scale) as f32).collect())
            .collect(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Minimal PCM WAV reader for the fixture comparison (16 / 24-bit integer).
    fn wav_pcm(d: &[u8]) -> (u16, usize, Vec<Vec<f32>>) {
        assert_eq!(&d[0..4], b"RIFF");
        let mut channels = 0usize;
        let mut bits = 0u16;
        let mut data = &d[0..0];
        let mut pos = 12usize;
        while pos + 8 <= d.len() {
            let id = &d[pos..pos + 4];
            let size = u32::from_le_bytes([d[pos + 4], d[pos + 5], d[pos + 6], d[pos + 7]]) as usize;
            let body = &d[pos + 8..pos + 8 + size];
            if id == b"fmt " {
                channels = u16::from_le_bytes([body[2], body[3]]) as usize;
                bits = u16::from_le_bytes([body[14], body[15]]);
            } else if id == b"data" {
                data = body;
            }
            pos += 8 + size + (size & 1);
        }
        let bytes = (bits / 8) as usize;
        let frames = data.len() / (channels * bytes);
        let mut out = vec![Vec::with_capacity(frames); channels];
        for f in 0..frames {
            for c in 0..channels {
                let at = (f * channels + c) * bytes;
                let p = &data[at..at + bytes];
                let mut raw = 0i64;
                for (k, b) in p.iter().enumerate() {
                    raw |= (*b as i64) << (8 * k);
                }
                let shift = 64 - bits as i32;
                raw = (raw << shift) >> shift;
                out[c].push(raw as f32 / (1i64 << (bits - 1)) as f32);
            }
        }
        (bits, channels, out)
    }

    fn round_trip(flac: &[u8], wav: &[u8]) {
        let (bits, channels, expected) = wav_pcm(wav);
        let d = decode(flac).expect("decodes");
        assert_eq!(d.bits_per_sample, bits);
        assert_eq!(d.num_channels(), channels);
        assert_eq!(d.frames(), expected[0].len());
        assert_eq!(d.sample_rate, 44100.0);
        for c in 0..channels {
            for i in 0..expected[c].len() {
                assert!(
                    (d.channels[c][i] - expected[c][i]).abs() <= 1.0 / (1i64 << (bits - 1)) as f32,
                    "channel {c} frame {i}: {} vs {}",
                    d.channels[c][i],
                    expected[c][i]
                );
            }
        }
    }

    #[test]
    fn coded_numbers_and_streaminfo_shape_edges() {
        // the UTF-8-like frame/sample number (dr_flac's coded number)
        let num = |bytes: &[u8]| coded_number(&mut Bits::new(bytes));
        assert_eq!(num(&[0x00]), Some(0));
        assert_eq!(num(&[0x7F]), Some(127)); // high bit clear: one byte
        assert_eq!(num(&[0xC2, 0x80]), Some(128));
        assert_eq!(num(&[0xE0, 0xA0, 0x80]), Some(0x800));
        assert_eq!(num(&[0x80]), None); // one leading one: no length
        assert_eq!(num(&[0xFF]), None); // eight leading ones: no length
        assert_eq!(num(&[0xC2, 0x00]), None); // a continuation without the 10 prefix
        assert_eq!(num(&[0xC2]), None); // cut short
        assert_eq!(num(&[]), None);
        // zero-width reads are zero, not errors (Bits::read_u64/read_signed's n == 0)
        let mut empty = Bits::new(&[]);
        assert_eq!(empty.read_u64(0), Some(0));
        assert_eq!(empty.read_signed(0), Some(0));

        // STREAMINFO's shape checks; the 64 bits after the frame sizes are
        // rate(20) channels−1(3) bits−1(5) total(36)
        let body = |min_block: u16, max_block: u16, rate: u32, bits_field: u64| {
            let mut b = [0u8; 34];
            b[0..2].copy_from_slice(&min_block.to_be_bytes());
            b[2..4].copy_from_slice(&max_block.to_be_bytes());
            let shape = ((rate as u64) << 44) | (bits_field << 36);
            b[10..18].copy_from_slice(&shape.to_be_bytes());
            b
        };
        let info = parse_stream_info(&body(16, 16, 44100, 15)).expect("valid");
        assert_eq!((info.sample_rate, info.channels, info.bits, info.total_samples), (44100, 1, 16, 0));
        assert!(parse_stream_info(&body(16, 16, 44100, 31)).is_some()); // 32-bit
        assert!(parse_stream_info(&body(16, 16, 44100, 15)[..33]).is_none()); // short body
        assert!(parse_stream_info(&body(15, 16, 44100, 15)).is_none()); // min block < 16
        assert!(parse_stream_info(&body(16, 15, 44100, 15)).is_none()); // max block < min block
        assert!(parse_stream_info(&body(16, 16, 0, 15)).is_none()); // no rate
        assert!(parse_stream_info(&body(16, 16, 44100, 2)).is_none()); // 3-bit samples
    }

    #[test]
    fn decodes_16_bit_stereo() {
        round_trip(
            include_bytes!("../tests/fixtures/tone.flac"),
            include_bytes!("../tests/fixtures/tone.wav"),
        );
    }

    #[test]
    fn decodes_24_bit_mono() {
        round_trip(
            include_bytes!("../tests/fixtures/tone24.flac"),
            include_bytes!("../tests/fixtures/tone24.wav"),
        );
    }

    // ffmpeg-made fixtures (distinct sine per channel): the format's channel count runs to
    // 8 in STREAMINFO's 3 bits, independent per-channel subframes above two channels.
    #[test]
    fn decodes_six_channel_24_bit() {
        round_trip(
            include_bytes!("../tests/fixtures/multi6_24.flac"),
            include_bytes!("../tests/fixtures/multi6_24.wav"),
        );
    }

    #[test]
    fn decodes_eight_channels() {
        round_trip(
            include_bytes!("../tests/fixtures/eight.flac"),
            include_bytes!("../tests/fixtures/eight_ref.wav"),
        );
    }

    // A 20-bit STREAMINFO stream (frame code 0 = the stream's depth): an odd depth no encoder
    // here writes, so the fixture is a hand-built verbatim frame (CRC-8/16 and the STREAMINFO
    // MD5 over 3-byte samples computed around it); ffmpeg decodes it as 20-bit too.
    #[test]
    fn decodes_20_bit_streaminfo_depth() {
        let flac = include_bytes!("../tests/fixtures/tone20.flac");
        let (_bits, _channels, expected) = wav_pcm(include_bytes!("../tests/fixtures/tone20_ref.wav"));
        let d = decode(flac).expect("decodes");
        assert_eq!(d.bits_per_sample, 20);
        assert_eq!(d.num_channels(), 1);
        assert_eq!(d.frames(), expected[0].len());
        for i in 0..expected[0].len() {
            assert!((d.channels[0][i] - expected[0][i]).abs() <= 1.0 / (1i64 << 19) as f32, "frame {i}");
        }
    }

    // Reserved frame-header codes are refused (dr_flac's tables): sample-rate code 15 and
    // bits-per-sample codes 3 and 7.
    #[test]
    fn refuses_reserved_frame_header_codes() {
        let full = include_bytes!("../tests/fixtures/tone20.flac");
        let frame = first_frame(full);
        let reseal = |v: &mut Vec<u8>| {
            // the CRC-8 sits after sync(2) blocksize/rate(1) assignment/bps(1) and the coded
            // frame number (1 byte here: 0)
            let crc_at = frame + 5;
            v[crc_at] = crc8(&v[frame..crc_at]);
        };
        // bits-per-sample code 7 (byte 3, bits 3..1)
        let mut v = full.to_vec();
        v[frame + 3] = (v[frame + 3] & 0xF1) | (7 << 1);
        reseal(&mut v);
        assert!(decode(&v).is_none(), "bps code 7 is reserved");
        // sample-rate code 15 (byte 2, low nibble)
        let mut v = full.to_vec();
        v[frame + 2] = (v[frame + 2] & 0xF0) | 15;
        reseal(&mut v);
        assert!(decode(&v).is_none(), "rate code 15 is reserved");
    }

    #[test]
    fn decodes_high_compression_lpc() {
        // compression level 12 picks LPC orders and higher Rice partitions
        round_trip(
            include_bytes!("../tests/fixtures/tone_lpc.flac"),
            include_bytes!("../tests/fixtures/tone.wav"),
        );
    }

    #[test]
    fn refuses_other_files_and_truncated_flac() {
        assert!(!is_flac(b"RIFF\0\0\0\0WAVE"));
        assert!(decode(b"RIFF\0\0\0\0WAVE").is_none());
        assert!(decode(b"fLaC").is_none());
        let full = include_bytes!("../tests/fixtures/tone.flac");
        for cut in [5, 20, 100, full.len() / 2, full.len() - 1] {
            let _ = decode(&full[..cut.min(full.len())]); // never panics
        }
    }

    #[test]
    fn refuses_malformed_metadata() {
        assert!(decode(&[]).is_none());
        assert!(decode(b"fLaC").is_none());
        // a metadata header cut mid-way
        assert!(decode(b"fLaC\x00\x00").is_none());
        // STREAMINFO shorter than 34 bytes
        let mut v = b"fLaC".to_vec();
        v.extend_from_slice(&[0x80, 0x00, 0x00, 16]);
        v.extend_from_slice(&[0u8; 16]);
        assert!(decode(&v).is_none());
        // a metadata block whose length runs past the file
        let mut v = b"fLaC".to_vec();
        v.extend_from_slice(&[0x80, 0xFF, 0xFF, 0xFF]);
        assert!(decode(&v).is_none());
        // an all-zero STREAMINFO: zero block size, zero rate, one-bit samples
        let mut v = b"fLaC".to_vec();
        v.extend_from_slice(&[0x80, 0x00, 0x00, 34]);
        v.extend_from_slice(&[0u8; 34]);
        assert!(decode(&v).is_none());
    }

    /// The first frame's offset: after the metadata blocks.
    fn first_frame(d: &[u8]) -> usize {
        let mut pos = 4usize;
        loop {
            let header = d[pos];
            let last = header & 0x80 != 0;
            let len = ((d[pos + 1] as usize) << 16) | ((d[pos + 2] as usize) << 8) | d[pos + 3] as usize;
            pos += 4 + len;
            if last {
                return pos;
            }
        }
    }

    #[test]
    fn crc_and_md5_failures_are_detected() {
        // the standard check values
        assert_eq!(crc8(b"123456789"), 0xF4);
        assert_eq!(crc16(b"123456789"), 0xFEE8);

        let full = include_bytes!("../tests/fixtures/tone.flac");
        assert!(decode(full).is_some());
        let frame = first_frame(full);
        // a bit flipped inside a frame is caught by its CRC (no full audio comes back)
        let mut caught = 0;
        for off in [3, 4, 8, 20, 40, 80] {
            let mut v = full.to_vec();
            v[frame + off] ^= 0x40;
            match decode(&v) {
                None => caught += 1,
                Some(d) => assert!(d.frames() < decode(full).unwrap().frames()),
            }
        }
        assert!(caught > 0, "a corrupted frame must be refused");
        // the MD5 in STREAMINFO (body offset 18) is checked after all frames decode
        let mut v = full.to_vec();
        v[8 + 18] ^= 0x01;
        assert!(decode(&v).is_none());
    }

    #[test]
    fn survives_mutations() {
        let full = include_bytes!("../tests/fixtures/tone24.flac");
        let mut seed = 123u32;
        for _ in 0..300 {
            let mut v = full.to_vec();
            seed = seed.wrapping_mul(1664525).wrapping_add(1013904223);
            let n = 1 + (seed % 8) as usize;
            for _ in 0..n {
                seed = seed.wrapping_mul(1664525).wrapping_add(1013904223);
                let at = (seed as usize) % v.len();
                seed = seed.wrapping_mul(1664525).wrapping_add(1013904223);
                v[at] = seed as u8;
            }
            let _ = decode(&v); // never panics
        }
    }
}
