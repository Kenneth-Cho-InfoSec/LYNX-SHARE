//! Port of `src/core/WorkerPool.h` / `WorkerPool.cpp`.
//!
//! Thread pool for the audio thread to split a block's work (channels and mixer tracks).
//! `parallel_for` neither allocates nor blocks on a mutex: workers take indices from an atomic counter; the calling
//! thread also works and waits for the last index.
//!
//! Platform boundary: the C++ used an OS semaphore (Win32 / libdispatch / POSIX). The Rust port uses a
//! `Mutex<usize> + Condvar` semaphore, which has the same release/acquire semantics (a futex underneath on Linux).

use std::sync::atomic::{fence, AtomicBool, AtomicI32, AtomicU32, AtomicU64, AtomicUsize, Ordering};
use std::sync::{Arc, Condvar, Mutex, OnceLock};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

/// An OS semaphore: `release` never blocks, `acquire` waits for a count.
pub struct OsSemaphore {
    state: Mutex<usize>,
    cv: Condvar,
}

impl Default for OsSemaphore {
    fn default() -> Self {
        Self::new()
    }
}

impl OsSemaphore {
    pub fn new() -> Self {
        Self {
            state: Mutex::new(0),
            cv: Condvar::new(),
        }
    }
    pub fn release(&self, n: usize) {
        if n == 0 {
            return;
        }
        if let Ok(mut s) = self.state.lock() {
            *s += n;
            self.cv.notify_all();
        }
    }
    pub fn acquire(&self) {
        if let Ok(mut s) = self.state.lock() {
            while *s == 0 {
                s = match self.cv.wait(s) {
                    Ok(g) => g,
                    Err(e) => e.into_inner(),
                };
            }
            *s -= 1;
        }
    }
}

/// The waiting policy, switchable while running.
pub struct Tuning {
    pub worker_spin_micros: AtomicI32,
    pub adaptive_spin: AtomicBool,
    pub dry_spin_micros: AtomicI32,
    pub wait_mode: AtomicI32,
    pub wait_spin_micros: AtomicI32,
    pub help_percent: AtomicI32,
    pub block_rounds: AtomicI32,
    pub live_rounds: AtomicI32,
}

impl Default for Tuning {
    fn default() -> Self {
        Self {
            worker_spin_micros: AtomicI32::new(WorkerPool::SPIN_MICROS),
            adaptive_spin: AtomicBool::new(true),
            dry_spin_micros: AtomicI32::new(4),
            wait_mode: AtomicI32::new(1),
            wait_spin_micros: AtomicI32::new(30),
            help_percent: AtomicI32::new(25),
            block_rounds: AtomicI32::new(1),
            live_rounds: AtomicI32::new(1),
        }
    }
}

impl Tuning {
    /// "spin=60,dry=4,adaptive=1,wait=1,waitspin=30,help=0,rounds=block,live=1" (missing keys: unchanged).
    pub fn apply(&self, spec: Option<&str>) {
        let Some(spec) = spec else { return };
        let get = |key: &str, fallback: i32| parsed_value(spec, key).unwrap_or(fallback);
        self.worker_spin_micros
            .store(get("spin", self.worker_spin_micros.load(Ordering::Relaxed)).clamp(0, 10000), Ordering::Relaxed);
        self.dry_spin_micros
            .store(get("dry", self.dry_spin_micros.load(Ordering::Relaxed)).clamp(0, 10000), Ordering::Relaxed);
        self.adaptive_spin.store(
            get("adaptive", self.adaptive_spin.load(Ordering::Relaxed) as i32) != 0,
            Ordering::Relaxed,
        );
        self.wait_mode
            .store(get("wait", self.wait_mode.load(Ordering::Relaxed)).clamp(0, 2), Ordering::Relaxed);
        self.wait_spin_micros
            .store(get("waitspin", self.wait_spin_micros.load(Ordering::Relaxed)).clamp(0, 10000), Ordering::Relaxed);
        self.help_percent
            .store(get("help", self.help_percent.load(Ordering::Relaxed)).clamp(0, 1000), Ordering::Relaxed);
        self.live_rounds
            .store(if get("live", self.live_rounds.load(Ordering::Relaxed)) != 0 { 1 } else { 0 }, Ordering::Relaxed);
        // "rounds=chunk" / "rounds=block", or 0 / 1
        if let Some(pos) = spec.find("rounds=") {
            let v = &spec[pos + 7..];
            if v.starts_with("chunk") {
                self.block_rounds.store(0, Ordering::Relaxed);
            } else if v.starts_with("block") {
                self.block_rounds.store(1, Ordering::Relaxed);
            } else {
                let n: i32 = v.split(',').next().unwrap_or("").trim().parse().unwrap_or(0);
                self.block_rounds.store(if n != 0 { 1 } else { 0 }, Ordering::Relaxed);
            }
        }
    }
}

