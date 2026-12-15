//! WAV (RIFF WAVE) reader. The plain PCM / IEEE-float formats JUCE's `WavAudioFormat` hands the
//! sample library: 8 / 16 / 24 / 32-bit integer and 32 / 64-bit float, mono or multi-channel.
//! The RF64 / BW64 spellings are read too (LYNX's own WAV readers in `core/Slicer.h`'s cousins
//! `Slicex.cpp` / `SamplerImport.cpp` take them): the `ds64` chunk carries the 64-bit sizes the
//! 32-bit header fields hold as `0xFFFFFFFF`.
//! An integer depth with no decoder (12, 20, ...) comes back as silence frames, as
//! `tools/WavReader.h` reads it.
//! FL's Ogg-in-WAV samples (fmt tag 0x674F/0x6750/0x6751) are not PCM here; `sample_io` decodes
//! them through the Ogg path.

use crate::audio::DecodedAudio;

const FMT_PCM: u16 = 1;
const FMT_FLOAT: u16 = 3;
const FMT_EXTENSIBLE: u16 = 0xFFFE;
const OGG_TAGS: [u16; 3] = [0x674F, 0x6750, 0x6751];

/// Whether bytes look like a RIFF WAVE file (`RIFF`, or the >4 GB `RF64` / `BW64` spellings).
pub fn is_wav(d: &[u8]) -> bool {
    d.len() >= 12 && matches!(&d[0..4], b"RIFF" | b"RF64" | b"BW64") && &d[8..12] == b"WAVE"
}

fn le64(d: &[u8], at: usize) -> u64 {
    u64::from_le_bytes(d[at..at + 8].try_into().unwrap())
}

fn le16(d: &[u8], at: usize) -> u16 {
    u16::from_le_bytes([d[at], d[at + 1]])
}
fn le32(d: &[u8], at: usize) -> u32 {
    u32::from_le_bytes([d[at], d[at + 1], d[at + 2], d[at + 3]])
}

#[derive(Clone, Copy)]
struct Fmt {
    tag: u16,
    channels: usize,
    rate: u32,
    bits: u16,
    actual_tag: u16,
}

fn parse_fmt(body: &[u8]) -> Option<Fmt> {
    if body.len() < 16 {
        return None;
    }
    let tag = le16(body, 0);
    let channels = le16(body, 2) as usize;
    let rate = le32(body, 4);
    let bits = le16(body, 14);
    let mut actual_tag = tag;
    if tag == FMT_EXTENSIBLE {
        // WAVEFORMATEXTENSIBLE: JUCE needs the whole 40-byte body, and the first two bytes of the
        // SubFormat GUID hold the real format tag. A shorter chunk is refused, not read as PCM.
        if body.len() < 40 {
            return None;
        }
        actual_tag = le16(body, 24);
        // Valid bits per sample sits at 18, but the container size in `bits` is what matters for
        // reading frames; keep `bits` (container).
    }
    Some(Fmt { tag, channels, rate, bits, actual_tag })
}

/// What [`read_sample`] decodes. A non-PCM code is refused; an integer PCM depth it lacks is read
/// as silence (see [`decode`]).
fn is_supported(fmt: &Fmt) -> bool {
    match fmt.actual_tag {
        FMT_PCM => matches!(fmt.bits, 8 | 16 | 24 | 32),
        FMT_FLOAT => matches!(fmt.bits, 32 | 64),
        _ => false,
    }
}

