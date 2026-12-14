//! Port of `src/core/SearchService.{h,cpp}`: one background worker owns the search index
//! (`crate::search_index::Index`) and serves the newest search first. Nothing is
//! killed: every walk stops between folders when a newer search arrives or the service closes, and the
//! index is only reachable while it is read or changed. Searches read the index; folders never indexed
//! are indexed first, then the searched folders are re-checked in the background ("dirty folders").
//! The disk and the index file go through callbacks. Thread priority (Windows background mode / macOS
//! QoS in the C++) stays the host's: no portable Rust equivalent is used here.
//!
//! While a walk runs the worker has taken the `Index` out of its `Mutex` (the shared slot holds an
//! empty placeholder, flagged so `folder_matches` returns its cache): that is what lets a walk stop
//! between folders and a newer search be served from what is already indexed, instead of the walk
//! holding the lock for its whole length. Status counts therefore read 0 during a walk and are exact
//! again between roots. `shortcut:` partial results are delivered at the end of a walk, not every
//! 500 ms during one, and the 60 s periodic save during a walk is skipped (the save at the walk's end
//! or interruption covers it); upgrade when a multi-minute first walk must show incremental results.

use std::collections::{HashMap, VecDeque};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Condvar, Mutex};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use crate::search_index::{FileSystem as CoreFileSystem, FolderListing, FolderMatches, Index};

/// The file system, through thread-safe callbacks (the shared version of `searchindex::FileSystem`).
pub struct FileSystem {
    pub folder_time: Arc<dyn Fn(&str) -> i64 + Send + Sync>,
    pub list: Arc<dyn Fn(&str) -> FolderListing + Send + Sync>,
    pub separator: char,
}

impl FileSystem {
    fn core(&self, counter: Option<Arc<AtomicUsize>>) -> CoreFileSystem {
        let time = self.folder_time.clone();
        let list = self.list.clone();
        CoreFileSystem {
            folder_time: Some(Box::new(move |p: &str| time(p))),
            list: Some(Box::new(move |p: &str| {
                if let Some(c) = &counter {
                    c.fetch_add(1, Ordering::Relaxed);
                }
                list(p)
            })),
            separator: self.separator,
        }
    }
}

/// The host's hooks: the index file's text in and out, change notifications, and the clock (tests).
#[derive(Default)]
pub struct Callbacks {
    /// The index file's text ("" when there is none).
    pub load: Option<Arc<dyn Fn() -> String + Send + Sync>>,
    /// Write the index file.
    pub save: Option<Arc<dyn Fn(&str) + Send + Sync>>,
    /// (from the worker thread)
    pub status_changed: Option<Arc<dyn Fn() + Send + Sync>>,
    /// A background pass listed folders again (worker thread).
    pub index_changed: Option<Arc<dyn Fn() + Send + Sync>>,
    /// ms clock; default: the system clock.
    pub now: Option<Arc<dyn Fn() -> i64 + Send + Sync>>,
}

#[derive(Clone, Debug, Default)]
pub struct IndexStatus {
    pub folders: usize,
    pub files: usize,
    /// The index file was read (or there was none).
    pub loaded: bool,
    /// A pass (or the indexing a search needs) is running.
    pub busy: bool,
    pub rebuilding: bool,
    /// The folder tree being walked.
    pub current: String,
    /// Folders listed (again) by the running pass.
    pub listed: usize,
    /// When the last full pass ended (ms since the epoch; 0: not in this session).
    pub checked_at: i64,
}

#[derive(Clone, Debug, Default)]
pub struct SearchResult {
    pub id: u64,
    pub paths: Vec<String>,
    /// More matches than `max`.
    pub truncated: bool,
    /// A folder searched was still being indexed: more results follow.
    pub partial: bool,
}

/// Folders searched less than this long ago are not checked again after a search.
pub const RECHECK_AFTER_MS: i64 = 30_000;

struct SearchJob {
    id: u64,
    query: String,
    roots: Vec<String>,
    max: usize,
    done: Option<Box<dyn Fn(&SearchResult) + Send>>,
}

#[derive(Clone)]
struct Pass {
    roots: Vec<String>,
    rebuild: bool,
    rebuild_mark: u64,
    listed_before: usize,
}