fn parsed_value(spec: &str, key: &str) -> Option<i32> {
    let mut rest = spec;
    loop {
        let at = rest.find(key)?;
        let after = &rest[at + key.len()..];
        if let Some(v) = after.strip_prefix('=') {
            let n: i32 = v.split(',').next().unwrap_or("").trim().parse().unwrap_or(0);
            return Some(n);
        }
        rest = &after[after.find(',')? + 1..];
        if rest.is_empty() {
            return None;
        }
    }
}

pub fn tuning() -> &'static Tuning {
    static TUNING: OnceLock<Tuning> = OnceLock::new();
    TUNING.get_or_init(|| {
        let t = Tuning::default();
        if let Ok(spec) = std::env::var("LYNX_POOL") {
            t.apply(Some(&spec));
        }
        t
    })
}

#[derive(Default, Clone, Copy)]
pub struct Stats {
    pub rounds: u64,
    pub work_ns: u64,
    pub spin_ns: u64,
    pub spins: u64,
    pub spin_found: u64,
    pub spin_parked: u64,
    pub spin_timed_out: u64,
    pub sleeps: u64,
    pub early_wakes: u64,
    pub wait_ns: u64,
    pub waits: u64,
    pub wait_yields: u64,
    pub wait_sleeps: u64,
    pub wait_sleep_ns: u64,
    pub caller_wait_ns: u64,
    pub caller_sleeps: u64,
}

struct Lane {
    work_ns: AtomicU64,
    spin_ns: AtomicU64,
    spins: AtomicU64,
    spin_found: AtomicU64,
    spin_parked: AtomicU64,
    spin_timed_out: AtomicU64,
    sleeps: AtomicU64,
    early_wakes: AtomicU64,
    wait_ns: AtomicU64,
    waits: AtomicU64,
    wait_yields: AtomicU64,
    wait_sleeps: AtomicU64,
    wait_sleep_ns: AtomicU64,
    caller_wait_ns: AtomicU64,
    caller_sleeps: AtomicU64,
    sleep_key: AtomicI32, // the await() key this thread sleeps on (-1: none)
    sleep: OsSemaphore,
}

impl Default for Lane {
    fn default() -> Self {
        Self {
            work_ns: AtomicU64::new(0),
            spin_ns: AtomicU64::new(0),
            spins: AtomicU64::new(0),
            spin_found: AtomicU64::new(0),
            spin_parked: AtomicU64::new(0),
            spin_timed_out: AtomicU64::new(0),
            sleeps: AtomicU64::new(0),
            early_wakes: AtomicU64::new(0),
            wait_ns: AtomicU64::new(0),
            waits: AtomicU64::new(0),
            wait_yields: AtomicU64::new(0),
            wait_sleeps: AtomicU64::new(0),
            wait_sleep_ns: AtomicU64::new(0),
            caller_wait_ns: AtomicU64::new(0),
            caller_sleeps: AtomicU64::new(0),
            sleep_key: AtomicI32::new(-1),
            sleep: OsSemaphore::new(),
        }
    }
}

type Call = Arc<dyn Fn(usize) + Send + Sync>;

struct Round {
    generation: u64,
    count: usize,
    next: AtomicUsize,
    done: AtomicUsize,
    call: Call,
}

