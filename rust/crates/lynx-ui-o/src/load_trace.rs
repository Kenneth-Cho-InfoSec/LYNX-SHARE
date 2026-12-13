//! Port of `src/core/LoadTrace.h` / `LoadTrace.cpp`: the bookkeeping behind opening a project with a progress panel
//! (phase timing, a progress bar that only moves forward, one probe per missing drive / network share).
//!
//! Thread-safe as the C++: the one global state is behind a mutex.

use std::collections::HashMap;
use std::sync::{Mutex, OnceLock};
use std::time::Instant;

/// One timed phase.
#[derive(Clone, Debug, PartialEq)]
pub struct Phase {
    pub name: String,
    pub ms: f64,
    pub count: i32,
}

/// The progress line: English text the UI translates, the item template and the item in it.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Status {
    pub text: String,
    pub item_template: String,
    pub item: String,
    pub index: i32,
    pub count: i32,
}

struct State {
    name: String,
    running: bool,
    started: Instant,
    final_ms: f64,
    phases: Vec<Phase>,
    progress: f64,
    stage_from: f64,
    stage_to: f64,
    status: Status,
}

impl State {
    fn new() -> Self {
        Self {
            name: String::new(),
            running: false,
            started: Instant::now(),
            final_ms: -1.0,
            phases: Vec::new(),
            progress: 0.0,
            stage_from: 0.0,
            stage_to: 1.0,
            status: Status::default(),
        }
    }

    fn raise(&mut self, p: f64) {
        self.progress = self.progress.max(p.clamp(0.0, 1.0));
    }
}

fn state() -> &'static Mutex<State> {
    static STATE: OnceLock<Mutex<State>> = OnceLock::new();
    STATE.get_or_init(|| Mutex::new(State::new()))
}

/// Milliseconds since `start`.
pub fn ms_since(start: Instant) -> f64 {
    start.elapsed().as_secs_f64() * 1000.0
}

/// Starts a new trace (forgets the previous one); `what` names it in the report.
pub fn begin(what: &str) {
    let mut s = state().lock().unwrap();
    s.name = what.to_owned();
    s.running = true;
    s.started = Instant::now();
    s.final_ms = -1.0;
    s.phases.clear();
    s.progress = 0.0;
    s.stage_from = 0.0;
    s.stage_to = 1.0;
    s.status = Status::default();
}

/// Ends the trace: the total time is fixed and the progress reads 1.
pub fn end() {
    let mut s = state().lock().unwrap();
    if !s.running {
        return;
    }
    s.running = false;
    s.final_ms = ms_since(s.started);
    s.progress = 1.0;
}

pub fn active() -> bool {
    state().lock().unwrap().running
}

/// Adds `ms` (and `count` events) to a phase. Phases keep the order in which they first appeared.
pub fn add(phase: &str, ms: f64, count: i32) {
    let mut s = state().lock().unwrap();
    match s.phases.iter_mut().find(|p| p.name == phase) {
        Some(p) => {
            p.ms += ms;
            p.count += count;
        }
        None => s.phases.push(Phase { name: phase.to_owned(), ms, count }),
    }
}

/// Times a block into a phase: `let _s = Scope::new("rack_build");`.
pub struct Scope {
    phase: String,
    started: Instant,
}

impl Scope {
    pub fn new(phase: &str) -> Self {
        Self { phase: phase.to_owned(), started: Instant::now() }
    }
}

impl Drop for Scope {
    fn drop(&mut self) {
        add(&self.phase, ms_since(self.started), 1);
    }
}

/// The open is split into stages, each owning a slice `[from, to)` of the bar.
pub fn stage(from: f64, to: f64, text: &str, item_template: &str) {
    let mut s = state().lock().unwrap();
    s.stage_from = from.clamp(0.0, 1.0);
    s.stage_to = from.max(to).clamp(0.0, 1.0);
    let start = s.stage_from;
    s.raise(start);
    s.status = Status { text: text.to_owned(), item_template: item_template.to_owned(), ..Default::default() };
}

/// Reports item `index` of `count` inside the stage. `shown` is the number printed (default `index`).
pub fn step(index: i32, count: i32, item: &str, shown: Option<i32>) {
    let mut s = state().lock().unwrap();
    let f = if count > 0 { (index as f64 / count as f64).clamp(0.0, 1.0) } else { 0.0 };
    let p = s.stage_from + (s.stage_to - s.stage_from) * f;
    s.raise(p);
    if !item.is_empty() {
        s.status.item = item.to_owned();
        s.status.index = shown.filter(|v| *v >= 0).unwrap_or(index);
        s.status.count = count;
    }
}