#[derive(Default)]
struct State {
    stopping: bool,
    working: bool,
    external: bool,
    reload_asked: bool,
    pending_search: Option<SearchJob>,
    latest_search: u64,
    passes: VecDeque<Pass>,
    checked: Vec<(String, i64)>,
    status: IndexStatus,
}

struct Shared {
    fs: FileSystem,
    callbacks: Callbacks,
    index: Mutex<Index>,
    index_out: AtomicBool,
    match_cache: Mutex<HashMap<i32, Arc<FolderMatches>>>,
    lock: Mutex<State>,
    wake: Condvar,
    idle_wake: Condvar,
}

impl Shared {
    fn now(&self) -> i64 {
        match &self.callbacks.now {
            Some(now) => now(),
            None => SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| d.as_millis() as i64),
        }
    }

    fn superseded(&self, id: u64) -> bool {
        let st = self.lock.lock().unwrap();
        st.stopping || st.latest_search != id
    }

    fn set_status(&self, change: impl Fn(&mut IndexStatus), notify: bool) {
        let (folders, files) = if self.index_out.load(Ordering::Relaxed) {
            (0, 0)
        } else {
            let index = self.index.lock().unwrap();
            (index.folder_count(), index.file_count())
        };
        {
            let mut st = self.lock.lock().unwrap();
            st.status.folders = folders;
            st.status.files = files;
            change(&mut st.status);
        }
        if notify {
            if let Some(f) = &self.callbacks.status_changed {
                f();
            }
        }
    }

    fn take_index(&self) -> Index {
        self.index_out.store(true, Ordering::Relaxed);
        std::mem::take(&mut *self.index.lock().unwrap())
    }

    fn put_back(&self, index: Index) {
        *self.index.lock().unwrap() = index;
        self.index_out.store(false, Ordering::Relaxed);
    }

    fn mark_checked(&self, root: &str) {
        let t = self.now();
        let mut st = self.lock.lock().unwrap();
        match st.checked.iter_mut().find(|(r, _)| r == root) {
            Some(found) => found.1 = t,
            None => st.checked.push((root.to_string(), t)),
        }
    }

    fn save_index(&self) {
        if self.callbacks.save.is_none() || self.lock.lock().unwrap().external {
            return;
        }
        let text = self.index.lock().unwrap().to_text();
        if let Some(save) = &self.callbacks.save {
            save(&text); // (the disk: without the lock)
        }
    }

    fn find(&self, job: &SearchJob, partial: bool) -> SearchResult {
        let index = self.index.lock().unwrap();
        let (paths, truncated) = index.find(&job.query, &job.roots, job.max);
        SearchResult { id: job.id, paths, truncated, partial }
    }
}

/// The Browser's search, run by one background worker.
pub struct Service {
    shared: Arc<Shared>,
    worker: Option<std::thread::JoinHandle<()>>,
}

impl Service {
    pub fn new(fs: FileSystem, callbacks: Callbacks) -> Service {
        let shared = Arc::new(Shared {
            fs,
            callbacks,
            index: Mutex::new(Index::default()),
            index_out: AtomicBool::new(false),
            match_cache: Mutex::new(HashMap::new()),
            lock: Mutex::new(State { working: true, ..State::default() }),
            wake: Condvar::new(),
            idle_wake: Condvar::new(),
        });
        let thread = shared.clone();
        let worker = std::thread::spawn(move || run(thread));
        Service { shared, worker: Some(worker) }
    }

    /// Searches `roots` for `query`; replaces a search still waiting or running. `done` is called on
    /// the worker thread, possibly several times (partial results while a folder is indexed, then the
    /// final ones), never after a newer `search` or `cancel_search`. Returns the search's id.
    pub fn search(
        &self,
        query: String,
        roots: Vec<String>,
        max: usize,
        done: Option<Box<dyn Fn(&SearchResult) + Send>>,
    ) -> u64 {
        let id;
        {
            let mut st = self.shared.lock.lock().unwrap();
            st.latest_search += 1;
            id = st.latest_search;
            st.pending_search = Some(SearchJob { id, query, roots, max, done });
        }
        self.shared.wake.notify_all();
        id
    }

