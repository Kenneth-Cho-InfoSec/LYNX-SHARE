//! One value handed from a non-real-time thread to the audio thread without locks or allocation on the audio side:
//! the writer fills the slot only while it is empty, the audio thread copies it out and empties it.
//!
//! Port of `core/StateHandoff.h`. The C++ used a `T` slot plus an atomic "full" flag; Rust has no generic atomic
//! `T`, so the slot is a `Mutex<Option<T>>` — `offer`/`take` keep the C++ accept/refuse contract exactly (false
//! while the previous value has not been taken yet), at the cost of one brief lock instead of a relaxed atomic.

use std::sync::Mutex;

pub struct StateHandoff<T> {
    slot: Mutex<Option<T>>,
}

impl<T> Default for StateHandoff<T> {
    fn default() -> Self {
        Self {
            slot: Mutex::new(None),
        }
    }
}

impl<T> StateHandoff<T> {
    pub fn new() -> Self {
        Self::default()
    }

    /// Writer (not the audio thread): false while the previous value has not been taken yet.
    pub fn offer(&self, value: T) -> bool {
        let mut slot = self.slot.lock().unwrap_or_else(|e| e.into_inner());
        if slot.is_some() {
            return false;
        }
        *slot = Some(value);
        true
    }

    /// Audio thread: the offered value, if any.
    pub fn take(&self) -> Option<T> {
        self.slot.lock().unwrap_or_else(|e| e.into_inner()).take()
    }

    pub fn is_full(&self) -> bool {
        self.slot.lock().unwrap_or_else(|e| e.into_inner()).is_some()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn writer_only_fills_an_empty_slot() {
        let h: StateHandoff<i32> = StateHandoff::new();
        assert_eq!(h.take(), None); // empty: nothing to take
        assert!(h.offer(41));
        assert!(!h.offer(42)); // still full: the C++ returns false, value dropped
        assert!(h.is_full());
        assert_eq!(h.take(), Some(41)); // the first value, not the refused second
        assert!(!h.is_full());
        assert_eq!(h.take(), None);
        assert!(h.offer(43)); // free again after the take
        assert_eq!(h.take(), Some(43));
    }

    #[test]
    fn carries_owned_values() {
        let h: StateHandoff<String> = StateHandoff::default();
        assert!(h.offer("session key:a".to_owned()));
        assert_eq!(h.take().as_deref(), Some("session key:a"));
    }
}
