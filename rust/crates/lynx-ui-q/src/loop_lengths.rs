//! The Loop Browser's background loop-length reader (`ui/LoopBrowserParts.inc`, `LoopLengths`), without JUCE.
//!
//! The host owns the thread, the mutex and the audio reader: it calls [`LoopLengths::request`], takes a
//! path with [`LoopLengths::take_job`], reads the file's length, and stores it with
//! [`LoopLengths::finish`]. The rows are told to update when `finish` returns true (every 32 files and
//! at the end of the queue).

use std::collections::{HashMap, HashSet, VecDeque};

/// A length never read: the row waits for it.
pub const UNKNOWN: f64 = -1.0;

/// Files read between two row updates.
const NOTICE_BATCH: i32 = 32;

#[derive(Clone, Debug, Default)]
pub struct LoopLengths {
    known: HashMap<String, f64>,
    queued: HashSet<String>,
    todo: VecDeque<String>,
    since_notice: i32,
}

impl LoopLengths {
    pub fn new() -> Self {
        Self::default()
    }

    /// The file's length in seconds; -1 = not read yet, 0 = unreadable.
    pub fn seconds(&self, path: &str) -> f64 {
        self.known.get(path).copied().unwrap_or(UNKNOWN)
    }

    /// Queues the paths not known or queued yet. Returns true when it queued something
    /// (start or wake the worker).
    pub fn request<I, S>(&mut self, paths: I) -> bool
    where
        I: IntoIterator<Item = S>,
        S: Into<String>,
    {
        let mut added = false;
        for p in paths {
            let p = p.into();
            if self.known.contains_key(&p) {
                continue;
            }
            if self.queued.insert(p.clone()) {
                self.todo.push_back(p);
                added = true;
            }
        }
        added
    }

    /// The next path to read; None when the queue is empty (the worker waits).
    pub fn take_job(&mut self) -> Option<String> {
        self.todo.pop_front()
    }

    /// Stores a read length (0 = unreadable). Returns true when the rows should be told.
    pub fn finish(&mut self, path: &str, seconds: f64) -> bool {
        self.known.insert(path.to_string(), seconds);
        self.queued.remove(path);
        let last = self.todo.is_empty();
        self.since_notice += 1;
        if last || self.since_notice >= NOTICE_BATCH {
            self.since_notice = 0;
            true
        } else {
            false
        }
    }

    /// Stops the worker: forgets what waits (the known lengths stay).
    pub fn cancel(&mut self) {
        self.todo.clear();
        self.queued.clear();
    }

    /// How many paths wait to be read.
    pub fn waiting(&self) -> usize {
        self.todo.len()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn unknown_then_requested_once() {
        let mut lengths = LoopLengths::new();
        assert_eq!(lengths.seconds("a"), UNKNOWN);
        assert!(lengths.request(["a", "b"]));
        // already queued: not queued twice
        assert!(!lengths.request(["a", "b"]));
        assert_eq!(lengths.waiting(), 2);
        assert_eq!(lengths.take_job().as_deref(), Some("a"));
        assert_eq!(lengths.take_job().as_deref(), Some("b"));
        assert_eq!(lengths.take_job(), None);
    }

    #[test]
    fn results_are_kept_and_notices_batched() {
        let mut lengths = LoopLengths::new();
        let paths: Vec<String> = (0..32).map(|i| format!("f{i}")).collect();
        assert!(lengths.request(paths.clone()));
        for (i, path) in paths.iter().enumerate() {
            assert_eq!(lengths.take_job().as_deref(), Some(path.as_str()));
            // every 32 files: one batch notice; the last one also ends the queue
            assert_eq!(lengths.finish(path, 1.5), i == 31);
        }
        assert_eq!(lengths.seconds("f31"), 1.5);
        // the end of the queue tells the rows at once
        lengths.request(["g"]);
        assert_eq!(lengths.take_job().as_deref(), Some("g"));
        assert!(lengths.finish("g", 0.0));
        assert_eq!(lengths.seconds("g"), 0.0); // unreadable, not -1: no longer waits
    }

    #[test]
    fn the_notice_is_every_32_files_while_the_queue_continues() {
        let mut lengths = LoopLengths::new();
        let paths: Vec<String> = (0..33).map(|i| format!("f{i}")).collect();
        assert!(lengths.request(paths.clone()));
        for (i, path) in paths.iter().take(32).enumerate() {
            lengths.take_job();
            // one file left in the queue, so the 32nd is a batch notice, not the end
            assert_eq!(lengths.finish(path, 1.0), i == 31, "file {i}");
        }
        // the last one tells the rows again
        assert_eq!(lengths.take_job().as_deref(), Some("f32"));
        assert!(lengths.finish("f32", 1.0));
    }

    #[test]
    fn a_path_in_flight_is_not_queued_twice() {
        let mut lengths = LoopLengths::new();
        assert!(!lengths.request(std::iter::empty::<String>()));
        assert!(lengths.request(["a"]));
        assert_eq!(lengths.take_job().as_deref(), Some("a"));
        assert_eq!(lengths.waiting(), 0); // taken
        assert!(!lengths.request(["a"])); // read now: still queued
        assert_eq!(lengths.waiting(), 0);
        assert!(lengths.finish("a", 3.0)); // the queue is empty: the end
        assert_eq!(lengths.seconds("a"), 3.0);
        assert!(!lengths.request(["a"])); // known
    }

    #[test]
    fn known_paths_are_skipped_and_cancel_forgets_the_queue() {
        let mut lengths = LoopLengths::new();
        lengths.request(["a"]);
        lengths.take_job();
        lengths.finish("a", 2.0);
        assert!(!lengths.request(["a"]));
        assert_eq!(lengths.seconds("a"), 2.0);
        assert!(lengths.request(["b", "c"]));
        lengths.cancel();
        assert_eq!(lengths.waiting(), 0);
        assert_eq!(lengths.take_job(), None);
        // a cancelled path can be requested again; the known ones stay known
        assert!(lengths.request(["b"]));
        assert!(!lengths.request(["a"]));
    }
}
