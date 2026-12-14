//! Port of `core/EditorLimit.h`: FL's General › "Limit the number of open plugin editors".
//!
//! FL keeps at most 25 plugin editor windows open (newest first, by the window's stamp); opening one more closes the
//! oldest. A window gets a new stamp when it opens and whenever it becomes active. The option is on by default.
//!
//! `oldest_beyond` is the pure rule; [`EditorLimit`] is the registry the UI uses. The C++ registry calls each victim's
//! `close` while the entry is still listed (the callback usually calls `forget`). Here the victim entry is removed
//! before its `close` runs, so a callback that also forgets it is a no-op instead of a second removal.

/// FL closes the oldest editor while more than this many are open (`editorlimit::maxOpen`).
pub const MAX_OPEN: usize = 25;

/// The keys to close so that at most `limit` stay open: the oldest stamps first (ties: the earlier entry).
pub fn oldest_beyond<K: Clone>(open: &[(K, u64)], limit: usize) -> Vec<K> {
    if open.len() <= limit {
        return Vec::new();
    }
    let mut sorted = open.to_vec();
    sorted.sort_by_key(|e| e.1); // stable, as the C++ stable_sort
    sorted[..open.len() - limit].iter().map(|e| e.0.clone()).collect()
}

struct Entry {
    key: usize,
    stamp: u64,
    close: Box<dyn FnMut()>,
}

/// The registry of open plugin editor windows (UI thread only).
pub struct EditorLimit {
    /// On by default, as in FL.
    pub enabled: bool,
    entries: Vec<Entry>,
    clock: u64,
}

impl Default for EditorLimit {
    fn default() -> Self {
        Self { enabled: true, entries: Vec::new(), clock: 0 }
    }
}

impl EditorLimit {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn entries(&self) -> impl Iterator<Item = (usize, u64)> + '_ {
        self.entries.iter().map(|e| (e.key, e.stamp))
    }

    pub fn len(&self) -> usize {
        self.entries.len()
    }

    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }

    fn next_stamp(&mut self) -> u64 {
        self.clock += 1;
        self.clock
    }

    /// The window of `key` was shown or became active.
    pub fn touch(&mut self, key: usize) {
        if self.entries.iter().any(|e| e.key == key) {
            let stamp = self.next_stamp();
            if let Some(e) = self.entries.iter_mut().find(|e| e.key == key) {
                e.stamp = stamp;
            }
        }
    }

    /// The window of `key` is gone.
    pub fn forget(&mut self, key: usize) {
        self.entries.retain(|e| e.key != key);
    }

    /// Closes the oldest windows past the limit (when the option is on) and runs their `close`.
    pub fn enforce(&mut self, limit: usize) {
        if !self.enabled {
            return;
        }
        let open: Vec<(usize, u64)> = self.entries.iter().map(|e| (e.key, e.stamp)).collect();
        for key in oldest_beyond(&open, limit) {
            if let Some(pos) = self.entries.iter().position(|e| e.key == key) {
                let mut entry = self.entries.remove(pos);
                (entry.close)();
            }
        }
    }

    /// A new editor window opened: it gets the newest stamp, then the limit applies.
    pub fn opened(&mut self, key: usize, close: impl FnMut() + 'static) {
        self.forget(key);
        let stamp = self.next_stamp();
        self.entries.push(Entry { key, stamp, close: Box::new(close) });
        self.enforce(MAX_OPEN);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::RefCell;
    use std::rc::Rc;

    /// Derived from `tests/Playlist189nTests.inc` (the editor-limit case).
    #[test]
    fn oldest_beyond_keeps_the_limit() {
        let mut open: Vec<(i32, u64)> = (0..25).map(|i| (i, (100 - i) as u64)).collect(); // window 24 is the oldest
        assert!(oldest_beyond(&open, MAX_OPEN).is_empty());
        open.push((25, 1000));
        let victims = oldest_beyond(&open, MAX_OPEN);
        assert_eq!(victims, vec![24]);
        assert_eq!(oldest_beyond(&open, 23).len(), 3);
    }

    /// Derived from `tests/Playlist189nTests.inc` (the registry case).
    #[test]
    fn registry_closes_the_oldest_and_touch_keeps_one() {
        let mut limit = EditorLimit::new();
        let closed = Rc::new(RefCell::new(Vec::new()));
        for i in 0..25 {
            let closed = closed.clone();
            limit.opened(i, move || closed.borrow_mut().push(i));
        }
        assert!(closed.borrow().is_empty());
        assert_eq!(limit.len(), 25);

        limit.touch(0); // window 0 used again: window 1 is now the oldest
        let closed2 = closed.clone();
        limit.opened(25, move || closed2.borrow_mut().push(25));
        assert_eq!(*closed.borrow(), vec![1]);
        assert_eq!(limit.len(), 25);

        // off: no limit
        limit.enabled = false;
        limit.opened(26, || {});
        assert_eq!(limit.len(), 26);
    }

    #[test]
    fn reopening_a_key_replaces_its_entry() {
        let mut limit = EditorLimit::new();
        limit.opened(7, || {});
        limit.opened(7, || {});
        assert_eq!(limit.len(), 1);
    }
}
