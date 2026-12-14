//! Port of src/core/ModuleWarmup.{h,cpp}: plugin modules started ahead of time, off the message thread.
//!
//! Opening a project with the Waves trials installed froze the window: the first call into a Waves shell's
//! plugin factory waited for the vendor's background service. The slow modules are loaded and their factory
//! listed on a thread of their own; this module is the bookkeeping (the platform part is a loader handed in).

use std::collections::BTreeMap;
use std::sync::{Arc, Mutex};
use std::time::Instant;

fn lower(s: &str) -> String {
    s.to_ascii_lowercase()
}

fn base_name(file: &str) -> &str {
    let s = file.trim_end_matches(['/', '\\']);
    match s.rfind(['/', '\\']) {
        Some(slash) => &s[slash + 1..],
        None => s,
    }
}

fn steady_seconds() -> f64 {
    use std::sync::OnceLock;
    static START: OnceLock<Instant> = OnceLock::new();
    START.get_or_init(Instant::now).elapsed().as_secs_f64()
}

/// Modules worth starting ahead: VST3 Waves shells ("WaveShell1-VST3 17.1_x64.vst3", any version, also inside
/// a bundle folder). Other plugins load in well under a second, and starting them on another thread is not
/// something every vendor supports.
pub fn worth_starting_ahead(format_name: &str, file: &str) -> bool {
    if format_name != "VST3" {
        return false;
    }
    let name = lower(base_name(file));
    name.starts_with("waveshell") && name.len() > 5 && name.ends_with(".vst3")
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum State {
    /// never asked
    None,
    /// its thread is running
    Warming,
    /// loaded, factory kept
    Ready,
    /// could not load (the normal creation reports why)
    Failed,
    /// the user chose to continue without it (this open only)
    Skipped,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Waiting {
    /// the module waited for longest (empty: none)
    pub file: String,
    pub seconds: f64,
    /// how many are still starting
    pub modules: i32,
}

#[derive(Clone, Copy, Debug)]
struct Entry {
    state: State,
    started: f64,
}

impl Default for Entry {
    fn default() -> Self {
        Entry { state: State::None, started: 0.0 }
    }
}

/// `load(file)` loads the module and lists its factory; true = ready. It runs on a thread of its own and may
/// take long; `clock()` returns seconds (steady). Both are injectable for tests.
pub type Loader = Box<dyn Fn(&str) -> bool + Send + Sync>;
pub type Clock = Box<dyn Fn() -> f64>;

pub struct Registry {
    load: Arc<dyn Fn(&str) -> bool + Send + Sync>,
    clock: Clock,
    threaded: bool,
    entries: Arc<Mutex<BTreeMap<String, Entry>>>,
}

impl Registry {
    /// How long until a wait is called slow in the panel (and the skip button shows).
    pub const SLOW_SECONDS: f64 = 8.0;

    pub fn new(load: Loader, clock: Option<Clock>, threaded: bool) -> Self {
        Registry {
            load: Arc::from(load),
            clock: clock.unwrap_or_else(|| Box::new(steady_seconds)),
            threaded,
            entries: Arc::new(Mutex::new(BTreeMap::new())),
        }
    }

    /// Starts `file` once per session (a module that failed is tried again on a later open). Returns its state.
    pub fn start(&self, file: &str) -> State {
        {
            let mut entries = self.entries.lock().unwrap();
            let e = entries.entry(file.to_string()).or_default();
            if e.state != State::None {
                // (a failed one is tried again on the next open: new_open forgets it)
                return e.state;
            }
            e.state = State::Warming;
            e.started = (self.clock)();
        }
        let loader = Arc::clone(&self.load);
        let map = Arc::clone(&self.entries);
        let key = file.to_string();
        let file = key.clone();
        let run = move || {
            // the C++ catches every exception: a loader that throws counts as failed
            let ok = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| loader(&file))).unwrap_or(false);
            let mut entries = map.lock().unwrap();
            let e = entries.entry(file).or_default();
            // a skipped module stays skipped for this open; its result counts from the next one
            e.state = if e.state == State::Skipped {
                if ok {
                    State::Skipped
                } else {
                    State::Failed
                }
            } else if ok {
                State::Ready
            } else {
                State::Failed
            };
            if e.state == State::Skipped && ok {
                e.started = -1.0; // (marks "ready once the skip is forgotten")
            }
        };
        if self.threaded {
            std::thread::spawn(run);
        } else {
            run();
        }
        self.state(&key)
    }

    pub fn state(&self, file: &str) -> State {
        let entries = self.entries.lock().unwrap();
        entries.get(file).map(|e| e.state).unwrap_or(State::None)
    }

    /// The modules of this open still starting (skipped ones excluded).
    pub fn waiting(&self) -> Waiting {
        let now = (self.clock)();
        let entries = self.entries.lock().unwrap();
        let mut w = Waiting::default();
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

    /// "Continue without it": the modules still starting are skipped until the next `new_open`.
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

/// The status line of the panel while it waits: "Starting {0}..." then, once slow, the longer message
/// (English template keys, translated by the UI; {0} = the module's display name, {1} = seconds).
pub fn wait_template(w: &Waiting) -> String {
    if w.file.is_empty() {
        return String::new();
    }
    if w.seconds >= Registry::SLOW_SECONDS {
        "{0} is slow to start ({1} s): its vendor's service is starting. You can wait or continue without it."
            .to_string()
    } else {
        "Starting {0}...".to_string()
    }
}

/// "WaveShell1-VST3 17.1_x64.vst3" -> "WaveShell1-VST3 17.1" (path, extension and the _x64 suffix dropped)
pub fn display_name(file: &str) -> String {
    let mut name = base_name(file).to_string();
    if let Some(dot) = name.rfind('.') {
        if dot > 0 {
            name.truncate(dot);
        }
    }
    // Compare the whole lowered name: slicing at name.len() - n can split a multibyte character.
    let lowered = lower(&name);
    for suffix in ["_x64", "_x86", "_arm64", "_arm64ec"] {
        let n = suffix.len();
        if name.len() > n && lowered.ends_with(suffix) {
            name.truncate(name.len() - n);
            break;
        }
    }
    name
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
    use std::sync::Condvar;

    // tests/LoadTests121.inc: only Waves shells start ahead
    #[test]
    fn load121_only_waves_shells_start_ahead() {
        assert!(worth_starting_ahead(
            "VST3",
            "C:\\Program Files\\Common Files\\VST3\\WaveShell1-VST3 17.1_x64.vst3"
        ));
        assert!(worth_starting_ahead(
            "VST3",
            "C:/Program Files/Common Files/VST3/WaveShell1-VST3-ARA 17.1_x64.vst3"
        ));
        assert!(worth_starting_ahead(
            "VST3",
            "/Library/Audio/Plug-Ins/VST3/WaveShell1-VST3 16.0.vst3/"
        )); // a bundle folder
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

    // load121_registry_starts_each_module_once_and_reports_the_wait
    #[test]
    fn load121_registry_starts_each_module_once_and_reports_the_wait() {
        let now = 100.0;
        let loads = Arc::new(AtomicUsize::new(0));
        let result = Arc::new(AtomicBool::new(true));
        // not threaded: the loader runs inside start() (a slow, threaded one is the next test)
        let reg = {
            let (loads, result) = (loads.clone(), result.clone());
            Registry::new(
                Box::new(move |_| {
                    loads.fetch_add(1, Ordering::SeqCst);
                    result.load(Ordering::SeqCst)
                }),
                Some(Box::new(move || now)),
                false,
            )
        };
        assert_eq!(reg.start("a.vst3"), State::Ready);
        assert_eq!(reg.start("a.vst3"), State::Ready);
        assert_eq!(loads.load(Ordering::SeqCst), 1);
        assert_eq!(reg.waiting().modules, 0);
        result.store(false, Ordering::SeqCst);
        assert_eq!(reg.start("b.vst3"), State::Failed);
        assert_eq!(reg.start("b.vst3"), State::Failed); // not retried in the same open
        assert_eq!(loads.load(Ordering::SeqCst), 2);
        reg.new_open(); // a later open tries a failed module again
        assert_eq!(reg.state("b.vst3"), State::None);
        assert_eq!(reg.state("a.vst3"), State::Ready); // a ready one stays ready for the session
        assert_eq!(reg.start("b.vst3"), State::Failed);
        assert_eq!(loads.load(Ordering::SeqCst), 3);
    }

    // load121_waiting_module_can_be_skipped_and_comes_back_next_open
    #[test]
    fn load121_waiting_module_can_be_skipped_and_comes_back_next_open() {
        let pair = Arc::new((Mutex::new(false), Condvar::new()));
        let now = Arc::new(Mutex::new(10.0_f64));
        let reg = {
            let pair = pair.clone();
            let now = now.clone();
            Registry::new(
                Box::new(move |_| {
                    let (m, cv) = &*pair;
                    let mut l = m.lock().unwrap();
                    while !*l {
                        l = cv.wait(l).unwrap();
                    }
                    true
                }),
                Some(Box::new(move || *now.lock().unwrap())),
                true,
            )
        };
        assert_eq!(reg.start("C:/VST3/WaveShell1-VST3 17.1_x64.vst3"), State::Warming);
        *now.lock().unwrap() = 13.0;
        let w = reg.waiting();
        assert_eq!(w.modules, 1);
        assert!((w.seconds - 3.0).abs() < 1e-9);
        assert_eq!(wait_template(&w), "Starting {0}...");
        *now.lock().unwrap() = 10.0 + Registry::SLOW_SECONDS + 1.0;
        let w = reg.waiting();
        assert!(wait_template(&w).contains("is slow to start"));
        assert!(wait_template(&Waiting::default()).is_empty());

        reg.skip_waiting(); // "Continue without it"
        assert!(reg.skipped("C:/VST3/WaveShell1-VST3 17.1_x64.vst3"));
        assert_eq!(reg.waiting().modules, 0);
        assert_eq!(reg.start("C:/VST3/WaveShell1-VST3 17.1_x64.vst3"), State::Skipped); // not started twice

        {
            let (m, cv) = &*pair;
            *m.lock().unwrap() = true;
            cv.notify_all();
        }
        let mut i = 0;
        while i < 400 && reg.state("C:/VST3/WaveShell1-VST3 17.1_x64.vst3") == State::Skipped {
            reg.new_open(); // (only after the thread ended does the module turn ready)
            if reg.state("C:/VST3/WaveShell1-VST3 17.1_x64.vst3") == State::Ready {
                break;
            }
            reg.skip_waiting();
            std::thread::sleep(std::time::Duration::from_millis(5));
            i += 1;
        }
        reg.new_open();
        assert_eq!(reg.state("C:/VST3/WaveShell1-VST3 17.1_x64.vst3"), State::Ready);
        assert_eq!(reg.waiting().modules, 0);
    }

    #[test]
    fn display_name_handles_non_ascii_and_odd_suffixes() {
        // name.len() - 4 would land inside the two bytes of 'é' without the lowered whole-name compare
        assert_eq!(display_name("C:/VST3/aé64.vst3"), "aé64");
        assert_eq!(display_name("C:/VST3/é_x64.vst3"), "é");
        assert_eq!(display_name("C:/VST3/ÀÉ_ARM64.vst3"), "ÀÉ");
        assert_eq!(display_name("x.vst3"), "x");
        assert_eq!(display_name(""), "");
        assert_eq!(display_name("C:\\VST3\\dir\\"), "dir");
    }

    #[test]
    fn a_panicking_loader_counts_as_failed() {
        let reg = Registry::new(Box::new(|_| panic!("vendor boom")), Some(Box::new(|| 0.0)), false);
        assert_eq!(reg.start("p.vst3"), State::Failed);
        assert_eq!(reg.start("p.vst3"), State::Failed); // not retried in the same open
        reg.new_open();
        assert_eq!(reg.state("p.vst3"), State::None);
    }

    #[test]
    fn a_skipped_module_that_fails_is_forgotten_on_the_next_open() {
        let pair = Arc::new((Mutex::new(false), Condvar::new()));
        let reg = {
            let pair = pair.clone();
            Registry::new(
                Box::new(move |_| {
                    let (m, cv) = &*pair;
                    let mut l = m.lock().unwrap();
                    while !*l {
                        l = cv.wait(l).unwrap();
                    }
                    false // the module could not load after all
                }),
                Some(Box::new(|| 0.0)),
                true,
            )
        };
        assert_eq!(reg.start("f.vst3"), State::Warming);
        reg.skip_waiting();
        assert!(reg.skipped("f.vst3"));
        {
            let (m, cv) = &*pair;
            *m.lock().unwrap() = true;
            cv.notify_all();
        }
        let mut i = 0;
        while i < 1000 && reg.state("f.vst3") == State::Skipped {
            std::thread::sleep(std::time::Duration::from_millis(1));
            i += 1;
        }
        assert_eq!(reg.state("f.vst3"), State::Failed);
        reg.new_open();
        assert_eq!(reg.state("f.vst3"), State::None); // a later open tries it again
    }

    // load121_registry_outlives_nothing_a_thread_still_loading
    #[test]
    fn load121_registry_outlives_nothing_a_thread_still_loading() {
        let go = Arc::new(AtomicBool::new(false));
        let finished = Arc::new(AtomicBool::new(false));
        {
            let (go, finished) = (go.clone(), finished.clone());
            let reg = Registry::new(
                Box::new(move |_| {
                    while !go.load(Ordering::SeqCst) {
                        std::thread::yield_now();
                    }
                    finished.store(true, Ordering::SeqCst);
                    true
                }),
                None,
                true,
            );
            assert_eq!(reg.start("x.vst3"), State::Warming);
        } // destroyed while its thread still runs
        go.store(true, Ordering::SeqCst);
        let mut i = 0;
        while i < 1000 && !finished.load(Ordering::SeqCst) {
            std::thread::sleep(std::time::Duration::from_millis(1));
            i += 1;
        }
        assert!(finished.load(Ordering::SeqCst));
    }
}
