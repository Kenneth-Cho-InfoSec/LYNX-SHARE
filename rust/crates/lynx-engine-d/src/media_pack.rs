//! Lossless media transfer for live sessions. Port of `src/engine/MediaPack.{h,cpp}`.
//!
//! A medium is identified by the SHA-256 of its bytes, so the receiver must end with exactly the
//! sender's file. A PCM WAV (16 or 24 bits, integer) travels as a *pack*: the file's bytes before
//! and after its sample data verbatim, plus the samples as FLAC; unpacking writes the samples back
//! in their own format between the two, byte for byte. Anything else travels as it is.
//!
//! Boundary: JUCE's `FlacAudioFormat` is the `FlacCodec` trait. The container, WAV layout,
//! bounds and byte-exact self-check are all here.

/// The smallest file worth packing (below it the raw bytes go faster than an encoder starts).
pub const MINIMUM_SIZE: i64 = 256 * 1024;
const MAGIC: [u8; 8] = *b"LYNXFLC1";
const MAX_SIZE: i64 = 4 << 30;

/// FLAC encoding and decoding, as JUCE's `FlacAudioFormat` does it. Samples use JUCE's integer
/// convention: the value in the top bits of an `i32`.
pub trait FlacCodec {
    /// Encodes `frames` frames of `channels` interleaved-by-channel samples at `bits` per sample.
    fn encode(&self, rate: f64, channels: usize, bits: usize, samples: &[Vec<i32>], frames: usize) -> Option<Vec<u8>>;
    /// Decodes exactly `frames` frames; `None` when the stream is damaged or its shape differs.
    fn decode(&self, data: &[u8], channels: usize, bits: usize, frames: usize) -> Option<Vec<Vec<i32>>>;
}

#[derive(Clone, Copy, Debug, PartialEq)]
struct Layout {
    data_start: usize,
    data_size: usize,
    channels: usize,
    bits: usize,
    rate: f64,
}

fn le32(p: &[u8]) -> u32 {
    u32::from_le_bytes([p[0], p[1], p[2], p[3]])
}

fn le16(p: &[u8]) -> u16 {
    u16::from_le_bytes([p[0], p[1]])
}

/// Where a PCM WAV's samples are: only integer 16 / 24-bit, 1..8 channels (what FLAC holds exactly).
fn layout_of(bytes: &[u8]) -> Option<Layout> {
    if bytes.len() < 44 || &bytes[0..4] != b"RIFF" || &bytes[8..12] != b"WAVE" {
        return None;
    }
    let mut out = Layout { data_start: 0, data_size: 0, channels: 0, bits: 0, rate: 0.0 };
    let mut have_format = false;
    let mut at = 12usize;
    while at + 8 <= bytes.len() {
        let chunk_size = le32(&bytes[at + 4..]) as usize;
        let body = at + 8;
        if body.checked_add(chunk_size)? > bytes.len() {
            return None;
        }
        if &bytes[at..at + 4] == b"fmt " && chunk_size >= 16 {
            let mut tag = le16(&bytes[body..]);
            out.channels = le16(&bytes[body + 2..]) as usize;
            out.rate = le32(&bytes[body + 4..]) as f64;
            out.bits = le16(&bytes[body + 14..]) as usize;
            if tag == 0xFFFE && chunk_size >= 40 {
                tag = le16(&bytes[body + 24..]); // WAVE_FORMAT_EXTENSIBLE: the sub-format's first two bytes
            }
            if tag != 1
                || (out.bits != 16 && out.bits != 24)
                || out.channels < 1
                || out.channels > 8
                || out.rate < 1000.0
                || out.rate > 655350.0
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
            return if chunk_size > 0 && chunk_size % (out.channels * (out.bits / 8)) == 0 { Some(out) } else { None };
        }
        at = body + chunk_size + (chunk_size & 1);
    }
    None
}

fn read_samples(data: &[u8], frames: usize, layout: Layout) -> Vec<Vec<i32>> {
    let bytes = layout.bits / 8;
    let mut out = vec![vec![0i32; frames]; layout.channels];
    for f in 0..frames {
        for c in 0..layout.channels {
            let at = (f * layout.channels + c) * bytes;
            let p = &data[at..at + bytes];
            let v = if bytes == 2 {
                (p[0] as u32) << 16 | (p[1] as u32) << 24
            } else {
                (p[0] as u32) << 8 | (p[1] as u32) << 16 | (p[2] as u32) << 24
            };
            out[c][f] = v as i32;
        }
    }
    out
}

