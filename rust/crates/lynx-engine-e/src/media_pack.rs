//! LYNX media pack (`engine/MediaPack.{h,cpp}`): lossless transport for PCM WAV media.
//!
//! Container: `"LYNXFLC1" + total(i64) + header_size(i64) + trailer_size(i64) + channels(i32)
//! + bits(i32) + frames(i64) + WAV header bytes + WAV trailer bytes + FLAC bytes`.
//! `unpack` decodes the FLAC and writes samples back into the original WAV layout, byte for byte.
//!
//! `pack_bytes` / `pack_file` are the C++ `pack`: the samples are FLAC-encoded (the encoder
//! below: fixed predictors of orders 0-4 with a searched Rice parameter, or a verbatim subframe
//! when smaller; independent channels, one Rice partition, no LPC and no stereo decorrelation,
//! so packs are larger than libFLAC level 5 but still lossless), the container is assembled, and
//! the pack is kept only when at least 10% smaller and unpacking to the exact original bytes.

use std::io;
use std::path::Path;

const MAGIC: &[u8; 8] = b"LYNXFLC1";
const MAX_SIZE: i64 = 4 << 30; // 4 GiB

/// The smallest file worth packing (`minimumSize` in MediaPack.h). Applied by [`pack_file`].
pub const MINIMUM_SIZE: i64 = 256 * 1024;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Layout {
    pub data_start: usize,
    pub data_size: usize,
    pub channels: u16,
    pub bits: u16,
    pub sample_rate: u32,
}

fn le16(d: &[u8]) -> u16 {
    u16::from_le_bytes([d[0], d[1]])
}
fn le32(d: &[u8]) -> u32 {
    u32::from_le_bytes([d[0], d[1], d[2], d[3]])
}
fn le32_at(d: &[u8], at: usize) -> Option<u32> {
    d.get(at..at + 4).map(|s| le32(s))
}

/// Where a PCM WAV's samples are (integer 16/24-bit, 1..8 channels: what FLAC holds exactly).
pub fn layout_of(bytes: &[u8]) -> Option<Layout> {
    if bytes.len() < 44 || &bytes[0..4] != b"RIFF" || &bytes[8..12] != b"WAVE" {
        return None;
    }
    let mut have_fmt = false;
    let mut out = Layout { data_start: 0, data_size: 0, channels: 0, bits: 0, sample_rate: 0 };
    let mut at: usize = 12;
    while at + 8 <= bytes.len() {
        let chunk_size = le32_at(bytes, at + 4)? as usize;
        let body = at + 8;
        if body.checked_add(chunk_size)? > bytes.len() {
            return None;
        }
        if &bytes[at..at + 4] == b"fmt " && chunk_size >= 16 {
            let mut tag = le16(&bytes[body..body + 2]);
            out.channels = le16(&bytes[body + 2..body + 4]);
            out.sample_rate = le32(&bytes[body + 4..body + 8]);
            out.bits = le16(&bytes[body + 14..body + 16]);
            if tag == 0xFFFE && chunk_size >= 40 {
                // WAVE_FORMAT_EXTENSIBLE: the sub-format's first two bytes
                tag = le16(&bytes[body + 24..body + 26]);
            }
            if tag != 1
                || (out.bits != 16 && out.bits != 24)
                || !(1..=8).contains(&out.channels)
                || !(1000..=655_350).contains(&out.sample_rate)
            {
                return None;
            }
            have_fmt = true;
        } else if &bytes[at..at + 4] == b"data" {
            if !have_fmt {
                return None;
            }
            out.data_start = body;
            out.data_size = chunk_size;
            let frame_bytes = out.channels as usize * (out.bits as usize / 8);
            return (chunk_size > 0 && frame_bytes > 0 && chunk_size % frame_bytes == 0)
                .then_some(out);
        }
        let padded = chunk_size + (chunk_size & 1);
        at = body.checked_add(padded)?;
    }
    None
}

/// Whether the bytes start like a pack.
pub fn is_pack(bytes: &[u8]) -> bool {
    bytes.len() >= 8 && &bytes[..8] == MAGIC
}

fn read_i64_le(d: &[u8], at: usize) -> Option<i64> {
    d.get(at..at + 8).map(|s| i64::from_le_bytes(s.try_into().unwrap()))
}
fn read_i32_le(d: &[u8], at: usize) -> Option<i32> {
    d.get(at..at + 4).map(|s| i32::from_le_bytes(s.try_into().unwrap()))
}

