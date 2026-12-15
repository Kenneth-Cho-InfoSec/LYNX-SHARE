//! Watching a mixer slot for its native effect window (issue #9, round 170b): when the slot is
//! removed or now holds another kind of effect (deleted or replaced, track removed), `onGone` runs
//! once and the window closes itself instead of staying on screen. Port of `src/ui/SlotWatch.h`
//! (`lynx::ui::SlotGoneWatcher`); the 4 Hz `juce::Timer` is the host's poll of
//! [`SlotWatchRegistry::tick`], and `engine_id` is the caller's token for the `AudioEngine`
//! identity the C++ compares by pointer. Note: `lynx-ui-f` carries an earlier fork of this watcher.

use lynx_core::song::mixer::{EffectKind, EffectSlot};
use lynx_core::song::Song;

/// Polling frequency of the C++ watcher (`startTimerHz (4)`).
pub const WATCH_HZ: i32 = 4;

/// `SlotGoneWatcher::find`: `song.mixer[track].effects[slot]`, or none when out of bounds.
pub fn find_slot(song: &Song, track: i32, slot: i32) -> Option<&EffectSlot> {
    if track < 0 || slot < 0 {
        return None;
    }
    song.mixer.get(track as usize)?.effects.get(slot as usize)
}

/// One slot's watcher (`SlotGoneWatcher` without the timer): constructed against a `Song`, it
/// records the slot's kind and starts polling only if the slot was there; [`Self::tick`] returns
/// true once, when the slot is gone or holds a different kind, and then stops for good.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SlotGoneWatcher {
    track: i32,
    slot: i32,
    kind: Option<EffectKind>,
    active: bool,
}

