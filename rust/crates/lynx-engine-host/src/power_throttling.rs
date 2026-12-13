//! Port of `src/platform/PowerThrottling.h`: Windows power throttling (EcoQoS) and LYNX's audio threads.
//!
//! The audio threads opt out, one call per thread at its start; while an audio device is open the whole
//! process opts out too, counted (each `true` matched by one `false`). The Windows calls are behind
//! [`PowerBackend`]; elsewhere ([`NoPowerThrottling`]) they do nothing, as in the C++.

use std::sync::{Mutex, OnceLock};

/// The OS power-throttling calls.
pub trait PowerBackend {
    /// The calling thread runs at full speed whatever the system decides (false: no such setting).
    fn opt_out_of_thread(&self) -> bool;
    /// The calling thread joins MMCSS "Pro Audio" at critical priority and opts out.
    fn become_pro_audio(&self);
    /// The whole process at full speed (`on`) or back to the system's choice.
    fn set_process_full_speed(&self, on: bool) -> bool;
    /// 1 = opted out, 0 = the system decides, -1 = unknown.
    fn thread_state(&self) -> i32;
}

/// macOS / Linux: nothing.
pub struct NoPowerThrottling;

impl PowerBackend for NoPowerThrottling {
    fn opt_out_of_thread(&self) -> bool {
        false
    }
    fn become_pro_audio(&self) {}
    fn set_process_full_speed(&self, _on: bool) -> bool {
        false
    }
    fn thread_state(&self) -> i32 {
        -1
    }
}

fn holders() -> &'static Mutex<i32> {
    static HOLDERS: OnceLock<Mutex<i32>> = OnceLock::new();
    HOLDERS.get_or_init(|| Mutex::new(0))
}

/// The whole process at full speed (`on`) or back to the system's choice. Counted: the process opts out
/// while at least one caller holds it on. Message thread (device start / stop).
pub fn hold_process_full_speed(backend: &dyn PowerBackend, on: bool) -> bool {
    let mut holders = holders().lock().unwrap_or_else(|e| e.into_inner());
    let before = *holders;
    *holders = if on { before + 1 } else { (before - 1).max(0) };
    if (before > 0) == (*holders > 0) {
        return true;
    }
    backend.set_process_full_speed(*holders > 0)
}

pub fn opt_out_of_power_throttling(backend: &dyn PowerBackend) -> bool {
    backend.opt_out_of_thread()
}

pub fn become_pro_audio_thread(backend: &dyn PowerBackend) {
    backend.become_pro_audio();
}

pub fn power_throttling_opt_out(backend: &dyn PowerBackend) -> i32 {
    backend.thread_state()
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicUsize, Ordering};

    #[derive(Default)]
    struct Fake {
        thread_opts: AtomicUsize,
        process_calls: Mutex<Vec<bool>>,
    }
    impl PowerBackend for Fake {
        fn opt_out_of_thread(&self) -> bool {
            self.thread_opts.fetch_add(1, Ordering::SeqCst);
            true
        }
        fn become_pro_audio(&self) {
            self.thread_opts.fetch_add(1, Ordering::SeqCst);
        }
        fn set_process_full_speed(&self, on: bool) -> bool {
            self.process_calls.lock().unwrap().push(on);
            true
        }
        fn thread_state(&self) -> i32 {
            1
        }
    }

    #[test]
    fn the_process_opt_out_is_counted() {
        let f = Fake::default();
        assert!(hold_process_full_speed(&f, true));
        assert!(hold_process_full_speed(&f, true));
        assert!(hold_process_full_speed(&f, false));
        assert_eq!(*f.process_calls.lock().unwrap(), vec![true]); // still held: no OS call
        assert!(hold_process_full_speed(&f, false));
        assert_eq!(*f.process_calls.lock().unwrap(), vec![true, false]);
        // never below zero
        assert!(hold_process_full_speed(&f, false));
        assert_eq!(*f.process_calls.lock().unwrap(), vec![true, false]);
        assert!(opt_out_of_power_throttling(&f));
        become_pro_audio_thread(&f);
        assert_eq!(f.thread_opts.load(Ordering::SeqCst), 2);
        assert_eq!(power_throttling_opt_out(&f), 1);

        let n = NoPowerThrottling;
        assert!(!opt_out_of_power_throttling(&n));
        become_pro_audio_thread(&n);
        assert!(!hold_process_full_speed(&n, true));
        assert!(!hold_process_full_speed(&n, false));
        assert_eq!(power_throttling_opt_out(&n), -1);
    }
}
