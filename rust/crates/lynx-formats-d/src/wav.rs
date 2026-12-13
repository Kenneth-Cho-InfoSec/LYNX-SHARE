//! WAV (RIFF WAVE) reader. The plain PCM / IEEE-float formats JUCE's `WavAudioFormat` hands the
//! sample library: 8 / 16 / 24 / 32-bit integer and 32 / 64-bit float, mono or multi-channel.
//! FL's Ogg-in-WAV samples (fmt tag 0x674F/0x6750/0x6751) are not PCM here; `sample_io` decodes
//! them through the Ogg path.

use crate::audio::DecodedAudio;

const FMT_PCM: u16 = 1;
const FMT_FLOAT: u16 = 3;
const FMT_EXTENSIBLE: u16 = 0xFFFE;
const OGG_TAGS: [u16; 3] = [0x674F, 0x6750, 0x6751];

/// Whether bytes look like a RIFF WAVE file.
pub fn is_wav(d: &[u8]) -> bool {
    d.len() >= 12 && &d[0..4] == b"RIFF" && &d[8..12] == b"WAVE"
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
    block_align: u16,
    actual_tag: u16,
}

fn parse_fmt(body: &[u8]) -> Option<Fmt> {
    if body.len() < 16 {
        return None;
    }
    let tag = le16(body, 0);
    let channels = le16(body, 2) as usize;
    let rate = le32(body, 4);
    let block_align = le16(body, 12);
    let bits = le16(body, 14);
    let mut actual_tag = tag;
    if tag == FMT_EXTENSIBLE && body.len() >= 40 {
        // WAVEFORMATEXTENSIBLE: first two bytes of the SubFormat GUID hold the real format tag.
        actual_tag = le16(body, 24);
        // Valid bits per sample sits at 18, but the container size in `bits` is what matters for
        // reading frames; keep `bits` (container).
    }
    Some(Fmt {
        tag,
        channels,
        rate,
        bits,
        block_align,
        actual_tag,
    })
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
    let mut pos = 12usize;
    while pos + 8 <= d.len() {
        let id = &d[pos..pos + 4];
        let size = le32(d, pos + 4) as usize;
        let body_start = pos + 8;
        let body_end = body_start.saturating_add(size).min(d.len());
        let body = &d[body_start..body_end];
        if id == b"fmt " {
            fmt = parse_fmt(body);
        } else if id == b"data" {
            data = Some((body_start, body_end - body_start));
            // keep scanning not needed; but some files put fmt after data rarely — be safe.
            if fmt.is_some() {
                break;
            }
        }
        pos = body_start.saturating_add(size).saturating_add(size & 1);
        if pos <= 12 {
            break;
        }
    }
    // If we broke early on data before fmt, continue scanning for fmt.
    if fmt.is_none() || data.is_none() {
        let mut pos = 12usize;
        while pos + 8 <= d.len() {
            let id = &d[pos..pos + 4];
            let size = le32(d, pos + 4) as usize;
            let body_start = pos + 8;
            let body_end = body_start.saturating_add(size).min(d.len());
            let body = &d[body_start..body_end];
            if id == b"fmt " && fmt.is_none() {
                fmt = parse_fmt(body);
            } else if id == b"data" && data.is_none() {
                data = Some((body_start, body_end - body_start));
            }
            if fmt.is_some() && data.is_some() {
                break;
            }
            pos = body_start.saturating_add(size).saturating_add(size & 1);
            if pos <= 12 {
                break;
            }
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
    let bytes_per_sample = (fmt.bits / 8) as usize;
    if bytes_per_sample == 0 {
        return None;
    }
    let frame_bytes = if fmt.block_align as usize >= fmt.channels * bytes_per_sample {
        fmt.block_align as usize
    } else {
        fmt.channels * bytes_per_sample
    };
    if frame_bytes == 0 {
        return None;
    }
    let frames = data_len / frame_bytes;
    let mut out = vec![Vec::with_capacity(frames); fmt.channels];
    for f in 0..frames {
        for c in 0..fmt.channels {
            let at = data_off + f * frame_bytes + c * bytes_per_sample;
            let v = read_sample(d, at, bytes_per_sample, fmt.bits, fmt.actual_tag)?;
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
