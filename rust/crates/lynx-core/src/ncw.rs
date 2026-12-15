//! Native Instruments' NCW (Kontakt's lossless compressed WAV) decoder (round 190ii, issue
//! #149): a 120-byte header, a block-offset table and per block one sub-block per channel
//! holding 512 values packed LSB first, as deltas or raw samples, optionally mid / side and IEEE
//! float. Port of `core/Ncw.{h,cpp}` (its `toWav` writer belongs to the sampler import).

pub const HEADER: usize = 120;
const SUB_HEADER: usize = 16;
const BLOCK: usize = 512;
const SUB_SIGNATURE: u32 = 0x3E9A_0C16;
const SIGNATURE: [u8; 8] = [0x01, 0xA8, 0x9E, 0xD6, 0x31, 0x01, 0x00, 0x00];

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Info {
    pub channels: i32,
    pub bits: i32, // bits 8 / 16 / 24 / 32
    pub is_float: bool,
    pub sample_rate: f64,
    pub frames: i64,
}

#[derive(Clone, Debug, Default)]
pub struct Decoded {
    pub info: Info,
    pub channels: Vec<Vec<f32>>, // planar, -1 .. 1
    pub error: String,
}

fn u32_at(d: &[u8], at: usize) -> u32 {
    u32::from_le_bytes([d[at], d[at + 1], d[at + 2], d[at + 3]])
}

fn u16_at(d: &[u8], at: usize) -> u16 {
    u16::from_le_bytes([d[at], d[at + 1]])
}

pub fn is_ncw(d: &[u8]) -> bool {
    d.len() >= HEADER
        && d[..4] == SIGNATURE[..4]
        && (d[4] == 0x31 || d[4] == 0x30)
        && d[5..8] == SIGNATURE[5..8]
}

fn read_info(d: &[u8], info: &mut Info) -> bool {
    if !is_ncw(d) {
        return false;
    }
    info.channels = u16_at(d, 8) as i32;
    info.bits = u16_at(d, 10) as i32;
    info.sample_rate = u32_at(d, 12) as f64;
    info.frames = u32_at(d, 16) as i64;
    (1..=2).contains(&info.channels)
        && matches!(info.bits, 8 | 16 | 24 | 32)
        && (1000.0..=768000.0).contains(&info.sample_rate)
}

// 512 values of `width` bits, LSB first, sign-extended.
fn unpack(p: &[u8], avail: usize, width: i32, out: &mut [i32; BLOCK]) -> bool {
    let need = width as usize * BLOCK / 8;
    if width < 1 || width > 32 || need > avail {
        return false;
    }
    let mut acc: u64 = 0;
    let mut have = 0;
    let mut at = 0;
    for slot in out.iter_mut() {
        while have < width {
            acc |= (p[at] as u64) << have;
            at += 1;
            have += 8;
        }
        let mut v = (acc & if width == 32 { 0xFFFF_FFFF } else { (1u64 << width) - 1 }) as u32;
        if width < 32 && (v >> (width - 1)) & 1 == 1 {
            v |= !0u32 << width;
        }
        *slot = v as i32;
        acc >>= width;
        have -= width;
    }
    true
}