struct Inner {
    quit: AtomicBool,
    sleeping: AtomicI32,
    wake_limit: AtomicI32,
    test_stall_micros: AtomicI32,
    parked: AtomicBool,
    generation: AtomicU64,
    round: Mutex<Option<Arc<Round>>>,
    round_cv: Condvar,
    finished: OsSemaphore,
    caller_waiting: AtomicBool,
    lanes: Vec<Lane>,
    by_workers: AtomicU64,
    woken_up: AtomicU64,
    workers_cpu: AtomicU64,
    refresh_generation: AtomicU32,
    thread_refresh: Mutex<Option<Arc<dyn Fn() + Send + Sync>>>,
    rounds_run: AtomicU64,
    wait_sleepers: AtomicI32,
}

fn bump(a: &AtomicU64, v: u64) {
    a.store(a.load(Ordering::Relaxed) + v, Ordering::Relaxed);
}

pub struct WorkerPool {
    inner: Arc<Inner>,
    threads: Vec<JoinHandle<()>>,
}

impl WorkerPool {
    pub const SPIN_MICROS: i32 = 60;
    const CALLER_SPIN_MICROS: i32 = 20;

    /// `threads` workers besides the calling thread. `on_thread_start` runs on each worker.
    pub fn new(threads: i32, on_thread_start: Option<Arc<dyn Fn() + Send + Sync>>) -> Self {
        let n = threads.max(0) as usize;
        let mut lanes = Vec::with_capacity(n + 1);
        for _ in 0..=n {
            lanes.push(Lane::default());
        }
        let inner = Arc::new(Inner {
            quit: AtomicBool::new(false),
            sleeping: AtomicI32::new(0),
            wake_limit: AtomicI32::new(-1),
            test_stall_micros: AtomicI32::new(0),
            parked: AtomicBool::new(false),
            generation: AtomicU64::new(0),
            round: Mutex::new(None),
            round_cv: Condvar::new(),
            finished: OsSemaphore::new(),
            caller_waiting: AtomicBool::new(false),
            lanes,
            by_workers: AtomicU64::new(0),
            woken_up: AtomicU64::new(0),
            workers_cpu: AtomicU64::new(0),
            refresh_generation: AtomicU32::new(0),
            thread_refresh: Mutex::new(None),
            rounds_run: AtomicU64::new(0),
            wait_sleepers: AtomicI32::new(0),
        });
        let mut handles = Vec::with_capacity(n);
        for i in 0..n {
            let inner = inner.clone();
            let start = on_thread_start.clone();
            handles.push(
                std::thread::Builder::new()
                    .name(format!("LYNX worker {}", i + 1))
                    .spawn(move || worker_loop(inner, i, start))
                    .expect("worker thread"),
            );
        }
        Self {
            inner,
            threads: handles,
        }
    }

    pub fn workers(&self) -> i32 {
        self.threads.len() as i32
    }

    /// Per-thread set-up that can change while the pool lives; runs on every worker the next time it looks for work.
    pub fn set_thread_refresh(&self, f: Option<Arc<dyn Fn() + Send + Sync>>) {
        *self.inner.thread_refresh.lock().unwrap() = f;
    }
    pub fn request_thread_refresh(&self) {
        self.inner.refresh_generation.fetch_add(1, Ordering::AcqRel);
    }

    /// Names the calling thread (Linux: 15 characters) for CPU lists and profilers.
    pub fn name_current_thread(name: &str) {
        platform::set_thread_name(name);
    }
    /// A spin-wait pause.
    pub fn relax() {
        std::hint::spin_loop();
    }
    /// The calling thread's CPU time (nanoseconds).
    pub fn thread_cpu_ns() -> u64 {
        platform::thread_cpu_ns()
    }
    /// The CPU time the workers have spent.
    pub fn cpu_ns(&self) -> u64 {
        self.inner.workers_cpu.load(Ordering::Relaxed)
    }

