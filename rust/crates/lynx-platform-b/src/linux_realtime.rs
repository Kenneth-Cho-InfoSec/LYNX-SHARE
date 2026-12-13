//! Port of `src/platform/LinuxRealtime.{h,cpp}`'s audio-thread registry: the threads that render audio are noted
//! once per device epoch and promoted on the next `promote_pending` (the device thread at priority 70, the others
//! at 65); the device thread's outcome and priority are what the Settings page shows.
//!
//! The registry is portable state, so it runs (and is tested) on every OS. The actual promotion is
//! `lynx-platform::realtime::promote_thread` on Linux; `current_thread_id` needs `gettid` there.

use std::sync::atomic::{AtomicBool, AtomicI32, Ordering};
use std::sync::Mutex;

use lynx_platform::realtime::{describe, Promotion, Status};

/// The slots the C++ keeps (`std::array<Slot, 64>`).
pub const MAX_SLOTS: usize = 64;

#[derive(Default)]
struct Slot {
    tid: AtomicI32,
    device: AtomicBool,
}

/// One registry per process (the C++ file's statics), but a value so tests get their own.
pub struct AudioThreadRegistry {
    slots: Vec<Slot>,
    epoch: AtomicI32,
    device_status: Mutex<Status>,
    device_priority: AtomicI32,
    device_noted: AtomicBool,
}

impl Default for AudioThreadRegistry {
    fn default() -> Self {
        Self {
            slots: (0..MAX_SLOTS).map(|_| Slot::default()).collect(),
            epoch: AtomicI32::new(1),
            device_status: Mutex::new(Status::Unknown),
            device_priority: AtomicI32::new(0),
            device_noted: AtomicBool::new(false),
        }
    }
}

thread_local! {
    /// The epoch this thread last noted itself in (the C++ `thread_local int notedEpoch`).
    static NOTED_EPOCH: std::cell::Cell<i32> = const { std::cell::Cell::new(0) };
}

impl AudioThreadRegistry {
    /// `noteAudioThread`: notes `tid` once per epoch. The first device thread of an epoch marks itself as the device
    /// one. Returns whether the thread was noted (false when it already was in this epoch or the slots are full).
    pub fn note(&self, tid: i32, device_thread: bool) -> bool {
        let now = self.epoch.load(Ordering::Relaxed);
        if NOTED_EPOCH.with(|e| e.get()) == now {
            return false;
        }
        NOTED_EPOCH.with(|e| e.set(now));
        self.place(tid, device_thread)
    }

    /// The slots part of `note`, without the per-thread epoch check (the C++ runs `note` on different threads).
    fn place(&self, tid: i32, device_thread: bool) -> bool {
        let is_device = device_thread && !self.device_noted.swap(true, Ordering::AcqRel);
        for slot in &self.slots {
            if slot.tid.compare_exchange(0, tid, Ordering::AcqRel, Ordering::Relaxed).is_ok() {
                slot.device.store(is_device, Ordering::Relaxed);
                return true;
            }
        }
        false
    }

    /// `promotePending`: promotes every noted thread; `promote(tid, wanted)` gives the answer. Returns whether the
    /// device thread's outcome changed.
    pub fn promote_pending(&self, mut promote: impl FnMut(i32, i32) -> Promotion) -> bool {
        let mut changed = false;
        for slot in &self.slots {
            let tid = slot.tid.swap(0, Ordering::AcqRel);
            if tid == 0 {
                continue;
            }
            let is_device = slot.device.swap(false, Ordering::Relaxed);
            let answer = promote(tid, if is_device { 70 } else { 65 });
            if is_device {
                *self.device_status.lock().unwrap_or_else(|e| e.into_inner()) = answer.status;
                self.device_priority.store(answer.priority, Ordering::Relaxed);
                changed = true;
            }
        }
        changed
    }

    pub fn status(&self) -> Status {
        *self.device_status.lock().unwrap_or_else(|e| e.into_inner())
    }