// The samples as integers (PCM) or float bit patterns, per channel.
fn decode_raw(d: &[u8], info: &mut Info, ch: &mut Vec<Vec<i32>>, error: &mut String, max_frames: i64) -> bool {
    if !read_info(d, info) {
        *error = "not an NCW file".to_string();
        return false;
    }
    if info.frames <= 0 || info.frames > max_frames {
        *error = "unexpected length".to_string();
        return false;
    }
    let n = d.len();
    let blocks = ((info.frames + BLOCK as i64 - 1) / BLOCK as i64) as usize;
    let table_at = u32_at(d, 0x14) as usize;
    let data_at = u32_at(d, 0x18) as usize;
    let data_size = u32_at(d, 0x1C) as usize;
    if table_at < HEADER
        || table_at > n
        || (n - table_at) / 4 < blocks + 1
        || data_at > n
        || data_size > n - data_at
    {
        *error = "damaged block table".to_string();
        return false;
    }
    // (the frame count is bounded by the file: a block takes at least 16 + 128 bytes per channel, width 2)
    if blocks > data_size / ((SUB_HEADER + 128) * info.channels as usize) + 1 {
        *error = "damaged block table".to_string();
        return false;
    }
    *ch = vec![vec![0i32; info.frames as usize]; info.channels as usize];
    let mut values = [0i32; BLOCK];
    let mut samples = [[0i32; BLOCK]; 2];
    let mut any_float = false;
    for b in 0..blocks {
        let from = u32_at(d, table_at + 4 * b) as usize;
        let to = u32_at(d, table_at + 4 * (b + 1)) as usize;
        if from >= to || to > data_size {
            *error = "damaged block table".to_string();
            return false;
        }
        let mut at = data_at + from;
        let end = data_at + to;
        let mut mid_side = false;
        for c in 0..info.channels as usize {
            if at + SUB_HEADER > end || u32_at(d, at) != SUB_SIGNATURE {
                *error = "damaged block".to_string();
                return false;
            }
            let base = u32_at(d, at + 4) as i32;
            let width = u16_at(d, at + 8) as i16 as i32;
            let flags = u16_at(d, at + 10);
            at += SUB_HEADER;
            if width == 0 || width == 1 || width < -32 || width > 32 {
                *error = "unsupported block width".to_string();
                return false;
            }
            let w = width.unsigned_abs() as i32;
            if !unpack(&d[at..], end - at, w, &mut values) {
                *error = "damaged block".to_string();
                return false;
            }
            at += w as usize * BLOCK / 8;
            let s = &mut samples[c];
            if width > 0 {
                let mut v = base as u32;
                for (slot, &delta) in s.iter_mut().zip(values.iter()) {
                    *slot = v as i32;
                    v = v.wrapping_add(delta as u32); // (the 512th delta is never heard)
                }
            } else {
                s.copy_from_slice(&values);
            }
            if c == 0 {
                mid_side = flags & 1 != 0;
            }
            any_float = any_float || flags & 2 != 0;
        }
        if mid_side && info.channels == 2 {
            let is_float = info.bits == 32 && any_float;
            for i in 0..BLOCK {
                if is_float {
                    let m = f32::from_bits(samples[0][i] as u32);
                    let sd = f32::from_bits(samples[1][i] as u32);
                    samples[0][i] = (m + sd).to_bits() as i32;
                    samples[1][i] = (m - sd).to_bits() as i32;
                } else {
                    let m = samples[0][i] as u32;
                    let sd = samples[1][i] as u32;
                    samples[0][i] = m.wrapping_add(sd) as i32;
                    samples[1][i] = m.wrapping_sub(sd) as i32;
                }
            }
        } else if mid_side {
            *error = "mid / side in a mono file".to_string();
            return false;
        }
        let first = b * BLOCK;
        let count = BLOCK.min((info.frames - first as i64) as usize);
        for c in 0..info.channels as usize {
            ch[c][first..first + count].copy_from_slice(&samples[c][..count]);
        }
    }
    info.is_float = info.bits == 32 && any_float;
    true
}

// Decodes a whole file; `max_frames` bounds the allocation (a malformed header cannot ask for more).
pub fn decode(data: &[u8], out: &mut Decoded, max_frames: i64) -> bool {
    let mut raw: Vec<Vec<i32>> = Vec::new();
    out.channels.clear();
    if !decode_raw(data, &mut out.info, &mut raw, &mut out.error, max_frames) {
        return false;
    }
    let scale = if out.info.is_float { 1.0 } else { 1.0 / (1u64 << (out.info.bits - 1)) as f64 };
    for c in raw {
        let mut v: Vec<f32> = Vec::with_capacity(c.len());
        for &x in &c {
            if out.info.is_float {
                v.push(f32::from_bits(x as u32));
            } else {
                v.push((x as f64 * scale) as f32);
            }
        }
        out.channels.push(v);
    }
    true
}