    /// Calls `f(i)` for i in [0, count), in parallel. Returns when all have finished.
    pub fn parallel_for<F>(&self, count: i32, f: F)
    where
        F: Fn(usize) + Send + Sync + 'static,
    {
        if count <= 0 {
            return;
        }
        let count = count as usize;
        if count == 1 || self.threads.is_empty() {
            for i in 0..count {
                f(i);
            }
            return;
        }
        let call: Call = Arc::new(f);
        let inner = &self.inner;
        let generation = inner.generation.fetch_add(1, Ordering::Relaxed) + 1;
        inner.rounds_run.fetch_add(1, Ordering::Relaxed);
        let round = Arc::new(Round {
            generation,
            count,
            next: AtomicUsize::new(0),
            done: AtomicUsize::new(0),
            call,
        });
        *inner.round.lock().unwrap() = Some(round.clone());
        inner.parked.store(false, Ordering::Relaxed);
        // wake only the sleepers that are needed (spinning workers already see the round)
        let asleep = inner.sleeping.load(Ordering::SeqCst);
        if asleep > 0 {
            let limit = inner.wake_limit.load(Ordering::Relaxed);
            let wanted = asleep.min((count - 1) as i32).min(if limit < 0 { count as i32 } else { limit });
            if wanted > 0 {
                inner.round_cv.notify_all();
            }
        }

        let lane_index = inner.lanes.len() - 1;
        let _caller_lane = CallerLane::set(&self.inner, lane_index);
        run_indices(&round, true);
        wait_for_round(&round, &inner.lanes[lane_index]);

        *inner.round.lock().unwrap() = None;
    }

    /// The caller's block is finished: spinning workers go to sleep now.
    pub fn park(&self) {
        self.inner.parked.store(true, Ordering::Release);
        self.inner.round_cv.notify_all();
    }

    /// Inside a `parallel_for`, wait until `ready()` holds; a later `notify(key)` releases the wait.
    pub fn r#await<Ready>(&self, key: i32, mut ready: Ready)
    where
        Ready: FnMut() -> bool,
    {
        if ready() {
            return;
        }
        let t = tuning();
        let lane_index = current_lane(&self.inner);
        let mode = if lane_index.is_some() { t.wait_mode.load(Ordering::Relaxed) } else { 0 };
        let spin_for = Duration::from_micros(t.wait_spin_micros.load(Ordering::Relaxed).max(0) as u64);
        let start = Instant::now();
        let mut yields = 0u64;
        let mut sleeps = 0u64;
        let mut slept_ns = 0u64;
        let mut spins = 0u64;
        loop {
            if ready() {
                break;
            }
            std::hint::spin_loop();
            spins += 1;
            if mode == 0 {
                if spins & 1023 == 1023 {
                    std::thread::yield_now();
                    yields += 1;
                }
                continue;
            }
            if spins & 63 != 63 || start.elapsed() < spin_for {
                continue;
            }
            let lane = &self.inner.lanes[lane_index.unwrap()];
            lane.sleep_key.store(key, Ordering::SeqCst);
            self.inner.wait_sleepers.fetch_add(1, Ordering::SeqCst);
            if ready() {
                if lane.sleep_key.swap(-1, Ordering::AcqRel) == -1 {
                    lane.sleep.acquire();
                }
                self.inner.wait_sleepers.fetch_sub(1, Ordering::SeqCst);
                break;
            }
            let asleep = Instant::now();
            lane.sleep.acquire();
            self.inner.wait_sleepers.fetch_sub(1, Ordering::SeqCst);
            sleeps += 1;
            slept_ns += asleep.elapsed().as_nanos() as u64;
            spins = 0;
        }
        if let Some(i) = lane_index {
            let lane = &self.inner.lanes[i];
            bump(&lane.wait_ns, start.elapsed().as_nanos() as u64);
            bump(&lane.waits, 1);
            bump(&lane.wait_yields, yields);
            bump(&lane.wait_sleeps, sleeps);
            bump(&lane.wait_sleep_ns, slept_ns);
        }
    }

    /// A wait the caller timed itself (the task graph's hand-off).
    pub fn note_wait(&self, ns: u64, handed_off: bool) {
        if let Some(i) = current_lane(&self.inner) {
            let lane = &self.inner.lanes[i];
            bump(&lane.wait_ns, ns);
            bump(&lane.waits, 1);
            if handed_off {
                bump(&lane.wait_sleeps, 1);
            }
        }
    }