/// Write decoded native-range integer samples into a PCM WAV data region.
/// (C++ stores samples top-bit-aligned in i32; writing those down-shifts back to the same LE bytes.
/// Our FLAC decoder returns native-range i32, so we write the native value directly.)
fn write_samples(data: &mut [u8], frames: usize, l: &Layout, channels: &[Vec<i32>], from: usize) {
    let bytes_per = (l.bits / 8) as usize;
    let chs = l.channels as usize;
    for f in 0..frames {
        for c in 0..chs {
            let v = channels.get(c).and_then(|ch| ch.get(f)).copied().unwrap_or(0);
            let idx = ((from + f) * chs + c) * bytes_per;
            let b = v.to_le_bytes();
            data[idx..idx + bytes_per].copy_from_slice(&b[..bytes_per]);
        }
    }
}

/// Decode a pack into the original WAV bytes. `None` when not a pack, damaged, or FLAC doesn't match.
pub fn unpack(pack: &[u8]) -> Option<Vec<u8>> {
    if !is_pack(pack) || pack.len() < 8 + 8 * 4 + 4 + 4 {
        return None;
    }
    let total = read_i64_le(pack, 8)?;
    let header_size = read_i64_le(pack, 16)?;
    let trailer_size = read_i64_le(pack, 24)?;
    let channels = read_i32_le(pack, 32)?;
    let bits = read_i32_le(pack, 36)?;
    let frames = read_i64_le(pack, 40)?;
    if total <= 0
        || total > MAX_SIZE
        || header_size < 0
        || trailer_size < 0
        || frames <= 0
        || (bits != 16 && bits != 24)
        || !(1..=8).contains(&channels)
    {
        return None;
    }
    let (total, header_size, trailer_size, frames) =
        (total as usize, header_size as usize, trailer_size as usize, frames as usize);
    let bytes_per = (bits as usize) / 8;
    let data_size = frames.checked_mul(channels as usize)?.checked_mul(bytes_per)?;
    if header_size.checked_add(data_size)?.checked_add(trailer_size)? != total {
        return None;
    }
    let header_end: usize = 8 + 8 * 4 + 4 + 4; // 52
    if header_end.checked_add(header_size)?.checked_add(trailer_size)? > pack.len() {
        return None;
    }
    let mut out = vec![0u8; total];
    out[..header_size].copy_from_slice(&pack[header_end..header_end + header_size]);
    let trailer_src = header_end + header_size;
    out[header_size + data_size..total]
        .copy_from_slice(&pack[trailer_src..trailer_src + trailer_size]);

    let flac_at = trailer_src + trailer_size;
    let flac_bytes = &pack[flac_at..];
    let decoded = lynx_codecs::flac::decode(flac_bytes)?;
    if decoded.channels != channels as usize
        || decoded.bits_per_sample != bits as u32
        || decoded.samples.first().map(|c| c.len()).unwrap_or(0) != frames
    {
        return None;
    }
    // verify all channels same length
    if decoded.samples.iter().any(|c| c.len() != frames) {
        return None;
    }
    let l = Layout {
        data_start: header_size,
        data_size,
        channels: channels as u16,
        bits: bits as u16,
        sample_rate: decoded.sample_rate,
    };
    write_samples(&mut out[header_size..header_size + data_size], frames, &l, &decoded.samples, 0);
    Some(out)
}

/// Convenience: read a file and unpack it.
pub fn unpack_file(path: &std::path::Path) -> io::Result<Option<Vec<u8>>> {
    let bytes = std::fs::read(path)?;
    Ok(unpack(&bytes))
}

/// The samples of a PCM WAV as native-range ints, deinterleaved (the C++ `readSamples` stores
/// them top-bit-aligned for JUCE's writer; a native value is what FLAC holds).
fn read_samples(wav: &[u8], l: &Layout) -> Vec<Vec<i32>> {
    let bytes_per = (l.bits / 8) as usize;
    let channels = l.channels as usize;
    let frames = l.data_size / (channels * bytes_per);
    let mut out = vec![vec![0i32; frames]; channels];
    let data = &wav[l.data_start..l.data_start + l.data_size];
    for f in 0..frames {
        for c in 0..channels {
            let p = &data[(f * channels + c) * bytes_per..][..bytes_per];
            out[c][f] = match bytes_per {
                2 => i16::from_le_bytes([p[0], p[1]]) as i32,
                _ => {
                    let v = p[0] as i32 | (p[1] as i32) << 8 | (p[2] as i32) << 16;
                    if v & 0x80_0000 != 0 { v - 0x100_0000 } else { v }
                }
            };
        }
    }
    out
}