#[cfg(test)]
mod tests {
    use super::*;

    // The test writer of Formats190iiTests.inc: delta blocks at the narrowest width >= 2, raw
    // blocks when that reaches the depth, optional mid / side.
    #[derive(Default)]
    struct Bytes(Vec<u8>);

    impl Bytes {
        fn u8(&mut self, v: u8) {
            self.0.push(v);
        }
        fn u16(&mut self, v: u16) {
            self.u8(v as u8);
            self.u8((v >> 8) as u8);
        }
        fn u32(&mut self, v: u32) {
            for k in 0..4 {
                self.u8(((v >> (8 * k)) & 0xFF) as u8);
            }
        }
    }

    fn ncw_file(ch: &[Vec<i32>], bits: i32, is_float: bool, mid_side: bool) -> Vec<u8> {
        let channels = ch.len();
        let frames = ch[0].len();
        let blocks = (frames + 511) / 512;
        let pack = |o: &mut Bytes, v: &[i32], w: i32| {
            let mut acc: u64 = 0;
            let mut have = 0;
            for &x in v.iter().take(512) {
                acc |= ((x as u32 as u64) & if w == 32 { 0xFFFF_FFFF } else { (1u64 << w) - 1 }) << have;
                have += w;
                while have >= 8 {
                    o.u8((acc & 0xFF) as u8);
                    acc >>= 8;
                    have -= 8;
                }
            }
        };
        let mut data = Bytes::default();
        let mut table: Vec<u32> = Vec::new();
        for b in 0..blocks {
            table.push(data.0.len() as u32);
            let mut s = vec![vec![0i32; 512]; channels];
            for c in 0..channels {
                for i in 0..512 {
                    let k = (frames - 1).min(b * 512 + i);
                    s[c][i] = ch[c][k];
                }
            }
            if mid_side {
                for i in 0..512 {
                    let (l, r) = (s[0][i], s[1][i]);
                    s[0][i] = (l.wrapping_add(r)) / 2;
                    s[1][i] = (l.wrapping_sub(r)) / 2;
                }
            }
            for v in &s {
                let mut d = [0i32; 512];
                let mut w = 2;
                for i in 0..511 {
                    d[i] = (v[i + 1] as u32).wrapping_sub(v[i] as u32) as i32;
                    while w < 32 && ((d[i] as i64) < -(1i64 << (w - 1)) || (d[i] as i64) >= (1i64 << (w - 1))) {
                        w += 1;
                    }
                }
                d[511] = 0;
                let raw = w >= bits;
                data.u32(SUB_SIGNATURE);
                data.u32(v[0] as u32);
                data.u16((if raw { -bits } else { w }) as i16 as u16);
                data.u16(((is_float as u16) << 1) | mid_side as u16);
                data.u32(0);
                if raw {
                    pack(&mut data, v, bits);
                } else {
                    pack(&mut data, &d, w);
                }
            }
        }
        table.push(data.0.len() as u32);
        let mut f = Bytes::default();
        for x in SIGNATURE {
            f.u8(x);
        }
        f.u16(channels as u16);
        f.u16(bits as u16);
        f.u32(48000);
        f.u32(frames as u32);
        f.u32(120);
        f.u32(120 + 4 * table.len() as u32);
        f.u32(data.0.len() as u32);
        f.u32(is_float as u32);
        while f.0.len() < 120 {
            f.u8(0);
        }
        for t in table {
            f.u32(t);
        }
        f.0.extend_from_slice(&data.0);
        f.0
    }

    fn lcg(s: &mut u32) -> u32 {
        *s = s.wrapping_mul(1664525).wrapping_add(1013904223);
        *s >> 8
    }

