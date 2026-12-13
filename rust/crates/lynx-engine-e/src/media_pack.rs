//! LYNX media pack (`engine/MediaPack.{h,cpp}`): lossless transport for PCM WAV media.
//!
//! Container: `"LYNXFLC1" + total(i64) + header_size(i64) + trailer_size(i64) + channels(i32)
//! + bits(i32) + frames(i64) + WAV header bytes + WAV trailer bytes + FLAC bytes`.
//! `unpack` decodes the FLAC and writes samples back into the original WAV layout, byte for byte.
//!
//! `pack` (FLAC encoding) is not ported: no FLAC encoder exists in the workspace.

use std::io;

const MAGIC: &[u8; 8] = b"LYNXFLC1";
const MAX_SIZE: i64 = 4 << 30; // 4 GiB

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
}