/// Pack a PCM WAV's bytes. `None` when not a WAV FLAC holds exactly (see [`layout_of`]), when
/// the pack would not be at least 10% smaller, or when it does not unpack to the same bytes
/// (the C++ `pack` checks, minus its file-level gates, which [`pack_file`] applies).
pub fn pack_bytes(wav: &[u8]) -> Option<Vec<u8>> {
    if wav.len() as i64 > MAX_SIZE {
        return None;
    }
    let l = layout_of(wav)?;
    let frames = (l.data_size / (l.channels as usize * (l.bits as usize / 8))) as i64;
    let flac = encode_flac(&read_samples(wav, &l), l.bits, l.sample_rate)?;
    let trailer_start = l.data_start + l.data_size;
    let mut out = Vec::with_capacity(52 + l.data_start + (wav.len() - trailer_start) + flac.len());
    out.extend_from_slice(MAGIC);
    out.extend_from_slice(&(wav.len() as i64).to_le_bytes());
    out.extend_from_slice(&(l.data_start as i64).to_le_bytes());
    out.extend_from_slice(&((wav.len() - trailer_start) as i64).to_le_bytes());
    out.extend_from_slice(&(l.channels as i32).to_le_bytes());
    out.extend_from_slice(&(l.bits as i32).to_le_bytes());
    out.extend_from_slice(&frames.to_le_bytes());
    out.extend_from_slice(&wav[..l.data_start]);
    out.extend_from_slice(&wav[trailer_start..]);
    out.extend_from_slice(&flac);
    if out.len() as f64 > 0.9 * wav.len() as f64 {
        return None;
    }
    if unpack(&out)? != wav {
        return None;
    }
    Some(out)
}

/// Pack a WAV file (`pack` in MediaPack.cpp). False when under [`MINIMUM_SIZE`] or over 4 GiB,
/// when the name does not end in `.wav`, or when [`pack_bytes`] refuses it. The pack file's
/// parent folder is created, as in the C++.
pub fn pack_file(wav_path: &Path, pack_path: &Path) -> io::Result<bool> {
    let size = std::fs::metadata(wav_path).map(|m| m.len() as i64).unwrap_or(0);
    let is_wav = wav_path.extension().is_some_and(|e| e.to_string_lossy().eq_ignore_ascii_case("wav"));
    if size < MINIMUM_SIZE || size > MAX_SIZE || !is_wav {
        return Ok(false);
    }
    let bytes = std::fs::read(wav_path)?;
    if bytes.len() as i64 != size {
        return Ok(false);
    }
    let Some(packed) = pack_bytes(&bytes) else { return Ok(false) };
    if let Some(parent) = pack_path.parent() {
        if !parent.as_os_str().is_empty() {
            std::fs::create_dir_all(parent)?;
        }
    }
    std::fs::write(pack_path, packed)?;
    Ok(true)
}

// --- a minimal FLAC encoder (the pack side) ---------------------------------------------------
//
// Native FLAC stream: one STREAMINFO block (its MD5 left zero, the "unset" value decoders
// accept; `pack` verifies by decoding instead, as the C++ does) and frames of independent-
// channel subframes. Each subframe is whichever is estimated smallest for its block: a verbatim
// subframe, or a fixed predictor (orders 0-4) with Rice coding (partition order 0, parameter
// searched over 0..=14).

const FLAC_BLOCK: usize = 8192;

#[derive(Default)]
struct BitWriter {
    bytes: Vec<u8>,
    acc: u32,
    nbits: u32,
}

impl BitWriter {
    fn new() -> Self { Self::default() }
    fn put(&mut self, value: u64, bits: u32) {
        if bits == 0 { return; }
        debug_assert!(bits <= 32);
        self.acc = (self.acc << bits) | value as u32;
        self.nbits += bits;
        while self.nbits >= 8 {
            let shift = self.nbits - 8;
            self.bytes.push((self.acc >> shift) as u8);
            self.nbits -= 8;
            self.acc &= (1u32 << self.nbits) - 1;
        }
    }
    fn align(&mut self) {
        if self.nbits > 0 { self.put(0, 8 - self.nbits); }
    }
}