    // formats190ii_ncw_decodes_delta_raw_midside_float (the decode lines; the WAV writer is another slice)
    #[test]
    fn ncw_decodes_delta_raw_midside_float() {
        let mut l = vec![0i32; 1300];
        let mut r = vec![0i32; 1300];
        let mut loud = vec![0i32; 700];
        let mut noise = vec![0i32; 600];
        let mut s: u32 = 7;
        for i in 0..l.len() {
            l[i] = ((i as f64 * 0.01).sin() * 30000.0) as i32 & !1; // (even sums: lossless mid / side)
            r[i] = ((i as f64 * 0.013).cos() * 20000.0) as i32 & !1;
        }
        for v in &mut noise {
            // full-scale noise: raw blocks
            *v = (lcg(&mut s) & 0xFFFF) as i32 - 32768;
        }
        for i in 0..loud.len() {
            loud[i] = ((i as f64 * 0.02).sin() * 8_000_000.0) as i32;
        }
        // 16-bit stereo, direct and mid / side
        for ms in [false, true] {
            let f = ncw_file(&[l.clone(), r.clone()], 16, false, ms);
            let mut d = Decoded::default();
            assert!(is_ncw(&f) && decode(&f, &mut d, 1 << 28));
            assert!(d.info.channels == 2 && d.info.bits == 16 && d.info.frames == 1300 && d.info.sample_rate == 48000.0);
            let mut same = d.channels.len() == 2;
            for i in 0..l.len() {
                if !same {
                    break;
                }
                same = d.channels[0][i] == l[i] as f32 / 32768.0 && d.channels[1][i] == r[i] as f32 / 32768.0;
            }
            assert!(same);
        }
        // raw 16-bit blocks
        {
            let f = ncw_file(&[noise.clone()], 16, false, false);
            let mut d = Decoded::default();
            assert!(decode(&f, &mut d, 1 << 28) && d.channels.len() == 1);
            let mut same = true;
            for i in 0..noise.len() {
                if !same {
                    break;
                }
                same = d.channels[0][i] == noise[i] as f32 / 32768.0;
            }
            assert!(same);
        }
        // 24-bit
        {
            let f = ncw_file(&[loud.clone()], 24, false, false);
            let mut d = Decoded::default();
            assert!(decode(&f, &mut d, 1 << 28) && d.info.bits == 24);
            assert!(d.channels.len() == 1 && (d.channels[0][100] - (loud[100] as f64 / 8388608.0) as f32).abs() < 1e-7);
        }
        // 32-bit floats: deltas on the bit patterns
        {
            let mut bits_of = vec![0i32; 600];
            for i in 0..bits_of.len() {
                let v = (i as f64 * 0.03).sin() as f32 * 0.5;
                bits_of[i] = v.to_bits() as i32;
            }
            let f = ncw_file(&[bits_of], 32, true, false);
            let mut d = Decoded::default();
            assert!(decode(&f, &mut d, 1 << 28) && d.info.is_float);
            assert!(d.channels.len() == 1 && d.channels[0][123] == (123.0f64 * 0.03).sin() as f32 * 0.5);
        }
        // widths 0 / 1 are refused (no decoder exists for them)
        {
            let mut f = ncw_file(&[l.clone()], 16, false, false);
            let sub = 120 + 4 * 4; // first sub-block (3 blocks + sentinel)
            f[sub + 8] = 1;
            f[sub + 9] = 0;
            let mut d = Decoded::default();
            assert!(!decode(&f, &mut d, 1 << 28));
        }
        // a header asking for a huge sample count is refused before any allocation
        {
            let mut huge = ncw_file(&[vec![0i32; 3000], vec![0i32; 3000]], 16, false, false);
            huge[16] = 0xFF;
            huge[17] = 0xFF;
            huge[18] = 0xFF;
            huge[19] = 0x7F;
            let mut d = Decoded::default();
            assert!(!decode(&huge, &mut d, 1 << 28));
        }
    }
}