    pub fn cancel_search(&self) {
        {
            let mut st = self.shared.lock.lock().unwrap();
            st.latest_search += 1;
            st.pending_search = None;
        }
        self.shared.wake.notify_all();
        self.shared.idle_wake.notify_all();
    }

    /// A background pass over these folders: only changed folders are listed again; `rebuild` lists
    /// every folder again without forgetting the index first.
    pub fn refresh(&self, roots: Vec<String>, rebuild: bool) {
        {
            let mut st = self.shared.lock.lock().unwrap();
            if rebuild {
                st.passes.clear();
            } else if st.passes.iter().any(|p| p.roots == roots && !p.rebuild) {
                return; // already waiting
            }
            st.passes.push_back(Pass { roots, rebuild, rebuild_mark: 0, listed_before: 0 });
        }
        self.shared.wake.notify_all();
    }

    /// Another process keeps the index file up to date (round 190hd): while it does, this service
    /// saves nothing and runs no re-check pass after a search. `reload` then takes its file in.
    pub fn set_external_indexer(&self, on: bool) {
        self.shared.lock.lock().unwrap().external = on;
    }

    pub fn has_external_indexer(&self) -> bool {
        self.shared.lock.lock().unwrap().external
    }

    pub fn reload(&self) {
        self.shared.lock.lock().unwrap().reload_asked = true;
        self.shared.wake.notify_all();
    }

    pub fn status(&self) -> IndexStatus {
        self.shared.lock.lock().unwrap().status.clone()
    }

    /// Which folders hold a file `accept` takes, kept per `key` until the index changes. Never waits
    /// for the worker: while a walk holds the index, the last answer for `key` (or None) is returned.
    pub fn folder_matches(&self, key: i32, accept: &dyn Fn(&str) -> bool) -> Option<Arc<FolderMatches>> {
        let cached = self.shared.match_cache.lock().unwrap().get(&key).cloned();
        if self.shared.index_out.load(Ordering::Relaxed) {
            return cached;
        }
        let Ok(index) = self.shared.index.try_lock() else { return cached };
        if let Some(c) = &cached {
            if c.generation == index.generation() {
                return cached;
            }
        }
        let fresh = Arc::new(index.folder_matches(accept));
        self.shared.match_cache.lock().unwrap().insert(key, fresh.clone());
        Some(fresh)
    }

    /// Waits until the worker has nothing to do (tests, --snapshot); false on time-out.
    pub fn wait_idle(&self, timeout_ms: i32) -> bool {
        let st = self.shared.lock.lock().unwrap();
        let idle =
            |s: &State| !s.working && s.pending_search.is_none() && s.passes.is_empty() && !s.reload_asked;
        let (_guard, timed_out) = self
            .shared
            .idle_wake
            .wait_timeout_while(st, Duration::from_millis(timeout_ms.max(0) as u64), |s| !idle(s))
            .unwrap();
        !timed_out.timed_out()
    }
}

impl Drop for Service {
    fn drop(&mut self) {
        {
            let mut st = self.shared.lock.lock().unwrap();
            st.stopping = true;
            st.pending_search = None;
            st.passes.clear();
        }
        self.shared.wake.notify_all();
        if let Some(worker) = self.worker.take() {
            let _ = worker.join(); // stops between two folders; never killed
        }
    }
}

fn run(shared: Arc<Shared>) {
    load_index(&shared);
    'outer: loop {
        let (job, pass, reload_now) = {
            let mut st = shared.lock.lock().unwrap();
            st.working = false;
            shared.idle_wake.notify_all();
            st = shared
                .wake
                .wait_while(st, |s| {
                    !(s.stopping || s.pending_search.is_some() || !s.passes.is_empty() || s.reload_asked)
                })
                .unwrap();
            if st.stopping {
                break 'outer;
            }
            st.working = true;
            if st.pending_search.is_some() {
                (st.pending_search.take(), None, false)
            } else if st.reload_asked {
                st.reload_asked = false;
                (None, None, true)
            } else {
                (None, st.passes.pop_front(), false)
            }
        };
        // (a panic in a callback must never take the app down: fall back to what is indexed)
        let thread = shared.clone();
        let outcome = std::panic::catch_unwind(std::panic::AssertUnwindSafe(move || {
            if let Some(job) = &job {
                run_search(&thread, job);
                None
            } else if reload_now {
                reload_index(&thread);
                None
            } else if let Some(mut pass) = pass {
                let interrupted = !run_pass(&thread, &mut pass);
                interrupted.then_some(pass)
            } else {
                None
            }
        }));
        match outcome {
            Ok(Some(pass)) => {
                let mut st = shared.lock.lock().unwrap();
                if !st.stopping {
                    st.passes.push_front(pass);
                }
            }
            Ok(None) => {}
            Err(_) => {
                eprintln!("browser search: worker panicked");
                shared.set_status(
                    |s| {
                        s.busy = false;
                        s.current.clear();
                    },
                    true,
                );
            }
        }
    }
    finish(&shared);
}

