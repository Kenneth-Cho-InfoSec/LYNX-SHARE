//! Native Instruments' NCW (Kontakt's lossless compressed WAV) decoder. Port of `src/core/Ncw.{h,cpp}`.
//!
//! NCW is a compression, not a protection: the samples of encrypted Kontakt libraries live in `.nkx` /
//! `.nkc` containers, which this does not open.
//!
//! Layout: a 120-byte header (signature `01 A8 9E D6 31|30 01 00 00`, channels, bits, rate, frames, block
//! table and data offsets), a table of block offsets (one per 512 frames, plus a sentinel), then per block
//! one sub-block per channel (16-byte header: signature `16 0C 9A 3E`, base value, signed width, flags)
//! holding 512 values packed LSB first: deltas (width > 0, the first sample = the base value) or raw
//! samples (width < 0). Flag bit 0: mid / side (left = mid + side, right = mid − side; channel 0's flag
//! decides), bit 1: IEEE floats (deltas on their bit patterns).

/// The fixed header size.
pub const HEADER: usize = 120;
const SUB_HEADER: usize = 16;
const BLOCK: usize = 512;
/// Bounds a malformed header's allocation.
pub const MAX_FRAMES: i64 = 1 << 28;

fn u32le(d: &[u8], at: usize) -> u32 {
    u32::from_le_bytes([d[at], d[at + 1], d[at + 2], d[at + 3]])
}

fn u16le(d: &[u8], at: usize) -> u16 {
    u16::from_le_bytes([d[at], d[at + 1]])
}

/// The header's information.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Info {
    /// 1 or 2.
    pub channels: i32,
    /// 8 / 16 / 24 / 32.
    pub bits: i32,
    /// 32-bit blocks flagged as floats.
    pub is_float: bool,
    pub sample_rate: f64,
    pub frames: i64,
}

/// A decoded file: planar channels in −1 … 1 (or the raw float range for float data).
#[derive(Clone, Debug, Default)]
pub struct Decoded {
    pub info: Info,
    pub channels: Vec<Vec<f32>>,
    pub error: String,
}

/// Whether the bytes start like an NCW file.
pub fn is_ncw(d: &[u8]) -> bool {
    d.len() >= HEADER
        && d[0] == 0x01
        && d[1] == 0xA8
        && d[2] == 0x9E
        && d[3] == 0xD6
        && (d[4] == 0x31 || d[4] == 0x30)
        && d[5] == 0x01
        && d[6] == 0x00
        && d[7] == 0x00
}

fn read_info(d: &[u8], info: &mut Info) -> bool {
    if !is_ncw(d) {
        return false;
    }
    info.channels = u16le(d, 8) as i32;
    info.bits = u16le(d, 10) as i32;
    info.sample_rate = u32le(d, 12) as f64;
    info.frames = u32le(d, 16) as i64;
    (1..=2).contains(&info.channels)
        && matches!(info.bits, 8 | 16 | 24 | 32)
        && (1000.0..=768000.0).contains(&info.sample_rate)
}

/// 512 values of `width` bits, LSB first, sign-extended.
fn unpack(p: &[u8], width: i32, out: &mut [i32; BLOCK]) -> bool {
    let need = width as usize * BLOCK / 8;
    if !(1..=32).contains(&width) || need > p.len() {
        return false;
    }
    let mut acc: u64 = 0;
    let mut have: i32 = 0;
    let mut at = 0usize;
    for value in out.iter_mut() {
        while have < width {
            acc |= (p[at] as u64) << have;
            at += 1;
            have += 8;
        }
        let mask = if width == 32 { 0xFFFF_FFFF } else { (1u64 << width) - 1 };
        let mut v = (acc & mask) as u32;
        if width < 32 && ((v >> (width - 1)) & 1) != 0 {
            v |= !0u32 << width;
        }
        *value = v as i32;
        acc >>= width;
        have -= width;
    }
    true
}

