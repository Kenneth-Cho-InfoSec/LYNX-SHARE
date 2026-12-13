//! Port of the portable state of `src/engine/DeviceGuard.{h,cpp}`: the hung-device registry and the
//! bounded driver call.
//!
//! An audio device type whose devices are made and opened on a worker thread with a time limit
//! (`LYNX_DEVICE_OPEN_TIMEOUT_MS`, 10 s by default). When the driver does not answer in time the device is
//! marked hung for this process: later opens fail at once with the same error, until "Try again"
//! ([`allow_again`]) asks for one more bounded attempt, and [`last_hung`] names it.
//!
//! Wrapping JUCE's `AudioIODeviceType` / `AudioIODevice`, the Windows message pump while waiting and the
//! signal-mask restore are OS glue: [`run_bounded`] takes the work, and [`wait_for`] is the wait.

use std::collections::HashSet;
use std::sync::atomic::{AtomicI32, Ordering};
use std::sync::mpsc::{Receiver, channel};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::Duration;

#[derive(Default)]
struct Registry {
    hung: HashSet<(String, String)>,
    again: HashSet<(String, String)>,
    last: String,
    count: i32,
}

fn registry() -> &'static Mutex<Registry> {
    static REGISTRY: OnceLock<Mutex<Registry>> = OnceLock::new();
    REGISTRY.get_or_init(|| Mutex::new(Registry::default()))
}

fn lock_registry() -> std::sync::MutexGuard<'static, Registry> {
    registry().lock().unwrap_or_else(|e| e.into_inner())
}

fn mark_hung(type_name: &str, device_name: &str) {
    let mut r = lock_registry();
    let key = (type_name.to_owned(), device_name.to_owned());
    r.hung.insert(key.clone());
    r.again.remove(&key);
    r.last = format!("{type_name}: {device_name}");
    r.count += 1;
}

static CHECK_TIMEOUT: AtomicI32 = AtomicI32::new(0);

/// The time limit (ms): the check's own, else `LYNX_DEVICE_OPEN_TIMEOUT_MS` (at least 200), else 10 s.
pub fn timeout_ms() -> i32 {
    let check = CHECK_TIMEOUT.load(Ordering::Relaxed);
    if check > 0 {
        return check;
    }
    std::env::var("LYNX_DEVICE_OPEN_TIMEOUT_MS")
        .ok()
        .and_then(|v| v.trim().parse::<i32>().ok())
        .filter(|v| *v >= 200)
        .unwrap_or(10000)
}

/// Another time limit for this process (0 = back to the setting).
pub fn set_timeout_for_checks(ms: i32) {
    CHECK_TIMEOUT.store(ms, Ordering::Relaxed);
}

/// The prewarmed ASIO device did not answer in time (`DllAsioDevice.cpp`): marked hung, as an open that
/// timed out.
pub fn mark_hung_for_prewarm(type_name: &str, device_name: &str) {
    mark_hung(type_name, device_name);
}

/// "<type>: <device>" of the newest device that did not answer in this process ("" when none).
pub fn last_hung() -> String {
    lock_registry().last.clone()
}

/// How many devices did not answer in this process.
pub fn hung_count() -> i32 {
    lock_registry().count
}

/// Is that device marked hung (its opens fail at once)? An open asks with `consume` (it uses up a
/// "Try again").
pub fn is_hung(type_name: &str, device_name: &str, consume: bool) -> bool {
    let mut r = lock_registry();
    let key = (type_name.to_owned(), device_name.to_owned());
    let asked = if consume { r.again.remove(&key) } else { r.again.contains(&key) };
    if asked {
        return false;
    }
    r.hung.contains(&key)
}

/// One more bounded attempt for it ("Try again").
pub fn allow_again(type_name: &str, device_name: &str) {
    lock_registry().again.insert((type_name.to_owned(), device_name.to_owned()));
}

/// The error the caller gets for a hung device.
pub fn hung_error(device_name: &str) -> String {
    format!(
        "The driver of {device_name} did not answer within {:.1} s",
        timeout_ms() as f64 / 1000.0
    )
}

/// Waits for `done` up to `ms`; true when signalled. On Windows the C++ answers sent messages meanwhile;
/// that message pump is OS glue and this wait is the blocking one.
pub fn wait_for(done: &Receiver<()>, ms: i32) -> bool {
    done.recv_timeout(Duration::from_millis(ms.max(0) as u64)).is_ok()
}

/// A call of the driver on a worker, waited for up to `timeout_ms`; false when it did not come back (the
/// worker then keeps going on its own, with everything it uses held by `state`).
///
/// After a `false` the caller must not read `state` again: the worker still owns it.
pub fn run_bounded<S, F>(state: Arc<Mutex<S>>, work: F, timeout_ms: i32) -> bool
where
    S: Send + 'static,
    F: FnOnce(&mut S) + Send + 'static,
{
    let (tx, rx) = channel();
    std::thread::spawn(move || {
        work(&mut state.lock().unwrap_or_else(|e| e.into_inner()));
        let _ = tx.send(());
    });
    wait_for(&rx, timeout_ms)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::AtomicBool;

    #[test]
    fn registry_states() {
        let (t, d) = ("test type 190rp", "test device 190rp");
        assert!(!is_hung(t, d, false));
        mark_hung(t, d);
        assert!(is_hung(t, d, false));
        assert_eq!(last_hung(), format!("{t}: {d}"));
        let count = hung_count();
        assert!(count >= 1);
        // one more attempt: consumed once, then hung again
        allow_again(t, d);
        assert!(!is_hung(t, d, true));
        assert!(is_hung(t, d, false));
        assert!(hung_error(d).contains(d));
        assert!(hung_error(d).ends_with(" s"));
        // marking again is counted and clears a pending retry
        allow_again(t, d);
        mark_hung(t, d);
        assert!(is_hung(t, d, false));
        assert_eq!(hung_count(), count + 1);
    }

    #[test]
    fn timeout_setting() {
        let old = std::env::var("LYNX_DEVICE_OPEN_TIMEOUT_MS").ok();
        // the check's own value wins
        set_timeout_for_checks(250);
        assert_eq!(timeout_ms(), 250);
        set_timeout_for_checks(0);
        assert!(timeout_ms() >= 200);
        unsafe { std::env::set_var("LYNX_DEVICE_OPEN_TIMEOUT_MS", "150") };
        assert_eq!(timeout_ms(), 10000); // below 200: the default
        unsafe { std::env::set_var("LYNX_DEVICE_OPEN_TIMEOUT_MS", "300") };
        assert_eq!(timeout_ms(), 300);
        match old {
            Some(v) => unsafe { std::env::set_var("LYNX_DEVICE_OPEN_TIMEOUT_MS", v) },
            None => unsafe { std::env::remove_var("LYNX_DEVICE_OPEN_TIMEOUT_MS") },
        }
    }

    #[test]
    fn a_bounded_call_times_out_and_a_quick_one_returns() {
        let state = Arc::new(Mutex::new(0));
        assert!(run_bounded(state.clone(), |s| *s = 7, 1000));
        assert_eq!(*state.lock().unwrap(), 7);

        let slow = Arc::new(AtomicBool::new(false));
        let s = slow.clone();
        assert!(!run_bounded(
            Arc::new(Mutex::new(())),
            move |_| {
                std::thread::sleep(Duration::from_millis(200));
                s.store(true, Ordering::SeqCst);
            },
            20
        ));
        // the worker keeps going on its own
        std::thread::sleep(Duration::from_millis(300));
        assert!(slow.load(Ordering::SeqCst));
    }
}
