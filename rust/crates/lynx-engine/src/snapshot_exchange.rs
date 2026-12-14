//! Port of `src/core/SnapshotExchange.h`: hands immutable objects from the UI to the audio thread
//! without locks or allocation / deallocation on the audio thread.
//!
//! - UI: `publish(next)` puts it in the inbox (replacing one not yet read);
//!   `collect_garbage()` frees the objects the audio thread returned.
//! - Audio: `acquire()` takes the most recent and returns the previous one for the UI to free.
//!
//! Only one UI thread and one audio thread may use the same instance.
//!
//! How many snapshots the audio side may hold between two collections is 8 (the C++'s
//! `retired` slots): with no free slot `acquire` keeps the current snapshot and tries again
//! on the next block.
//!
//! The C++ keeps raw `const T*` in atomics. Rust cannot express that sharing safely, so this
//! port keeps the same raw-pointer atomics (`AtomicPtr` plus an `UnsafeCell` for the audio
//! thread's `active`), like `live_event_queue.rs` does for its SPSC queue: the exchange's
//! contract (one UI thread, one audio thread, `Held` given back on the audio side) is what makes
//! the accesses sound.

use std::marker::PhantomData;
use std::ops::Deref;
use std::ptr::NonNull;
use std::sync::atomic::{AtomicPtr, Ordering};

/// The snapshots the audio side may hold returned but not yet collected (`retired` in the C++).
pub const RETIRED_SLOTS: usize = 8;

/// A snapshot taken out with [`SnapshotExchange::acquire_holding`]: the audio side owns it until
/// it is given back with [`SnapshotExchange::retire`] (or dropped, which leaks it, as the C++
/// leaks a pointer that is never retired).
pub struct Held<T> {
    ptr: NonNull<T>,
    // The audio side's own: never moved to another thread.
    _thread: PhantomData<*const ()>,
}

impl<T> Held<T> {
    fn new(ptr: *mut T) -> Option<Self> {
        NonNull::new(ptr).map(|ptr| Self { ptr, _thread: PhantomData })
    }
}

impl<T> Deref for Held<T> {
    type Target = T;
    fn deref(&self) -> &T {
        // SAFETY: the snapshot is alive until it is retired (or leaked).
        unsafe { self.ptr.as_ref() }
    }
}

/// Hands immutable snapshots from the UI to the audio thread (the C++ `SnapshotExchange<T>`).
pub struct SnapshotExchange<T> {
    incoming: AtomicPtr<T>,
    retired: [AtomicPtr<T>; RETIRED_SLOTS],
    /// Only the audio thread touches it (the C++ `active`).
    active: std::cell::UnsafeCell<*mut T>,
    /// The owner's disposer for the objects the audio thread returned (the C++ `dispose`): set
    /// before the first publish; without it they are freed at once.
    dispose: Option<Box<dyn Fn(Box<T>) + Send + Sync>>,
}

// SAFETY: the exchange moves `Box<T>` between threads and hands `&T` to the audio thread only;
// its contract is one UI thread and one audio thread (T: Send is what crosses).
unsafe impl<T: Send> Send for SnapshotExchange<T> {}
unsafe impl<T: Send> Sync for SnapshotExchange<T> {}

impl<T> Default for SnapshotExchange<T> {
    fn default() -> Self {
        Self::new()
    }
}

impl<T> SnapshotExchange<T> {
    pub fn new() -> Self {
        Self {
            incoming: AtomicPtr::new(std::ptr::null_mut()),
            retired: std::array::from_fn(|_| AtomicPtr::new(std::ptr::null_mut())),
            active: std::cell::UnsafeCell::new(std::ptr::null_mut()),
            dispose: None,
        }
    }

    /// The owner's disposer for returned snapshots (set before the first publish): it takes
    /// ownership of each one, so it may free it later outside the collecting callback.
    pub fn set_dispose(&mut self, dispose: impl Fn(Box<T>) + Send + Sync + 'static) {
        self.dispose = Some(Box::new(dispose));
    }

    /// Frees a snapshot nobody can reach any more: the owner's `dispose`, or at once.
    fn release(&self, old: *mut T) {
        if old.is_null() {
            return;
        }
        // SAFETY: `old` came from Box::into_raw and was swapped out of the exchange (or replaced
        // in the inbox) by its only owner, so no other party holds it.
        let boxed = unsafe { Box::from_raw(old) };
        match &self.dispose {
            Some(dispose) => dispose(boxed),
            None => drop(boxed),
        }
    }