/// The samples as integers (PCM) or float bit patterns, per channel.
fn decode_raw(d: &[u8], info: &mut Info, ch: &mut Vec<Vec<i32>>, max_frames: i64) -> Result<(), String> {
    if !read_info(d, info) {
        return Err("not an NCW file".into());
    }
    if info.frames <= 0 || info.frames > max_frames {
        return Err("unexpected length".into());
    }
    let blocks = ((info.frames + BLOCK as i64 - 1) / BLOCK as i64) as usize;
    let table_at = u32le(d, 0x14) as usize;
    let data_at = u32le(d, 0x18) as usize;
    let data_size = u32le(d, 0x1C) as usize;
    if table_at < HEADER
        || table_at > d.len()
        || (d.len() - table_at) / 4 < blocks + 1
        || data_at > d.len()
        || data_size > d.len() - data_at
    {
        return Err("damaged block table".into());
    }
    // (the frame count is bounded by the file: a block takes at least 16 + 128 bytes per channel, width 2)
    if blocks > data_size / ((SUB_HEADER + 128) * info.channels as usize) + 1 {
        return Err("damaged block table".into());
    }
    ch.clear();
    ch.resize_with(info.channels as usize, || vec![0; info.frames as usize]);

    let mut values = [0i32; BLOCK];
    let mut samples = [[0i32; BLOCK]; 2];
    let mut any_float = false;
    for b in 0..blocks {
        let from = u32le(d, table_at + 4 * b) as usize;
        let to = u32le(d, table_at + 4 * (b + 1)) as usize;
        if from >= to || to > data_size {
            return Err("damaged block table".into());
        }
        let mut at = data_at + from;
        let end = data_at + to;
        let mut mid_side = false;
        for c in 0..info.channels as usize {
            if at + SUB_HEADER > end || u32le(d, at) != 0x3E9A_0C16 {
                return Err("damaged block".into());
            }
            let base = u32le(d, at + 4) as i32;
            let width = u16le(d, at + 8) as i16 as i32;
            let flags = u16le(d, at + 10);
            at += SUB_HEADER;
            if width == 0 || width == 1 || !(-32..=32).contains(&width) {
                return Err("unsupported block width".into());
            }
            let w = width.unsigned_abs() as i32;
            if !unpack(&d[at..end], w, &mut values) {
                return Err("damaged block".into());
            }
            at += w as usize * BLOCK / 8;
            let s = &mut samples[c];
            if width > 0 {
                let mut v = base as u32;
                for (i, value) in values.iter().enumerate() {
                    s[i] = v as i32;
                    v = v.wrapping_add(*value as u32); // (wrapping; the 512th delta is never heard)
                }
            } else {
                s.copy_from_slice(&values);
            }
            if c == 0 {
                mid_side = flags & 1 != 0;
            }
            any_float |= flags & 2 != 0;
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
            return Err("mid / side in a mono file".into());
        }
        let first = b * BLOCK;
        let count = (BLOCK as i64).min(info.frames - first as i64) as usize;
        for c in 0..info.channels as usize {
            ch[c][first..first + count].copy_from_slice(&samples[c][..count]);
        }
    }
    info.is_float = info.bits == 32 && any_float;
    Ok(())
}

/// Decodes a whole file. `max_frames` bounds the allocation (a malformed header cannot ask for more).
pub fn decode_with_limit(d: &[u8], max_frames: i64) -> Decoded {
    let mut out = Decoded::default();
    let mut raw = Vec::new();
    if let Err(error) = decode_raw(d, &mut out.info, &mut raw, max_frames) {
        out.error = error;
        return out;
    }
    let scale = if out.info.is_float {
        1.0
    } else {
        1.0 / (1u32 << (out.info.bits - 1)) as f64
    };
    for c in raw {
        out.channels.push(
            c.into_iter()
                .map(|v| {
                    if out.info.is_float {
                        f32::from_bits(v as u32)
                    } else {
                        (v as f64 * scale) as f32
                    }
                })
                .collect(),
        );
    }
    out
}

/// Decodes a whole file; the channels are empty on failure and `error` says why.
pub fn decode(d: &[u8]) -> Decoded {
    decode_with_limit(d, MAX_FRAMES)
}