/// 0..1, never decreases during one trace.
pub fn progress() -> f64 {
    state().lock().unwrap().progress
}

pub fn status() -> Status {
    state().lock().unwrap().status.clone()
}

/// Fills `{0}` (the item), `{1}` (the index) and `{2}` (the count) in `pattern`.
pub fn fill(pattern: &str, item: &str, index: i32, count: i32) -> String {
    let chars: Vec<char> = pattern.chars().collect();
    let mut out = String::new();
    let mut i = 0;
    while i < chars.len() {
        if chars[i] == '{'
            && i + 2 < chars.len()
            && chars[i + 2] == '}'
            && chars[i + 1].is_ascii_digit()
            && chars[i + 1] <= '2'
        {
            let k = chars[i + 1];
            match k {
                '0' => out.push_str(item),
                '1' => out.push_str(&index.to_string()),
                _ => out.push_str(&count.to_string()),
            }
            i += 3;
            continue;
        }
        out.push(chars[i]);
        i += 1;
    }
    out
}

/// The status in English with the template filled; `tr` translates the text and the template.
pub fn describe_with(st: &Status, tr: impl Fn(&str) -> String) -> String {
    if st.item.is_empty() || st.item_template.is_empty() {
        return tr(&st.text);
    }
    fill(&tr(&st.item_template), &st.item, st.index, st.count)
}

/// [`describe_with`] without a translation.
pub fn describe(st: &Status) -> String {
    describe_with(st, |t| t.to_owned())
}

pub fn phases() -> Vec<Phase> {
    state().lock().unwrap().phases.clone()
}

pub fn total_ms() -> f64 {
    let s = state().lock().unwrap();
    if s.final_ms >= 0.0 {
        return s.final_ms;
    }
    if s.running { ms_since(s.started) } else { 0.0 }
}

pub fn name() -> String {
    state().lock().unwrap().name.clone()
}

fn format_ms(ms: f64) -> String {
    format!("{ms:.0}")
}

/// `load_total_ms=..\nload_<phase>_ms=..\nload_<phase>_count=..\n` for the --export report.
pub fn report_lines() -> String {
    let mut out = format!("load_total_ms={}\n", format_ms(total_ms()));
    for p in phases() {
        out.push_str(&format!("load_{}_ms={}\nload_{}_count={}\n", p.name, format_ms(p.ms), p.name, p.count));
    }
    out
}

/// A human-readable table, slowest phases first, for load.log.
pub fn table() -> String {
    let mut list = phases();
    list.sort_by(|a, b| b.ms.partial_cmp(&a.ms).unwrap_or(std::cmp::Ordering::Equal)); // stable
    let mut out = format!("open: {}\ntotal: {} ms\n", name(), format_ms(total_ms()));
    for p in list {
        out.push_str(&format!("  {:<28} {:>9} ms  x{}\n", p.name, format_ms(p.ms), p.count));
    }
    out
}

/// The root of an absolute path: `K:\` for a drive, `\\server\share\` for a network path; empty otherwise.
pub fn path_root(path: &str) -> String {
    let p: Vec<char> = path.chars().map(|c| if c == '/' { '\\' } else { c }).collect();
    let s: String = p.iter().collect();
    // drive: "K:\..." (letters only; "K:" alone counts as that drive)
    if p.len() >= 2 && p[1] == ':' && p[0].is_ascii_alphabetic() {
        return format!("{}:\\", p[0].to_ascii_uppercase());
    }
    // network: "\\server\share\..."
    if p.len() > 2 && p[0] == '\\' && p[1] == '\\' && p[2] != '?' && p[2] != '.' {
        let server = s[2..].find('\\').map(|i| i + 2);
        let Some(server) = server else { return String::new() };
        if server == 2 {
            return String::new();
        }
        let share = s[server + 1..].find('\\').map(|i| i + server + 1);
        let root = match share {
            None => format!("{s}\\"),
            Some(share) => s[..=share].to_owned(),
        };
        if root.chars().count() <= server + 2 {
            return String::new();
        }
        return root.to_ascii_lowercase();
    }
    // POSIX absolute paths: the first folder
    if path.starts_with('/') {
        return match path[1..].find('/') {
            None => "/".to_owned(),
            Some(second) => path[..second + 2].to_owned(),
        };
    }
    String::new()
}