fn crc8(data: &[u8]) -> u8 {
    let mut crc = 0u8;
    for &b in data {
        crc ^= b;
        for _ in 0..8 { crc = if crc & 0x80 != 0 { (crc << 1) ^ 0x07 } else { crc << 1 }; }
    }
    crc
}

fn crc16(data: &[u8]) -> u16 {
    let mut crc = 0u16;
    for &b in data {
        crc ^= (b as u16) << 8;
        for _ in 0..8 { crc = if crc & 0x8000 != 0 { (crc << 1) ^ 0x8005 } else { crc << 1 }; }
    }
    crc
}

/// The FLAC UTF-8 coded number (frame number): the leading-ones count says how many bytes follow.
fn utf8_coded_number(w: &mut BitWriter, v: u64) {
    if v < 0x80 { w.put(v, 8); return; }
    let value_bits = 64 - v.leading_zeros();
    let mut n = 2usize;
    while (7 - n) + 6 * (n - 1) < value_bits as usize { n += 1; }
    debug_assert!(n <= 7);
    let prefix = (((1u64 << n) - 1) << (8 - n)) as u8;
    w.put(prefix as u64 | (v >> (6 * (n - 1))), 8);
    for k in 1..n {
        w.put(0x80 | ((v >> (6 * (n - 1 - k))) & 0x3F), 8);
    }
}

/// The fixed-predictor residual of `samples[i]` (the FLAC spec's predictors, as the decoder's).
fn fixed_residual(samples: &[i32], i: usize, order: usize) -> i64 {
    let x = |j: usize| samples[j] as i64;
    samples[i] as i64 - match order {
        0 => 0,
        1 => x(i - 1),
        2 => 2 * x(i - 1) - x(i - 2),
        3 => 3 * x(i - 1) - 3 * x(i - 2) + x(i - 3),
        _ => 4 * x(i - 1) - 6 * x(i - 2) + 4 * x(i - 3) - x(i - 4),
    }
}

fn zigzag(r: i64) -> u64 {
    if r >= 0 { (r as u64) << 1 } else { ((-r as u64) << 1) - 1 }
}

fn rice_bits(residuals: &[i64], k: u32) -> u64 {
    residuals.iter().map(|&r| (zigzag(r) >> k) + 1 + k as u64).sum()
}

fn put_rice(w: &mut BitWriter, r: i64, k: u32) {
    let u = zigzag(r);
    let mut quotient = u >> k;
    while quotient >= 32 { w.put(0, 32); quotient -= 32; }
    if quotient > 0 { w.put(0, quotient as u32); }
    w.put(1, 1);
    if k > 0 { w.put(u & ((1u64 << k) - 1), k); }
}

/// One subframe for one channel's block: verbatim or the best fixed predictor, by estimated size.
fn encode_subframe(w: &mut BitWriter, samples: &[i32], bps: u32) {
    let mask = if bps >= 32 { u32::MAX } else { (1u32 << bps) - 1 };
    let mut best_bits = 8 + samples.len() as u64 * bps as u64;
    let mut best: Option<(usize, u32, Vec<i64>)> = None;
    for order in 0..=4usize.min(samples.len().saturating_sub(1)) {
        if order >= samples.len() { break; }
        let residuals: Vec<i64> = (order..samples.len()).map(|i| fixed_residual(samples, i, order)).collect();
        let mut best_k = 0u32;
        let mut k_bits = u64::MAX;
        for k in 0..=14u32 {
            let bits = rice_bits(&residuals, k);
            if bits < k_bits { k_bits = bits; best_k = k; }
        }
        let total = 8 + order as u64 * bps as u64 + 2 + 4 + 4 + k_bits;
        if total < best_bits { best_bits = total; best = Some((order, best_k, residuals)); }
    }
    match best {
        None => {
            w.put(0, 1);
            w.put(1, 6); // verbatim
            w.put(0, 1); // no wasted bits
            for &s in samples { w.put((s as u32 & mask) as u64, bps); }
        }
        Some((order, k, residuals)) => {
            w.put(0, 1);
            w.put(8 + order as u64, 6); // fixed, `order`
            w.put(0, 1);
            for &s in &samples[..order] { w.put((s as u32 & mask) as u64, bps); }
            w.put(0, 2); // Rice method 0
            w.put(0, 4); // partition order 0: one partition
            w.put(k as u64, 4);
            for r in residuals { put_rice(w, r, k); }
        }
    }
}