fn finish(shared: &Shared) {
    let mut st = shared.lock.lock().unwrap();
    st.working = false;
    shared.idle_wake.notify_all();
}

fn load_index(shared: &Shared) {
    let mut text = String::new();
    let loaded = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        if let Some(load) = &shared.callbacks.load {
            text = load();
        }
    }));
    if loaded.is_ok() && !text.is_empty() {
        let mut index = shared.index.lock().unwrap();
        if !index.from_text(&text) {
            index.clear();
        }
    } else if loaded.is_err() {
        eprintln!("browser index: load callback panicked");
        shared.index.lock().unwrap().clear();
    }
    shared.set_status(|s| s.loaded = true, true);
}

fn reload_index(shared: &Shared) {
    let mut text = String::new();
    let ok = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        if let Some(load) = &shared.callbacks.load {
            text = load();
        }
    }));
    if ok.is_err() {
        eprintln!("browser index: load callback panicked");
        return;
    }
    let mut newer = Index::default();
    if text.is_empty() || !newer.from_text(&text) {
        return; // (no file, or one being replaced: the next reload reads it)
    }
    shared.index.lock().unwrap().adopt(&newer);
    shared.set_status(|s| s.checked_at = shared.now(), true);
    if let Some(f) = &shared.callbacks.index_changed {
        f();
    }
}

fn run_search(shared: &Arc<Shared>, job: &SearchJob) {
    let mut missing: Vec<String> = Vec::new();
    {
        let index = shared.index.lock().unwrap();
        for r in &job.roots {
            if !index.is_complete(r) {
                missing.push(r.clone());
            }
        }
    }
    if !missing.is_empty() {
        let listed = Arc::new(AtomicUsize::new(0));
        let mut saved_at = 0;
        let mut shown_at = shared.now();
        for root in &missing {
            shared.set_status(
                |s| {
                    s.busy = true;
                    s.current = root.clone();
                    s.listed = listed.load(Ordering::Relaxed);
                },
                true,
            );
            let mut index = shared.take_index();
            let fs = shared.fs.core(Some(listed.clone()));
            let counter = listed.clone();
            let shown = std::cell::Cell::new(shown_at);
            let shown_ref = &shown;
            let job_id = job.id;
            let stop = move || -> bool {
                if shared.superseded(job_id) {
                    return true;
                }
                let t = shared.now();
                if t - shown_ref.get() >= 500 {
                    shown_ref.set(t);
                    shared.set_status(|s| s.listed = counter.load(Ordering::Relaxed), true);
                }
                false
            };
            index.refresh(root, &fs, Some(&stop), None, 0);
            shown_at = shown.get();
            shared.put_back(index);
            if shared.superseded(job.id) {
                break;
            }
            shared.index.lock().unwrap().mark_complete(root);
            shared.mark_checked(root);
        }
        let n = listed.load(Ordering::Relaxed);
        if n > saved_at {
            saved_at = n;
            shared.save_index();
        }
        let _ = saved_at;
        shared.set_status(
            |s| {
                s.busy = false;
                s.current.clear();
                s.listed = listed.load(Ordering::Relaxed);
            },
            true,
        );
    }
    if shared.superseded(job.id) {
        return;
    }
    let result = shared.find(job, false);
    let stale: Vec<String> = {
        let mut st = shared.lock.lock().unwrap();
        if st.stopping || st.latest_search != job.id {
            return;
        }
        if st.external {
            Vec::new()
        } else {
            let t = shared.now();
            let stale: Vec<String> = job
                .roots
                .iter()
                .filter(|r| {
                    !st.checked.iter().any(|(root, at)| root == *r && t - *at < RECHECK_AFTER_MS)
                })
                .cloned()
                .collect();
            if !stale.is_empty() && !st.passes.iter().any(|p| p.roots == stale) {
                st.passes.push_back(Pass {
                    roots: stale.clone(),
                    rebuild: false,
                    rebuild_mark: 0,
                    listed_before: 0,
                });
            }
            stale
        }
    };
    let _ = stale;
    if let Some(done) = &job.done {
        done(&result);
    }
}

