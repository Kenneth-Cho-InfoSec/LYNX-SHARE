//! The host's sample-library slice of `src/engine/SampleLibrary.{h,cpp}`.
//!
//! Duplication check: the cache itself (shared decoded samples, disk cache, stretch cache) is
//! `lynx-engine-e::sample_library` and is reused, not copied. What the host adds is the decoder
//! wiring the C++ gets from JUCE's `AudioFormatManager`: a real [`CodecDecoder`] behind the
//! `SampleDecoder` trait — WAV/AIFF from `lynx-engine-e`, and FLAC / MP3 / Ogg Vorbis / WavPack
//! from `lynx-codecs` (`audio::decode`, with `lynx-codecs-b`'s Ogg-in-WAV) — dispatched by
//! extension first, then by signature for extensionless/wrongly-named files.

use std::path::Path;
use std::sync::Arc;

use lynx_engine::time_stretch::SampleData;

pub use lynx_engine_e::sample_library::{cache_folder, DiskCache, MemoryUse, SampleLibrary, STREAM_ABOVE_SECONDS};

/// Decodes one sample file by extension, then by signature (`None`: unknown or damaged).
#[derive(Default)]
pub struct CodecDecoder;

impl CodecDecoder {
    pub fn decode_path(&self, path: &Path) -> Option<SampleData> {
        let bytes = std::fs::read(path).ok()?;
        self.decode_bytes(path, &bytes)
    }

    pub fn decode_bytes(&self, path: &Path, bytes: &[u8]) -> Option<SampleData> {
        if let Some(d) = lynx_engine_e::sample_library::decode_by_extension(path, bytes) {
            return Some(d);
        }
        // signature dispatch: WAV/AIFF (engine-e), then FLAC, MP3, Ogg Vorbis, WavPack (lynx-codecs)
        if let Some(d) =
            lynx_engine_e::sample_library::decode_wav(bytes).or_else(|| lynx_engine_e::sample_library::decode_aiff(bytes))
        {
            return Some(d);
        }
        let d = lynx_codecs::audio::decode(bytes)?;
        let mut channels = d.channels.into_iter();
        let left = channels.next()?;
        let right = channels.next().unwrap_or_default();
        if left.is_empty() {
            return None;
        }
        Some(SampleData { sample_rate: d.sample_rate, left, right, ..Default::default() })
    }

    /// Seconds of audio in the file (0 when unreadable) — the FL-export sample-length probe.
    pub fn sample_seconds(&self, path: &Path) -> f64 {
        self.decode_path(path).map(|d| if d.sample_rate > 0.0 { d.frames() as f64 / d.sample_rate } else { 0.0 }).unwrap_or(0.0)
    }
}

impl lynx_engine_e::sample_library::SampleDecoder for CodecDecoder {
    fn decode(&self, path: &Path) -> Option<SampleData> {
        self.decode_path(path)
    }
}

/// The host's library: engine-e's shared cache over the codec decoder.
pub fn host_library() -> SampleLibrary {
    SampleLibrary::new(Box::new(CodecDecoder)).with_decoder_id(lynx_codecs::audio::DECODER_ID)
}

/// Decodes `path` for the preview player / browser.
pub fn load_for_preview(library: &SampleLibrary, path: &Path) -> Option<Arc<SampleData>> {
    library.load(path)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn wav16(frames: usize, rate: u32) -> Vec<u8> {
        let mut out = Vec::new();
        out.extend_from_slice(b"RIFF");
        out.extend_from_slice(&(36 + frames as u32 * 4).to_le_bytes());
        out.extend_from_slice(b"WAVEfmt ");
        out.extend_from_slice(&16u32.to_le_bytes());
        out.extend_from_slice(&1u16.to_le_bytes());
        out.extend_from_slice(&2u16.to_le_bytes());
        out.extend_from_slice(&rate.to_le_bytes());
        out.extend_from_slice(&(rate * 4).to_le_bytes());
        out.extend_from_slice(&4u16.to_le_bytes());
        out.extend_from_slice(&16u16.to_le_bytes());
        out.extend_from_slice(b"data");
        out.extend_from_slice(&(frames as u32 * 4).to_le_bytes());
        for i in 0..frames {
            out.extend_from_slice(&(((i as i32) * 100) as i16).to_le_bytes());
            out.extend_from_slice(&((-(i as i32) * 100) as i16).to_le_bytes());
        }
        out
    }

    #[test]
    fn wav_decodes_by_extension_and_signature_and_caches() {
        let dir = std::env::temp_dir().join(format!("lynx-host-samples-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("a.wav");
        let bytes = wav16(480, 48000);
        std::fs::write(&path, &bytes).unwrap();
        let lib = host_library();
        let d = load_for_preview(&lib, &path).unwrap();
        assert_eq!(d.frames(), 480);
        assert_eq!(d.sample_rate, 48000.0);
        assert!((d.left[1] - 100.0 / 32768.0).abs() < 1e-7);
        // shared: the same Arc on the second load
        let d2 = load_for_preview(&lib, &path).unwrap();
        assert!(Arc::ptr_eq(&d, &d2));
        // signature dispatch on a misnamed copy (still WAV content)
        let odd = dir.join("a.bin");
        std::fs::write(&odd, &bytes).unwrap();
        assert_eq!(CodecDecoder.decode_path(&odd).unwrap().frames(), 480);
        assert!((CodecDecoder.sample_seconds(&path) - 0.01).abs() < 1e-9);
        assert_eq!(CodecDecoder.sample_seconds(&dir.join("missing.wav")), 0.0);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn real_flac_fixture_decodes_through_signature_dispatch() {
        // lynx-codecs' own fixture, reached by path so the host decoder proves the codec wiring
        let fixture = Path::new(env!("CARGO_MANIFEST_DIR")).join("../lynx-codecs/tests/fixtures/flac_s16_l5.flac");
        if fixture.exists() {
            let bytes = std::fs::read(&fixture).unwrap();
            let d = CodecDecoder.decode_bytes(Path::new("noext"), &bytes).expect("FLAC via lynx-codecs");
            assert_eq!(d.sample_rate, 44100.0);
            assert!(!d.left.is_empty());
        }
    }

    #[test]
    fn garbage_is_rejected() {
        assert!(CodecDecoder.decode_bytes(Path::new("x.wav"), b"not audio").is_none());
        assert!(CodecDecoder.decode_bytes(Path::new("x.flac"), b"fLaC garbage").is_none());
    }
}