fn encode_frame(channels: &[Vec<i32>], at: usize, count: usize, frame_number: u64, bps: u16) -> Vec<u8> {
    let mut w = BitWriter::new();
    w.put(0xFF, 8);
    w.put(0xF8, 8); // sync, reserved 0, fixed block size (frame number)
    w.put(7 << 4, 8); // block size code 7 (16-bit count follows), sample rate from STREAMINFO
    let size_code: u64 = if bps == 16 { 4 } else { 6 };
    w.put(((channels.len() - 1) as u64) << 4 | size_code << 1, 8); // independent channels
    utf8_coded_number(&mut w, frame_number);
    w.put((count - 1) as u64, 16);
    let crc = crc8(&w.bytes);
    w.put(crc as u64, 8);
    for ch in channels { encode_subframe(&mut w, &ch[at..at + count], bps as u32); }
    w.align();
    let crc = crc16(&w.bytes);
    w.bytes.extend_from_slice(&crc.to_be_bytes());
    w.bytes
}

/// Encode native-range integer samples as a complete FLAC stream. `None` for no channels, no
/// frames, mismatched channel lengths, or a bit depth this encoder cannot hold.
fn encode_flac(channels: &[Vec<i32>], bps: u16, sample_rate: u32) -> Option<Vec<u8>> {
    if channels.is_empty() || !(16..=24).contains(&bps) || sample_rate == 0 || sample_rate > 655_350 {
        return None;
    }
    let frames = channels[0].len();
    if frames == 0 || channels.iter().any(|c| c.len() != frames) { return None; }
    let mut encoded_frames: Vec<Vec<u8>> = Vec::new();
    let mut at = 0;
    while at < frames {
        let count = FLAC_BLOCK.min(frames - at);
        encoded_frames.push(encode_frame(channels, at, count, (at / FLAC_BLOCK) as u64, bps));
        at += count;
    }
    let last = frames % FLAC_BLOCK;
    let block_min = if frames < FLAC_BLOCK || last == 0 { FLAC_BLOCK.min(frames) } else { last };
    let block_max = FLAC_BLOCK.min(frames);
    let mut streaminfo = [0u8; 34];
    streaminfo[0..2].copy_from_slice(&(block_min as u16).to_be_bytes());
    streaminfo[2..4].copy_from_slice(&(block_max as u16).to_be_bytes());
    let frame_min = encoded_frames.iter().map(|f| f.len()).min().unwrap_or(0) as u32;
    let frame_max = encoded_frames.iter().map(|f| f.len()).max().unwrap_or(0) as u32;
    streaminfo[4..7].copy_from_slice(&frame_min.to_be_bytes()[1..]);
    streaminfo[7..10].copy_from_slice(&frame_max.to_be_bytes()[1..]);
    let total = frames as u64;
    streaminfo[10] = (sample_rate >> 12) as u8;
    streaminfo[11] = (sample_rate >> 4) as u8;
    streaminfo[12] = (((sample_rate & 0xF) << 4) as u8)
        | ((((channels.len() - 1) & 7) << 1) as u8)
        | (((bps - 1) >> 4) as u8 & 1);
    streaminfo[13] = ((((bps - 1) & 0xF) << 4) as u8) | ((total >> 32) as u8 & 0xF);
    streaminfo[14..18].copy_from_slice(&(total as u32).to_be_bytes());
    // bytes 18..34: the MD5, left zero (unset)
    let mut out = Vec::new();
    out.extend_from_slice(b"fLaC");
    out.push(0x80); // last metadata block, STREAMINFO
    out.extend_from_slice(&34u32.to_be_bytes()[1..]);
    out.extend_from_slice(&streaminfo);
    for f in &encoded_frames { out.extend_from_slice(f); }
    Some(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn make_wav_16_mono(samples: &[i16], rate: u32) -> Vec<u8> {
        let data_size = samples.len() * 2;
        let mut out = Vec::with_capacity(44 + data_size);
        out.extend_from_slice(b"RIFF");
        out.extend_from_slice(&((36 + data_size) as u32).to_le_bytes());
        out.extend_from_slice(b"WAVE");
        out.extend_from_slice(b"fmt ");
        out.extend_from_slice(&16u32.to_le_bytes()); // fmt chunk size
        out.extend_from_slice(&1u16.to_le_bytes()); // PCM
        out.extend_from_slice(&1u16.to_le_bytes()); // channels
        out.extend_from_slice(&rate.to_le_bytes());
        out.extend_from_slice(&(rate * 2).to_le_bytes()); // byte rate
        out.extend_from_slice(&2u16.to_le_bytes()); // block align
        out.extend_from_slice(&16u16.to_le_bytes()); // bits
        out.extend_from_slice(b"data");
        out.extend_from_slice(&(data_size as u32).to_le_bytes());
        for &s in samples {
            out.extend_from_slice(&s.to_le_bytes());
        }
        out
    }

    #[test]
    fn layout_parses_pcm16_wav() {
        let wav = make_wav_16_mono(&[0, 1, -1, 100], 44100);
        let l = layout_of(&wav).expect("layout");
        assert_eq!(l.channels, 1);
        assert_eq!(l.bits, 16);
        assert_eq!(l.sample_rate, 44100);
        assert_eq!(l.data_size, 8);
        assert_eq!(&wav[l.data_start..l.data_start + l.data_size], &[0, 0, 1, 0, 255, 255, 100, 0]);
    }

    #[test]
    fn layout_rejects_non_pcm_or_bad_size() {
        let mut wav = make_wav_16_mono(&[0; 4], 44100);
        assert!(layout_of(&wav).is_some());
        wav[20] = 3; // float tag
        assert!(layout_of(&wav).is_none());
        let mut bad = make_wav_16_mono(&[0; 4], 44100);
        // corrupt data size to not be a whole frame
        let data_pos = 40usize;
        bad[data_pos..data_pos + 4].copy_from_slice(&3u32.to_le_bytes());
        // but RIFF size also lies; layout reads chunkSize and checks bounds against file len
        // easier: just truncate
        bad.truncate(45);
        assert!(layout_of(&bad).is_none());
    }

    #[test]
    fn is_pack_detects_magic() {
        assert!(is_pack(b"LYNXFLC1xxxxxxxx"));
        assert!(!is_pack(b"RIFFxxxxWAVExxxx"));
        assert!(!is_pack(b"short"));
    }

    fn build_pack(wav: &[u8], flac: &[u8], frames: i64, channels: i32, bits: i32) -> Vec<u8> {
        let l = layout_of(wav).expect("wav layout");
        let header = &wav[..l.data_start];
        let trailer = &wav[l.data_start + l.data_size..];
        let total = (header.len() + l.data_size + trailer.len()) as i64;
        let mut out = Vec::new();
        out.extend_from_slice(MAGIC);
        out.extend_from_slice(&total.to_le_bytes());
        out.extend_from_slice(&(header.len() as i64).to_le_bytes());
        out.extend_from_slice(&(trailer.len() as i64).to_le_bytes());
        out.extend_from_slice(&channels.to_le_bytes());
        out.extend_from_slice(&bits.to_le_bytes());
        out.extend_from_slice(&frames.to_le_bytes());
        out.extend_from_slice(header);
        out.extend_from_slice(trailer);
        out.extend_from_slice(flac);
        out
    }

    #[test]
    fn unpack_roundtrips_real_flac_fixture() {
        let flac = include_bytes!("../../lynx-codecs/tests/fixtures/flac_s16_l5.flac");
        let decoded = lynx_codecs::flac::decode(flac).expect("decode fixture");
        let frames = decoded.samples[0].len();
        let chs = decoded.channels as usize;
        let bits = decoded.bits_per_sample;
        assert_eq!(chs, 2);
        assert_eq!(bits, 16);

        // Reference WAV built from decoded native samples (the exact original PCM bytes).
        let mut wav = Vec::new();
        let data_size = frames * chs * 2;
        wav.extend_from_slice(b"RIFF");
        wav.extend_from_slice(&((36 + data_size) as u32).to_le_bytes());
        wav.extend_from_slice(b"WAVEfmt ");
        wav.extend_from_slice(&16u32.to_le_bytes());
        wav.extend_from_slice(&1u16.to_le_bytes()); // PCM
        wav.extend_from_slice(&(chs as u16).to_le_bytes());
        wav.extend_from_slice(&decoded.sample_rate.to_le_bytes());
        wav.extend_from_slice(&(decoded.sample_rate * (chs as u32) * 2).to_le_bytes());
        wav.extend_from_slice(&((chs as u16) * 2).to_le_bytes());
        wav.extend_from_slice(&(bits as u16).to_le_bytes());
        wav.extend_from_slice(b"data");
        wav.extend_from_slice(&(data_size as u32).to_le_bytes());
        for i in 0..frames {
            for c in 0..chs {
                let s = decoded.samples[c][i] as i16;
                wav.extend_from_slice(&s.to_le_bytes());
            }
        }

        let pack = build_pack(&wav, flac, frames as i64, chs as i32, bits as i32);
        let out = unpack(&pack).expect("unpack");
        assert_eq!(out, wav); // byte-identical
    }

    #[test]
    fn unpack_rejects_bad_pack() {
        assert!(unpack(b"not a pack").is_none());
        let bad = build_pack(&make_wav_16_mono(&[1, 2], 44100), b"fLaCgarbage", 2, 1, 16);
        assert!(unpack(&bad).is_none());
        let mut bad_magic = build_pack(&make_wav_16_mono(&[1, 2], 44100), b"xx", 2, 1, 16);
        bad_magic[0] = b'X';
        assert!(unpack(&bad_magic).is_none());
    }

    fn sine(frames: usize, hz: f64, amp: f64) -> Vec<f64> {
        (0..frames).map(|i| amp * (2.0 * std::f64::consts::PI * hz * i as f64 / 48000.0).sin()).collect()
    }

    fn make_wav_24_stereo(left: &[f64], right: &[f64]) -> Vec<u8> {
        let frames = left.len();
        let data_size = frames * 2 * 3;
        let mut out = Vec::with_capacity(44 + data_size);
        out.extend_from_slice(b"RIFF");
        out.extend_from_slice(&((36 + data_size) as u32).to_le_bytes());
        out.extend_from_slice(b"WAVEfmt ");
        out.extend_from_slice(&16u32.to_le_bytes());
        out.extend_from_slice(&1u16.to_le_bytes());
        out.extend_from_slice(&2u16.to_le_bytes());
        out.extend_from_slice(&48000u32.to_le_bytes());
        out.extend_from_slice(&(48000u32 * 6).to_le_bytes());
        out.extend_from_slice(&6u16.to_le_bytes());
        out.extend_from_slice(&24u16.to_le_bytes());
        out.extend_from_slice(b"data");
        out.extend_from_slice(&(data_size as u32).to_le_bytes());
        for i in 0..frames {
            for &v in &[left[i], right[i]] {
                let s = (v * 8_388_607.0).round() as i32;
                out.extend_from_slice(&s.to_le_bytes()[..3]);
            }
        }
        out
    }

    #[test]
    fn pack_roundtrips_sine_16_and_24_like_the_cpp_live_test() {
        // LiveTest.cpp's pack cases: s16 mono and s24 stereo sines pack and unpack byte-identical;
        // the f32 case does not (layout) and the tiny case does not (file gate, tested below).
        let mono: Vec<i16> = sine(48000, 440.0, 0.5).iter().map(|&v| (v * 32767.0) as i16).collect();
        let wav16 = make_wav_16_mono(&mono, 48000);
        let packed = pack_bytes(&wav16).expect("s16 sine packs");
        assert!(is_pack(&packed));
        assert!((packed.len() as f64) < 0.9 * wav16.len() as f64);
        assert_eq!(unpack(&packed).expect("unpack"), wav16);

        let left = sine(48000, 110.0, 0.5);
        let right = sine(48000, 165.0, 0.5);
        let wav24 = make_wav_24_stereo(&left, &right);
        let packed = pack_bytes(&wav24).expect("s24 sine packs");
        assert_eq!(unpack(&packed).expect("unpack"), wav24);

        // a damaged byte in the container header is refused on the way back
        let mut damaged = pack_bytes(&wav16).expect("packs");
        damaged[20] ^= 0x55;
        assert!(unpack(&damaged).is_none());
    }

    #[test]
    fn pack_rejects_noise_float_and_junk() {
        // white noise: FLAC saves nothing, so the pack is not 10% smaller (LiveTest's noise case)
        let mut state = 0x1234_5678u32;
        let noise: Vec<i16> = (0..48000).map(|_| { state ^= state << 13; state ^= state >> 17; state ^= state << 5; state as i16 }).collect();
        assert!(pack_bytes(&make_wav_16_mono(&noise, 48000)).is_none());
        // 32-bit float WAV (tag 3): layout refuses it, as the C++ f32 case
        let mut floaty = make_wav_16_mono(&[0; 4800], 48000);
        floaty[20] = 3;
        assert!(pack_bytes(&floaty).is_none());
        assert!(pack_bytes(b"not a wav").is_none());
        assert!(pack_bytes(&[]).is_none());
    }

    #[test]
    fn flac_encoder_roundtrips_extremes_constants_and_silence() {
        // the extremes of each depth, a constant (order-1 residual 0) and silence, decoded by
        // lynx-codecs' FLAC decoder (CRC-8/16 checked there)
        let cases_16: Vec<Vec<i32>> = vec![
            vec![0, 1, -1, 32767, -32768, 12345, -12345, 0],
            vec![777; 100],
            vec![0; 9000], // spans more than one 8192-frame block
        ];
        for ch in &cases_16 {
            let flac = encode_flac(&[ch.clone()], 16, 44100).expect("encode");
            let decoded = lynx_codecs::flac::decode(&flac).expect("decode");
            assert_eq!(decoded.samples[0], *ch);
            assert_eq!(decoded.bits_per_sample, 16);
            assert_eq!(decoded.sample_rate, 44100);
        }
        let ch24 = vec![0i32, 8_388_607, -8_388_608, 1, -1, 4_000_000, -4_000_000];
        let flac = encode_flac(&[ch24.clone()], 24, 48000).expect("encode");
        let decoded = lynx_codecs::flac::decode(&flac).expect("decode");
        assert_eq!(decoded.samples[0], ch24);
        // stereo extremes are independent channels here, so they come back as written
        let stereo = vec![vec![100i32, -200, 300], vec![-100i32, 200, -300]];
        let flac = encode_flac(&stereo, 16, 48000).expect("encode");
        let decoded = lynx_codecs::flac::decode(&flac).expect("decode");
        assert_eq!(decoded.samples, stereo);
        // degenerate inputs refuse
        assert!(encode_flac(&[], 16, 48000).is_none());
        assert!(encode_flac(&[vec![]], 16, 48000).is_none());
        assert!(encode_flac(&[vec![0, 1], vec![0]], 16, 48000).is_none());
        assert!(encode_flac(&[vec![0]], 8, 48000).is_none());
    }

    #[test]
    fn pack_file_applies_the_cpp_file_gates() {
        let dir = std::env::temp_dir().join(format!("lynx-engine-e-mediapack-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).expect("dir");
        let mono: Vec<i16> = sine(200000, 440.0, 0.5).iter().map(|&v| (v * 32767.0) as i16).collect();
        let wav = make_wav_16_mono(&mono, 48000); // 400044 bytes: over the 256 KiB minimum
        let wav_path = dir.join("s16.wav");
        std::fs::write(&wav_path, &wav).expect("write");
        let pack_path = dir.join("out/s16.wav.lxf");
        assert!(pack_file(&wav_path, &pack_path).expect("pack_file"));
        let packed = std::fs::read(&pack_path).expect("read pack");
        assert_eq!(unpack(&packed).expect("unpack"), wav);
        // below minimumSize (= LiveTest's tiny case): refused, and no pack file appears
        let tiny_path = dir.join("tiny.wav");
        std::fs::write(&tiny_path, &make_wav_16_mono(&mono[..1000], 48000)).expect("write");
        let tiny_pack = dir.join("tiny.lxf");
        assert!(!pack_file(&tiny_path, &tiny_pack).expect("pack_file"));
        assert!(!tiny_pack.exists());
        // a non-.wav name travels raw, whatever the bytes
        let renamed = dir.join("s16.flac");
        std::fs::write(&renamed, &wav).expect("write");
        assert!(!pack_file(&renamed, &dir.join("renamed.lxf")).expect("pack_file"));
        // uppercase .WAV is a wav (the C++ lowercases the extension)
        let upper = dir.join("S16.WAV");
        std::fs::write(&upper, &wav).expect("write");
        assert!(pack_file(&upper, &dir.join("upper.lxf")).expect("pack_file"));
        let _ = std::fs::remove_dir_all(&dir);
    }
}
