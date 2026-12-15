//! The two "doorbells" between LYNX and a sandbox process, and an in-memory one for tests.
//!
//! The parent signals `request` when an audio block is ready; the child signals `response` when it is
//! processed. The real doorbells are OS objects (named events on Windows, process-shared semaphores on Linux,
//! named FIFOs on macOS: `SandboxChannel` in `engine/SandboxShared.h`); creating and mapping them is platform
//! glue. [`Doorbells`] is all the protocol needs from them, and [`FakeDoorbells`] is the portable
//! implementation the fake-pipe tests use.

use std::sync::{Condvar, Mutex};
use std::time::{Duration, Instant};

/// Request (parent -> child) and response (child -> parent) signalling with a timeout.
pub trait Doorbells: Send + Sync {
    fn signal_request(&self);
    fn signal_response(&self);
    /// Waits up to `timeout_ms` for a request; true when one was there (and is consumed).
    fn wait_request(&self, timeout_ms: i32) -> bool;
    /// Waits up to `timeout_ms` for a response; true when one was there (and is consumed).
    fn wait_response(&self, timeout_ms: i32) -> bool;
    /// The child has attached (mapped the shared block): the parent unlinks the name, so nothing is
    /// left behind if it dies (`SandboxSession::childAttached`). The default does nothing; the OS
    /// channel removes its name.
    fn child_attached(&self) {}
}

/// In-memory doorbells: a counter per side, waited on with a condition variable. A signal before the wait is
/// kept, as an auto-reset event / a semaphore does.
#[derive(Default)]
pub struct FakeDoorbells {
    request: Mutex<usize>,
    request_cv: Condvar,
    response: Mutex<usize>,
    response_cv: Condvar,
}

impl FakeDoorbells {
    fn signal(count: &Mutex<usize>, cv: &Condvar) {
        *count.lock().unwrap_or_else(|e| e.into_inner()) += 1;
        cv.notify_one();
    }

    fn wait(count: &Mutex<usize>, cv: &Condvar, timeout_ms: i32) -> bool {
        let deadline = Instant::now() + Duration::from_millis(timeout_ms.max(0) as u64);
        let mut pending = count.lock().unwrap_or_else(|e| e.into_inner());
        while *pending == 0 {
            let now = Instant::now();
            if now >= deadline {
                return false;
            }
            let (guard, timeout) = cv.wait_timeout(pending, deadline - now).unwrap_or_else(|e| e.into_inner());
            pending = guard;
            if timeout.timed_out() && *pending == 0 {
                return false;
            }
        }
        *pending -= 1;
        true
    }
}

impl Doorbells for FakeDoorbells {
    fn signal_request(&self) {
        Self::signal(&self.request, &self.request_cv);
    }

    fn signal_response(&self) {
        Self::signal(&self.response, &self.response_cv);
    }

    fn wait_request(&self, timeout_ms: i32) -> bool {
        Self::wait(&self.request, &self.request_cv, timeout_ms)
    }

    fn wait_response(&self, timeout_ms: i32) -> bool {
        Self::wait(&self.response, &self.response_cv, timeout_ms)
    }
}

// A shared fake: the test keeps one handle, the session owns another.
impl<T: Doorbells + ?Sized> Doorbells for std::sync::Arc<T> {
    fn signal_request(&self) {
        (**self).signal_request();
    }

    fn signal_response(&self) {
        (**self).signal_response();
    }

    fn wait_request(&self, timeout_ms: i32) -> bool {
        (**self).wait_request(timeout_ms)
    }

    fn wait_response(&self, timeout_ms: i32) -> bool {
        (**self).wait_response(timeout_ms)
    }

    fn child_attached(&self) {
        (**self).child_attached();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Arc;
    use std::thread;

    #[test]
    fn a_signal_is_kept_until_waited_for() {
        let doorbells = FakeDoorbells::default();
        assert!(!doorbells.wait_request(1));
        doorbells.signal_request();
        assert!(doorbells.wait_request(1));
        assert!(!doorbells.wait_request(1)); // one signal, one wait
    }

    #[test]
    fn a_waiting_side_wakes_on_the_signal() {
        let doorbells = Arc::new(FakeDoorbells::default());
        let waiter = {
            let doorbells = Arc::clone(&doorbells);
            thread::spawn(move || doorbells.wait_response(5000))
        };
        thread::sleep(Duration::from_millis(5));
        doorbells.signal_response();
        assert!(waiter.join().unwrap());
    }

    #[test]
    fn a_wait_times_out() {
        let doorbells = FakeDoorbells::default();
        let start = Instant::now();
        assert!(!doorbells.wait_response(10));
        assert!(start.elapsed() >= Duration::from_millis(10));
    }

    #[test]
    fn signals_accumulate_and_the_two_sides_are_independent() {
        // an auto-reset event / a semaphore keeps every signal until a wait takes it
        let doorbells = FakeDoorbells::default();
        doorbells.signal_request();
        doorbells.signal_request();
        doorbells.signal_response();
        assert!(doorbells.wait_response(1)); // the response is not the request
        assert!(!doorbells.wait_response(1));
        assert!(doorbells.wait_request(1));
        assert!(doorbells.wait_request(1));
        assert!(!doorbells.wait_request(1));
    }

    #[test]
    fn a_negative_timeout_returns_at_once() {
        let doorbells = FakeDoorbells::default();
        let start = Instant::now();
        assert!(!doorbells.wait_request(-5));
        assert!(start.elapsed() < Duration::from_millis(100));
    }

    #[derive(Default)]
    struct CountingAttach(Arc<std::sync::atomic::AtomicUsize>);

    impl Doorbells for CountingAttach {
        fn signal_request(&self) {}
        fn signal_response(&self) {}
        fn wait_request(&self, _timeout_ms: i32) -> bool {
            false
        }
        fn wait_response(&self, _timeout_ms: i32) -> bool {
            false
        }
        fn child_attached(&self) {
            self.0.fetch_add(1, std::sync::atomic::Ordering::AcqRel);
        }
    }

    #[test]
    fn the_arc_handle_forwards_every_call_including_child_attached() {
        let inner = Arc::new(CountingAttach::default());
        let handle = Arc::clone(&inner);
        let doorbells: &dyn Doorbells = &handle;
        doorbells.signal_request();
        doorbells.signal_response();
        assert!(!doorbells.wait_request(0));
        assert!(!doorbells.wait_response(0));
        doorbells.child_attached(); // the default would drop this
        assert_eq!(inner.0.load(std::sync::atomic::Ordering::Acquire), 1);
    }
}
