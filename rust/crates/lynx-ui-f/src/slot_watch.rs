//! Port of `src/ui/SlotWatch.h`: watching a mixer slot for a native effect window (issue #9, round 170b).
//!
//! When a watched slot is removed, its track is removed, or the slot now holds another kind of effect, the watcher
//! fires its `on_gone` callback once so the window closes itself instead of staying on screen after its effect was
//! removed. [`SlotWatchRegistry`] provides the open-window lookup and close-by-slot operations (`isWindowOpen` /
//! `closeWindow` in C++) without global mutable state.

use lynx_core::song::mixer::{EffectKind, EffectSlot};
use lynx_core::song::Song;

/// Polling frequency used by C++ `SlotGoneWatcher` (`startTimerHz (4)`).
pub const WATCH_HZ: i32 = 4;

/// Looks up `song.mixer[track].effects[slot]`, returning `None` if `track` or `slot` is out of bounds.
pub fn find_slot(song: &Song, track: i32, slot: i32) -> Option<&EffectSlot> {
    if track < 0 || slot < 0 {
        return None;
    }
    song.mixer.get(track as usize)?.effects.get(slot as usize)
}

/// Pure state machine for `lynx::ui::SlotGoneWatcher`.
///
/// Constructed against a `Song` snapshot for `(track, slot)`. If the slot exists at construction time, the watcher
/// records its `EffectKind` and becomes active; [`Self::tick`] then checks subsequent `Song` snapshots and returns
/// `true` once when the slot disappears or changes kind.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SlotGoneWatcher {
    track: i32,
    slot: i32,
    kind: Option<EffectKind>,
    active: bool,
}

impl SlotGoneWatcher {
    /// Creates a new watcher for `(track, slot)` against `song`.
    ///
    /// Matches `SlotGoneWatcher::SlotGoneWatcher`: if `find_slot(song, track, slot)` is `Some(fx)`, records `fx.kind`
    /// and starts active; otherwise stays inactive.
    pub fn new(song: &Song, track: i32, slot: i32) -> Self {
        match find_slot(song, track, slot) {
            Some(fx) => Self { track, slot, kind: Some(fx.kind), active: true },
            None => Self { track, slot, kind: None, active: false },
        }
    }

    pub fn track(&self) -> i32 {
        self.track
    }

    pub fn slot(&self) -> i32 {
        self.slot
    }

    pub fn kind(&self) -> Option<EffectKind> {
        self.kind
    }

    pub fn is_active(&self) -> bool {
        self.active
    }

    /// Stops watching (matches `stopTimer()`).
    pub fn stop(&mut self) {
        self.active = false;
    }

    /// Polls `song` (matches `SlotGoneWatcher::timerCallback`).
    ///
    /// Returns `true` once when the watched slot is gone or holds a different `EffectKind`, stopping the watcher so
    /// subsequent ticks return `false`.
    pub fn tick(&mut self, song: &Song) -> bool {
        if !self.active {
            return false;
        }
        if let Some(fx) = find_slot(song, self.track, self.slot) {
            if Some(fx.kind) == self.kind {
                return false;
            }
        }
        self.active = false;
        true
    }
}

/// Identifier of a registered watcher in [`SlotWatchRegistry`].
pub type WatchId = u64;

struct WatchEntry {
    id: WatchId,
    engine_id: u64,
    watcher: SlotGoneWatcher,
    on_gone: Option<Box<dyn FnOnce()>>,
}

/// Registry of open native effect window watchers, mirroring `SlotGoneWatcher::all()`, `isWindowOpen`, and
/// `closeWindow` in `SlotWatch.h`.
#[derive(Default)]
pub struct SlotWatchRegistry {
    next_id: WatchId,
    entries: Vec<WatchEntry>,
}