fn write_samples(data: &mut [u8], frames: usize, layout: Layout, channels: &[Vec<i32>], from: usize) {
    let bytes = layout.bits / 8;
    for f in 0..frames {
        for c in 0..layout.channels {
            let v = channels[c][f] as u32;
            let at = ((from + f) * layout.channels + c) * bytes;
            let p = &mut data[at..at + bytes];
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

fn i64_at(data: &[u8], at: usize) -> i64 {
    i64::from_le_bytes(data[at..at + 8].try_into().unwrap())
}

fn i32_at(data: &[u8], at: usize) -> i32 {
    i32::from_le_bytes(data[at..at + 4].try_into().unwrap())
}

fn decode(packed: &[u8], codec: &dyn FlacCodec) -> Option<Vec<u8>> {
    if packed.len() < 48 || packed[0..8] != MAGIC {
        return None;
    }
    let total = i64_at(packed, 8);
    let header_size = i64_at(packed, 16);
    let trailer_size = i64_at(packed, 24);
    let channels = i32_at(packed, 32);
    let bits = i32_at(packed, 36);
    let frames = i64_at(packed, 40);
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
    let channels = channels as usize;
    let bits = bits as usize;
    let header_size = header_size as usize;
    let trailer_size = trailer_size as usize;
    let frames = frames as usize;
    let data_size = frames.checked_mul(channels)?.checked_mul(bits / 8)?;
    if header_size + data_size + trailer_size != total as usize || header_size + trailer_size > packed.len() {
        return None;
    }
    let mut out = vec![0u8; total as usize];
    out[..header_size].copy_from_slice(&packed[48..48 + header_size]);
    out[header_size + data_size..].copy_from_slice(&packed[48 + header_size..48 + header_size + trailer_size]);
    let flac_at = 48 + header_size + trailer_size;
    let decoded = codec.decode(&packed[flac_at..], channels, bits, frames)?;
    if decoded.len() != channels || decoded.iter().any(|c| c.len() != frames) {
        return None;
    }
    write_samples(&mut out[header_size..], frames, Layout { data_start: header_size, data_size, channels, bits, rate: 0.0 }, &decoded, 0);
    Some(out)
}

/// Packs a PCM WAV into a pack. `None` when the file is not a PCM WAV FLAC can hold, when the pack
/// would not be at least 10% smaller, or when unpacking it would not give back the same bytes
/// (checked before it is kept).
pub fn pack(wav: &[u8], codec: &dyn FlacCodec) -> Option<Vec<u8>> {
    let size = wav.len() as i64;
    if size < MINIMUM_SIZE || size > MAX_SIZE {
        return None;
    }
    let layout = layout_of(wav)?;
    let frames = layout.data_size / (layout.channels * (layout.bits / 8));
    let samples = read_samples(&wav[layout.data_start..], frames, layout);

    let flac = codec.encode(layout.rate, layout.channels, layout.bits, &samples, frames)?;

    let trailer_start = layout.data_start + layout.data_size;
    let mut out = Vec::with_capacity(wav.len() + flac.len());
    out.extend_from_slice(&MAGIC);
    out.extend_from_slice(&size.to_le_bytes());
    out.extend_from_slice(&(layout.data_start as i64).to_le_bytes());
    out.extend_from_slice(&((size - trailer_start as i64) as i64).to_le_bytes());
    out.extend_from_slice(&(layout.channels as i32).to_le_bytes());
    out.extend_from_slice(&(layout.bits as i32).to_le_bytes());
    out.extend_from_slice(&(frames as i64).to_le_bytes());
    out.extend_from_slice(&wav[..layout.data_start]);
    out.extend_from_slice(&wav[trailer_start..]);
    out.extend_from_slice(&flac);
    if out.len() as f64 > 0.9 * size as f64 {
        return None; // not worth it: noise, or already small
    }
    // the receiver must end with exactly these bytes: check it here first
    if decode(&out, codec)?.as_slice() != wav {
        return None;
    }
    Some(out)
}

/// Writes the original file from a pack (`None`: not a pack, or damaged).
pub fn unpack(packed: &[u8], codec: &dyn FlacCodec) -> Option<Vec<u8>> {
    if packed.len() as i64 > MAX_SIZE {
        return None;
    }
    decode(packed, codec)
}

/// Whether the bytes start like a pack.
pub fn is_pack(bytes: &[u8]) -> bool {
    bytes.len() >= 8 && bytes[..8] == MAGIC
}

#[cfg(test)]
mod tests {
    use super::*;

    // A stand-in FLAC that run-length encodes (what the real encoder is behind FlacCodec).
    struct Rle;

    impl FlacCodec for Rle {
        fn encode(&self, _rate: f64, channels: usize, _bits: usize, samples: &[Vec<i32>], frames: usize) -> Option<Vec<u8>> {
            let mut out = Vec::new();
            for c in 0..channels {
                let mut at = 0;
                while at < frames {
                    let value = samples[c][at];
                    let mut run = 1;
                    while at + run < frames && samples[c][at + run] == value && run < u16::MAX as usize {
                        run += 1;
                    }
                    out.extend_from_slice(&(run as u16).to_le_bytes());
                    out.extend_from_slice(&value.to_le_bytes());
                    at += run;
                }
            }
            Some(out)
        }

        fn decode(&self, data: &[u8], channels: usize, _bits: usize, frames: usize) -> Option<Vec<Vec<i32>>> {
            let mut out = vec![vec![0i32; frames]; channels];
            let mut at = 0;
            for channel in out.iter_mut() {
                let mut f = 0;
                while f < frames {
                    if at + 6 > data.len() {
                        return None;
                    }
                    let run = u16::from_le_bytes([data[at], data[at + 1]]) as usize;
                    let value = i32::from_le_bytes(data[at + 2..at + 6].try_into().unwrap());
                    at += 6;
                    if f + run > frames {
                        return None;
                    }
                    for slot in &mut channel[f..f + run] {
                        *slot = value;
                    }
                    f += run;
                }
            }
            Some(out)
        }
    }

    fn wav(bits: usize, channels: usize, frames: usize, rate: u32, sample: impl Fn(usize, usize) -> i32) -> Vec<u8> {
        let bytes = bits / 8;
        let data_size = frames * channels * bytes;
        let mut out = Vec::with_capacity(44 + data_size);
        out.extend_from_slice(b"RIFF");
        out.extend_from_slice(&((36 + data_size) as u32).to_le_bytes());
        out.extend_from_slice(b"WAVEfmt ");
        out.extend_from_slice(&16u32.to_le_bytes());
        out.extend_from_slice(&1u16.to_le_bytes());
        out.extend_from_slice(&(channels as u16).to_le_bytes());
        out.extend_from_slice(&rate.to_le_bytes());
        out.extend_from_slice(&(rate * (channels * bytes) as u32).to_le_bytes());
        out.extend_from_slice(&((channels * bytes) as u16).to_le_bytes());
        out.extend_from_slice(&(bits as u16).to_le_bytes());
        out.extend_from_slice(b"data");
        out.extend_from_slice(&(data_size as u32).to_le_bytes());
        for f in 0..frames {
            for c in 0..channels {
                let v = sample(f, c) as u32;
                if bytes == 2 {
                    out.extend_from_slice(&[(v >> 16) as u8, (v >> 24) as u8]);
                } else {
                    out.extend_from_slice(&[(v >> 8) as u8, (v >> 16) as u8, (v >> 24) as u8]);
                }
            }
        }
        out
    }

    #[test]
    fn packs_and_unpacks_byte_for_byte() {
        let source = wav(16, 2, 140_000, 44100, |f, c| (((f / 100) as i32) << 16) ^ ((c as i32) << 20));
        let packed = pack(&source, &Rle).expect("a constant-ish WAV should pack");
        assert!(is_pack(&packed));
        assert!((packed.len() as f64) < 0.9 * source.len() as f64);
        assert_eq!(unpack(&packed, &Rle).unwrap(), source);
    }

    #[test]
    fn packs_24_bit_too() {
        let source = wav(24, 1, 100_000, 48000, |f, _| ((f / 1000) as i32) << 8);
        let packed = pack(&source, &Rle).expect("24-bit packs");
        assert_eq!(unpack(&packed, &Rle).unwrap(), source);
    }

    #[test]
    fn refuses_what_flac_cannot_hold() {
        // too short
        let short = wav(16, 2, 100, 44100, |_, _| 0);
        assert!(pack(&short, &Rle).is_none());
        // 32-bit float (format tag 3)
        let mut float = wav(16, 2, 140_000, 44100, |_, _| 0);
        float[20..22].copy_from_slice(&3u16.to_le_bytes());
        assert!(pack(&float, &Rle).is_none());
        // not a RIFF file
        assert!(pack(&vec![0u8; 300_000], &Rle).is_none());
        // a truncated data chunk
        let mut cut = wav(16, 2, 140_000, 44100, |_, _| 0);
        cut.truncate(cut.len() - 1);
        assert!(pack(&cut, &Rle).is_none());
    }

    #[test]
    fn refuses_a_pack_that_would_not_shrink_or_round_trip() {
        // Noise-like data: the run-length stand-in cannot shrink it.
        let noise = wav(16, 2, 140_000, 44100, |f, c| ((f.wrapping_mul(2654435761) >> (c * 3)) as i32) << 16);
        assert!(pack(&noise, &Rle).is_none());
        // A codec whose decode differs must be caught by the self-check.
        struct Lossy;
        impl FlacCodec for Lossy {
            fn encode(&self, _r: f64, _c: usize, _b: usize, _s: &[Vec<i32>], _f: usize) -> Option<Vec<u8>> {
                Some(vec![0; 4])
            }
            fn decode(&self, _d: &[u8], channels: usize, _b: usize, frames: usize) -> Option<Vec<Vec<i32>>> {
                Some(vec![vec![0; frames]; channels])
            }
        }
        let source = wav(16, 2, 140_000, 44100, |_, _| 1 << 16);
        assert!(pack(&source, &Lossy).is_none());
    }

    #[test]
    fn damaged_packs_are_refused() {
        let source = wav(16, 1, 140_000, 44100, |_, _| 0);
        let packed = pack(&source, &Rle).unwrap();
        let mut truncated = packed.clone();
        truncated.truncate(truncated.len() - 3);
        assert!(unpack(&truncated, &Rle).is_none());
        let mut wrong_magic = packed.clone();
        wrong_magic[0] = b'X';
        assert!(!is_pack(&wrong_magic) && unpack(&wrong_magic, &Rle).is_none());
        let mut header = packed.clone();
        header[16..24].copy_from_slice(&(-1i64).to_le_bytes());
        assert!(unpack(&header, &Rle).is_none());
    }
}