/// Remembers, for one open, which roots exist. `root_exists` is asked once per root; a path under a missing root is
/// answered "no" without touching it.
pub struct RootProbe {
    exists: Option<Box<dyn Fn(&str) -> bool + Send + Sync>>,
    roots: Mutex<HashMap<String, bool>>,
    probe_count: Mutex<i32>,
    skipped_count: Mutex<i32>,
}

impl RootProbe {
    pub fn new(root_exists: impl Fn(&str) -> bool + Send + Sync + 'static) -> Self {
        Self {
            exists: Some(Box::new(root_exists)),
            roots: Mutex::new(HashMap::new()),
            probe_count: Mutex::new(0),
            skipped_count: Mutex::new(0),
        }
    }

    /// False when the path's root is known to be missing; true otherwise (the caller then checks the file itself).
    pub fn root_available(&self, path: &str) -> bool {
        let root = path_root(path);
        let Some(exists) = &self.exists else { return true };
        if root.is_empty() {
            return true;
        }
        {
            let roots = self.roots.lock().unwrap();
            if let Some(&ok) = roots.get(&root) {
                if !ok {
                    *self.skipped_count.lock().unwrap() += 1;
                }
                return ok;
            }
        }
        let ok = exists(&root); // outside the lock: it may take a while
        let mut roots = self.roots.lock().unwrap();
        match roots.get(&root) {
            Some(&known) => {
                if !known {
                    *self.skipped_count.lock().unwrap() += 1;
                }
                known
            }
            None => {
                roots.insert(root.clone(), ok);
                *self.probe_count.lock().unwrap() += 1;
                ok
            }
        }
    }

    pub fn probes(&self) -> i32 {
        *self.probe_count.lock().unwrap()
    }

    pub fn skipped(&self) -> i32 {
        *self.skipped_count.lock().unwrap()
    }