impl SlotWatchRegistry {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn len(&self) -> usize {
        self.entries.len()
    }

    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }

    /// Registers a watcher for `(engine_id, track, slot)` with an `on_gone` callback.
    pub fn register(
        &mut self,
        engine_id: u64,
        song: &Song,
        track: i32,
        slot: i32,
        on_gone: impl FnOnce() + 'static,
    ) -> WatchId {
        self.next_id += 1;
        let id = self.next_id;
        self.entries.push(WatchEntry {
            id,
            engine_id,
            watcher: SlotGoneWatcher::new(song, track, slot),
            on_gone: Some(Box::new(on_gone)),
        });
        id
    }

    /// Unregisters a watcher by its [`WatchId`] (matches `~SlotGoneWatcher`).
    pub fn unregister(&mut self, id: WatchId) -> bool {
        let before = self.entries.len();
        self.entries.retain(|e| e.id != id);
        self.entries.len() != before
    }

    /// Returns whether any watcher is registered for `(engine_id, track, slot)`
    /// (matches `SlotGoneWatcher::isWindowOpen`).
    pub fn is_window_open(&self, engine_id: u64, track: i32, slot: i32) -> bool {
        self.entries
            .iter()
            .any(|e| e.engine_id == engine_id && e.watcher.track() == track && e.watcher.slot() == slot)
    }

    /// Closes the registered window for `(engine_id, track, slot)` by invoking its `on_gone` callback and removing
    /// the entry (matches `SlotGoneWatcher::closeWindow`). Returns `false` if no matching watcher with a callback was
    /// found.
    pub fn close_window(&mut self, engine_id: u64, track: i32, slot: i32) -> bool {
        let Some(pos) = self.entries.iter().rposition(|e| {
            e.engine_id == engine_id
                && e.watcher.track() == track
                && e.watcher.slot() == slot
                && e.on_gone.is_some()
        }) else {
            return false;
        };
        let mut entry = self.entries.remove(pos);
        entry.watcher.stop();
        if let Some(cb) = entry.on_gone.take() {
            cb();
        }
        true
    }

    /// Polls all watchers belonging to `engine_id` against `song`. Any watcher whose slot is gone or changed kind
    /// fires its `on_gone` callback once and is removed. Returns the number of watchers that fired.
    pub fn tick(&mut self, engine_id: u64, song: &Song) -> usize {
        let mut fired_callbacks = Vec::new();
        let mut i = 0;
        while i < self.entries.len() {
            if self.entries[i].engine_id == engine_id && self.entries[i].watcher.tick(song) {
                let mut entry = self.entries.remove(i);
                if let Some(cb) = entry.on_gone.take() {
                    fired_callbacks.push(cb);
                }
            } else {
                i += 1;
            }
        }
        let count = fired_callbacks.len();
        for cb in fired_callbacks {
            cb();
        }
        count
    }
}

#[cfg(test)]
mod tests {
    use std::cell::Cell;
    use std::rc::Rc;

    use lynx_core::song::mixer::EffectSlot;

    use super::*;

    fn song_with_effect(track: usize, kind: EffectKind) -> Song {
        let mut song = Song::make_default();
        while song.mixer.size() <= track {
            song.mixer.push(Default::default());
        }
        let mut fx = EffectSlot::default();
        fx.kind = kind;
        song.mixer[track].effects.push(fx);
        song
    }

    #[test]
    fn find_slot_checks_bounds() {
        let song = song_with_effect(1, EffectKind::Reverb);
        assert!(find_slot(&song, -1, 0).is_none());
        assert!(find_slot(&song, 1, -1).is_none());
        assert!(find_slot(&song, 99, 0).is_none());
        assert!(find_slot(&song, 1, 1).is_none());
        assert_eq!(find_slot(&song, 1, 0).unwrap().kind, EffectKind::Reverb);
    }

    #[test]
    fn watcher_stays_active_while_same_kind_and_fires_once_when_gone_or_replaced() {
        let mut song = song_with_effect(1, EffectKind::Delay);
        let mut watcher = SlotGoneWatcher::new(&song, 1, 0);
        assert!(watcher.is_active());
        assert_eq!(watcher.kind(), Some(EffectKind::Delay));

        // Same kind: stays open.
        assert!(!watcher.tick(&song));
        assert!(watcher.is_active());

        // Replaced by a different kind: fires once and stops.
        song.mixer[1].effects[0].kind = EffectKind::Eq;
        assert!(watcher.tick(&song));
        assert!(!watcher.is_active());
        assert!(!watcher.tick(&song));

        // Deleted slot: fires once and stops.
        let mut song2 = song_with_effect(1, EffectKind::Chorus);
        let mut w2 = SlotGoneWatcher::new(&song2, 1, 0);
        song2.mixer[1].effects.clear();
        assert!(w2.tick(&song2));
        assert!(!w2.is_active());

        // Track removed: fires once and stops.
        let mut song3 = song_with_effect(2, EffectKind::Compressor);
        let mut w3 = SlotGoneWatcher::new(&song3, 2, 0);
        song3.mixer = Song::default_mixer(1).into();
        assert!(w3.tick(&song3));
        assert!(!w3.is_active());
    }

    #[test]
    fn watcher_for_missing_slot_starts_inactive() {
        let song = Song::make_default();
        let mut watcher = SlotGoneWatcher::new(&song, 1, 0);
        assert!(!watcher.is_active());
        assert_eq!(watcher.kind(), None);
        assert!(!watcher.tick(&song));
    }

