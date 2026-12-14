//! The deeper half of the 32-bit plugin bridge and the plugin sandbox: the real OS channel, process
//! supervision and the worker lifecycle. `lynx-bridge` has the portable protocol (the message tree, the
//! shared-block layout, the parent / child dispatch); this crate owns the operating-system side that was
//! still missing there.
//!
//!  - [`shm`]: the real `SandboxChannel` (`engine/SandboxShared.h`) - POSIX shared memory with
//!    process-shared semaphores, macOS named FIFOs, Windows named mapping and events - and its layout;
//!  - [`wire`]: byte compatibility with JUCE's `ValueTree` stream, so a Rust bridge and a C++ LYNX can
//!    talk to each other;
//!  - [`supervise`]: the child-process watch (crash noticed at once), the death ring the UI reads and the
//!    teardown threads;
//!  - [`lifecycle`]: the sandbox modes and group keys, the separate-process list and the running group
//!    registry;
//!  - [`worker`]: the worker process's receive / dispatch / send loop and its command line;
//!  - [`host`]: `lynx-bridge`'s plugin host - the `AudioPluginInstance` adapter with
//!    `prepare_plugin` and state capture, the editor widget behind `EditorHost` - running over
//!    this crate's pipe and worker loop;
//!  - [`session`]: the parent-side session naming (`LYNX-sandbox-<pid>-<n>`) and
//!    `createSandboxedPlugin`'s error / watch decisions;
//!  - [`bitness`]: 32-bit PE module / VST3 bundle detection and the `plugin-bits.txt` cache;
//!  - [`sandbox_log`]: the `LYNX_SANDBOX_LOG` diagnostics (`processTag` / `trace`).
//!
//! See `PORTING.md` for what is ported, what it skips and the remaining OS/JUCE glue.

pub mod bitness;
pub mod host;
pub mod lifecycle;
#[cfg(any(unix, windows))]
pub mod pipe;
pub mod sandbox_log;
pub mod session;
pub mod shm;
pub mod supervise;
pub mod wire;
pub mod worker;
