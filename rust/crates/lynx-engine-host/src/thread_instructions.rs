//! Port of `src/platform/ThreadInstructions.h`: the instructions the calling thread retires in user
//! space, for `--paintbench` (the performance gate's paint cells).
//!
//! Reading the hardware counter (Linux `perf_event_open`) is behind [`InstructionCounter`]; with no
//! counter the answer is -1, as the C++ answers where the counter cannot be read.

/// A thread's retired-instruction counter.
pub trait InstructionCounter: Send {
    /// The running count, or -1 when it cannot be read.
    fn now(&self) -> i64;
    fn available(&self) -> bool;
}

/// No counter (macOS, Windows, a VM without the PMU, `perf_event_paranoid` too strict).
pub struct Unavailable;

impl InstructionCounter for Unavailable {
    fn now(&self) -> i64 {
        -1
    }
    fn available(&self) -> bool {
        false
    }
}

/// The counter of this thread.
pub struct ThreadInstructions {
    counter: Box<dyn InstructionCounter>,
}

impl ThreadInstructions {
    pub fn new(counter: Box<dyn InstructionCounter>) -> Self {
        Self { counter }
    }

    /// The running count (-1: not available); the difference of two reads is what the thread retired
    /// between them.
    pub fn now(&self) -> i64 {
        self.counter.now()
    }

    pub fn available(&self) -> bool {
        self.counter.available()
    }

    /// What the thread retired between two reads.
    pub fn between(first: i64, second: i64) -> i64 {
        if first < 0 || second < 0 { -1 } else { second - first }
    }
}

impl Default for ThreadInstructions {
    fn default() -> Self {
        Self::new(Box::new(Unavailable))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    struct Counter(i64);
    impl InstructionCounter for Counter {
        fn now(&self) -> i64 {
            self.0
        }
        fn available(&self) -> bool {
            true
        }
    }

    #[test]
    fn reads_and_differences() {
        let t = ThreadInstructions::new(Box::new(Counter(1000)));
        assert!(t.available());
        let a = t.now();
        let t = ThreadInstructions::new(Box::new(Counter(1750)));
        assert_eq!(ThreadInstructions::between(a, t.now()), 750);
        assert_eq!(ThreadInstructions::between(-1, 10), -1);
        let none = ThreadInstructions::default();
        assert!(!none.available());
        assert_eq!(none.now(), -1);
    }
}