impl SlotGoneWatcher {
    pub fn new(song: &Song, track: i32, slot: i32) -> Self {
        match find_slot(song, track, slot) {
            Some(fx) => Self { track, slot, kind: Some(fx.kind), active: true },
            // no slot at construction: the C++ starts no timer, so it never fires - not even if
            // an effect appears in the slot later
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

    /// Stops polling (`stopTimer`).
    pub fn stop(&mut self) {
        self.active = false;
    }

    /// One timer tick against `song`: true once when the watched slot is gone or changed kind.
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

/// Identifier of a registered watcher.
pub type WatchId = u64;

struct Entry {
    id: WatchId,
    engine_id: u64,
    watcher: SlotGoneWatcher,
    on_gone: Option<Box<dyn FnOnce()>>,
}

/// The process-wide watcher list (`SlotGoneWatcher::all`) as an explicit registry the host owns.
#[derive(Default)]
pub struct SlotWatchRegistry {
    next_id: WatchId,
    entries: Vec<Entry>,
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

    fn register_inner(&mut self, engine_id: u64, song: &Song, track: i32, slot: i32, on_gone: Option<Box<dyn FnOnce()>>) -> WatchId {
        self.next_id += 1;
        let id = self.next_id;
        self.entries.push(Entry { id, engine_id, watcher: SlotGoneWatcher::new(song, track, slot), on_gone });
        id
    }

    /// Registers a watcher whose `onGone` closes its window.
    pub fn register(&mut self, engine_id: u64, song: &Song, track: i32, slot: i32, on_gone: impl FnOnce() + 'static) -> WatchId {
        self.register_inner(engine_id, song, track, slot, Some(Box::new(on_gone)))
    }

    /// Registers a watcher with no callback (`onGone` empty in the C++): open, but `closeWindow`
    /// cannot close it, and firing only stops its timer - it stays registered.
    pub fn register_silent(&mut self, engine_id: u64, song: &Song, track: i32, slot: i32) -> WatchId {
        self.register_inner(engine_id, song, track, slot, None)
    }

    /// Removes a watcher (`~SlotGoneWatcher`): true when it was registered.
    pub fn unregister(&mut self, id: WatchId) -> bool {
        let before = self.entries.len();
        self.entries.retain(|e| e.id != id);
        self.entries.len() != before
    }

    /// Whether a watcher for `(engine_id, track, slot)` is registered (`isWindowOpen`, round 170b:
    /// a click on a slot's name shows or hides its editor).
    pub fn is_window_open(&self, engine_id: u64, track: i32, slot: i32) -> bool {
        self.entries.iter().any(|e| e.engine_id == engine_id && e.watcher.track() == track && e.watcher.slot() == slot)
    }

    /// Closes the window of `(engine_id, track, slot)`: the C++ loop keeps the last matching
    /// watcher's `onGone`, so the most recently registered one with a callback is called (and,
    /// closing with its window, unregistered here). False when none matches.
    pub fn close_window(&mut self, engine_id: u64, track: i32, slot: i32) -> bool {
        let Some(pos) = self.entries.iter().rposition(|e| {
            e.engine_id == engine_id && e.watcher.track() == track && e.watcher.slot() == slot && e.on_gone.is_some()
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

    /// Polls `engine_id`'s watchers against `song` (one 4 Hz timer tick). A watcher whose slot
    /// is gone or replaced fires once: with a callback it is unregistered and the callback runs
    /// after the poll; a silent one stays registered with its timer stopped. Returns how many
    /// watchers fired.
    pub fn tick(&mut self, engine_id: u64, song: &Song) -> usize {
        let mut callbacks: Vec<Box<dyn FnOnce()>> = Vec::new();
        let mut fired = 0;
        let mut i = 0;
        while i < self.entries.len() {
            let gone = self.entries[i].engine_id == engine_id && self.entries[i].watcher.tick(song);
            if gone {
                fired += 1;
                if self.entries[i].on_gone.is_some() {
                    let mut entry = self.entries.remove(i);
                    if let Some(cb) = entry.on_gone.take() {
                        callbacks.push(cb);
                    }
                    continue; // (the next entry shifted into i)
                }
            }
            i += 1;
        }
        for cb in callbacks {
            cb();
        }
        fired
    }
}

#[cfg(test)]
mod tests {
    use std::cell::Cell;
    use std::rc::Rc;

    use lynx_core::song::MixerTrack;

    use super::*;

    fn song_with(track: usize, kind: EffectKind) -> Song {
        let mut song = Song::default();
        while song.mixer.size() <= track {
            song.mixer.push(MixerTrack::default());
        }
        let mut fx = EffectSlot::default();
        fx.kind = kind;
        song.mixer[track].effects.push(fx);
        song
    }

    #[test]
    fn find_slot_checks_bounds() {
        // SlotGoneWatcher::find: negative or >= size on either axis is none
        let song = song_with(1, EffectKind::Reverb);
        assert!(find_slot(&song, -1, 0).is_none());
        assert!(find_slot(&song, 1, -1).is_none());
        assert!(find_slot(&song, 99, 0).is_none());
        assert!(find_slot(&song, 1, 1).is_none());
        assert!(find_slot(&song, 0, 0).is_none()); // track 0 is the master: no effects here
        assert_eq!(find_slot(&song, 1, 0).unwrap().kind, EffectKind::Reverb);
    }

    #[test]
    fn watcher_fires_once_when_replaced_deleted_or_track_removed() {
        let mut song = song_with(1, EffectKind::Delay);
        let mut w = SlotGoneWatcher::new(&song, 1, 0);
        assert!(w.is_active() && w.kind() == Some(EffectKind::Delay));
        assert!(!w.tick(&song)); // same kind: stays open
        assert!(w.is_active());
        song.mixer[1].effects[0].kind = EffectKind::Eq; // replaced
        assert!(w.tick(&song));
        assert!(!w.is_active());
        assert!(!w.tick(&song)); // once only (the timer stopped)

        let mut song = song_with(1, EffectKind::Chorus);
        let mut w = SlotGoneWatcher::new(&song, 1, 0);
        song.mixer[1].effects.clear(); // slot deleted
        assert!(w.tick(&song) && !w.is_active());

        let mut song = song_with(2, EffectKind::Compressor);
        let mut w = SlotGoneWatcher::new(&song, 2, 0);
        song.mixer.clear(); // track removed
        assert!(w.tick(&song) && !w.is_active());
    }

    #[test]
    fn watcher_for_a_missing_slot_never_starts() {
        // the C++ ctor starts the timer only when find() succeeds: no slot, no firing ever
        let mut song = Song::default();
        let mut w = SlotGoneWatcher::new(&song, 1, 0);
        assert!(!w.is_active() && w.kind().is_none());
        while song.mixer.size() <= 1 {
            song.mixer.push(MixerTrack::default());
        }
        let mut fx = EffectSlot::default();
        fx.kind = EffectKind::Delay;
        song.mixer[1].effects.push(fx); // the slot appears later: still no timer
        assert!(!w.tick(&song));
        w.stop();
        assert!(!w.tick(&song));
    }

    #[test]
    fn registry_open_close_and_unregister() {
        let song = song_with(1, EffectKind::Reverb);
        let mut reg = SlotWatchRegistry::new();
        assert!(reg.is_empty());
        let count = Rc::new(Cell::new(0));
        let c = count.clone();
        let id = reg.register(10, &song, 1, 0, move || c.set(c.get() + 1));
        assert_eq!(reg.len(), 1);
        assert!(reg.is_window_open(10, 1, 0));
        assert!(!reg.is_window_open(11, 1, 0)); // another engine
        assert!(!reg.is_window_open(10, 1, 1)); // another slot
        assert!(!reg.close_window(11, 1, 0) && count.get() == 0);
        assert!(!reg.close_window(10, 2, 0) && count.get() == 0);
        assert!(reg.close_window(10, 1, 0));
        assert_eq!(count.get(), 1);
        assert!(!reg.is_window_open(10, 1, 0));
        assert!(!reg.unregister(id)); // already gone with its window

        let id = reg.register_silent(10, &song, 1, 0);
        assert!(reg.is_window_open(10, 1, 0));
        assert!(reg.unregister(id));
        assert!(!reg.unregister(id));
        assert!(reg.is_empty());
    }

    #[test]
    fn close_window_calls_the_last_registered_callback() {
        // SlotWatch.h closeWindow: the loop overwrites `close`, so the last match with onGone wins
        let song = song_with(1, EffectKind::Reverb);
        let mut reg = SlotWatchRegistry::new();
        let first = Rc::new(Cell::new(0));
        let second = Rc::new(Cell::new(0));
        let (f, s) = (first.clone(), second.clone());
        reg.register(10, &song, 1, 0, move || f.set(f.get() + 1));
        let (f, s) = (first.clone(), second.clone());
        reg.register(10, &song, 1, 0, move || s.set(s.get() + 1));
        assert!(reg.close_window(10, 1, 0));
        assert_eq!((first.get(), second.get()), (0, 1));
        assert!(reg.is_window_open(10, 1, 0)); // the first watcher is still registered
        assert!(reg.close_window(10, 1, 0));
        assert_eq!((first.get(), second.get()), (1, 1));
        assert!(!reg.close_window(10, 1, 0));
    }

    #[test]
    fn tick_polls_only_its_engine_and_fires_once() {
        let mut song = song_with(1, EffectKind::Reverb);
        let mut reg = SlotWatchRegistry::new();
        let a = Rc::new(Cell::new(0));
        let b = Rc::new(Cell::new(0));
        let (ca, cb) = (a.clone(), b.clone());
        reg.register(10, &song, 1, 0, move || ca.set(ca.get() + 1));
        let (ca, cb) = (a.clone(), b.clone());
        reg.register(11, &song, 1, 0, move || cb.set(cb.get() + 1));
        assert_eq!(reg.tick(10, &song), 0); // same kind: nothing fires
        song.mixer[1].effects[0].kind = EffectKind::Delay; // replaced for both engines' songs (one song)
        assert_eq!(reg.tick(10, &song), 1);
        assert_eq!((a.get(), b.get()), (1, 0));
        assert!(!reg.is_window_open(10, 1, 0) && reg.is_window_open(11, 1, 0));
        assert_eq!(reg.tick(10, &song), 0); // unregistered: never again
        assert_eq!(reg.tick(11, &song), 1);
        assert_eq!((a.get(), b.get()), (1, 1));
    }

    #[test]
    fn silent_watcher_fires_into_the_void_and_stays_registered() {
        // onGone empty: timerCallback stops the timer and calls nothing; the watcher stays in all()
        let mut song = song_with(1, EffectKind::Reverb);
        let mut reg = SlotWatchRegistry::new();
        let id = reg.register_silent(10, &song, 1, 0);
        assert!(!reg.close_window(10, 1, 0)); // no callback to close with
        song.mixer[1].effects.clear();
        assert_eq!(reg.tick(10, &song), 1);
        assert!(reg.is_window_open(10, 1, 0));
        assert_eq!(reg.tick(10, &song), 0); // timer stopped: once only
        assert!(reg.unregister(id));
        assert_eq!(WATCH_HZ, 4); // startTimerHz (4)
    }
}
