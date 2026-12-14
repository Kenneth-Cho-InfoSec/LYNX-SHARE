//! Port of the LYNX SHARE engine C++ sources that are not in `lynx-engine` / `lynx-engine-host`: audio devices,
//! their selection and latency, MIDI hot-plug, the ASIO input drift FIFO and PipeWire's device bookkeeping.
//! See `PORTING.md`.

pub mod audio_check;
pub mod audio_device;
pub mod audio_engine;
pub mod audio_logger;
pub mod cache_check;
pub mod device_loss;
pub mod dll_asio;
pub mod input_drift;
pub mod link_sync;
pub mod mapped_file;
pub mod media_pack;
pub mod midi_devices;
pub mod pipewire;
#[cfg(target_os = "linux")]
pub(crate) mod pipewire_live;
pub mod pw_channels;
pub mod power_hints;
pub mod sample_library;
pub mod transport;
pub mod unique_samples;
pub mod xxh3;
