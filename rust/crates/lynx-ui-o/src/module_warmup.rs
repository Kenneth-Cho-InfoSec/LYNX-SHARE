//! Port of `src/core/ModuleWarmup.h` / `ModuleWarmup.cpp`: slow plugin modules (a Waves shell) started ahead on
//! their own thread, and the progress panel's wait for them (round 121).
//!
//! This is the bookkeeping only: the platform part (loading the module and listing its factory) is the loader
//! handed in by the plugin host. No JUCE.

use std::collections::BTreeMap;
use std::sync::{Arc, Mutex};
use std::time::Instant;

/// Modules worth starting ahead: VST3 Waves shells ("WaveShell1-VST3 17.1_x64.vst3", any version, also inside a
/// bundle folder). Other plugins load in well under a second, and starting them on another thread is not something
/// every vendor supports.
pub fn worth_starting_ahead(format_name: &str, file: &str) -> bool {
    if format_name != "VST3" {
        return false;
    }
    let name = base_name(file).to_ascii_lowercase();
    name.starts_with("waveshell") && name.len() > 5 && name.ends_with(".vst3")
}

/// "WaveShell1-VST3 17.1_x64.vst3" -> "WaveShell1-VST3 17.1" (path, extension and the _x64 suffix dropped).
pub fn display_name(file: &str) -> String {
    let mut name = base_name(file);
    if let Some(dot) = name.rfind('.') {
        if dot > 0 {
            name.truncate(dot);
        }
    }
    let lower = name.to_ascii_lowercase();
    for suffix in ["_x64", "_x86", "_arm64", "_arm64ec"] {
        let n = suffix.len();
        if name.len() > n && lower.ends_with(suffix) {
            name.truncate(name.len() - n);
            break;
        }
    }
    name
}

fn base_name(file: &str) -> String {
    let s = file.trim_end_matches(['/', '\\']);
    match s.rfind(['/', '\\']) {
        Some(slash) => s[slash + 1..].to_owned(),
        None => s.to_owned(),
    }
}

fn steady_seconds() -> f64 {
    static START: std::sync::OnceLock<Instant> = std::sync::OnceLock::new();
    START.get_or_init(Instant::now).elapsed().as_secs_f64()
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum State {
    /// Never asked.
    #[default]
    None,
    /// Its thread is running.
    Warming,
    /// Loaded, factory kept.
    Ready,
    /// Could not load (the normal creation reports why).
    Failed,
    /// The user chose to continue without it (this open only).
    Skipped,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Waiting {
    /// The module waited for longest (empty: none).
    pub file: String,
    pub seconds: f64,
    /// How many are still starting.
    pub modules: i32,
}

#[derive(Clone, Copy, Debug)]
struct Entry {
    state: State,
    started: f64,
}

type Loader = dyn Fn(&str) -> bool + Send + Sync;
type Clock = dyn Fn() -> f64 + Send + Sync;

/// Runs the loader on a thread of its own (or inline when not threaded), once per module per session.
pub struct Registry {
    load: Arc<Loader>,
    clock: Arc<Clock>,
    threaded: bool,
    entries: Arc<Mutex<BTreeMap<String, Entry>>>,
}

impl Registry {
    /// How long until a wait is called slow in the panel (and the skip button shows).
    pub const SLOW_SECONDS: f64 = 8.0;

    /// A registry with the steady clock, running the loader on its own thread.
    pub fn new<L>(load: L) -> Self
    where
        L: Fn(&str) -> bool + Send + Sync + 'static,
    {
        Self::with_clock(load, steady_seconds, true)
    }

    /// `load` runs on a thread of its own when `threaded`; `clock` returns seconds (steady) and both are injectable
    /// for tests.
    pub fn with_clock<L, C>(load: L, clock: C, threaded: bool) -> Self
    where
        L: Fn(&str) -> bool + Send + Sync + 'static,
        C: Fn() -> f64 + Send + Sync + 'static,
    {
        Self {
            load: Arc::new(load),
            clock: Arc::new(clock),
            threaded,
            entries: Arc::new(Mutex::new(BTreeMap::new())),
        }
    }

    /// Starts `file` once per session (a module that failed is tried again on a later open). Returns its state.
    pub fn start(&self, file: &str) -> State {
        {
            let mut entries = self.entries.lock().unwrap();
            let e = entries.entry(file.to_owned()).or_insert(Entry { state: State::None, started: 0.0 });
            if e.state != State::None {
                return e.state;
            }
            e.state = State::Warming;
            e.started = (self.clock)();
        }
        let run = {
            let load = Arc::clone(&self.load);
            let entries = Arc::clone(&self.entries);
            let file = file.to_owned();
            move || {
                let ok = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| load(&file))).unwrap_or(false);
                let mut map = entries.lock().unwrap();
                let e = map.entry(file).or_insert(Entry { state: State::None, started: 0.0 });
                // a skipped module stays skipped for this open; its result counts from the next one
                e.state = if e.state == State::Skipped {
                    if ok { State::Skipped } else { State::Failed }
                } else if ok {
                    State::Ready
                } else {
                    State::Failed
                };
                if e.state == State::Skipped && ok {
                    e.started = -1.0; // (marks "ready once the skip is forgotten")
                }
            }
        };
        if self.threaded {
            let _ = std::thread::spawn(run);
        } else {
            run();
        }
        self.state(file)
    }

    pub fn state(&self, file: &str) -> State {
        self.entries.lock().unwrap().get(file).map_or(State::None, |e| e.state)
    }

    /// The modules of this open still starting (skipped ones excluded).
    pub fn waiting(&self) -> Waiting {
        let mut w = Waiting::default();
        let now = (self.clock)();
        let entries = self.entries.lock().unwrap();
        for (file, e) in entries.iter() {
            if e.state == State::Warming {
                w.modules += 1;
                let s = (now - e.started).max(0.0);
                if w.file.is_empty() || s > w.seconds {
                    w.file = file.clone();
                    w.seconds = s;
                }
            }
        }
        w
    }

    /// "Continue without it": the modules still starting are skipped until the next [`Registry::new_open`].
    pub fn skip_waiting(&self) {
        let mut entries = self.entries.lock().unwrap();
        for e in entries.values_mut() {
            if e.state == State::Warming {
                e.state = State::Skipped;
            }
        }
    }

    pub fn skipped(&self, file: &str) -> bool {
        self.state(file) == State::Skipped
    }

    /// A new open: forgets skips; failed modules may be tried again.
    pub fn new_open(&self) {
        let mut entries = self.entries.lock().unwrap();
        entries.retain(|_, e| {
            if e.state == State::Skipped && e.started < 0.0 {
                e.state = State::Ready; // finished after the skip
            } else if e.state == State::Skipped {
                e.state = State::Warming; // its thread is still running
            }
            e.state != State::Failed
        });
    }
}