    fn active(&self) -> *mut T {
        // SAFETY: the audio thread is the only writer of `active`, and it reads it under the
        // exchange's contract (no concurrent write while a & is handed out).
        unsafe { *self.active.get() }
    }

    /// UI: publishes `next`; one not yet read goes the way the returned ones go.
    pub fn publish(&self, next: Box<T>) {
        self.collect_garbage();
        // An unread one is simply swapped. It goes the way the returned ones go: with no audio
        // callback running every publish replaces an unread snapshot, and freeing it here would
        // free it inside whatever called publish.
        let unread = self.incoming.swap(Box::into_raw(next), Ordering::AcqRel);
        self.release(unread);
    }

    /// UI: frees the objects the audio thread returned.
    pub fn collect_garbage(&self) {
        for slot in &self.retired {
            let old = slot.swap(std::ptr::null_mut(), Ordering::AcqRel);
            self.release(old);
        }
    }

    /// Audio: is a newer snapshot waiting?
    pub fn has_incoming(&self) -> bool {
        !self.incoming.load(Ordering::Relaxed).is_null()
    }

    /// Audio: the current snapshot (None before the first publish).
    pub fn acquire(&self) -> Option<&T> {
        let active = self.active();
        if self.incoming.load(Ordering::Relaxed).is_null() {
            // SAFETY: `active` stays alive until it is replaced by a later acquire.
            return unsafe { active.as_ref() };
        }

        // Needs a free slot to return the previous one; with no slot, keeps the current one and
        // tries again on the next block.
        let mut free_slot = None;
        if !active.is_null() {
            for slot in &self.retired {
                if slot.load(Ordering::Acquire).is_null() {
                    free_slot = Some(slot);
                    break;
                }
            }
            if free_slot.is_none() {
                // SAFETY: as above.
                return unsafe { active.as_ref() };
            }
        }

        let next = self.incoming.swap(std::ptr::null_mut(), Ordering::AcqRel);
        if next.is_null() {
            // SAFETY: as above.
            return unsafe { active.as_ref() };
        }
        if let Some(slot) = free_slot {
            slot.store(active, Ordering::Release);
        }
        // SAFETY: the audio thread is the only writer of `active`.
        unsafe { *self.active.get() = next };
        // SAFETY: `next` is alive: it is the active snapshot now.
        unsafe { next.as_ref() }
    }

    /// Audio (render-ahead): like `acquire`, but the previous snapshot is handed back to the
    /// caller (the second item) instead of being returned to the UI; the caller gives it back
    /// with `retire`. The second item stays None when nothing new was taken.
    pub fn acquire_holding(&self) -> (Option<&T>, Option<Held<T>>) {
        let next = self.incoming.swap(std::ptr::null_mut(), Ordering::AcqRel);
        if next.is_null() {
            let active = self.active();
            // SAFETY: as above.
            return (unsafe { active.as_ref() }, None);
        }
        // SAFETY: the audio thread is the only writer of `active`.
        let previous = unsafe { std::mem::replace(&mut *self.active.get(), next) };
        // SAFETY: `next` is alive: it is the active snapshot now.
        (unsafe { next.as_ref() }, Held::new(previous))
    }

    /// Audio: a snapshot taken out with `acquire_holding` goes back to the UI to be freed. Err
    /// (the same `Held`) when no slot is free now: try again on a later block.
    pub fn retire(&self, old: Held<T>) -> Result<(), Held<T>> {
        for slot in &self.retired {
            if slot.load(Ordering::Acquire).is_null() {
                slot.store(old.ptr.as_ptr(), Ordering::Release);
                std::mem::forget(old);
                return Ok(());
            }
        }
        Err(old)
    }
}

impl<T> Drop for SnapshotExchange<T> {
    fn drop(&mut self) {
        // The C++ destructor clears `dispose` and deletes everything it holds (retired ones too).
        let free = |ptr: *mut T| {
            if !ptr.is_null() {
                // SAFETY: every pointer in the exchange came from Box::into_raw and is dropped once.
                drop(unsafe { Box::from_raw(ptr) });
            }
        };
        free(self.incoming.swap(std::ptr::null_mut(), Ordering::AcqRel));
        // SAFETY: &mut self: the audio thread is done with it.
        free(unsafe { *self.active.get() });
        for slot in &self.retired {
            free(slot.swap(std::ptr::null_mut(), Ordering::AcqRel));
        }
    }
}
