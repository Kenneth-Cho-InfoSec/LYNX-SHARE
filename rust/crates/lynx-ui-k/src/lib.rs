//! Port of the corresponding LYNX SHARE C++ sources. See ../PORTING.md.
//!
//! The Edison / audio editor / waveform family: the spectrogram, FL Edison's sample properties, Edison's view laws,
//! Edison as an effect, Edison's session/recording ring, Edison's script API, the audio clipboard, the audio check,
//! the waveform analysis and display geometry, the Wave Traveller model/engine and editor curve logic, and the sampler
//! import UI's file access. JUCE components and painting stay with the host.

pub mod audio_check;
pub mod audio_clipboard;
pub mod audio_editor_time;
pub mod audio_editor_tools;
pub mod clip_brace;
pub mod edison_fx;
pub mod edison_script;
pub mod edison_session;
pub mod edison_view;
pub mod sample_props;
pub mod sampler_import_ui;
pub mod spectrogram;
pub mod wave_analysis;
pub mod wave_traveller;
pub mod wave_traveller_editor;
pub mod waveform_view;