/// Returns false when interrupted by a search or closing (the pass then carries on after it).
fn run_pass(shared: &Arc<Shared>, pass: &mut Pass) -> bool {
    if pass.rebuild {
        pass.rebuild_mark = shared.index.lock().unwrap().begin_rebuild();
        shared.lock.lock().unwrap().checked.clear();
        pass.rebuild = false; // (an interrupted rebuild resumes without clearing again)
        shared.set_status(|s| s.rebuilding = true, true);
    }
    let listed = Arc::new(AtomicUsize::new(0));
    let saved_at = 0usize; // (the 60 s periodic save during a walk is skipped: see the module note)
    let interrupted = |shared: &Arc<Shared>| {
        let st = shared.lock.lock().unwrap();
        st.stopping || st.pending_search.is_some()
    };
    let mut shown_at = shared.now();
    while !pass.roots.is_empty() {
        let root = pass.roots.first().unwrap().clone();
        shared.set_status(
            |s| {
                s.busy = true;
                s.current = root.clone();
                s.listed = listed.load(Ordering::Relaxed);
            },
            true,
        );
        let mut index = shared.take_index();
        let fs = shared.fs.core(Some(listed.clone()));
        let counter = listed.clone();
        let shown = std::cell::Cell::new(shown_at);
        let shown_ref = &shown;
        let stop = move || -> bool {
            if interrupted(shared) {
                return true;
            }
            let t = shared.now();
            if t - shown_ref.get() >= 500 {
                shown_ref.set(t);
                shared.set_status(|s| s.listed = counter.load(Ordering::Relaxed), true);
            }
            false
        };
        index.refresh(&root, &fs, Some(&stop), None, pass.rebuild_mark);
        shown_at = shown.get();
        shared.put_back(index);
        if interrupted(shared) {
            if listed.load(Ordering::Relaxed) > saved_at {
                shared.save_index();
            }
            shared.set_status(
                |s| {
                    s.busy = false;
                    s.current.clear();
                },
                true,
            );
            pass.listed_before += listed.load(Ordering::Relaxed);
            return false;
        }
        shared.index.lock().unwrap().mark_complete(&root);
        shared.mark_checked(&root);
        pass.roots.remove(0);
    }
    if pass.rebuild_mark != 0 {
        shared.index.lock().unwrap().sweep(pass.rebuild_mark);
    }
    if listed.load(Ordering::Relaxed) > saved_at || pass.rebuild_mark != 0 {
        shared.save_index();
    }
    let changed = listed.load(Ordering::Relaxed) + pass.listed_before > 0;
    shared.set_status(
        |s| {
            s.busy = false;
            s.rebuilding = false;
            s.current.clear();
            s.listed = listed.load(Ordering::Relaxed);
            s.checked_at = shared.now();
        },
        true,
    );
    if changed {
        if let Some(f) = &shared.callbacks.index_changed {
            f();
        }
    }
    true
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashMap;
    use std::time::Instant;

    #[derive(Default)]
    struct RawFolder {
        time: i64,
        files: Vec<String>,
        subs: Vec<String>,
    }

    // tests/Browser162Tests.inc's SlowDisk: `width` x `width` leaf folders under /lib, 20 files each.
    struct SlowDisk {
        disk: Arc<Mutex<HashMap<String, RawFolder>>>,
        lists: Arc<AtomicUsize>,
        list_us: u64,
    }

    impl SlowDisk {
        fn new(width: usize, us: u64) -> SlowDisk {
            let mut disk: HashMap<String, RawFolder> = HashMap::new();
            {
                for a in 0..width {
                    disk.entry("/lib".into()).or_default().subs.push(format!("a{a}"));
                    for b in 0..width {
                        let pa = format!("/lib/a{a}");
                        disk.entry(pa.clone()).or_default().subs.push(format!("b{b}"));
                        let leaf = disk.entry(format!("{pa}/b{b}")).or_default();
                        leaf.time = 1;
                        for i in 0..20 {
                            leaf.files.push(format!(
                                "{}{a}-{b}-{i}.wav",
                                if i % 5 == 0 { "kick " } else { "snare " }
                            ));
                        }
                    }
                }
            }
            SlowDisk { disk: Arc::new(Mutex::new(disk)), lists: Arc::new(AtomicUsize::new(0)), list_us: us }
        }

        fn fs(&self) -> FileSystem {
            let (disk_time, disk_list, lists) =
                (self.disk.clone(), self.disk.clone(), self.lists.clone());
            let us = self.list_us;
            FileSystem {
                folder_time: Arc::new(move |p: &str| {
                    disk_time.lock().unwrap().get(p).map_or(-1, |f| f.time)
                }),
                list: Arc::new(move |p: &str| {
                    lists.fetch_add(1, Ordering::Relaxed);
                    if us > 0 {
                        std::thread::sleep(Duration::from_micros(us));
                    }
                    match disk_list.lock().unwrap().get(p) {
                        Some(f) => FolderListing {
                            exists: true,
                            time: f.time,
                            files: f.files.clone(),
                            subfolders: f.subs.clone(),
                        },
                        None => FolderListing::default(),
                    }
                }),
                separator: '/',
            }
        }

        fn lists(&self) -> usize {
            self.lists.load(Ordering::Relaxed)
        }
    }

    #[derive(Default, Clone)]
    struct Inbox {
        results: Arc<Mutex<Vec<SearchResult>>>,
    }

    impl Inbox {
        fn sink(&self) -> Option<Box<dyn Fn(&SearchResult) + Send>> {
            let results = self.results.clone();
            Some(Box::new(move |r: &SearchResult| results.lock().unwrap().push(r.clone())))
        }

        fn take(&self) -> Vec<SearchResult> {
            std::mem::take(&mut *self.results.lock().unwrap())
        }
    }

    fn ms_since(t: Instant) -> f64 {
        t.elapsed().as_secs_f64() * 1000.0
    }

    // tests/Browser162Tests.inc
    #[test]
    fn browser162_typing_fast_during_a_slow_first_index() {
        let disk = SlowDisk::new(31, 1000);
        let saved = Arc::new(Mutex::new(String::new()));
        let mut cb = Callbacks::default();
        {
            let saved = saved.clone();
            cb.save = Some(Arc::new(move |t: &str| *saved.lock().unwrap() = t.to_string()));
        }
        let service = Service::new(disk.fs(), cb);
        let inbox = Inbox::default();
        let mut last = 0;
        for q in ["k", "ki", "kic", "kick", "kick 3"] {
            let t = Instant::now();
            last = service.search(q.into(), vec!["/lib".into()], 100_000, inbox.sink());
            assert!(ms_since(t) < 50.0, "asking never waits for the walk");
            std::thread::sleep(Duration::from_millis(60));
        }
        assert!(service.wait_idle(20_000));
        let results = inbox.take();
        assert!(!results.is_empty() && results.last().unwrap().id == last && !results.last().unwrap().partial);
        let mut expected = 0;
        for a in 0..31 {
            for b in 0..31 {
                for i in (0..20).step_by(5) {
                    if format!("{a}-{b}-{i}").contains('3') {
                        expected += 1;
                    }
                }
            }
        }
        assert_eq!(results.last().unwrap().paths.len(), expected);
        let mut seen_last = false;
        let mut order = true;
        for r in &results {
            seen_last = seen_last || r.id == last;
            order = order && (!seen_last || r.id == last);
        }
        assert!(order, "superseded searches never answer after the next one started");
        assert_eq!(disk.lists(), 993, "every folder listed once, despite the interruptions");
        let st = service.status();
        assert!(st.loaded && !st.busy && st.folders == 993 && st.files == 961 * 20);
        assert!(saved.lock().unwrap().starts_with("LYNX browser index 1\n"));
    }

    #[test]
    fn browser162_closing_mid_walk_is_quick() {
        let disk = SlowDisk::new(60, 2000);
        let inbox = Inbox::default();
        let mut service = Some(Service::new(disk.fs(), Callbacks::default()));
        service.as_ref().unwrap().search("kick".into(), vec!["/lib".into()], 500, inbox.sink());
        std::thread::sleep(Duration::from_millis(300));
        assert!(service.as_ref().unwrap().status().busy);
        let t = Instant::now();
        drop(service.take());
        assert!(ms_since(t) < 500.0);
        assert!(disk.lists() < 3661);
    }

    #[test]
    fn browser162_index_persists_and_follows_changes() {
        let disk = SlowDisk::new(6, 0);
        let saved = Arc::new(Mutex::new(String::new()));
        {
            let mut cb = Callbacks::default();
            let s = saved.clone();
            cb.save = Some(Arc::new(move |t: &str| *s.lock().unwrap() = t.to_string()));
            let service = Service::new(disk.fs(), cb);
            service.refresh(vec!["/lib".into()], false);
            assert!(service.wait_idle(10_000));
            let st = service.status();
            assert_eq!((st.folders, st.checked_at > 0), (43, true));
        }
        assert!(!saved.lock().unwrap().is_empty());
        let listed_first = disk.lists();
        assert_eq!(listed_first, 43);

        let clock = Arc::new(std::sync::atomic::AtomicI64::new(1_000_000));
        let changed = Arc::new(AtomicUsize::new(0));
        let mut cb = Callbacks::default();
        {
            let (s_load, s_save, c, ch) =
                (saved.clone(), saved.clone(), clock.clone(), changed.clone());
            cb.load = Some(Arc::new(move || s_load.lock().unwrap().clone()));
            cb.save = Some(Arc::new(move |t: &str| *s_save.lock().unwrap() = t.to_string()));
            cb.index_changed = Some(Arc::new(move || {
                ch.fetch_add(1, Ordering::Relaxed);
            }));
            cb.now = Some(Arc::new(move || c.load(Ordering::Relaxed)));
        }
        let service = Service::new(disk.fs(), cb);
        let inbox = Inbox::default();
        service.search("kick?2-*".into(), vec!["/lib".into()], 500, inbox.sink());
        assert!(service.wait_idle(10_000));
        let r = inbox.take();
        assert_eq!((r.len(), r[0].paths.len(), r[0].partial), (1, 24, false));
        assert_eq!(disk.lists(), listed_first, "the check after the search found nothing changed");
        assert_eq!(changed.load(Ordering::Relaxed), 0);

        {
            let mut d = disk.disk.lock().unwrap();
            let f = d.get_mut("/lib/a2/b1").unwrap();
            f.files.push("kick 2-new.wav".into());
            f.time = 2;
        }
        clock.fetch_add(RECHECK_AFTER_MS, Ordering::Relaxed);
        service.search("kick?2-*".into(), vec!["/lib".into()], 500, inbox.sink());
        assert!(service.wait_idle(10_000));
        assert_eq!(inbox.take()[0].paths.len(), 24);
        assert_eq!((changed.load(Ordering::Relaxed), disk.lists()), (1, listed_first + 1));
        service.search("kick?2-*".into(), vec!["/lib".into()], 500, inbox.sink());
        assert!(service.wait_idle(10_000));
        assert_eq!(inbox.take()[0].paths.len(), 25);

        service.refresh(vec!["/lib".into()], true);
        assert!(service.wait_idle(10_000));
        assert_eq!((disk.lists(), service.status().files), (listed_first + 1 + 43, 36 * 20 + 1));

        service.search("kick".into(), vec!["/lib".into()], 500, inbox.sink());
        service.cancel_search();
        assert!(service.wait_idle(10_000));
        assert!(inbox.take().len() <= 1);
    }

    #[test]
    fn browser162_search_is_served_before_a_background_pass() {
        let disk = SlowDisk::new(50, 1000);
        let service = Service::new(disk.fs(), Callbacks::default());
        let inbox = Inbox::default();
        service.search("kick".into(), vec!["/lib/a1".into()], 500, inbox.sink());
        assert!(service.wait_idle(10_000));
        inbox.take();
        service.refresh(vec!["/lib".into()], true);
        std::thread::sleep(Duration::from_millis(200));
        assert!(service.status().busy);
        let t = Instant::now();
        service.search("kick 1-".into(), vec!["/lib/a1".into()], 500, inbox.sink());
        while inbox.take().is_empty() && ms_since(t) < 5000.0 {
            std::thread::sleep(Duration::from_millis(2));
        }
        let answered = ms_since(t);
        assert!(answered < 500.0, "search answered in {answered} ms during a rebuild");
        assert!(service.wait_idle(30_000));
        let st = service.status();
        assert_eq!((st.folders, st.busy), (2551, false));
    }

    #[test]
    fn browser164_rebuild_keeps_the_index_readable_and_drops_what_is_gone() {
        let disk = SlowDisk::new(5, 0);
        let service = Service::new(disk.fs(), Callbacks::default());
        let inbox = Inbox::default();
        service.search("kick".into(), vec!["/lib".into()], 500, inbox.sink());
        assert!(service.wait_idle(10_000));
        let r = inbox.take();
        assert_eq!((r.len(), r[0].paths.len()), (1, 100));
        let listed_first = disk.lists();
        {
            let mut d = disk.disk.lock().unwrap();
            d.get_mut("/lib").unwrap().subs.retain(|s| s != "a2");
            d.get_mut("/lib/a3/b1").unwrap().files.push("kick new.wav".into());
        }
        service.refresh(vec!["/lib".into()], false); // an ordinary pass trusts the times
        assert!(service.wait_idle(10_000));
        assert_eq!(disk.lists(), listed_first);
        service.refresh(vec!["/lib".into()], true);
        assert!(service.wait_idle(10_000));
        assert_eq!(disk.lists(), listed_first + 1 + 4 * 6);
        let st = service.status();
        assert_eq!((st.folders, st.files), (1 + 4 * 6, 4 * 5 * 20 + 1));
        service.search("kick".into(), vec!["/lib".into()], 500, inbox.sink());
        assert!(service.wait_idle(10_000));
        let r = inbox.take();
        assert_eq!((r.len(), r[0].partial, r[0].paths.len()), (1, false, 4 * 5 * 4 + 1));
        assert!(r[0].paths.iter().all(|p| !p.starts_with("/lib/a2/")));
    }

    #[test]
    fn external_indexer_reload_adopts_and_saves_nothing() {
        // Round 190hd (in SearchService.h): while the indexer process owns the file, this service
        // saves nothing; reload() adopts what it wrote.
        let disk = SlowDisk::new(2, 0);
        let file = Arc::new(Mutex::new(String::new()));
        let saves = Arc::new(AtomicUsize::new(0));
        let mut cb = Callbacks::default();
        {
            let (f, s, saved_file) = (file.clone(), saves.clone(), file.clone());
            cb.load = Some(Arc::new(move || f.lock().unwrap().clone()));
            cb.save = Some(Arc::new(move |t: &str| {
                s.fetch_add(1, Ordering::Relaxed);
                *saved_file.lock().unwrap() = t.to_string();
            }));
        }
        let service = Service::new(disk.fs(), cb);
        let inbox = Inbox::default();
        service.set_external_indexer(true);
        assert!(service.has_external_indexer());
        service.search("kick".into(), vec!["/lib".into()], 500, inbox.sink());
        assert!(service.wait_idle(10_000));
        assert_eq!(saves.load(Ordering::Relaxed), 0);
        assert_eq!(inbox.take().len(), 1);

        // the indexer process writes a fuller index (built by a plain pass in a twin service)
        let twin = Service::new(disk.fs(), {
            let mut c = Callbacks::default();
            let f = file.clone();
            c.save = Some(Arc::new(move |t: &str| *f.lock().unwrap() = t.to_string()));
            c
        });
        twin.refresh(vec!["/lib".into()], false);
        assert!(twin.wait_idle(10_000));
        drop(twin);
        let listed = disk.lists();
        service.reload();
        assert!(service.wait_idle(10_000));
        service.search("kick".into(), vec!["/lib".into()], 500, inbox.sink());
        assert!(service.wait_idle(10_000));
        assert_eq!(inbox.take()[0].paths.len(), 16);
        assert_eq!(disk.lists(), listed, "the adopted index needs no walk");
    }
}
