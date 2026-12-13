//! Port of `src/engine/MediaPack.{h,cpp}`: lossless FLAC for a live session's media transfer.
//!
//! A medium is identified by the SHA-256 of its bytes, so the receiver must end with exactly the
//! sender's file. A PCM WAV (16 or 24 bits, integer) travels as a "pack": the file's bytes before and
//! after its sample data, verbatim, plus the samples as FLAC; unpacking writes the samples back in their
//! own format between the two, byte for byte. Anything else travels as it is.
//!
//! FLAC itself is behind [`FlacCodec`] (JUCE's `FlacAudioFormat` in the C++).

use std::path::Path;

pub const MAGIC: &[u8; 8] = b"LYNXFLC1";
/// The smallest file worth packing (below it the raw bytes go faster than an encoder starts).
pub const MINIMUM_SIZE: usize = 256 * 1024;
pub const MAX_SIZE: u64 = 4 << 30;

/// The FLAC encoder / decoder. Integer samples use JUCE's convention: the sample's value in the
/// integer's top bits (`bits` of them).
pub trait FlacCodec {
    fn encode(&self, channels: &[Vec<i32>], rate: f64, bits: u16) -> Option<Vec<u8>>;
    /// (channels, bits, rate)
    fn decode(&self, bytes: &[u8]) -> Option<(Vec<Vec<i32>>, u16, f64)>;
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Layout {
    pub data_start: usize,
    pub data_size: usize,
    pub channels: usize,
    pub bits: u16,
    pub rate: f64,
}

fn le16(p: &[u8]) -> u16 {
    u16::from_le_bytes([p[0], p[1]])
}
fn le32(p: &[u8]) -> u32 {
    u32::from_le_bytes([p[0], p[1], p[2], p[3]])
}
fn le64(p: &[u8]) -> u64 {
    u64::from_le_bytes([p[0], p[1], p[2], p[3], p[4], p[5], p[6], p[7]])
}

/// Where a PCM WAV's samples are (only integer 16 / 24-bit, 1..8 channels: what FLAC holds exactly).
pub fn layout_of(bytes: &[u8]) -> Option<Layout> {
    if bytes.len() < 44 || &bytes[0..4] != b"RIFF" || &bytes[8..12] != b"WAVE" {
        return None;
    }
    let mut out = Layout::default();
    let mut have_format = false;
    let mut at = 12usize;
    while at + 8 <= bytes.len() {
        let chunk_size = le32(&bytes[at + 4..]) as usize;
        let body = at + 8;
        if body + chunk_size > bytes.len() {
            return None;
        }
        if &bytes[at..at + 4] == b"fmt " && chunk_size >= 16 {
            let mut tag = le16(&bytes[body..]);
            out.channels = le16(&bytes[body + 2..]) as usize;
            out.rate = le32(&bytes[body + 4..]) as f64;
            out.bits = le16(&bytes[body + 14..]);
            if tag == 0xFFFE && chunk_size >= 40 {
                tag = le16(&bytes[body + 24..]); // WAVE_FORMAT_EXTENSIBLE: the sub-format's first two bytes
            }
            if tag != 1
                || (out.bits != 16 && out.bits != 24)
                || !(1..=8).contains(&out.channels)
                || !(1000.0..=655350.0).contains(&out.rate)
            {
                return None;
            }
            have_format = true;
        } else if &bytes[at..at + 4] == b"data" {
            if !have_format {
                return None;
            }
            out.data_start = body;
            out.data_size = chunk_size;
            let frame = out.channels * (out.bits as usize / 8);
            return (chunk_size > 0 && chunk_size % frame == 0).then_some(out);
        }
        at = body + chunk_size + (chunk_size & 1);
    }
    None
}

/// The samples as ints with their value in the top bits (JUCE's integer convention).
fn read_samples(data: &[u8], frames: usize, l: &Layout) -> Vec<Vec<i32>> {
    let bytes = l.bits as usize / 8;
    let mut out = vec![vec![0i32; frames]; l.channels];
    for f in 0..frames {
        for c in 0..l.channels {
            let p = &data[(f * l.channels + c) * bytes..];
            let v: u32 = if bytes == 2 {
                (p[0] as u32) << 16 | (p[1] as u32) << 24
            } else {
                (p[0] as u32) << 8 | (p[1] as u32) << 16 | (p[2] as u32) << 24
            };
            out[c][f] = v as i32;
        }
    }
    out
}

fn write_samples(data: &mut [u8], frames: usize, l: &Layout, channels: &[Vec<i32>], from: usize) {
    let bytes = l.bits as usize / 8;
    for f in 0..frames {
        for c in 0..l.channels {
            let v = channels[c][f] as u32;
            let p = &mut data[((from + f) * l.channels + c) * bytes..];
            if bytes == 2 {
                p[0] = (v >> 16) as u8;
                p[1] = (v >> 24) as u8;
            } else {
                p[0] = (v >> 8) as u8;
                p[1] = (v >> 16) as u8;
                p[2] = (v >> 24) as u8;
            }
        }
    }
}

const HEADER_BYTES: usize = 8 + 8 + 8 + 8 + 4 + 4 + 8;

pub fn is_pack(bytes: &[u8]) -> bool {
    bytes.len() >= 8 && &bytes[..8] == MAGIC
}

/// Unpacks a pack's original file (None: not a pack, or damaged).
pub fn unpack(bytes: &[u8], codec: &dyn FlacCodec) -> Option<Vec<u8>> {
    if !is_pack(bytes) {
        return None;
    }
    let total = le64(&bytes[8..]) as i64;
    let header_size = le64(&bytes[16..]) as i64;
    let trailer_size = le64(&bytes[24..]) as i64;
    let channels = le32(&bytes[32..]) as i64;
    let bits = le32(&bytes[36..]) as i64;
    let frames = le64(&bytes[40..]) as i64;
    if total <= 0
        || total as u64 > MAX_SIZE
        || header_size < 0
        || trailer_size < 0
        || frames <= 0
        || (bits != 16 && bits != 24)
        || !(1..=8).contains(&channels)
    {
        return None;
    }
    let data_size = frames * channels * (bits / 8);
    if header_size + data_size + trailer_size != total || (header_size + trailer_size) as u64 > bytes.len() as u64 {
        return None;
    }
    let mut out = vec![0u8; total as usize];
    let h = header_size as usize;
    let tr = trailer_size as usize;
    out[..h].copy_from_slice(bytes.get(HEADER_BYTES..HEADER_BYTES + h)?);
    out[h + data_size as usize..].copy_from_slice(bytes.get(HEADER_BYTES + h..HEADER_BYTES + h + tr)?);
    let flac_at = HEADER_BYTES + h + tr;
    let (decoded, decoded_bits, _rate) = codec.decode(bytes.get(flac_at..)?)?;
    if decoded.len() != channels as usize || decoded_bits != bits as u16 || decoded.first().map(|c| c.len()).unwrap_or(0) != frames as usize {
        return None;
    }
    let layout = Layout { data_start: 0, data_size: data_size as usize, channels: channels as usize, bits: bits as u16, rate: 0.0 };
    write_samples(&mut out[h..h + data_size as usize], frames as usize, &layout, &decoded, 0);
    Some(out)
}

/// Packs `wav` (None when it is not a PCM WAV FLAC can hold, when the pack would not be at least 10 %
/// smaller, or when unpacking it would not give back the same bytes).
pub fn pack(wav: &[u8], codec: &dyn FlacCodec) -> Option<Vec<u8>> {
    if wav.len() < MINIMUM_SIZE || wav.len() as u64 > MAX_SIZE {
        return None;
    }
    let l = layout_of(wav)?;
    let frames = l.data_size / (l.channels * (l.bits as usize / 8));
    let samples = read_samples(&wav[l.data_start..l.data_start + l.data_size], frames, &l);
    let flac = codec.encode(&samples, l.rate, l.bits)?;

    let trailer_start = l.data_start + l.data_size;
    let mut out = Vec::with_capacity(wav.len());
    out.extend_from_slice(MAGIC);
    out.extend_from_slice(&(wav.len() as u64).to_le_bytes());
    out.extend_from_slice(&(l.data_start as u64).to_le_bytes());
    out.extend_from_slice(&((wav.len() - trailer_start) as u64).to_le_bytes());
    out.extend_from_slice(&(l.channels as u32).to_le_bytes());
    out.extend_from_slice(&(l.bits as u32).to_le_bytes());
    out.extend_from_slice(&(frames as u64).to_le_bytes());
    out.extend_from_slice(&wav[..l.data_start]);
    out.extend_from_slice(&wav[trailer_start..]);
    out.extend_from_slice(&flac);
    if out.len() as f64 > 0.9 * wav.len() as f64 {
        return None; // not worth it: noise, or already small
    }
    // the receiver must end with exactly these bytes: check it here first
    if unpack(&out, codec).as_deref() != Some(wav) {
        return None;
    }
    Some(out)
}

/// `pack` from a file to a file.
pub fn pack_file(wav: &Path, pack_file: &Path, codec: &dyn FlacCodec) -> Result<bool, String> {
    let bytes = match std::fs::read(wav) {
        Ok(b) => b,
        Err(_) => return Ok(false),
    };
    let Some(packed) = pack(&bytes, codec) else { return Ok(false) };
    crate::safe_write::replace_with_data(pack_file, &packed)?;
    Ok(true)
}

/// Writes the original file from a pack (false: not a pack, or damaged).
pub fn unpack_file(pack_file: &Path, out_file: &Path, codec: &dyn FlacCodec) -> Result<bool, String> {
    let Ok(bytes) = std::fs::read(pack_file) else { return Ok(false) };
    let Some(original) = unpack(&bytes, codec) else { return Ok(false) };
    crate::safe_write::replace_with_data(out_file, &original)?;
    Ok(true)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A lossless stand-in for FLAC: the integer samples as they are (the real codec is JUCE's FLAC).
    struct RawCodec;

    impl FlacCodec for RawCodec {
        fn encode(&self, channels: &[Vec<i32>], rate: f64, bits: u16) -> Option<Vec<u8>> {
            let mut out = Vec::new();
            out.extend_from_slice(b"RAW1");
            out.extend_from_slice(&bits.to_le_bytes());
            out.extend_from_slice(&(channels.len() as u16).to_le_bytes());
            out.extend_from_slice(&rate.to_le_bytes());
            out.extend_from_slice(&(channels.first()?.len() as u64).to_le_bytes());
            for c in channels {
                let mut at = 0;
                while at < c.len() {
                    let v = c[at];
                    let mut run = 1u32;
                    while (at + run as usize) < c.len() && c[at + run as usize] == v {
                        run += 1;
                    }
                    out.extend_from_slice(&run.to_le_bytes());
                    out.extend_from_slice(&v.to_le_bytes());
                    at += run as usize;
                }
            }
            Some(out)
        }
        fn decode(&self, bytes: &[u8]) -> Option<(Vec<Vec<i32>>, u16, f64)> {
            if bytes.get(0..4)? != b"RAW1" {
                return None;
            }
            let bits = u16::from_le_bytes([bytes[4], bytes[5]]);
            let channels = u16::from_le_bytes([bytes[6], bytes[7]]) as usize;
            let rate = f64::from_le_bytes(bytes[8..16].try_into().ok()?);
            let frames = u64::from_le_bytes(bytes[16..24].try_into().ok()?) as usize;
            let mut out: Vec<Vec<i32>> = vec![Vec::with_capacity(frames); channels];
            let mut at = 24;
            for c in out.iter_mut() {
                while c.len() < frames {
                    let run = u32::from_le_bytes(bytes.get(at..at + 4)?.try_into().ok()?) as usize;
                    let v = i32::from_le_bytes(bytes.get(at + 4..at + 8)?.try_into().ok()?);
                    at += 8;
                    c.extend(std::iter::repeat_n(v, run.min(frames - c.len())));
                }
            }
            Some((out, bits, rate))
        }
    }

    fn wav16(frames: usize, channels: usize, rate: u32) -> Vec<u8> {
        let data: Vec<u8> = (0..frames * channels)
            .flat_map(|i| (((i / 64) % 100) as i16).to_le_bytes())
            .collect();
        let mut out = Vec::new();
        out.extend_from_slice(b"RIFF");
        out.extend_from_slice(&(36 + data.len() as u32).to_le_bytes());
        out.extend_from_slice(b"WAVEfmt ");
        out.extend_from_slice(&16u32.to_le_bytes());
        out.extend_from_slice(&1u16.to_le_bytes());
        out.extend_from_slice(&(channels as u16).to_le_bytes());
        out.extend_from_slice(&rate.to_le_bytes());
        out.extend_from_slice(&(rate * channels as u32 * 2).to_le_bytes());
        out.extend_from_slice(&(channels as u16 * 2).to_le_bytes());
        out.extend_from_slice(&16u16.to_le_bytes());
        out.extend_from_slice(b"data");
        out.extend_from_slice(&(data.len() as u32).to_le_bytes());
        out.extend_from_slice(&data);
        out
    }

    #[test]
    fn layout_finds_the_samples() {
        let w = wav16(10, 2, 44100);
        let l = layout_of(&w).unwrap();
        assert_eq!(l.channels, 2);
        assert_eq!(l.bits, 16);
        assert_eq!(l.rate, 44100.0);
        assert_eq!(l.data_size, 40);
        assert_eq!(l.data_start, 44);
        assert!(layout_of(b"nope").is_none());
        // a float WAV is not packed
        let mut f = wav16(10, 2, 44100);
        f[20] = 3;
        f[21] = 0;
        assert!(layout_of(&f).is_none());
    }

    #[test]
    fn a_pack_round_trips_byte_for_byte() {
        let wav = wav16(100_000, 2, 48000); // 400 KB
        let packed = pack(&wav, &RawCodec).unwrap();
        assert!(is_pack(&packed));
        assert!(packed.len() < wav.len());
        assert_eq!(unpack(&packed, &RawCodec).unwrap(), wav);
        // a damaged pack
        let mut bad = packed.clone();
        bad.truncate(bad.len() - 4);
        assert!(unpack(&bad, &RawCodec).is_none());
        assert!(unpack(b"not a pack", &RawCodec).is_none());
    }

    #[test]
    fn small_or_non_wav_files_are_not_packed() {
        assert!(pack(&wav16(10, 2, 44100), &RawCodec).is_none());
        let big = vec![0u8; MINIMUM_SIZE + 100];
        assert!(pack(&big, &RawCodec).is_none());
        // a pack that would not shrink by 10 %
        struct Incompressible;
        impl FlacCodec for Incompressible {
            fn encode(&self, c: &[Vec<i32>], _r: f64, _b: u16) -> Option<Vec<u8>> {
                Some(vec![0; c.iter().map(|x| x.len()).sum::<usize>() * 4])
            }
            fn decode(&self, _b: &[u8]) -> Option<(Vec<Vec<i32>>, u16, f64)> {
                None
            }
        }
        assert!(pack(&wav16(100_000, 2, 48000), &Incompressible).is_none());
    }

    #[test]
    fn pack_and_unpack_files() {
        let dir = std::env::temp_dir().join(format!("lynx-media-pack-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let wav = dir.join("a.wav");
        let packed = dir.join("a.pack");
        let back = dir.join("b.wav");
        let bytes = wav16(200_000, 1, 44100);
        std::fs::write(&wav, &bytes).unwrap();
        assert!(pack_file(&wav, &packed, &RawCodec).unwrap());
        assert!(pack_file(&wav, &packed, &RawCodec).unwrap()); // replaces
        assert!(unpack_file(&packed, &back, &RawCodec).unwrap());
        assert_eq!(std::fs::read(&back).unwrap(), bytes);
        let _ = std::fs::remove_dir_all(&dir);
    }
}
