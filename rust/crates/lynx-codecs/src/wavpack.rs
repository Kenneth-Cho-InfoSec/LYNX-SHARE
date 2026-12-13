//! Port of `src/core/WavPack.{h,cpp}`: WavPack (.wv) decoding for samples and
//! audio clips, using the pure-Rust decoder in `lynx-codecs-c` (itself a port
//! of the official vendored C library).

use lynx_codecs_c::WavpackFile;

/// Decoded audio: planar channels in −1..1, plus the sample rate.
#[derive(Clone, Debug, Default)]
pub struct DecodedAudio {
    pub channels: Vec<Vec<f32>>,
    pub sample_rate: f64,
}

/// Decodes a complete in-memory `.wv` file. `None` when the file is not valid
/// WavPack (or is a format the two-channel wrapper does not accept).
///
/// Mirrors `lynx::decodeWavPack`: at most two channels
/// (`OPEN_2CH_MAX`), normalized integer samples
/// (`OPEN_NORMALIZE`), float data reinterpreted as `f32`, non-finite values
/// replaced by zero, and `bits` in 1..=32.
pub fn decode_wavpack(data: &[u8]) -> Option<DecodedAudio> {
    if data.len() < 32 || &data[..4] != b"wvpk" {
        return None;
    }

    // WavpackFile::open uses OPEN_NORMALIZE | OPEN_2CH_MAX, like the wrapper.
    let mut file = WavpackFile::open(data).ok()?;

    let channels = file.num_channels();
    let total = file.total_samples();
    let is_float = file.is_float();
    let bits = file.bits_per_sample();
    let sample_rate = file.sample_rate();

    if !(1..=2).contains(&channels)
        || total <= 0
        || total > (1i64 << 31)
        || sample_rate < 1000
        || !(1..=32).contains(&bits)
    {
        return None;
    }

    let ch = channels as usize;
    let total = total as usize;
    let mut out = DecodedAudio {
        channels: vec![vec![0.0f32; total]; ch],
        sample_rate: sample_rate as f64,
    };
    // right-aligned integers: the C++ divides by 2^(bits-1)
    let scale = if is_float {
        1.0f32
    } else {
        1.0f32 / (1u32 << (bits - 1)) as f32
    };
    let mut buffer = vec![0i32; 4096 * ch];
    let mut done = 0usize;
    while done < total {
        let want = (4096).min(total - done) as u32;
        let got = file.unpack_samples(&mut buffer, want) as usize;
        if got == 0 {
            break;
        }
        for i in 0..got {
            for c in 0..ch {
                let raw = buffer[i * ch + c];
                let v = if is_float {
                    // the C++ memcpy's the int32 bits into a float
                    f32::from_bits(raw as u32)
                } else {
                    raw as f32 * scale
                };
                out.channels[c][done + i] = if v.is_finite() { v } else { 0.0 };
            }
        }
        done += got;
    }

    for channel in &mut out.channels {
        channel.truncate(done);
    }
    if done > 0 { Some(out) } else { None }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn raw_values(raw: &[u8], bytes: usize) -> Vec<i32> {
        match bytes {
            2 => raw
                .chunks_exact(2)
                .map(|c| i16::from_le_bytes([c[0], c[1]]) as i32)
                .collect(),
            3 => raw
                .chunks_exact(3)
                .map(|c| (i32::from_le_bytes([c[0], c[1], c[2], 0]) << 8) >> 8)
                .collect(),
            4 => raw
                .chunks_exact(4)
                .map(|c| i32::from_le_bytes([c[0], c[1], c[2], c[3]]))
                .collect(),
            _ => panic!("unexpected sample width"),
        }
    }

    // Exact PCM: the C++ wrapper scales right-aligned integers by 2^(1-bits)
    // and reinterprets float data's bits; the raw dumps are `wvunpack --raw`.
    fn check_fixture(name: &str, channels: usize, bytes: usize, bits: i32, is_float: bool) {
        let wv = match name {
            "stereo16" => include_bytes!("../tests/fixtures/stereo16.wv").as_slice(),
            "mono16" => include_bytes!("../tests/fixtures/mono16.wv").as_slice(),
            "stereo24" => include_bytes!("../tests/fixtures/stereo24.wv").as_slice(),
            "float32" => include_bytes!("../tests/fixtures/float32.wv").as_slice(),
            "hybrid" => include_bytes!("../tests/fixtures/hybrid.wv").as_slice(),
            _ => unreachable!(),
        };
        let raw = match name {
            "stereo16" => include_bytes!("../tests/fixtures/stereo16.raw").as_slice(),
            "mono16" => include_bytes!("../tests/fixtures/mono16.raw").as_slice(),
            "stereo24" => include_bytes!("../tests/fixtures/stereo24.raw").as_slice(),
            "float32" => include_bytes!("../tests/fixtures/float32.raw").as_slice(),
            "hybrid" => include_bytes!("../tests/fixtures/hybrid.raw").as_slice(),
            _ => unreachable!(),
        };

        let d = decode_wavpack(wv).unwrap_or_else(|| panic!("{name}: decodes"));
        assert_eq!(d.channels.len(), channels, "{name}");
        assert!(d.sample_rate >= 1000.0, "{name}");
        let scale = 1.0f32 / (1u32 << (bits - 1)) as f32;
        let expected: Vec<f32> = raw_values(raw, bytes)
            .into_iter()
            .map(|v| if is_float { f32::from_bits(v as u32) } else { v as f32 * scale })
            .collect();
        let frames = d.channels[0].len();
        assert_eq!(frames * channels, expected.len(), "{name}");
        for i in 0..frames {
            for c in 0..channels {
                assert_eq!(
                    d.channels[c][i].to_bits(),
                    expected[i * channels + c].to_bits(),
                    "{name}: frame {i} channel {c}"
                );
            }
        }
    }

    #[test]
    fn lossless_pcm_is_exact() {
        check_fixture("stereo16", 2, 2, 16, false);
        check_fixture("mono16", 1, 2, 16, false);
        check_fixture("stereo24", 2, 3, 24, false);
        check_fixture("float32", 2, 4, 32, true);
        check_fixture("hybrid", 2, 2, 16, false);
    }

    #[test]
    fn rejects_invalid_input() {
        assert!(decode_wavpack(&[]).is_none());
        assert!(decode_wavpack(b"wvpk").is_none());
        assert!(decode_wavpack(&[0u8; 64]).is_none());
    }

    #[test]
    fn truncated_and_corrupted_never_panic() {
        let data = include_bytes!("../tests/fixtures/stereo16.wv");
        for cut in (0..data.len()).step_by(37) {
            let _ = decode_wavpack(&data[..cut]);
        }
        for pos in (0..data.len()).step_by(53) {
            let mut bad = data.to_vec();
            bad[pos] ^= 0xff;
            let _ = decode_wavpack(&bad);
        }
    }
}
