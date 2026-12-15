//! Port of the remaining `src/platform` and `src/plugin` sources. See `PORTING.md` for what each module covers.

pub mod appimage;
pub mod clap_entry;
pub mod crash_dispatch;
pub mod crash_handlers;
pub mod crash_os;
pub mod crash_profiler;
pub mod cvwait;
pub mod file_types_os;
pub mod helper_dock;
#[cfg(target_os = "macos")]
pub mod helper_dock_mac;
pub mod linux_realtime;
pub mod lv2_defines;
pub mod mingw_fixes;
pub mod os_clipboard_files_mac;
pub mod os_keys_mac;
pub mod package_migration;
pub mod power_throttling;
pub mod prefault_memory;
pub mod thread_instructions;
pub mod window_guard;