    /// After publishing what `await(key, ..)` waits for: wakes the thread sleeping on that key, if any.
    pub fn notify(&self, key: i32) {
        fence(Ordering::SeqCst);
        if self.inner.wait_sleepers.load(Ordering::Relaxed) > 0 {
            for lane in &self.inner.lanes {
                if lane
                    .sleep_key
                    .compare_exchange(key, -1, Ordering::AcqRel, Ordering::Relaxed)
                    .is_ok()
                {
                    lane.sleep.release(1);
                }
            }
        }
    }

    /// At most this many sleeping workers are woken by the next rounds (< 0: no limit).
    pub fn set_wake_limit(&self, limit: i32) {
        self.inner.wake_limit.store(limit, Ordering::Relaxed);
    }

    pub fn indices_run_by_workers(&self) -> u64 {
        self.inner.by_workers.load(Ordering::Relaxed)
    }
    pub fn wake_ups(&self) -> u64 {
        self.inner.woken_up.load(Ordering::Relaxed)
    }
    pub fn set_stall_for_test(&self, micros: i32) {
        self.inner.test_stall_micros.store(micros, Ordering::Relaxed);
    }

    pub fn stats(&self) -> Stats {
        let mut s = Stats {
            rounds: self.inner.rounds_run.load(Ordering::Relaxed),
            ..Stats::default()
        };
        for l in &self.inner.lanes {
            let r = |a: &AtomicU64| a.load(Ordering::Relaxed);
            s.work_ns += r(&l.work_ns);
            s.spin_ns += r(&l.spin_ns);
            s.spins += r(&l.spins);
            s.spin_found += r(&l.spin_found);
            s.spin_parked += r(&l.spin_parked);
            s.spin_timed_out += r(&l.spin_timed_out);
            s.sleeps += r(&l.sleeps);
            s.early_wakes += r(&l.early_wakes);
            s.wait_ns += r(&l.wait_ns);
            s.waits += r(&l.waits);
            s.wait_yields += r(&l.wait_yields);
            s.wait_sleeps += r(&l.wait_sleeps);
            s.wait_sleep_ns += r(&l.wait_sleep_ns);
            s.caller_wait_ns += r(&l.caller_wait_ns);
            s.caller_sleeps += r(&l.caller_sleeps);
        }
        s
    }
}

impl Drop for WorkerPool {
    fn drop(&mut self) {
        self.inner.quit.store(true, Ordering::Relaxed);
        self.inner.round_cv.notify_all();
        for t in self.threads.drain(..) {
            let _ = t.join();
        }
    }
}

fn run_indices(round: &Round, is_worker: bool) -> bool {
    let mut any = false;
    let mut ran = 0u64;
    loop {
        let i = round.next.fetch_add(1, Ordering::AcqRel);
        if i >= round.count {
            if ran > 0 && is_worker {
                // no per-round attribution needed for these counters beyond the batch
            }
            return any;
        }
        (round.call)(i);
        any = true;
        ran += 1;
        let done = round.done.fetch_add(1, Ordering::AcqRel) + 1;
        if done == round.count {
            // the last of the round: the caller may sleep on `finished`
            let inner_finished = FINISHED.with(|f| f.borrow().clone());
            if let Some(fin) = inner_finished {
                if let Some(inner) = fin.upgrade() {
                    if inner.caller_waiting.swap(false, Ordering::AcqRel) {
                        inner.finished.release(1);
                    }
                }
            }
        }
    }
}

// The finish hand-off needs the pool's `finished` semaphore from inside a round. A thread-local weak handle
// keeps `run_indices` free of another parameter (the C++ used the pool's own member).
thread_local! {
    static FINISHED: std::cell::RefCell<Option<std::sync::Weak<Inner>>> = const { std::cell::RefCell::new(None) };
    static LANE: std::cell::Cell<Option<(usize, usize)>> = const { std::cell::Cell::new(None) };
}

struct CallerLane {
    previous: Option<(usize, usize)>,
}