/// The status line of the panel while it waits: "Starting {0}..." then, once slow, the longer message (English
/// template keys, translated by the UI; {0} = the module's display name, {1} = seconds).
pub fn wait_template(w: &Waiting) -> String {
    if w.file.is_empty() {
        return String::new();
    }
    if w.seconds >= Registry::SLOW_SECONDS {
        "{0} is slow to start ({1} s): its vendor's service is starting. You can wait or continue without it."
            .to_owned()
    } else {
        "Starting {0}...".to_owned()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering};
    use std::sync::{Condvar, Mutex};
    use std::thread::sleep;
    use std::time::Duration;

    // tests/LoadTests121.inc
    #[test]
    fn load121_only_waves_shells_start_ahead() {
        assert!(worth_starting_ahead("VST3", "C:\\Program Files\\Common Files\\VST3\\WaveShell1-VST3 17.1_x64.vst3"));
        assert!(worth_starting_ahead("VST3", "C:/Program Files/Common Files/VST3/WaveShell1-VST3-ARA 17.1_x64.vst3"));
        assert!(worth_starting_ahead("VST3", "/Library/Audio/Plug-Ins/VST3/WaveShell1-VST3 16.0.vst3/")); // a bundle folder
        assert!(worth_starting_ahead("VST3", "C:\\VST3\\waveshell1-vst3 15.5_x64.VST3"));
        assert!(!worth_starting_ahead("VST", "C:\\VST\\WaveShell1-VST 17.1_x64.dll")); // VST2: not this path
        assert!(!worth_starting_ahead("VST3", "C:\\VST3\\FabFilter Pro-Q 4.vst3"));
        assert!(!worth_starting_ahead("VST3", "C:\\VST3\\Antares\\Auto-Tune Pro.vst3"));
        assert!(!worth_starting_ahead("VST3", "C:\\VST3\\WaveShell-readme.txt"));
        assert_eq!(
            display_name("C:\\Program Files\\Common Files\\VST3\\WaveShell1-VST3 17.1_x64.vst3"),
            "WaveShell1-VST3 17.1"
        );
        assert_eq!(display_name("/x/WaveShell1-VST3 16.0.vst3/"), "WaveShell1-VST3 16.0");
    }

    #[test]
    fn load121_registry_starts_each_module_once_and_reports_the_wait() {
        let now = Arc::new(AtomicU64::new(100.0f64.to_bits()));
        let loads = Arc::new(AtomicUsize::new(0));
        let result = Arc::new(AtomicBool::new(true));
        // not threaded: the loader runs inside start() (a slow, threaded one is the next test)
        let quick = {
            let (now, loads, result) = (Arc::clone(&now), Arc::clone(&loads), Arc::clone(&result));
            Registry::with_clock(
                move |_: &str| {
                    loads.fetch_add(1, Ordering::SeqCst);
                    result.load(Ordering::SeqCst)
                },
                move || f64::from_bits(now.load(Ordering::SeqCst)),
                false,
            )
        };
        assert_eq!(quick.start("a.vst3"), State::Ready);
        assert_eq!(quick.start("a.vst3"), State::Ready);
        assert_eq!(loads.load(Ordering::SeqCst), 1);
        assert_eq!(quick.waiting().modules, 0);
        result.store(false, Ordering::SeqCst);
        assert_eq!(quick.start("b.vst3"), State::Failed);
        assert_eq!(quick.start("b.vst3"), State::Failed); // not retried in the same open
        assert_eq!(loads.load(Ordering::SeqCst), 2);
        quick.new_open(); // a later open tries a failed module again
        assert_eq!(quick.state("b.vst3"), State::None);
        assert_eq!(quick.state("a.vst3"), State::Ready); // a ready one stays ready for the session
        assert_eq!(quick.start("b.vst3"), State::Failed);
        assert_eq!(loads.load(Ordering::SeqCst), 3);
    }

    #[test]
    fn load121_waiting_module_can_be_skipped_and_comes_back_next_open() {
        let gate = Arc::new((Mutex::new(false), Condvar::new()));
        let now = Arc::new(AtomicU64::new(10.0f64.to_bits()));
        let path = "C:/VST3/WaveShell1-VST3 17.1_x64.vst3";
        let reg = {
            let gate = Arc::clone(&gate);
            let now = Arc::clone(&now);
            Registry::with_clock(
                move |_: &str| {
                    let (lock, cv) = &*gate;
                    let mut release = lock.lock().unwrap();
                    while !*release {
                        release = cv.wait(release).unwrap();
                    }
                    true
                },
                move || f64::from_bits(now.load(Ordering::SeqCst)),
                true,
            )
        };
        assert_eq!(reg.start(path), State::Warming);
        now.store(13.0f64.to_bits(), Ordering::SeqCst);
        let w = reg.waiting();
        assert_eq!(w.modules, 1);
        assert!((w.seconds - 3.0).abs() < 1e-9);
        assert_eq!(wait_template(&w), "Starting {0}...");
        now.store((10.0 + Registry::SLOW_SECONDS + 1.0).to_bits(), Ordering::SeqCst);
        let w = reg.waiting();
        assert!(wait_template(&w).contains("is slow to start"));
        assert!(wait_template(&Waiting::default()).is_empty());

        reg.skip_waiting(); // "Continue without it"
        assert!(reg.skipped(path));
        assert_eq!(reg.waiting().modules, 0);
        assert_eq!(reg.start(path), State::Skipped); // not started twice

        {
            let (lock, cv) = &*gate;
            *lock.lock().unwrap() = true;
            cv.notify_all();
        }
        for _ in 0..400 {
            if reg.state(path) != State::Skipped {
                break;
            }
            reg.new_open(); // (only after the thread ended does the module turn ready)
            if reg.state(path) == State::Ready {
                break;
            }
            reg.skip_waiting();
            sleep(Duration::from_millis(5));
        }
        reg.new_open();
        assert_eq!(reg.state(path), State::Ready);
        assert_eq!(reg.waiting().modules, 0);
    }

    #[test]
    fn load121_registry_outlives_nothing_a_thread_still_loading() {
        let go = Arc::new(AtomicBool::new(false));
        let finished = Arc::new(AtomicBool::new(false));
        {
            let (go, finished) = (Arc::clone(&go), Arc::clone(&finished));
            let reg = Registry::new(move |_: &str| {
                while !go.load(Ordering::SeqCst) {
                    std::thread::yield_now();
                }
                finished.store(true, Ordering::SeqCst);
                true
            });
            assert_eq!(reg.start("x.vst3"), State::Warming);
        } // dropped while its thread still runs
        go.store(true, Ordering::SeqCst);
        for _ in 0..1000 {
            if finished.load(Ordering::SeqCst) {
                break;
            }
            sleep(Duration::from_millis(1));
        }
        assert!(finished.load(Ordering::SeqCst));
    }
}