    #[test]
    fn registry_is_window_open_close_window_and_tick() {
        let mut song = song_with_effect(1, EffectKind::Reverb);
        let mut reg = SlotWatchRegistry::new();

        let closed_count = Rc::new(Cell::new(0));
        let c1 = closed_count.clone();
        let id = reg.register(10, &song, 1, 0, move || c1.set(c1.get() + 1));

        assert!(reg.is_window_open(10, 1, 0));
        assert!(!reg.is_window_open(11, 1, 0));
        assert!(!reg.is_window_open(10, 1, 1));

        // Wrong engine or slot does not close.
        assert!(!reg.close_window(11, 1, 0));
        assert!(!reg.close_window(10, 2, 0));
        assert_eq!(closed_count.get(), 0);

        // Closing the right window invokes callback once and removes it.
        assert!(reg.close_window(10, 1, 0));
        assert_eq!(closed_count.get(), 1);
        assert!(!reg.is_window_open(10, 1, 0));
        assert!(!reg.unregister(id));

        // Re-register and trigger via tick when the slot is deleted.
        let c2 = closed_count.clone();
        reg.register(10, &song, 1, 0, move || c2.set(c2.get() + 1));
        assert_eq!(reg.tick(10, &song), 0);
        assert!(reg.is_window_open(10, 1, 0));

        song.mixer[1].effects.clear();
        assert_eq!(reg.tick(10, &song), 1);
        assert_eq!(closed_count.get(), 2);
        assert!(!reg.is_window_open(10, 1, 0));
    }

    #[test]
    fn a_stopped_watcher_never_fires() {
        let mut song = song_with_effect(1, EffectKind::Delay);
        let mut watcher = SlotGoneWatcher::new(&song, 1, 0);
        watcher.stop();
        song.mixer[1].effects.clear();
        assert!(!watcher.tick(&song));
        assert!(!watcher.is_active());
    }

    #[test]
    fn the_registry_ticks_only_its_engines_watchers() {
        let mut song = song_with_effect(1, EffectKind::Delay);
        let mut reg = SlotWatchRegistry::new();
        let a = Rc::new(Cell::new(0));
        let b = Rc::new(Cell::new(0));
        let (ca, cb) = (a.clone(), b.clone());
        reg.register(10, &song, 1, 0, move || ca.set(ca.get() + 1));
        reg.register(11, &song, 1, 0, move || cb.set(cb.get() + 1));
        song.mixer[1].effects[0].kind = EffectKind::Eq;
        assert_eq!(reg.tick(10, &song), 1);
        assert_eq!((a.get(), b.get()), (1, 0));
        assert!(reg.is_window_open(11, 1, 0)); // the other engine's stays
        assert_eq!(reg.tick(11, &song), 1);
        assert_eq!((a.get(), b.get()), (1, 1));
        assert!(reg.is_empty());
    }

    #[test]
    fn closing_picks_the_last_matching_window() {
        let song = song_with_effect(1, EffectKind::Reverb);
        let mut reg = SlotWatchRegistry::new();
        let first = Rc::new(Cell::new(0));
        let second = Rc::new(Cell::new(0));
        let (c1, c2) = (first.clone(), second.clone());
        reg.register(10, &song, 1, 0, move || c1.set(c1.get() + 1));
        reg.register(10, &song, 1, 0, move || c2.set(c2.get() + 1));
        // SlotGoneWatcher::closeWindow keeps the last matching watcher's callback
        assert!(reg.close_window(10, 1, 0));
        assert_eq!((first.get(), second.get()), (0, 1));
        assert!(reg.is_window_open(10, 1, 0)); // the first window is still open
        assert!(reg.close_window(10, 1, 0));
        assert_eq!(first.get(), 1);
        assert!(!reg.close_window(10, 1, 0));
    }

    #[test]
    fn unregister_removes_without_closing_and_a_missing_slots_window_stays_open() {
        let song = Song::make_default();
        let mut reg = SlotWatchRegistry::new();
        let closed = Rc::new(Cell::new(0));
        let c = closed.clone();
        // no such slot: the watcher is inactive, but its window is registered (the C++ all() list)
        let id = reg.register(10, &song, 1, 0, move || c.set(c.get() + 1));
        assert!(reg.is_window_open(10, 1, 0));
        assert_eq!(reg.tick(10, &song), 0);
        assert!(reg.is_window_open(10, 1, 0));
        assert!(reg.unregister(id));
        assert_eq!(closed.get(), 0); // the destructor closes nothing
        assert!(!reg.is_window_open(10, 1, 0));
        assert!(!reg.unregister(id));
    }
}
