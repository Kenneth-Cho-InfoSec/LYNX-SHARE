//! Sample file readers and sample I/O, ported from the LYNX SHARE C++ engine.
//!
//! - [`wav`]: RIFF WAVE (PCM / IEEE float) reader.
//! - [`mp3_format`]: `engine/Mp3Format`, MP3 / MPEG audio through `lynx-codecs`.
//! - [`wavpack_format`]: `engine/WavPackFormat`, FL's WavPack samples through `lynx-codecs-c`.
//! - [`ncw`] / [`ncw_format`]: `core/Ncw` and `engine/NcwFormat`, Kontakt's NCW.
//! - [`aac`]: `engine/AacEncoder`, M4A export through the system's encoder (none on Linux).
//! - [`sample_io`]: the file handling of `engine/SampleLibrary` (FL's Ogg-in-WAV, reader dispatch,
//!   mono reads). `MediaPack` is already ported in `lynx-engine-host`; `SampleFiles` in `lynx-core`.
//!
//! See `PORTING.md` for what was ported and what depends on the platform.

pub mod aac;
pub mod aiff;
pub mod audio;
pub mod cachebudget;
pub mod cachecheck;
pub mod contentshare;
pub mod flac;
pub mod mp3_format;
pub mod ncw;
pub mod ncw_format;
pub mod sample_io;
pub mod sample_library;
pub mod wav;
pub mod wavpack_format;

pub use audio::DecodedAudio;