impl CallerLane {
    fn set(inner: &Arc<Inner>, index: usize) -> Self {
        let previous = LANE.with(|l| l.get());
        LANE.with(|l| l.set(Some((Arc::as_ptr(inner) as usize, index))));
        FINISHED.with(|f| *f.borrow_mut() = Some(Arc::downgrade(inner)));
        Self { previous }
    }
}
impl Drop for CallerLane {
    fn drop(&mut self) {
        LANE.with(|l| l.set(self.previous));
    }
}

fn current_lane(inner: &Arc<Inner>) -> Option<usize> {
    LANE.with(|l| match l.get() {
        Some((id, index)) if id == Arc::as_ptr(inner) as usize => Some(index),
        _ => None,
    })
}

fn wait_for_round(round: &Round, lane: &Lane) {
    let start = Instant::now();
    let spin_until = start + Duration::from_micros(WorkerPool::CALLER_SPIN_MICROS as u64);
    let mut spins = 0u64;
    while round.done.load(Ordering::Acquire) < round.count {
        std::hint::spin_loop();
        spins += 1;
        if spins & 63 == 63 && Instant::now() > spin_until {
            let inner_finished = FINISHED.with(|f| f.borrow().clone());
            if let Some(inner) = inner_finished.and_then(|w| w.upgrade()) {
                loop {
                    inner.caller_waiting.store(true, Ordering::SeqCst);
                    if round.done.load(Ordering::SeqCst) >= round.count {
                        if !inner.caller_waiting.swap(false, Ordering::AcqRel) {
                            inner.finished.acquire();
                        }
                        break;
                    }
                    inner.finished.acquire();
                    bump(&lane.caller_sleeps, 1);
                    if round.done.load(Ordering::Acquire) >= round.count {
                        break;
                    }
                }
            }
            break;
        }
    }
    bump(&lane.caller_wait_ns, start.elapsed().as_nanos() as u64);
}

