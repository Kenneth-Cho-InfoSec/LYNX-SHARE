//! `Scheduler.h` / `Scheduler.cpp`: re-exported from `lynx-core`'s `song::scheduler` (Scheduler is a `src/core` module
//! and lives in the model crate). This module keeps the engine's historical name for the event type.

pub use lynx_core::song::scheduler::*;

/// The engine's name for the scheduler's event type (`NoteEvent::Type` in the C++).
pub use lynx_core::song::scheduler::EventType as NoteEventType;
