//! Port of `src/core/LiveEventQueue.h`: lock-free single-producer/single-consumer queues (notes played live,
//! recording). The C++ alias `LiveEventQueue = SpscQueue<NoteEvent, 256>` lives with the Scheduler's `NoteEvent`.

use std::cell::UnsafeCell;
use std::mem::MaybeUninit;
use std::sync::atomic::{AtomicUsize, Ordering};

/// A lock-free SPSC ring. `CAPACITY` must be a power of two; one slot is always kept free to tell full from empty,
/// as in the C++.
pub struct SpscQueue<T, const CAPACITY: usize> {
    items: [UnsafeCell<MaybeUninit<T>>; CAPACITY],
    write_index: AtomicUsize,
    read_index: AtomicUsize,
}

// SAFETY: the queue is single-producer / single-consumer: the producer touches the write end and the consumer the
// read end, and the release/acquire index pairs order the item accesses between them (as the C++ does).
unsafe impl<T: Send, const CAPACITY: usize> Send for SpscQueue<T, CAPACITY> {}
unsafe impl<T: Send, const CAPACITY: usize> Sync for SpscQueue<T, CAPACITY> {}

impl<T, const CAPACITY: usize> Default for SpscQueue<T, CAPACITY> {
    fn default() -> Self {
        Self::new()
    }
}

impl<T, const CAPACITY: usize> SpscQueue<T, CAPACITY> {
    const MASK: usize = CAPACITY - 1;

    pub fn new() -> Self {
        assert!(CAPACITY.is_power_of_two(), "capacity must be a power of 2");
        Self {
            items: std::array::from_fn(|_| UnsafeCell::new(MaybeUninit::uninit())),
            write_index: AtomicUsize::new(0),
            read_index: AtomicUsize::new(0),
        }
    }

    pub const fn capacity() -> usize {
        CAPACITY
    }

    /// Producer. Returns false if the queue is full (the item is dropped).
    pub fn push(&self, item: T) -> bool {
        let w = self.write_index.load(Ordering::Relaxed);
        let next = (w + 1) & Self::MASK;
        if next == self.read_index.load(Ordering::Acquire) {
            return false;
        }
        // SAFETY: single producer; the slot is free until the consumer passes it, and the release store below
        // publishes the write.
        unsafe {
            (*self.items[w].get()).write(item);
        }
        self.write_index.store(next, Ordering::Release);
        true
    }

    /// Consumer.
    pub fn pop(&self) -> Option<T> {
        let r = self.read_index.load(Ordering::Relaxed);
        if r == self.write_index.load(Ordering::Acquire) {
            return None;
        }
        // SAFETY: single consumer; the acquire load above saw the producer's release store for this slot.
        let item = unsafe { (*self.items[r].get()).assume_init_read() };
        self.read_index.store((r + 1) & Self::MASK, Ordering::Release);
        Some(item)
    }
}

impl<T, const CAPACITY: usize> Drop for SpscQueue<T, CAPACITY> {
    fn drop(&mut self) {
        let r = *self.read_index.get_mut();
        let w = *self.write_index.get_mut();
        let mut i = r;
        while i != w {
            // SAFETY: the slots between the read and write indices hold initialised items.
            unsafe { (*self.items[i].get()).assume_init_drop() };
            i = (i + 1) & (CAPACITY - 1);
        }
    }
}
