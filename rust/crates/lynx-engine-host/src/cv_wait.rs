//! Port of `src/platform/CvWait.h`: a timed condition-variable wait.
//!
//! On Windows with libc++ a timed wait truncated the time left to whole milliseconds and spun when
//! under 1 ms; the fix sleeps whole milliseconds rounded up. Everywhere else it is std's wait. The
//! rounding rule is [`rounded_up_millis`], the waits are [`wait_for`] and [`wait_for_timeout`].

use std::sync::{Condvar, MutexGuard};
use std::time::Duration;

/// The Windows wait's time in milliseconds: rounded up, at least 1, at most `i32::MAX`.
pub fn rounded_up_millis(timeout: Duration) -> u64 {
    let millis = timeout.as_micros().div_ceil(1000) as u64;
    millis.clamp(1, 0x7fff_fffe)
}

/// `cv.wait_for (lock, timeout, pred)`: true when `pred` holds at the end.
pub fn wait_for<T, P>(cv: &Condvar, lock: MutexGuard<'_, T>, timeout: Duration, mut pred: P) -> bool
where
    P: FnMut() -> bool,
{
    let (_lock, _) = cv
        .wait_timeout_while(lock, timeout, |_| !pred())
        .unwrap_or_else(|e| e.into_inner());
    pred()
}

/// `cv.wait_for (lock, timeout)` without a predicate: one wait (it may end early, as std's may).
pub fn wait_for_timeout<T>(cv: &Condvar, lock: MutexGuard<'_, T>, timeout: Duration) {
    let _ = cv.wait_timeout(lock, timeout);
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Arc;
    use std::time::Instant;

    #[test]
    fn millis_round_up_and_clamp() {
        assert_eq!(rounded_up_millis(Duration::from_micros(1)), 1);
        assert_eq!(rounded_up_millis(Duration::from_micros(1001)), 2);
        assert_eq!(rounded_up_millis(Duration::from_millis(10)), 10);
        assert_eq!(rounded_up_millis(Duration::from_secs(60)), 60_000);
        assert_eq!(rounded_up_millis(Duration::from_secs(3_000_000)), 0x7fff_fffe);
    }

    #[test]
    fn a_wait_wakes_on_the_predicate_or_the_timeout() {
        let flag = Arc::new(std::sync::atomic::AtomicBool::new(false));
        let pair = Arc::new((std::sync::Mutex::new(()), Condvar::new()));
        let p = pair.clone();
        let f = flag.clone();
        let handle = std::thread::spawn(move || {
            std::thread::sleep(Duration::from_millis(5));
            f.store(true, std::sync::atomic::Ordering::SeqCst);
            p.1.notify_all();
        });
        let (lock, cv) = &*pair;
        let start = Instant::now();
        let f = flag.clone();
        assert!(wait_for(cv, lock.lock().unwrap(), Duration::from_secs(5), || f.load(std::sync::atomic::Ordering::SeqCst)));
        handle.join().unwrap();
        assert!(start.elapsed() < Duration::from_secs(5));
        // a timeout without a predicate
        let (lock, cv) = &*pair;
        let start = Instant::now();
        wait_for_timeout(cv, lock.lock().unwrap(), Duration::from_millis(10));
        assert!(start.elapsed() >= Duration::from_millis(8));
    }

    // Port of tests/Lighter190laTests.inc `lighter190la_cvwait_predicate_already_true`
    // (the C++ also checks the lock is still owned; the Rust guard is consumed by the wait).
    #[test]
    fn lighter190la_cvwait_predicate_already_true() {
        let pair = (std::sync::Mutex::new(()), Condvar::new());
        let start = Instant::now();
        assert!(wait_for(&pair.1, pair.0.lock().unwrap(), Duration::from_millis(500), || true));
        assert!(start.elapsed() < Duration::from_millis(100));
    }

    // Port of tests/Lighter190laTests.inc `lighter190la_cvwait_times_out_never_early`.
    #[test]
    fn lighter190la_cvwait_times_out_never_early() {
        let pair = (std::sync::Mutex::new(()), Condvar::new());
        for ms in [1, 3, 17] {
            let start = Instant::now();
            assert!(!wait_for(&pair.1, pair.0.lock().unwrap(), Duration::from_millis(ms), || false));
            assert!(start.elapsed() >= Duration::from_millis(ms), "{ms} ms wait returned after {:?}", start.elapsed());
        }
        // (a fractional timeout too: the SampleSimilarity pause)
        let start = Instant::now();
        assert!(!wait_for(&pair.1, pair.0.lock().unwrap(), Duration::from_micros(2500), || false));
        assert!(start.elapsed() >= Duration::from_micros(2500), "2.5 ms wait returned after {:?}", start.elapsed());
    }

    // Port of tests/Lighter190laTests.inc `lighter190la_cvwait_notify_wakes_it`
    // (ready is an atomic here, where the C++ reads it under the lock).
    #[test]
    fn lighter190la_cvwait_notify_wakes_it() {
        use std::sync::atomic::{AtomicBool, Ordering};
        let ready = Arc::new(AtomicBool::new(false));
        let pair = Arc::new((std::sync::Mutex::new(()), Condvar::new()));
        let p = pair.clone();
        let r = ready.clone();
        let handle = std::thread::spawn(move || {
            std::thread::sleep(Duration::from_millis(20));
            r.store(true, Ordering::SeqCst);
            p.1.notify_all();
        });
        let (lock, cv) = &*pair;
        let start = Instant::now();
        let r = ready.clone();
        assert!(wait_for(cv, lock.lock().unwrap(), Duration::from_secs(10), move || r.load(Ordering::SeqCst)));
        assert!(start.elapsed() < Duration::from_secs(5));
        handle.join().unwrap();
        // the overload without a predicate returns after at most its timeout (it may return early, as std's may)
        let start = Instant::now();
        wait_for_timeout(cv, lock.lock().unwrap(), Duration::from_millis(5));
        assert!(start.elapsed() < Duration::from_secs(5));
    }
}
