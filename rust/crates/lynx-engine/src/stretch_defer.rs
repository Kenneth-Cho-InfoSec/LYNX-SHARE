//! Port of `src/core/StretchDefer.h` / `StretchDefer.cpp`.
//!
//! The queue's logic for deferred stretch renders, without threads or clocks of its own, so the tests can drive it
//! step by step. See the C++ header for the full rationale (round 190un, issue #381).

use std::any::Any;
use std::collections::BTreeMap;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;

static ENABLED: AtomicBool = AtomicBool::new(true);
static RESUME: AtomicBool = AtomicBool::new(true);

/// Whether the live engine defers stretch renders (default on).
pub fn enabled() -> bool {
    ENABLED.load(Ordering::Relaxed)
}
pub fn set_enabled(on: bool) {
    ENABLED.store(on, Ordering::Relaxed);
}
/// Whether a channel built anew from its new stretch resumes its clips where they are (default on).
pub fn resume_enabled() -> bool {
    RESUME.load(Ordering::Relaxed)
}
pub fn set_resume_enabled(on: bool) {
    RESUME.store(on, Ordering::Relaxed);
}

/// What a render returns: what it made, held until the channel is built from it.
pub type Result = Option<Arc<dyn Any + Send + Sync>>;
/// A render; `cancelled` turns true when a newer request made it useless.
pub type Render = Box<dyn Fn(&AtomicBool) -> Result + Send + Sync>;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Answer {
    /// The render for the key is done: build the channel now.
    Ready,
    /// Keep the channel's running instrument; the render is waiting or running.
    Deferred,
}

pub struct Job {
    pub channel: u64,
    pub key: String,
    pub render: Render,
    pub cancelled: Arc<AtomicBool>,
}

#[derive(Default, Clone, Copy)]
pub struct Counts {
    pub requested: i32,
    pub started: i32,
    pub cancelled: i32,
    pub kept: i32,
    pub ready_hits: i32,
}

struct Waiting {
    key: String,
    render: Option<Render>,
    since: f64,
}

struct Running {
    channel: u64,
    key: String,
    cancelled: Arc<AtomicBool>,
}

struct Done {
    channel: u64,
    // held until the next publish builds from it (the C++ shared_ptr<const void>)
    #[allow(dead_code)]
    result: Result,
    serial: u64,
}

pub struct Queue {
    debounce: f64,
    waiting: BTreeMap<u64, Waiting>,
    running: Option<Running>,
    done: BTreeMap<String, Done>,
    publish_serial: u64,
    stats: Counts,
}

impl Queue {
    pub fn new(debounce_ms: f64) -> Self {
        Self {
            debounce: debounce_ms,
            waiting: BTreeMap::new(),
            running: None,
            done: BTreeMap::new(),
            publish_serial: 0,
            stats: Counts::default(),
        }
    }

    /// A build wants channel `channel`'s stretch `key` (message thread), at time `now_ms`.
    pub fn request(&mut self, channel: u64, key: &str, render: Render, now_ms: f64) -> Answer {
        self.stats.requested += 1;
        if self.done.contains_key(key) {
            self.stats.ready_hits += 1;
            return Answer::Ready;
        }
        // the channel's other results are out of date now (a newer tempo, other markers)
        self.done.retain(|_, d| d.channel != channel);
        if let Some(running) = &mut self.running {
            if running.channel == channel {
                if running.key == key {
                    self.waiting.remove(&channel); // (it renders what is wanted: nothing else waits)
                    return Answer::Deferred;
                }
                running.cancelled.store(true, Ordering::Relaxed); // superseded
            }
        }
        let w = self.waiting.entry(channel).or_insert_with(|| Waiting {
            key: String::new(),
            render: None,
            since: 0.0,
        });
        if w.key != key || w.render.is_none() {
            // (the same request again - another edit's build - keeps its place in the debounce)
            w.key = key.to_string();
            w.since = now_ms;
        }
        w.render = Some(render);
        Answer::Deferred
    }

    /// The next render due at `now_ms`, marked running; empty when none is due.
    pub fn next(&mut self, now_ms: f64, mut due_in_ms: Option<&mut f64>) -> Option<Job> {
        if let Some(d) = due_in_ms.as_deref_mut() {
            *d = -1.0;
        }
        if self.running.is_some() {
            return None;
        }
        let best = self
            .waiting
            .iter()
            .min_by(|a, b| a.1.since.partial_cmp(&b.1.since).unwrap_or(std::cmp::Ordering::Equal))
            .map(|(k, _)| *k)?;
        let due = self.waiting[&best].since + self.debounce;
        if now_ms < due {
            if let Some(d) = due_in_ms.as_deref_mut() {
                *d = due - now_ms;
            }
            return None;
        }
        let mut w = self.waiting.remove(&best).unwrap();
        let cancelled = Arc::new(AtomicBool::new(false));
        let job = Job {
            channel: best,
            key: std::mem::take(&mut w.key),
            render: w.render.take().unwrap(),
            cancelled: cancelled.clone(),
        };
        self.running = Some(Running {
            channel: job.channel,
            key: job.key.clone(),
            cancelled,
        });
        self.stats.started += 1;
        Some(job)
    }

    /// A render ended. True when its result was kept (the engine then builds the rack again).
    pub fn finished(&mut self, job: &Job, result: Result) -> bool {
        if let Some(running) = &self.running {
            if Arc::ptr_eq(&running.cancelled, &job.cancelled) {
                self.running = None;
            }
        }
        if job.cancelled.load(Ordering::Relaxed) || result.is_none() {
            self.stats.cancelled += 1;
            return false;
        }
        self.done.insert(
            job.key.clone(),
            Done {
                channel: job.channel,
                result,
                serial: self.publish_serial,
            },
        );
        self.stats.kept += 1;
        true
    }

    /// After a publish: the results it built from are let go; those that finished after `publish_started` stay.
    pub fn begin_publish(&mut self) -> u64 {
        self.publish_serial += 1;
        self.publish_serial
    }
    pub fn end_publish(&mut self, publish_started: u64) {
        self.done.retain(|_, d| d.serial >= publish_started);
    }

    /// Everything waiting dropped, the running render cancelled, results let go.
    pub fn clear(&mut self) {
        self.waiting.clear();
        if let Some(running) = &self.running {
            running.cancelled.store(true, Ordering::Relaxed);
        }
        self.done.clear();
    }

    pub fn idle(&self) -> bool {
        self.waiting.is_empty() && self.running.is_none()
    }
    pub fn has_results(&self) -> bool {
        !self.done.is_empty()
    }
    pub fn waiting_count(&self) -> usize {
        self.waiting.len()
    }
    pub fn is_running(&self) -> bool {
        self.running.is_some()
    }
    pub fn counts(&self) -> &Counts {
        &self.stats
    }
}