fn read_sample(data: &[u8], at: usize, bytes: usize, bits: u16, actual_tag: u16) -> Option<f32> {
    if at + bytes > data.len() {
        return None;
    }
    let p = &data[at..at + bytes];
    Some(match actual_tag {
        FMT_FLOAT if bits == 32 && bytes == 4 => f32::from_le_bytes([p[0], p[1], p[2], p[3]]),
        FMT_FLOAT if bits == 64 && bytes == 8 => {
            f64::from_le_bytes([p[0], p[1], p[2], p[3], p[4], p[5], p[6], p[7]]) as f32
        }
        FMT_PCM | FMT_EXTENSIBLE => match (bits, bytes) {
            (8, 1) => (p[0] as f32 - 128.0) / 128.0,
            (16, 2) => i16::from_le_bytes([p[0], p[1]]) as f32 / 32768.0,
            (24, 3) => {
                let raw = (p[0] as i32) | ((p[1] as i32) << 8) | ((p[2] as i32) << 16);
                let raw = if raw & 0x800000 != 0 { raw | !0xFFFFFF } else { raw };
                raw as f32 / 8_388_608.0
            }
            (32, 4) => i32::from_le_bytes([p[0], p[1], p[2], p[3]]) as f32 / 2_147_483_648.0,
            _ => return None,
        },
        _ => return None,
    })
}

/// Decode a RIFF WAVE file into planar float channels.
pub fn decode(d: &[u8]) -> Option<DecodedAudio> {
    if !is_wav(d) {
        return None;
    }
    let mut fmt: Option<Fmt> = None;
    let mut data: Option<(usize, usize)> = None; // (offset, len)
    let mut ds64_data_size: Option<u64> = None;
    let mut pos = 12usize;
    while pos + 8 <= d.len() {
        let id = &d[pos..pos + 4];
        let size = le32(d, pos + 4) as usize;
        let body_start = pos + 8;
        let body_end = body_start.saturating_add(size).min(d.len());
        let body = &d[body_start..body_end];
        if id == b"ds64" && body.len() >= 16 {
            // riffSize (u64) then the data chunk's size (u64): what a `0xFFFFFFFF` chunk size means
            ds64_data_size = Some(le64(body, 8));
        } else if id == b"fmt " {
            // A truncated `fmt ` is ignored, keeping the last complete one (JUCE and tools/WavReader.h
            // both skip a chunk they cannot parse), but the last complete one wins.
            if let Some(parsed) = parse_fmt(body) {
                fmt = Some(parsed);
            }
        } else if id == b"data" {
            // JUCE and tools/WavReader.h keep scanning and the LAST data chunk wins. An RF64
            // `0xFFFFFFFF` size is the ds64 data size (both capped by what is actually there).
            let len = if size == 0xFFFF_FFFF {
                (ds64_data_size.unwrap_or(u64::MAX) as usize).min(d.len() - body_start)
            } else {
                body_end - body_start
            };
            data = Some((body_start, len));
        }
        pos = body_start.saturating_add(size).saturating_add(size & 1);
        if pos <= 12 {
            break;
        }
    }
    let fmt = fmt?;
    let (data_off, data_len) = data?;
    if fmt.channels == 0 || fmt.rate == 0 || fmt.bits == 0 {
        return None;
    }
    if OGG_TAGS.contains(&fmt.tag) {
        // FL's Ogg-in-WAV: not PCM; sample_io handles it.
        return None;
    }
    // Before any frame is read: a non-PCM code is refused even when the data chunk is empty (the
    // C++ readers create no reader at all for it).
    if fmt.actual_tag != FMT_PCM && fmt.actual_tag != FMT_FLOAT {
        return None;
    }
    // tools/WavReader.h reads an integer depth it has no decoder for (12, 20, ...) as silence: its
    // `read` returns 0.0f for it, and the frame count still comes from bits / 8. Match that. A
    // sub-byte depth would divide by zero there, so refuse it. IEEE-float depths other than 32 / 64
    // are refused too (JUCE's reader does) instead of being read as integers.
    let decodable = is_supported(&fmt);
    let silence = fmt.actual_tag == FMT_PCM && !decodable;
    if !decodable && !silence {
        return None;
    }
    let bytes_per_sample = (fmt.bits / 8) as usize;
    if bytes_per_sample == 0 {
        return None;
    }
    // JUCE and the tools reader size a frame from channels × bytes, not nBlockAlign.
    let frame_bytes = fmt.channels * bytes_per_sample;
    if frame_bytes == 0 {
        return None;
    }
    let frames = data_len / frame_bytes;
    let mut out = vec![Vec::with_capacity(frames); fmt.channels];
    for f in 0..frames {
        for c in 0..fmt.channels {
            let at = data_off + f * frame_bytes + c * bytes_per_sample;
            let v = if silence {
                0.0
            } else {
                read_sample(d, at, bytes_per_sample, fmt.bits, fmt.actual_tag)?
            };
            out[c].push(v);
        }
    }
    Some(DecodedAudio {
        sample_rate: fmt.rate as f64,
        bits_per_sample: fmt.bits,
        uses_floating_point_data: fmt.actual_tag == FMT_FLOAT,
        channels: out,
    })
}