/// The file as a WAV (16 / 24-bit PCM as in the file, 32-bit floats for float files): what the importer
/// stores. Empty on failure, with the reason in `error`.
pub fn to_wav(d: &[u8], error: &mut String) -> Vec<u8> {
    let mut info = Info::default();
    let mut raw = Vec::new();
    if let Err(e) = decode_raw(d, &mut info, &mut raw, MAX_FRAMES) {
        *error = e;
        return Vec::new();
    }
    let bytes = info.bits as usize / 8;
    let frames = info.frames as usize;
    let mut pcm = vec![0u8; frames * info.channels as usize * bytes];
    let mut p = 0usize;
    for i in 0..frames {
        for c in 0..info.channels as usize {
            let mut v = raw[c][i] as u32;
            if info.bits == 8 {
                v = v.wrapping_add(0x80); // (WAV's 8-bit samples are unsigned)
            }
            for k in 0..bytes {
                pcm[p] = (v >> (8 * k)) as u8;
                p += 1;
            }
        }
    }
    wav_file(&pcm, info.channels as usize, if info.is_float { -32 } else { info.bits }, info.sample_rate)
}

/// A 16- / 24-bit PCM or 32-bit float WAV of interleaved frames (`bits` 8, 16, 24, 32 = PCM, -32 = float).
/// Port of `msimport::wavFile` for the no-loop, no-root case NCW's `toWav` uses.
fn wav_file(data: &[u8], channels: usize, bits: i32, rate: f64) -> Vec<u8> {
    let is_float = bits == -32;
    let bytes_per_sample = (if is_float { 32 } else { bits }) as usize / 8;
    if !(1..=8).contains(&channels)
        || !(1..=4).contains(&bytes_per_sample)
        || !(1000.0..=768000.0).contains(&rate)
    {
        return Vec::new();
    }
    let block = channels * bytes_per_sample;
    let bytes = data.len() - data.len() % block;
    if bytes > 0xFFFF_FF00 - 200 {
        return Vec::new();
    }
    let r = rate.round() as u32;
    let mut out = Vec::with_capacity(44 + bytes + 1);
    out.extend_from_slice(b"RIFF");
    out.extend_from_slice(&0u32.to_le_bytes());
    out.extend_from_slice(b"WAVEfmt ");
    out.extend_from_slice(&16u32.to_le_bytes());
    out.extend_from_slice(&(if is_float { 3u16 } else { 1 }).to_le_bytes());
    out.extend_from_slice(&(channels as u16).to_le_bytes());
    out.extend_from_slice(&r.to_le_bytes());
    out.extend_from_slice(&(r * block as u32).to_le_bytes());
    out.extend_from_slice(&(block as u16).to_le_bytes());
    out.extend_from_slice(&((bytes_per_sample * 8) as u16).to_le_bytes());
    out.extend_from_slice(b"data");
    out.extend_from_slice(&(bytes as u32).to_le_bytes());
    out.extend_from_slice(&data[..bytes]);
    if bytes & 1 != 0 {
        out.push(0);
    }
    let total = (out.len() - 8) as u32;
    out[4..8].copy_from_slice(&total.to_le_bytes());
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    struct Bytes(Vec<u8>);

    impl Bytes {
        fn new() -> Self {
            Self(Vec::new())
        }
        fn u8(&mut self, v: u32) {
            self.0.push(v as u8);
        }
        fn u16(&mut self, v: u32) {
            self.u8(v & 0xFF);
            self.u8((v >> 8) & 0xFF);
        }
        fn u32(&mut self, v: u32) {
            for k in 0..4 {
                self.u8((v >> (8 * k)) & 0xFF);
            }
        }
        fn add(&mut self, v: &[u8]) {
            self.0.extend_from_slice(v);
        }
    }

    fn lcg(seed: &mut u32) -> u32 {
        *seed = seed.wrapping_mul(1664525).wrapping_add(1013904223);
        *seed
    }

    /// Test-only NCW writer: delta blocks at the narrowest width ≥ 2, raw blocks when that reaches the
    /// depth, optional mid / side. Port of `formats190ii::ncwFile`.
    fn ncw_file(ch: &[Vec<i32>], bits: i32, is_float: bool, mid_side: bool) -> Vec<u8> {
        let channels = ch.len();
        let frames = ch[0].len();
        let blocks = (frames + 511) / 512;
        let pack = |o: &mut Bytes, v: &[i32], w: i32| {
            let mut acc: u64 = 0;
            let mut have = 0;
            for &x in v.iter().take(512) {
                let mask = if w == 32 { 0xFFFF_FFFFu64 } else { (1u64 << w) - 1 };
                acc |= ((x as u32 as u64) & mask) << have;
                have += w;
                while have >= 8 {
                    o.u8((acc & 0xFF) as u32);
                    acc >>= 8;
                    have -= 8;
                }
            }
        };
        let mut data = Bytes::new();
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
                    s[0][i] = ((l as i64 + r as i64) / 2) as i32;
                    s[1][i] = ((l as i64 - r as i64) / 2) as i32;
                }
            }
            for sc in &s {
                let mut d = [0i32; 512];
                let mut w = 2;
                for i in 0..511 {
                    d[i] = sc[i + 1].wrapping_sub(sc[i]);
                    while w < 32 && ((d[i] as i64) < -(1i64 << (w - 1)) || (d[i] as i64) >= (1i64 << (w - 1))) {
                        w += 1;
                    }
                }
                d[511] = 0;
                let raw = w >= bits;
                data.u32(0x3E9A0C16);
                data.u32(sc[0] as u32);
                data.u16(((if raw { -bits } else { w }) as i16) as u16 as u32);
                data.u16(((is_float as u32) << 1) | mid_side as u32);
                data.u32(0);
                pack(&mut data, if raw { sc } else { &d }, if raw { bits } else { w });
            }
        }
        table.push(data.0.len() as u32);
        let mut f = Bytes::new();
        for x in [0x01u32, 0xA8, 0x9E, 0xD6, 0x31, 0x01, 0x00, 0x00] {
            f.u8(x);
        }
        f.u16(channels as u32);
        f.u16(bits as u32);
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
        f.add(&data.0);
        f.0
    }

    #[test]
    fn ncw_decodes_delta_raw_midside_float() {
        let mut l = vec![0i32; 1300];
        let mut r = vec![0i32; 1300];
        for i in 0..l.len() {
            l[i] = ((i as f64 * 0.01).sin() * 30000.0) as i32 & !1;
            r[i] = ((i as f64 * 0.013).cos() * 20000.0) as i32 & !1;
        }
        let mut seed = 7u32;
        let noise: Vec<i32> = (0..600).map(|_| (lcg(&mut seed) & 0xFFFF) as i32 - 32768).collect();
        let loud: Vec<i32> = (0..700).map(|i| ((i as f64 * 0.02).sin() * 8_000_000.0) as i32).collect();

        // 16-bit stereo, direct and mid / side
        for ms in [false, true] {
            let f = ncw_file(&[l.clone(), r.clone()], 16, false, ms);
            let d = decode(&f);
            assert!(is_ncw(&f) && d.error.is_empty(), "{}", d.error);
            assert_eq!((d.info.channels, d.info.bits, d.info.frames, d.info.sample_rate), (2, 16, 1300, 48000.0));
            assert_eq!(d.channels.len(), 2);
            for i in 0..l.len() {
                assert_eq!(d.channels[0][i], l[i] as f32 / 32768.0);
                assert_eq!(d.channels[1][i], r[i] as f32 / 32768.0);
            }
        }
        // raw 16-bit blocks
        {
            let f = ncw_file(&[noise.clone()], 16, false, false);
            let d = decode(&f);
            assert!(d.error.is_empty());
            assert_eq!(d.channels.len(), 1);
            for i in 0..noise.len() {
                assert_eq!(d.channels[0][i], noise[i] as f32 / 32768.0);
            }
            let mut error = String::new();
            let w = to_wav(&f, &mut error);
            assert!(error.is_empty());
            assert_eq!(w.len(), 44 + 2 * noise.len());
            assert_eq!(&w[8..12], b"WAVE");
            assert_eq!(i16::from_le_bytes([w[44], w[45]]), noise[0] as i16);
        }
        // 24-bit
        {
            let f = ncw_file(&[loud.clone()], 24, false, false);
            let d = decode(&f);
            assert!(d.error.is_empty() && d.info.bits == 24);
            assert!((d.channels[0][100] - (loud[100] as f64 / 8388608.0) as f32).abs() < 1e-7);
        }
        // 32-bit floats: deltas on the bit patterns
        {
            let bits_of: Vec<i32> = (0..600)
                .map(|i| (((i as f64 * 0.03).sin() * 0.5) as f32).to_bits() as i32)
                .collect();
            let f = ncw_file(&[bits_of], 32, true, false);
            let d = decode(&f);
            assert!(d.error.is_empty() && d.info.is_float);
            assert_eq!(d.channels.len(), 1);
            assert_eq!(d.channels[0][123], ((123.0f64 * 0.03).sin() as f32) * 0.5);
        }
        // widths 0 / 1 are refused (no decoder exists for them)
        {
            let mut f = ncw_file(&[l], 16, false, false);
            let sub = 120 + 4 * 4; // first sub-block (3 blocks + sentinel)
            f[sub + 8] = 1;
            f[sub + 9] = 0;
            assert!(!decode(&f).error.is_empty());
        }
        // a header asking for a huge sample count is refused before any allocation
        {
            let mut huge = ncw_file(&[vec![0i32; 100]], 16, false, false);
            huge[16] = 0xFF;
            huge[17] = 0xFF;
            huge[18] = 0xFF;
            huge[19] = 0x7F;
            assert!(!decode(&huge).error.is_empty());
        }
    }

    // Ncw.cpp's guards: mid / side in a mono file, a block table that does not move
    // forward, a wrong sub-block signature, and the 8-bit WAV output (unsigned bytes).
    #[test]
    fn ncw_refuses_bad_shapes_and_writes_8_bit_wav() {
        let tone: Vec<i32> = (0..700).map(|i| ((i as f64 * 0.02).sin() * 100.0) as i32).collect();
        let other: Vec<i32> = (0..700).map(|i| ((i as f64 * 0.03).cos() * 100.0) as i32).collect();

        // mid / side flagged in a file whose header says one channel
        let mut mono_ms = ncw_file(&[tone.clone(), other.clone()], 16, false, true);
        mono_ms[8..10].copy_from_slice(&1u16.to_le_bytes());
        let d = decode(&mono_ms);
        assert!(d.error.contains("mid / side in a mono file"), "{}", d.error);

        // a block whose end is not after its start
        let mut flat = ncw_file(&[tone.clone()], 16, false, false);
        let first = [flat[120], flat[121], flat[122], flat[123]];
        flat[124..128].copy_from_slice(&first);
        assert!(decode(&flat).error.contains("damaged block table"));

        // the first sub-block's signature
        let mut bad_sig = ncw_file(&[tone.clone()], 16, false, false);
        let data_at = u32::from_le_bytes([bad_sig[0x18], bad_sig[0x19], bad_sig[0x1A], bad_sig[0x1B]]) as usize;
        bad_sig[data_at..data_at + 4].fill(0);
        assert!(decode(&bad_sig).error.contains("damaged block"));

        // 8-bit: the samples scale by 1/128 and the WAV bytes are unsigned (v + 0x80)
        let eight = ncw_file(&[vec![0, 1, -1, 127, -128]], 8, false, false);
        let d = decode(&eight);
        assert!(d.error.is_empty(), "{}", d.error);
        assert_eq!(d.channels[0], vec![0.0, 1.0 / 128.0, -1.0 / 128.0, 127.0 / 128.0, -1.0]);
        let mut error = String::new();
        let w = to_wav(&eight, &mut error);
        assert!(error.is_empty());
        assert_eq!(w.len(), 44 + 5 + 1); // the odd data chunk's pad byte
        assert_eq!(&w[44..49], &[0x80, 0x81, 0x7F, 0xFF, 0x00]);
        assert_eq!(w[49], 0);

        // the WAV writer reports the decode error instead of writing a file
        let mut error = String::new();
        assert!(to_wav(&bad_sig, &mut error).is_empty());
        assert!(!error.is_empty());
    }

    #[test]
    fn ncw_survives_mutations() {
        let tone: Vec<i32> = (0..3000).map(|i| ((i as f64 * 0.05).sin() * 20000.0) as i32).collect();
        let ncw = ncw_file(&[tone.clone(), tone], 16, false, false);
        let mut seed = 99u32;
        for _ in 0..500 {
            let mut v = ncw.clone();
            match lcg(&mut seed) % 3 {
                0 if !v.is_empty() => v.truncate((lcg(&mut seed) as usize) % v.len()),
                _ => {
                    let n = 1 + (lcg(&mut seed) % 8) as usize;
                    for _ in 0..n {
                        if v.is_empty() {
                            break;
                        }
                        let at = (lcg(&mut seed) as usize) % v.len();
                        v[at] = lcg(&mut seed) as u8;
                    }
                }
            }
            let d = decode(&v);
            if d.error.is_empty() {
                assert_eq!(d.channels.len(), 2);
                assert!(d.channels[0].len() <= 3000);
            }
            let mut error = String::new();
            let _ = to_wav(&v, &mut error);
        }
    }
}