fn worker_loop(inner: Arc<Inner>, index: usize, on_start: Option<Arc<dyn Fn() + Send + Sync>>) {
    platform::set_thread_name(&format!("LYNX worker {}", index + 1));
    LANE.with(|l| l.set(Some((Arc::as_ptr(&inner) as usize, index))));
    FINISHED.with(|f| *f.borrow_mut() = Some(Arc::downgrade(&inner)));
    if let Some(f) = on_start {
        f();
    }
    let mut refresh_seen = 0u32;
    let mut last_generation = 0u64;
    let mut cpu_mark = platform::thread_cpu_ns();
    let mut dry = 0;
    loop {
        if inner.quit.load(Ordering::Relaxed) {
            return;
        }
        // per-thread set-up that changed
        let now = inner.refresh_generation.load(Ordering::Acquire);
        if now != refresh_seen {
            refresh_seen = now;
            if let Some(f) = inner.thread_refresh.lock().unwrap().clone() {
                f();
            }
        }
        // work?
        let round = {
            let guard = inner.round.lock().unwrap();
            guard.as_ref().filter(|r| r.generation > last_generation && r.next.load(Ordering::Relaxed) < r.count).cloned()
        };
        let spin_start = Instant::now();
        let mut got = round;
        if got.is_some() {
            // found on the first look: still one spin episode (as the C++ counts it)
            bump(&inner.lanes[index].spins, 1);
            bump(&inner.lanes[index].spin_found, 1);
        } else {
            let t = tuning();
            let full = Duration::from_micros(t.worker_spin_micros.load(Ordering::Relaxed).max(0) as u64);
            let spin_for = if t.adaptive_spin.load(Ordering::Relaxed) && dry >= 4 {
                full.min(Duration::from_micros(t.dry_spin_micros.load(Ordering::Relaxed).max(0) as u64))
            } else {
                full
            };
            loop {
                if inner.quit.load(Ordering::Relaxed) {
                    return;
                }
                let r = {
                    let guard = inner.round.lock().unwrap();
                    guard.as_ref().filter(|r| r.generation > last_generation).cloned()
                };
                if let Some(r) = r {
                    if r.next.load(Ordering::Relaxed) < r.count {
                        got = Some(r);
                        break;
                    }
                }
                std::hint::spin_loop();
                if spin_start.elapsed() >= spin_for {
                    break;
                }
            }
            bump(&inner.lanes[index].spin_ns, spin_start.elapsed().as_nanos() as u64);
            bump(&inner.lanes[index].spins, 1);
            match &got {
                Some(_) => {
                    bump(&inner.lanes[index].spin_found, 1);
                    dry = 0;
                }
                None if inner.parked.load(Ordering::Relaxed) => bump(&inner.lanes[index].spin_parked, 1),
                None => bump(&inner.lanes[index].spin_timed_out, 1),
            }
        }
        if let Some(round) = got {
            last_generation = round.generation;
            let work_start = Instant::now();
            let any = run_indices(&round, true);
            bump(&inner.lanes[index].work_ns, work_start.elapsed().as_nanos() as u64);
            if any {
                inner.by_workers.fetch_add(1, Ordering::Relaxed);
            }
            let now = platform::thread_cpu_ns();
            inner.workers_cpu.fetch_add(now.saturating_sub(cpu_mark), Ordering::Relaxed);
            cpu_mark = now;
            continue;
        }
        if !inner.parked.load(Ordering::Relaxed) {
            dry += 1;
        }
        // sleep on the round condvar with a short timeout (bounded by the spin time)
        let guard = inner.round.lock().unwrap();
        inner.sleeping.fetch_add(1, Ordering::SeqCst);
        let ready = guard
            .as_ref()
            .map(|r| r.generation > last_generation && r.next.load(Ordering::Relaxed) < r.count)
            .unwrap_or(false)
            || inner.quit.load(Ordering::Relaxed);
        if ready {
            drop(guard);
            inner.sleeping.fetch_sub(1, Ordering::SeqCst);
            continue;
        }
        let timeout = if inner.parked.load(Ordering::Relaxed) {
            Duration::from_millis(10)
        } else {
            Duration::from_micros(tuning().worker_spin_micros.load(Ordering::Relaxed).max(1) as u64)
        };
        let (_g, _timeout) = inner.round_cv.wait_timeout(guard, timeout).unwrap();
        inner.sleeping.fetch_sub(1, Ordering::SeqCst);
        inner.woken_up.fetch_add(1, Ordering::Relaxed);
        bump(&inner.lanes[index].sleeps, 1);
    }
}

/// The platform boundary (thread naming and per-thread CPU time).
mod platform {
    #[cfg(target_os = "linux")]
    pub fn set_thread_name(text: &str) {
        use std::ffi::CString;
        let Ok(name) = CString::new(&text.as_bytes()[..text.len().min(15)]) else {
            return;
        };
        // SAFETY: pthread_self/pthread_setname_np are the libc thread APIs; the name is a valid C string.
        unsafe {
            unsafe extern "C" {
                fn pthread_self() -> usize;
                fn pthread_setname_np(thread: usize, name: *const std::ffi::c_char) -> i32;
            }
            pthread_setname_np(pthread_self(), name.as_ptr());
        }
    }
    #[cfg(not(target_os = "linux"))]
    pub fn set_thread_name(_text: &str) {
        // std has no portable thread-naming API; the platform needs its own call here.
    }

    #[cfg(target_os = "linux")]
    pub fn thread_cpu_ns() -> u64 {
        #[repr(C)]
        struct Timespec {
            tv_sec: i64,
            tv_nsec: i64,
        }
        // SAFETY: clock_gettime with a valid timespec out-pointer; CLOCK_THREAD_CPUTIME_ID = 3 on Linux.
        unsafe {
            unsafe extern "C" {
                fn clock_gettime(clk_id: i32, tp: *mut Timespec) -> i32;
            }
            let mut ts = Timespec { tv_sec: 0, tv_nsec: 0 };
            if clock_gettime(3, &mut ts) != 0 {
                return 0;
            }
            ts.tv_sec as u64 * 1_000_000_000 + ts.tv_nsec as u64
        }
    }
    #[cfg(not(target_os = "linux"))]
    pub fn thread_cpu_ns() -> u64 {
        0
    }
}
