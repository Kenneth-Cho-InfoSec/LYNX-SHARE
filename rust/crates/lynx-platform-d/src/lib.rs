//! Port of the corresponding LYNX SHARE C++ sources. See `PORTING.md`.
//!
//! This crate owns the `src/platform` / `src/plugin` files that no other `lynx-*` crate had ported
//! (survey: `rust/scripts/coverage.sh`):
//! - `os_clipboard_files` — `src/platform/OsClipboardFiles.{h,cpp}` (the system clipboard's files for
//!   Ctrl+V: CF_HDROP / NSPasteboard / X11 readers, the text fallback, the change token and the own-copy
//!   rule). `lynx-platform::clipboard` covers the same ground with command-line tools; this port keeps
//!   the C++'s native readers (direct X11 selections and the checks' fake owner included).
//! - `juce_lv2_defines` — `src/plugin/lv2/JuceLV2Defines.h` (the LV2 URI from the CLAP id), also in
//!   `lynx-platform-b` in the same terms; plus the cmake pass's other per-plugin LV2 laws from
//!   `cmake/LynxPlugins.cmake` (the effect class from the VST3 category, the `.lv2` bundle name, and
//!   the pass's reading of `src/plugin/plugins.def`: the built-line STRINGS filter, the parse regex
//!   with its "can't read" fatal, the `lv2_id` REGEX REPLACE extraction and the export-index loop).

pub mod juce_lv2_defines;
pub mod os_clipboard_files;