    pub fn device_priority(&self) -> i32 {
        self.device_priority.load(Ordering::Relaxed)
    }

    /// `resetForNewDevice`: the next device starts a new epoch (its threads note themselves again).
    pub fn reset_for_new_device(&self) {
        self.device_noted.store(false, Ordering::Relaxed);
        *self.device_status.lock().unwrap_or_else(|e| e.into_inner()) = Status::Unknown;
        self.device_priority.store(0, Ordering::Relaxed);
        self.epoch.fetch_add(1, Ordering::Relaxed);
    }

    /// The Settings page's text.
    pub fn describe(&self) -> String {
        describe(self.status(), self.device_priority())
    }
}

/// The calling thread's id (`gettid` on Linux; 0 elsewhere, where the C++ does nothing).
pub fn current_thread_id() -> i32 {
    #[cfg(target_os = "linux")]
    {
        // SAFETY: gettid has no arguments and cannot fail.
        unsafe { libc::syscall(libc::SYS_gettid) as i32 }
    }
    #[cfg(not(target_os = "linux"))]
    {
        0
    }
}

/// Notes the calling thread in `registry`.
pub fn note_current_audio_thread(registry: &AudioThreadRegistry, device_thread: bool) {
    registry.note(current_thread_id(), device_thread);
}

#[cfg(test)]
mod tests {
    use super::*;

    fn answer(status: Status, priority: i32) -> Promotion {
        Promotion { status, priority }
    }

    #[test]
    fn the_device_thread_is_the_first_one_and_gets_priority_70() {
        let registry = AudioThreadRegistry::default();
        // three threads in one epoch (the C++ calls note() on each): only the first device thread is the device one
        assert!(registry.place(101, true));
        assert!(registry.place(102, true));
        assert!(registry.place(103, false));

        let mut calls = Vec::new();
        let changed = registry.promote_pending(|tid, wanted| {
            calls.push((tid, wanted));
            if wanted == 70 { answer(Status::Direct, 70) } else { answer(Status::Denied, 0) }
        });
        calls.sort();
        assert_eq!(calls, vec![(101, 70), (102, 65), (103, 65)]);
        assert!(changed);
        assert_eq!(registry.status(), Status::Direct);
        assert_eq!(registry.device_priority(), 70);
        assert_eq!(registry.describe(), "SCHED_FIFO 70 (RLIMIT_RTPRIO)");
        // nothing left to promote
        assert!(!registry.promote_pending(|_, _| answer(Status::Denied, 0)));
    }

    #[test]
    fn a_thread_notes_itself_once_per_epoch() {
        let registry = AudioThreadRegistry::default();
        assert!(registry.note(1, false));
        // the same thread again in the same epoch: not noted
        assert!(!registry.note(2, false));
        registry.reset_for_new_device();
        // a new epoch: it notes itself again
        assert!(registry.note(3, false));
    }

    #[test]
    fn a_new_device_starts_a_new_epoch() {
        let registry = AudioThreadRegistry::default();
        assert!(registry.place(1, true));
        registry.promote_pending(|_, _| answer(Status::Rtkit, 20));
        assert_eq!(registry.status(), Status::Rtkit);
        registry.reset_for_new_device();
        assert_eq!(registry.status(), Status::Unknown);
        assert_eq!(registry.device_priority(), 0);
        // the device slot is free again
        assert!(registry.place(2, true));
        registry.promote_pending(|_, wanted| answer(Status::Portal, wanted));
        assert_eq!(registry.status(), Status::Portal);
        assert_eq!(registry.device_priority(), 70);
    }

    #[test]
    fn the_slots_are_bounded() {
        let registry = AudioThreadRegistry::default();
        for i in 0..MAX_SLOTS {
            assert!(registry.place((i + 1) as i32, false));
        }
        assert!(!registry.place(999, false));
        let mut promoted = 0;
        registry.promote_pending(|_, _| {
            promoted += 1;
            answer(Status::Denied, 0)
        });
        assert_eq!(promoted, MAX_SLOTS);
    }
}