    pub fn missing_roots(&self) -> Vec<String> {
        let roots = self.roots.lock().unwrap();
        let mut out: Vec<String> = roots.iter().filter(|(_, ok)| !**ok).map(|(r, _)| r.clone()).collect();
        out.sort();
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    // tests/LoadTraceTests112.inc
    static TEST_LOCK: Mutex<()> = Mutex::new(());

    #[test]
    fn load112_progress_moves_forward_through_stages() {
        let _g = TEST_LOCK.lock().unwrap();
        begin("song.flp");
        assert!(active());
        assert_eq!(progress(), 0.0);

        stage(0.30, 0.55, "Reading the samples...", "Reading {0}... {1}/{2}");
        assert!((progress() - 0.30).abs() < 1e-9);
        assert_eq!(describe(&status()), "Reading the samples...");

        step(2, 4, "take 1.wav", None);
        assert!((progress() - 0.425).abs() < 1e-9);
        assert_eq!(describe(&status()), "Reading take 1.wav... 2/4");

        // a late item of an earlier slice never moves the bar back
        stage(0.55, 0.90, "Loading plugins...", "Loading {0}... {1}/{2}");
        step(0, 12, "Auto-Tune Pro", Some(1));
        assert!((progress() - 0.55).abs() < 1e-9);
        assert_eq!(describe(&status()), "Loading Auto-Tune Pro... 1/12");
        step(3, 12, "Pro-Q 4", Some(4));
        assert!((progress() - (0.55 + 0.35 * 3.0 / 12.0)).abs() < 1e-9);
        assert_eq!(describe(&status()), "Loading Pro-Q 4... 4/12");
        let before = progress();
        stage(0.20, 0.30, "Reading the project...", "");
        assert_eq!(progress(), before);
        step(1, 1, "", None);
        assert_eq!(progress(), before);

        // the template goes through the UI's translation
        stage(0.55, 0.90, "Loading plugins...", "Loading {0}... {1}/{2}");
        step(3, 12, "Pro-Q 4", Some(4));
        let pt = describe_with(&status(), |s| if s == "Loading {0}... {1}/{2}" { "Carregando {0}... {1}/{2}".to_owned() } else { s.to_owned() });
        assert_eq!(pt, "Carregando Pro-Q 4... 4/12");

        end();
        assert!(!active());
        assert_eq!(progress(), 1.0);
    }

    #[test]
    fn load112_phases_accumulate_and_report() {
        let _g = TEST_LOCK.lock().unwrap();
        begin("vocal.flp");
        add("parse", 12.0, 1);
        add("sample_decode", 100.0, 1);
        add("sample_decode", 50.0, 1);
        add("plugin_instantiate", 900.0, 1);
        {
            let _s = Scope::new("rack_build");
        }
        end();
        let list = phases();
        assert_eq!(list.len(), 4);
        assert_eq!(list[0].name, "parse"); // first-seen order
        assert_eq!(list[1].name, "sample_decode");
        assert_eq!(list[1].count, 2);
        assert!((list[1].ms - 150.0).abs() < 1e-9);
        assert_eq!(list[3].name, "rack_build");
        assert_eq!(list[3].count, 1);
        assert!(list[3].ms >= 0.0);

        let report = report_lines();
        assert!(report.starts_with("load_total_ms="));
        assert!(report.contains("load_sample_decode_ms=150\n"));
        assert!(report.contains("load_sample_decode_count=2\n"));
        assert!(report.contains("load_plugin_instantiate_ms=900\n"));

        // the log table: slowest first
        let table = table();
        assert!(table.starts_with("open: vocal.flp"));
        assert!(table.find("plugin_instantiate") < table.find("sample_decode"));
        assert!(table.find("sample_decode") < table.find("parse"));

        // a new trace forgets the last one
        begin("next.flp");
        assert!(phases().is_empty());
        assert_eq!(progress(), 0.0);
        end();
    }

    #[test]
    fn load112_path_roots() {
        assert_eq!(path_root("K:\\LIWN-EP-ANTIGOS\\vocal\\take 1.wav"), "K:\\");
        assert_eq!(path_root("k:/LIWN/take.wav"), "K:\\");
        assert_eq!(path_root("K:"), "K:\\");
        assert_eq!(path_root("\\\\Studio-PC\\Samples\\Vox\\a.wav"), "\\\\studio-pc\\samples\\");
        assert_eq!(path_root("\\\\studio-pc\\samples"), "\\\\studio-pc\\samples\\");
        assert_eq!(path_root("//nas/share/x.wav"), "\\\\nas\\share\\");
        assert_eq!(path_root("\\\\server"), ""); // no share
        assert_eq!(path_root("\\\\?\\C:\\long\\path.wav"), ""); // device paths are left to the file check
        assert_eq!(path_root("Audio\\take.wav"), ""); // relative
        assert_eq!(path_root(""), "");
        assert_eq!(path_root("/mnt/k/take.wav"), "/mnt/");
        // non-ASCII folders: the slices stay on character boundaries
        assert_eq!(path_root("/música/faixa.wav"), "/música/");
        assert_eq!(path_root("K:\\Música\\x.wav"), "K:\\");
        assert_eq!(path_root("\\\\Servidor\\Compartilhado\\x.wav"), "\\\\servidor\\compartilhado\\");
        assert_eq!(path_root("/日本語"), "/");
    }

    #[test]
    fn load112_missing_drive_is_probed_once_per_root() {
        use std::sync::Arc;
        use std::sync::atomic::{AtomicI32, Ordering};
        // the user's vocal projects keep their takes on an external drive (K:\) that is not plugged in
        let root_queries = Arc::new(AtomicI32::new(0));
        let counter = root_queries.clone();
        let probe = RootProbe::new(move |root| {
            counter.fetch_add(1, Ordering::SeqCst);
            root == "C:\\"
        });
        for i in 0..40 {
            assert!(!probe.root_available(&format!("K:\\LIWN-EP-ANTIGOS\\voz\\take {i}.wav")));
        }
        assert!(probe.root_available("C:\\Users\\inliw\\Documents\\Image-Line\\FL Studio\\Projects\\kwe\\Audio\\a.wav"));
        assert!(probe.root_available("c:/other.wav"));
        assert!(!probe.root_available("\\\\old-pc\\samples\\kick.wav"));
        assert!(!probe.root_available("\\\\OLD-PC\\Samples\\snare.wav"));
        assert!(probe.root_available("relative\\take.wav")); // not a root question
        assert_eq!(root_queries.load(Ordering::SeqCst), 3); // K:\, C:\, \\old-pc\samples\ — once each
        assert_eq!(probe.probes(), 3);
        assert_eq!(probe.skipped(), 39 + 1);
        let missing = probe.missing_roots();
        assert_eq!(missing.len(), 2);
    }
}
