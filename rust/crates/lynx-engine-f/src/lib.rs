//! Port of the LYNX SHARE C++ engine plugin-hosting sources. See ../PORTING.md and PORTING.md here.
//!
//! Each module is one C++ translation unit. The SDKs (JUCE, ysfx, CLAP, VST2, ARA) stay outside: the logic
//! around them is ported and the SDK call sites are documented host traits.

pub mod ara_host;
pub mod clap_format;
pub mod jsfx;
pub mod plugin_host;
pub mod plugin_instance;
pub mod plugin_sandbox;
pub mod sandbox_proxy;
pub mod vst2_format;
