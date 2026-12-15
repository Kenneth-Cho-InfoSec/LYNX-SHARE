//! One background thread that runs small jobs in the order they were posted.
//! Port of `src/core/SerialJobs.h` (round 165r, crash13 / issue #13): file writes the
//! message thread must not wait for.
//!
//! The thread starts with the first job; `wait_idle` waits for every job posted so
//! far; the drop runs what is still queued, so nothing posted is lost when the app
//! quits. Jobs capture what they need by value (they may run after the poster is gone).

use std::collections::VecDeque;
use std::panic::{catch_unwind, AssertUnwindSafe};
use std::sync::{Arc, Condvar, Mutex};
use std::thread::{self, JoinHandle};

type Job = Box<dyn FnOnce() + Send + 'static>;

#[derive(Default)]
struct State {
    queue: VecDeque<Job>,
    busy: bool,
    stopping: bool,
}

#[derive(Default)]
struct Shared {
    state: Mutex<State>,
    wake: Condvar,
    idle: Condvar,
}

fn run_safely(job: Job) {
    let _ = catch_unwind(AssertUnwindSafe(job));
}

/// One background thread that runs small jobs in the order they were posted.
#[derive(Default)]
pub struct SerialJobs {
    shared: Arc<Shared>,
    worker: Option<JoinHandle<()>>,
}

impl Drop for SerialJobs {
    fn drop(&mut self) {
        self.stop();
    }
}

impl SerialJobs {
    pub fn new() -> Self {
        Self::default()
    }

    /// Queues `job`; after `stop` it runs at once on the caller's thread.
    pub fn post<F: FnOnce() + Send + 'static>(&mut self, job: F) {
        let job: Job = Box::new(job);
        {
            let mut state = self.shared.state.lock().unwrap();
            if !state.stopping {
                state.queue.push_back(job);
                if self.worker.is_none() {
                    let shared = Arc::clone(&self.shared);
                    self.worker = Some(thread::spawn(move || run(shared)));
                }
                self.shared.wake.notify_one();
                return;
            }
        }
        run_safely(job); // after stop(): at once, on the caller's thread
    }

    /// Blocks until every job posted before this call has run.
    pub fn wait_idle(&self) {
        let mut state = self.shared.state.lock().unwrap();
        while !state.queue.is_empty() || state.busy {
            state = self.shared.idle.wait(state).unwrap();
        }
    }

    /// Runs the queued jobs, then ends the thread. Later posts run on the caller's thread.
    pub fn stop(&mut self) {
        {
            let mut state = self.shared.state.lock().unwrap();
            state.stopping = true;
            self.shared.wake.notify_all();
        }
        if let Some(worker) = self.worker.take() {
            if worker.thread().id() != thread::current().id() {
                let _ = worker.join();
            }
        }
    }

    pub fn is_idle(&self) -> bool {
        let state = self.shared.state.lock().unwrap();
        state.queue.is_empty() && !state.busy
    }
}

fn run(shared: Arc<Shared>) {
    loop {
        let mut state = shared.state.lock().unwrap();
        while !state.stopping && state.queue.is_empty() {
            state = shared.wake.wait(state).unwrap();
        }
        let Some(job) = state.queue.pop_front() else {
            return; // stopping, nothing left
        };
        state.busy = true;
        drop(state);
        run_safely(job);
        let mut state = shared.state.lock().unwrap();
        state.busy = false;
        if state.queue.is_empty() {
            shared.idle.notify_all();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicBool, AtomicI32, AtomicUsize, Ordering};
    use std::time::{Duration, Instant};

    // tests/Crash13Tests.inc: crash13_serial_jobs_run_in_order_off_the_caller_thread
    #[test]
    fn jobs_run_in_order_off_the_caller_thread() {
        let mut jobs = SerialJobs::new();
        let order = Arc::new(Mutex::new(Vec::new()));
        let on_caller = Arc::new(AtomicUsize::new(0));
        let caller = thread::current().id();
        for i in 0..200 {
            let order = Arc::clone(&order);
            let on_caller = Arc::clone(&on_caller);
            jobs.post(move || {
                if thread::current().id() == caller {
                    on_caller.fetch_add(1, Ordering::SeqCst);
                }
                order.lock().unwrap().push(i);
            });
        }
        jobs.wait_idle();
        assert!(jobs.is_idle());
        assert_eq!(on_caller.load(Ordering::SeqCst), 0);
        let order = order.lock().unwrap();
        assert_eq!(order.len(), 200);
        assert!(order.iter().copied().eq(0..200));
    }

    // tests/Crash13Tests.inc: crash13_serial_jobs_post_returns_while_a_write_waits
    #[test]
    fn post_returns_while_a_write_waits() {
        let mut jobs = SerialJobs::new();
        let release = Arc::new(AtomicBool::new(false));
        let done = Arc::new(AtomicBool::new(false));
        let start = Instant::now();
        {
            let release = Arc::clone(&release);
            let done = Arc::clone(&done);
            jobs.post(move || {
                while !release.load(Ordering::SeqCst) {
                    thread::sleep(Duration::from_millis(1));
                }
                done.store(true, Ordering::SeqCst);
            });
        }
        jobs.post(|| {});
        let posted = start.elapsed().as_secs_f64() * 1000.0;
        assert!(posted < 100.0, "post took {posted} ms");
        assert!(!done.load(Ordering::SeqCst));
        assert!(!jobs.is_idle());
        release.store(true, Ordering::SeqCst);
        jobs.wait_idle();
        assert!(done.load(Ordering::SeqCst));
    }

    // tests/Crash13Tests.inc: crash13_serial_jobs_destructor_writes_what_is_queued
    #[test]
    fn drop_writes_what_is_queued() {
        let ran = Arc::new(AtomicI32::new(0));
        {
            let mut jobs = SerialJobs::new();
            for _ in 0..50 {
                let ran = Arc::clone(&ran);
                jobs.post(move || {
                    thread::sleep(Duration::from_micros(200));
                    ran.fetch_add(1, Ordering::SeqCst);
                });
            }
        }
        assert_eq!(ran.load(Ordering::SeqCst), 50);

        // after stop(), a post runs at once on the caller's thread (never lost, never queued forever)
        let mut stopped = SerialJobs::new();
        stopped.stop();
        let inline = Arc::new(AtomicBool::new(false));
        let caller = thread::current().id();
        {
            let inline = Arc::clone(&inline);
            stopped.post(move || inline.store(thread::current().id() == caller, Ordering::SeqCst));
        }
        assert!(inline.load(Ordering::SeqCst));

        // a panicking job does not end the thread
        let mut jobs = SerialJobs::new();
        let after = Arc::new(AtomicI32::new(0));
        jobs.post(|| panic!("disk full"));
        {
            let after = Arc::clone(&after);
            jobs.post(move || after.store(1, Ordering::SeqCst));
        }
        jobs.wait_idle();
        assert_eq!(after.load(Ordering::SeqCst), 1);
    }
}