/// Extract the first sample loop `(loop_start, loop_end)` from a RIFF WAVE `smpl` chunk.
///
/// Matches `SampleLibrary::decode` in `SampleLibrary.cpp`: the `smpl` chunk's `Loop0End` is
/// inclusive in the WAV spec, so `loop_end = dwEnd + 1`, validated against `frames`.
pub fn decode_smpl_loop(d: &[u8], frames: i64) -> Option<(i64, i64)> {
    if !is_wav(d) || frames <= 0 {
        return None;
    }
    let mut pos = 12usize;
    while pos + 8 <= d.len() {
        let id = &d[pos..pos + 4];
        let size = le32(d, pos + 4) as usize;
        let body_start = pos + 8;
        let body_end = body_start.saturating_add(size).min(d.len());
        let body = &d[body_start..body_end];
        if id == b"smpl" && body.len() >= 60 {
            let num_loops = le32(body, 28);
            if num_loops > 0 {
                let start = le32(body, 36 + 8) as i64;
                let end = le32(body, 36 + 12) as i64 + 1;
                if start >= 0 && end > start && end <= frames {
                    return Some((start, end));
                }
            }
        }
        pos = body_start.saturating_add(size).saturating_add(size & 1);
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    fn wav_pcm16(channels: usize, rate: u32, samples: &[i16]) -> Vec<u8> {
        let data_len = samples.len() * 2;
        let mut out = Vec::new();
        out.extend_from_slice(b"RIFF");
        out.extend_from_slice(&((36 + data_len) as u32).to_le_bytes());
        out.extend_from_slice(b"WAVE");
        out.extend_from_slice(b"fmt ");
        out.extend_from_slice(&16u32.to_le_bytes());
        out.extend_from_slice(&1u16.to_le_bytes()); // PCM
        out.extend_from_slice(&(channels as u16).to_le_bytes());
        out.extend_from_slice(&rate.to_le_bytes());
        let byte_rate = rate * channels as u32 * 2;
        out.extend_from_slice(&byte_rate.to_le_bytes());
        let block_align = (channels * 2) as u16;
        out.extend_from_slice(&block_align.to_le_bytes());
        out.extend_from_slice(&16u16.to_le_bytes()); // bits
        out.extend_from_slice(b"data");
        out.extend_from_slice(&(data_len as u32).to_le_bytes());
        for &s in samples {
            out.extend_from_slice(&s.to_le_bytes());
        }
        out
    }

    #[test]
    fn decodes_pcm16_stereo() {
        let wav = wav_pcm16(2, 44100, &[0, 1000, -1000, 32767, -32768, 0]);
        assert!(is_wav(&wav));
        let d = decode(&wav).expect("decode");
        assert_eq!(d.sample_rate, 44100.0);
        assert_eq!(d.bits_per_sample, 16);
        assert!(!d.uses_floating_point_data);
        assert_eq!(d.num_channels(), 2);
        assert_eq!(d.frames(), 3);
        assert!((d.channels[0][0] - 0.0).abs() < 1e-6);
        assert!((d.channels[1][0] - 1000.0 / 32768.0).abs() < 1e-5);
        assert!((d.channels[0][2] - (-32768.0 / 32768.0)).abs() < 1e-5);
    }

    #[test]
    fn decodes_pcm8_unsigned() {
        // 8-bit PCM is unsigned: 128 = silence, 0 = -1, 255 ~ +1
        let mut out = Vec::new();
        let data = [128u8, 255, 0, 64];
        out.extend_from_slice(b"RIFF");
        out.extend_from_slice(&((36 + data.len()) as u32).to_le_bytes());
        out.extend_from_slice(b"WAVEfmt ");
        out.extend_from_slice(&16u32.to_le_bytes());
        out.extend_from_slice(&1u16.to_le_bytes());
        out.extend_from_slice(&1u16.to_le_bytes()); // mono
        out.extend_from_slice(&22050u32.to_le_bytes());
        out.extend_from_slice(&22050u32.to_le_bytes());
        out.extend_from_slice(&1u16.to_le_bytes());
        out.extend_from_slice(&8u16.to_le_bytes());
        out.extend_from_slice(b"data");
        out.extend_from_slice(&(data.len() as u32).to_le_bytes());
        out.extend_from_slice(&data);
        let d = decode(&out).expect("decode");
        assert_eq!(d.frames(), 4);
        assert!((d.channels[0][0]).abs() < 1e-6); // 128 -> 0
        assert!(d.channels[0][1] > 0.99);
        assert!(d.channels[0][2] <= -1.0);
    }

    #[test]
    fn decodes_float32() {
        let samples: [f32; 4] = [0.0, 0.5, -0.5, 1.0];
        let mut out = Vec::new();
        out.extend_from_slice(b"RIFF");
        out.extend_from_slice(&((36 + 16) as u32).to_le_bytes());
        out.extend_from_slice(b"WAVEfmt ");
        out.extend_from_slice(&16u32.to_le_bytes());
        out.extend_from_slice(&3u16.to_le_bytes()); // IEEE float
        out.extend_from_slice(&1u16.to_le_bytes());
        out.extend_from_slice(&48000u32.to_le_bytes());
        out.extend_from_slice(&192000u32.to_le_bytes());
        out.extend_from_slice(&4u16.to_le_bytes());
        out.extend_from_slice(&32u16.to_le_bytes());
        out.extend_from_slice(b"data");
        out.extend_from_slice(&16u32.to_le_bytes());
        for s in samples {
            out.extend_from_slice(&s.to_le_bytes());
        }
        let d = decode(&out).expect("decode");
        assert!(d.uses_floating_point_data);
        assert_eq!(d.sample_rate, 48000.0);
        assert_eq!(d.channels[0], samples);
    }

    #[test]
    fn refuses_ogg_in_wav_and_junk() {
        // Ogg-in-WAV: is_wav is true but decode must refuse (sample_io handles it)
        let mut out = wav_pcm16(1, 44100, &[1, 2]);
        // patch fmt tag to Ogg
        out[20] = 0x4F;
        out[21] = 0x67;
        assert!(is_wav(&out));
        assert!(decode(&out).is_none());

        assert!(!is_wav(b"not a wav"));
        assert!(decode(b"RIFF\0\0\0\0WAVE").is_none());
    }

    #[test]
    fn decodes_real_fixture_16bit() {
        let d = decode(include_bytes!("../tests/fixtures/tone.wav")).expect("tone.wav");
        assert_eq!(d.num_channels(), 2);
        assert_eq!(d.bits_per_sample, 16);
        assert_eq!(d.sample_rate, 44100.0);
        assert!(d.frames() > 0);
        // a real tone: not silence
        assert!(d.channels[0].iter().any(|v| v.abs() > 0.01));
    }

    #[test]
    fn decodes_real_fixture_24bit() {
        let d = decode(include_bytes!("../tests/fixtures/tone24.wav")).expect("tone24.wav");
        assert_eq!(d.num_channels(), 1);
        assert_eq!(d.bits_per_sample, 24);
        assert_eq!(d.sample_rate, 44100.0);
        assert!(d.frames() > 0);
    }

    #[test]
    fn truncation_never_panics() {
        let full = include_bytes!("../tests/fixtures/tone.wav");
        for cut in [0, 4, 12, 20, 40, 60, full.len() / 2, full.len() - 1] {
            let _ = decode(&full[..cut.min(full.len())]);
        }
    }

    fn chunk(id: &[u8; 4], body: &[u8]) -> Vec<u8> {
        let mut out = id.to_vec();
        out.extend_from_slice(&(body.len() as u32).to_le_bytes());
        out.extend_from_slice(body);
        if body.len() & 1 != 0 {
            out.push(0);
        }
        out
    }

    fn riff(chunks: Vec<u8>) -> Vec<u8> {
        let mut out = b"RIFF".to_vec();
        out.extend_from_slice(&(chunks.len() as u32).to_le_bytes());
        out.extend_from_slice(b"WAVE");
        out.extend_from_slice(&chunks);
        out
    }

    fn fmt_body(tag: u16, channels: u16, rate: u32, bits: u16) -> Vec<u8> {
        let block = (channels * bits / 8) as u16;
        let mut b = Vec::new();
        b.extend_from_slice(&tag.to_le_bytes());
        b.extend_from_slice(&channels.to_le_bytes());
        b.extend_from_slice(&rate.to_le_bytes());
        b.extend_from_slice(&(rate * block as u32).to_le_bytes());
        b.extend_from_slice(&block.to_le_bytes());
        b.extend_from_slice(&bits.to_le_bytes());
        b
    }

    fn wav(tag: u16, channels: u16, rate: u32, bits: u16, data: &[u8]) -> Vec<u8> {
        let mut chunks = chunk(b"fmt ", &fmt_body(tag, channels, rate, bits));
        chunks.extend(chunk(b"data", data));
        riff(chunks)
    }

    // RF64 / BW64: the header sizes are 0xFFFFFFFF and the ds64 chunk carries the real ones
    // (EBU Tech 3306; dr_wav reads the same layout). The data size there caps the frames.
    #[test]
    fn decodes_rf64_and_bw64_with_ds64_sizes() {
        fn rf64(magic: &[u8; 4], data: &[i16], ds64_data: u64) -> Vec<u8> {
            let pcm: Vec<u8> = data.iter().flat_map(|v| v.to_le_bytes()).collect();
            let mut out = magic.to_vec();
            out.extend_from_slice(&0xFFFF_FFFFu32.to_le_bytes());
            out.extend_from_slice(b"WAVE");
            let mut ds64 = Vec::new();
            ds64.extend_from_slice(&0u64.to_le_bytes()); // riff size (unused by this reader)
            ds64.extend_from_slice(&ds64_data.to_le_bytes());
            ds64.extend_from_slice(&(data.len() as u64).to_le_bytes()); // sample count
            ds64.extend_from_slice(&0u32.to_le_bytes()); // table length
            out.extend_from_slice(&chunk(b"ds64", &ds64));
            out.extend_from_slice(&chunk(b"fmt ", &fmt_body(1, 1, 22050, 16)));
            out.extend_from_slice(b"data");
            out.extend_from_slice(&0xFFFF_FFFFu32.to_le_bytes());
            out.extend_from_slice(&pcm);
            out
        }
        for magic in [b"RF64", b"BW64"] {
            let d = decode(&rf64(magic, &[0, 1000, -1000, 32767], 8)).expect("rf64 decodes");
            assert_eq!((d.sample_rate, d.frames()), (22050.0, 4));
            assert_eq!(d.channels[0][3], 32767.0 / 32768.0);
            assert!(is_wav(&rf64(magic, &[0], 2)));
        }
        // a ds64 data size smaller than the bytes present caps the frame count
        let d = decode(&rf64(b"RF64", &[0, 1000, -1000, 32767], 4)).expect("ds64 caps");
        assert_eq!(d.frames(), 2);
        // and a ds64 promising more than the file holds decodes what is there
        let d = decode(&rf64(b"RF64", &[0, 1000], 1_000_000)).expect("ds64 past EOF");
        assert_eq!(d.frames(), 2);
    }

    #[test]
    fn refuses_malformed_headers() {
        assert!(decode(&[]).is_none());
        assert!(decode(b"RIFF").is_none());
        assert!(decode(b"RIFF\0\0\0\0WAVE").is_none());

        // a fmt chunk truncated below its 16-byte minimum
        let mut chunks = chunk(b"fmt ", &[1, 0, 1, 0]);
        chunks.extend(chunk(b"data", &[0, 0]));
        assert!(decode(&riff(chunks)).is_none());

        // zero channels / rate / bit depth
        assert!(decode(&wav(1, 0, 44100, 16, &[0, 0])).is_none());
        assert!(decode(&wav(1, 1, 0, 16, &[0, 0])).is_none());
        assert!(decode(&wav(1, 1, 44100, 0, &[0, 0])).is_none());
    }

    #[test]
    fn an_unsupported_pcm_depth_reads_as_silence_like_the_tools_reader() {
        // tools/WavReader.h: bits / 8 bytes per sample, and read() returns 0.0f for 12 bits.
        let d = decode(&wav(1, 1, 44100, 12, &[0x10, 0x20, 0x30])).expect("12-bit yields frames");
        assert_eq!((d.frames(), d.bits_per_sample), (3, 12));
        assert!(d.channels[0].iter().all(|&v| v == 0.0));

        // stereo: one frame is two bytes
        let d = decode(&wav(1, 2, 44100, 12, &[1, 2, 3, 4, 5, 6])).expect("12-bit stereo");
        assert_eq!((d.frames(), d.num_channels()), (3, 2));
        assert!(d.channels.iter().all(|c| c.iter().all(|&v| v == 0.0)));

        // 20-bit: two bytes per sample, still silence
        let d = decode(&wav(1, 1, 44100, 20, &[0xFF; 8])).expect("20-bit");
        assert_eq!(d.frames(), 4);
        assert!(d.channels[0].iter().all(|&v| v == 0.0));

        // an empty data chunk: a reader with no frames
        let d = decode(&wav(1, 1, 44100, 12, &[])).expect("12-bit, empty data");
        assert_eq!(d.frames(), 0);

        // a sub-byte depth would divide by zero in the C++ reader: refused
        assert!(decode(&wav(1, 1, 44100, 4, &[0; 4])).is_none());
    }

    #[test]
    fn refuses_non_pcm_format_codes_even_without_samples() {
        for tag in [2u16, 6, 0x11, 0x55] {
            assert!(decode(&wav(tag, 1, 44100, 16, &[0, 0])).is_none(), "tag {tag:#x}");
            // an empty data chunk used to slip through: no sample was ever read
            assert!(decode(&wav(tag, 1, 44100, 16, &[])).is_none(), "tag {tag:#x}, empty data");
        }
        // FL's Ogg-in-WAV is not PCM either
        assert!(decode(&wav(0x674F, 1, 44100, 16, &[])).is_none());
        assert!(decode(&wav(0x674F, 1, 44100, 16, &[0, 0])).is_none());
    }

    #[test]
    fn refuses_a_short_extensible_fmt() {
        // WAVE_FORMAT_EXTENSIBLE with a 16-byte fmt body: JUCE refuses it (needs 40).
        assert!(decode(&wav(0xFFFE, 1, 44100, 16, &[0, 0])).is_none());

        // the full 40-byte form with a PCM subformat decodes
        let mut fmt = fmt_body(0xFFFE, 1, 44100, 16);
        fmt.extend_from_slice(&22u16.to_le_bytes()); // cbSize
        fmt.extend_from_slice(&16u16.to_le_bytes()); // valid bits
        fmt.extend_from_slice(&4u32.to_le_bytes()); // channel mask
        fmt.extend_from_slice(&1u16.to_le_bytes()); // subformat GUID: PCM
        fmt.extend_from_slice(&[0u8; 14]);
        let mut chunks = chunk(b"fmt ", &fmt);
        chunks.extend(chunk(b"data", &[0, 0, 1, 0]));
        let d = decode(&riff(chunks)).expect("extensible PCM decodes");
        assert_eq!(d.frames(), 2);
    }

    #[test]
    fn skips_unknown_and_odd_sized_chunks() {
        let mut chunks = chunk(b"JUNK", &[1, 2, 3]); // odd size, padded
        let mut fmt = fmt_body(1, 1, 44100, 16);
        fmt.push(0xAA); // odd fmt size: 17 bytes, still parseable
        chunks.extend(chunk(b"fmt ", &fmt));
        chunks.extend(chunk(b"LIST", &[0; 5]));
        chunks.extend(chunk(b"data", &[0, 0, 1, 0]));
        let d = decode(&riff(chunks)).expect("decodes around unknown / odd chunks");
        assert_eq!(d.frames(), 2);
    }

    #[test]
    fn truncated_and_oversized_chunks_use_what_is_present() {
        // data claims 100 bytes but only 3 follow
        let mut chunks = chunk(b"fmt ", &fmt_body(1, 1, 44100, 16));
        chunks.extend_from_slice(b"data");
        chunks.extend_from_slice(&100u32.to_le_bytes());
        chunks.extend_from_slice(&[0, 0, 1]);
        let d = decode(&riff(chunks)).expect("decodes the present bytes");
        assert_eq!(d.frames(), 1); // 3 bytes / 2

        // data claims 0xFFFFFFFF bytes
        let mut chunks = chunk(b"fmt ", &fmt_body(1, 1, 44100, 16));
        chunks.extend_from_slice(b"data");
        chunks.extend_from_slice(&u32::MAX.to_le_bytes());
        chunks.extend_from_slice(&[0, 0, 1, 0, 2, 0]);
        let d = decode(&riff(chunks)).expect("decodes the present bytes");
        assert_eq!(d.frames(), 3);
    }

    #[test]
    fn last_data_chunk_wins_like_juce_and_the_tools_reader() {
        // Both scan every chunk and overwrite on each `data`; the last one is the audio.
        let mut chunks = chunk(b"fmt ", &fmt_body(1, 1, 44100, 16));
        chunks.extend(chunk(b"data", &[0, 0, 1, 0]));
        chunks.extend(chunk(b"data", &[2, 0]));
        let d = decode(&riff(chunks)).expect("decode");
        assert_eq!(d.frames(), 1);
        assert!((d.channels[0][0] - 2.0 / 32768.0).abs() < 1e-9);

        // data before fmt, then another data: still the last data chunk
        let mut chunks = chunk(b"data", &[0, 0]);
        chunks.extend(chunk(b"fmt ", &fmt_body(1, 1, 44100, 16)));
        chunks.extend(chunk(b"data", &[1, 0]));
        let d = decode(&riff(chunks)).expect("decode");
        assert_eq!(d.frames(), 1);
        assert!((d.channels[0][0] - 1.0 / 32768.0).abs() < 1e-9);
    }

    #[test]
    fn a_truncated_fmt_keeps_the_last_complete_one() {
        // A `fmt ` shorter than 16 bytes is skipped, not read as a format that clears the earlier one.
        let mut chunks = chunk(b"fmt ", &fmt_body(1, 1, 44100, 16));
        chunks.extend(chunk(b"fmt ", &[1, 0, 1, 0]));
        chunks.extend(chunk(b"data", &[1, 0, 2, 0]));
        let d = decode(&riff(chunks)).expect("keeps the complete fmt");
        assert_eq!((d.frames(), d.sample_rate), (2, 44100.0));
        assert!((d.channels[0][1] - 2.0 / 32768.0).abs() < 1e-9);
    }

    #[test]
    fn known_sample_arrays_across_depths_and_channels() {
        // 24-bit mono, 96 kHz: sign extension and the 2^23 scale.
        let data = [0x01, 0x00, 0x00, 0xFF, 0xFF, 0x7F, 0x00, 0x00, 0x80, 0xFF, 0xFF, 0xFF];
        let d = decode(&wav(1, 1, 96000, 24, &data)).expect("24-bit");
        assert_eq!((d.sample_rate, d.num_channels(), d.frames()), (96000.0, 1, 4));
        let want = [1.0 / 8_388_608.0, 8_388_607.0 / 8_388_608.0, -1.0, -1.0 / 8_388_608.0];
        for (got, want) in d.channels[0].iter().zip(want) {
            assert!((got - want).abs() < 1e-9, "{got} != {want}");
        }

        // 32-bit stereo, 48 kHz: full-scale, minimum, zero and half-scale.
        let mut data = Vec::new();
        for v in [i32::MAX, i32::MIN, 0, 1 << 30, -(1 << 30), 1] {
            data.extend_from_slice(&v.to_le_bytes());
        }
        let d = decode(&wav(1, 2, 48000, 32, &data)).expect("32-bit stereo");
        assert_eq!((d.sample_rate, d.num_channels(), d.frames()), (48000.0, 2, 3));
        assert!((d.channels[0][0] - i32::MAX as f32 / 2_147_483_648.0).abs() < 1e-9);
        assert_eq!(d.channels[1][0], -1.0);
        assert_eq!(d.channels[0][1], 0.0);
        assert_eq!(d.channels[1][1], 0.5);
        assert_eq!(d.channels[0][2], -0.5);
        assert!((d.channels[1][2] - 1.0 / 2_147_483_648.0).abs() < 1e-12);
    }

    #[test]
    fn data_before_fmt_still_decodes() {
        let mut chunks = chunk(b"data", &[0, 0, 1, 0]);
        chunks.extend(chunk(b"fmt ", &fmt_body(1, 1, 44100, 16)));
        let d = decode(&riff(chunks)).expect("decodes");
        assert_eq!(d.frames(), 2);
    }

    #[test]
    fn decodes_smpl_loop_and_rejects_invalid_bounds() {
        let mut wav = wav_pcm16(1, 44100, &[0; 100]);
        let mut smpl = vec![0u8; 36 + 24];
        smpl[28..32].copy_from_slice(&1u32.to_le_bytes()); // cSampleLoops = 1
        smpl[36 + 8..36 + 12].copy_from_slice(&10u32.to_le_bytes()); // dwStart = 10
        smpl[36 + 12..36 + 16].copy_from_slice(&49u32.to_le_bytes()); // dwEnd = 49 -> exclusive 50
        wav.extend_from_slice(b"smpl");
        wav.extend_from_slice(&(smpl.len() as u32).to_le_bytes());
        wav.extend_from_slice(&smpl);
        let body_len = (wav.len() - 8) as u32;
        wav[4..8].copy_from_slice(&body_len.to_le_bytes());

        assert_eq!(decode_smpl_loop(&wav, 100), Some((10, 50)));
        assert_eq!(decode_smpl_loop(&wav, 50), Some((10, 50)));
        // end > frames is rejected
        assert_eq!(decode_smpl_loop(&wav, 49), None);
        // zero loops is rejected
        let mut no_loops = wav.clone();
        let smpl_pos = no_loops.len() - smpl.len() + 28;
        no_loops[smpl_pos..smpl_pos + 4].copy_from_slice(&0u32.to_le_bytes());
        assert_eq!(decode_smpl_loop(&no_loops, 100), None);
    }
}
