//! Port of `src/platform/CvWait.h` (round 190la): a timed condition-variable wait.
//!
//! The C++ has a Windows-only branch because libc++'s timed wait truncates the time left to whole milliseconds and
//! spins under 1 ms. Rust's `Condvar::wait_timeout` already sleeps the remaining time, so the contract is the same on
//! every platform: with a predicate, `true` as soon as it holds and `false` only once the timeout has passed (never
//! early); without one, one wait that may end early, as `std`'s may.

use std::sync::{Condvar, MutexGuard};
use std::time::{Duration, Instant};

/// `cv.wait_for (lock, timeout, pred)`: true when `pred` holds at the end. The lock is returned (still held).
pub fn wait_for<'a, T, P>(cv: &Condvar, mut guard: MutexGuard<'a, T>, timeout: Duration, mut pred: P) -> (MutexGuard<'a, T>, bool)
where
    P: FnMut() -> bool,
{
    let deadline = Instant::now().checked_add(timeout);
    loop {
        if pred() {
            return (guard, true);
        }
        let Some(deadline) = deadline else {
            // (a timeout too large to add to this instant: wait it out in one go, as std does)
            let (g, _) = cv.wait_timeout(guard, timeout).unwrap_or_else(|e| e.into_inner());
            return (g, pred());
        };
        let now = Instant::now();
        if now >= deadline {
            return (guard, pred());
        }
        guard = cv.wait_timeout(guard, deadline - now).unwrap_or_else(|e| e.into_inner()).0;
    }
}

/// `cv.wait_for (lock, timeout)` without a predicate: one wait (it may end early, as std's may). Returns the lock and
/// whether the timeout elapsed.
pub fn wait_for_timeout<'a, T>(cv: &Condvar, guard: MutexGuard<'a, T>, timeout: Duration) -> (MutexGuard<'a, T>, bool) {
    let (g, result) = cv.wait_timeout(guard, timeout).unwrap_or_else(|e| e.into_inner());
    (g, result.timed_out())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::{Arc, Mutex};
    use std::thread;

    // tests/Lighter190laTests.inc
    #[test]
    fn cvwait_predicate_already_true() {
        let m = Mutex::new(());
        let cv = Condvar::new();
        let l = m.lock().unwrap();
        let t0 = Instant::now();
        let (l, ok) = wait_for(&cv, l, Duration::from_millis(500), || true);
        assert!(ok);
        assert!(t0.elapsed() < Duration::from_millis(100));
        drop(l);
    }

    #[test]
    fn cvwait_times_out_never_early() {
        let m = Mutex::new(());
        let cv = Condvar::new();
        for ms in [1u64, 3, 17] {
            let l = m.lock().unwrap();
            let t0 = Instant::now();
            let (l, ok) = wait_for(&cv, l, Duration::from_millis(ms), || false);
            assert!(!ok);
            assert!(t0.elapsed() >= Duration::from_millis(ms));
            drop(l);
        }
        // (a fractional timeout too: the SampleSimilarity pause)
        let l = m.lock().unwrap();
        let t0 = Instant::now();
        let (l, ok) = wait_for(&cv, l, Duration::from_secs_f64(0.0025), || false);
        assert!(!ok);
        assert!(t0.elapsed() >= Duration::from_micros(2500));
        drop(l);
    }

    #[test]
    fn cvwait_notify_wakes_it() {
        let m = Mutex::new(());
        let ready = Arc::new(std::sync::atomic::AtomicBool::new(false));
        let cv = Arc::new(Condvar::new());
        let other = {
            let ready = ready.clone();
            let cv = cv.clone();
            thread::spawn(move || {
                thread::sleep(Duration::from_millis(20));
                ready.store(true, std::sync::atomic::Ordering::Release);
                cv.notify_all();
            })
        };
        let l = m.lock().unwrap();
        let t0 = Instant::now();
        let (l, ok) = wait_for(&cv, l, Duration::from_secs(10), || ready.load(std::sync::atomic::Ordering::Acquire));
        assert!(ok);
        assert!(t0.elapsed() < Duration::from_secs(5));
        drop(l);
        other.join().unwrap();
        // the overload without a predicate returns after at most its timeout (it may return early, as std's may)
        let l2 = m.lock().unwrap();
        let t1 = Instant::now();
        let (_l2, _timed_out) = wait_for_timeout(&cv, l2, Duration::from_millis(5));
        assert!(t1.elapsed() < Duration::from_secs(5));
    }
}
