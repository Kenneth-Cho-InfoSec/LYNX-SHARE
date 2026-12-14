//! WavPack decoding, ported from the vendored official decoder
//! (`third_party/wavpack`) and the LYNX SHARE wrapper `src/core/WavPack.cpp`.

mod bitstream;
mod decorr;
mod dsd;
mod entropy;
mod file;
mod floats;
mod header;
mod stream;
mod tables;
mod tags;

pub use file::WavpackFile;
pub use stream::{
    OPEN_2CH_MAX, OPEN_DSD_AS_PCM, OPEN_DSD_NATIVE, OPEN_EDIT_TAGS, OPEN_NORMALIZE, OPEN_STREAMING,
    OPEN_ALT_TYPES, OPEN_TAGS, OPEN_WRAPPER,
};
pub use tags::{ApeItem, ApeTagHeader, Id3Tag, LoadedTag, parse_ape_items};

/// Decoded audio, matching the C++ `lynx::DecodedAudio`.
#[derive(Clone, Debug, Default)]
pub struct DecodedAudio {
    /// Planar channels, each in −1..1 (or the raw float range for float data).
    pub channels: Vec<Vec<f32>>,
    pub sample_rate: f64,
}

/// `decodeWavPack()`: decode a complete in-memory `.wv` file to planar float
/// channels. Returns `None` if the file is not valid, unsupported, or empty.
pub fn decode_wavpack(data: &[u8]) -> Option<DecodedAudio> {
    decode_wavpack_result(data).ok()
}

/// Like [`decode_wavpack`], but with the reason for a failure.
pub fn decode_wavpack_result(data: &[u8]) -> Result<DecodedAudio, String> {
    if data.len() < 32 || &data[0..4] != b"wvpk" {
        return Err("not a WavPack file".into());
    }

    let mut file = WavpackFile::open(data)?;

    let channels = file.num_channels();
    let total = file.total_samples();
    let is_float = file.is_float();
    let bits = file.bits_per_sample();
    let sample_rate = file.sample_rate();

    if channels < 1
        || channels > 2
        || total <= 0
        || total > (1i64 << 31)
        || sample_rate < 1000
        || !(1..=32).contains(&bits)
    {
        return Err("unsupported WavPack format".into());
    }

    let ch = channels as usize;
    let total = total as usize;
    let mut out = DecodedAudio {
        channels: vec![vec![0.0f32; total]; ch],
        sample_rate: sample_rate as f64,
    };
    let scale = if is_float {
        1.0f32
    } else {
        1.0f32 / (1u32 << (bits - 1)) as f32
    };
    let mut buffer = vec![0i32; 4096 * ch];
    let mut done = 0usize;

    while done < total {
        let want = std::cmp::min(4096, total - done) as u32;
        let got = file.unpack_samples(&mut buffer, want) as usize;

        if got == 0 {
            break;
        }

        for i in 0..got {
            for c in 0..ch {
                let raw = buffer[i * ch + c];
                let v = if is_float {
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

    if done == 0 {
        Err("no audio decoded".into())
    } else {
        Ok(out)
    }
}
