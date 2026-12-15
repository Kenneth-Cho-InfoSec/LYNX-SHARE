//! Port of the LYNX SHARE engine-host C++ sources: audio/MIDI devices, plugin hosting formats, JSFX and
//! the bridge's process side. See `PORTING.md`.

pub mod ableton_link;
pub mod aac_encoder;
pub mod audio_engine;
pub mod audio_format;
pub mod cv_wait;
pub mod device_guard;
pub mod generator_catalog;
pub mod helper_dock;
pub mod jsfx_format;
pub mod metronome;
pub mod mp3_format;
pub mod ncw_format;
pub mod midi_file_io;
pub mod midi_sync_io;
pub mod media_pack;
pub mod power_throttling;
pub mod prefault_memory;
pub mod preview_player;
pub mod safe_write;
pub mod sample_library;
pub mod stream_prefetcher;
pub mod thread_instructions;
pub mod wav_pack_format;
pub mod standin_audio_device;
