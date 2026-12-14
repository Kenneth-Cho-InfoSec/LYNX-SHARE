//! Port of the 32-bit plugin bridge and the plugin sandbox's worker IPC (`src/bridge/Bridge32Main.cpp`,
//! `src/engine/SandboxWorker.cpp`, `src/engine/SandboxShared.h`, the portable parts of
//! `src/engine/PluginSandbox.cpp`, `src/platform/HelperDock`). See PORTING.md.

pub mod audio;
pub mod application;
pub mod base64;
pub mod bridge32_main;
pub use bridge32_main as bridge;
pub mod bridge32_test;
pub mod channel;
pub mod child;
pub mod editor;
pub mod entry;
pub mod helper_dock;
pub mod message;
#[cfg(any(unix, windows))]
pub mod os_channel;
pub mod parent;
pub mod plugin;
pub mod plugin_host;
pub mod process;
pub mod remote;
pub mod sandbox;
pub mod shared;
#[cfg(test)]
pub(crate) mod test_support;
pub mod xml;
