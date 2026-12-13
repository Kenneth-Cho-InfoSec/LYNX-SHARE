//! Audio preview for the Piano roll: the host sounds notes through [`AudioPreview`]; [`HeldNotes`]
//! and [`KeyLedger`] keep every note-on matched by its note-off. Port of `src/core/HeldNotes.h`.

/// What the host does with a previewed note (the engine's live-note sink).
pub trait AudioPreview {
    fn live_note(&mut self, channel: i32, key: i32, velocity: f32, on: bool);
}

impl AudioPreview for Vec<(i32, i32, f32, bool)> {
    fn live_note(&mut self, channel: i32, key: i32, velocity: f32, on: bool) {
        self.push((channel, key, velocity, on));
    }
}

/// Live notes that something started and must stop again: every note-on is matched by exactly one
/// note-off for the same channel and key, however the gesture ends.
#[derive(Default)]
pub struct HeldNotes<S: AudioPreview> {
    sink: Option<S>,
    held: Vec<Held>,
}

#[derive(Clone, Copy)]
struct Held {
    channel: i32,
    key: i32,
    tag: i32,
}

impl<S: AudioPreview> HeldNotes<S> {
    pub fn new(sink: S) -> Self {
        Self { sink: Some(sink), held: Vec::new() }
    }
    pub fn sink(&mut self) -> &mut S {
        self.sink.as_mut().expect("sink taken")
    }
    pub fn into_sink(mut self) -> Option<S> {
        self.sink.take()
    }

    /// Starts a note (a note already held on the same channel and key is stopped first, never doubled).
    pub fn press(&mut self, channel: i32, key: i32, velocity: f32, tag: i32) {
        if channel < 0 || !(0..=127).contains(&key) {
            return;
        }
        self.release(channel, key);
        self.held.push(Held { channel, key, tag });
        if let Some(s) = self.sink.as_mut() {
            s.live_note(channel, key, velocity, true);
        }
    }

    pub fn release(&mut self, channel: i32, key: i32) {
        if let Some(i) = self.held.iter().position(|h| h.channel == channel && h.key == key) {
            self.held.remove(i);
            if let Some(s) = self.sink.as_mut() {
                s.live_note(channel, key, 0.0, false);
            }
        }
    }

    /// Stops every note started with this tag.
    pub fn release_tag(&mut self, tag: i32) {
        let mut i = 0;
        while i < self.held.len() {
            if self.held[i].tag == tag {
                let h = self.held.remove(i);
                if let Some(s) = self.sink.as_mut() {
                    s.live_note(h.channel, h.key, 0.0, false);
                }
            } else {
                i += 1;
            }
        }
    }

    /// Stops everything (mouse up, focus lost, hidden).
    pub fn release_all(&mut self) {
        let doomed = std::mem::take(&mut self.held);
        if let Some(s) = self.sink.as_mut() {
            for h in doomed {
                s.live_note(h.channel, h.key, 0.0, false);
            }
        }
    }

    pub fn is_held(&self, channel: i32, key: i32) -> bool {
        self.held.iter().any(|h| h.channel == channel && h.key == key)
    }
    pub fn has_tag(&self, tag: i32) -> bool {
        self.held.iter().any(|h| h.tag == tag)
    }
    /// The distinct tags in use, in first-seen order.
    pub fn tags(&self) -> Vec<i32> {
        let mut out: Vec<i32> = Vec::new();
        for h in &self.held {
            if !out.contains(&h.tag) {
                out.push(h.tag);
            }
        }
        out
    }
    pub fn is_empty(&self) -> bool {
        self.held.is_empty()
    }
    pub fn len(&self) -> usize {
        self.held.len()
    }
}

impl<S: AudioPreview> Drop for HeldNotes<S> {
    fn drop(&mut self) {
        self.release_all();
    }
}

/// The key a played note really started (after the scale snap), so its note-off stops that same key
/// even when the snap changed while the key was held.
#[derive(Default)]
pub struct KeyLedger {
    entries: Vec<(i32, i32, i32)>,
}

impl KeyLedger {
    pub fn on(&mut self, channel: i32, key: i32, resolved: i32) {
        self.entries.push((channel, key, resolved));
    }
    /// The key the matching note-on started (the oldest one still open), or `fallback` if none.
    pub fn off(&mut self, channel: i32, key: i32, fallback: i32) -> i32 {
        if let Some(i) = self.entries.iter().position(|e| e.0 == channel && e.1 == key) {
            self.entries.remove(i).2
        } else {
            fallback
        }
    }
    pub fn len(&self) -> usize {
        self.entries.len()
    }
    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn held() -> HeldNotes<Vec<(i32, i32, f32, bool)>> {
        HeldNotes::new(Vec::new())
    }

    #[test]
    fn every_on_is_matched_by_an_off() {
        let mut h = held();
        h.press(0, 60, 0.8, 1);
        h.press(0, 60, 0.5, 1); // restrike: off then on, never doubled
        h.press(0, 64, 0.5, 2);
        assert_eq!(h.len(), 2);
        h.release(0, 60);
        h.release(0, 60); // already off: nothing
        h.release_all();
        let log = h.into_sink().unwrap();
        assert_eq!(
            log,
            vec![
                (0, 60, 0.8, true),
                (0, 60, 0.0, false),
                (0, 60, 0.5, true),
                (0, 64, 0.5, true),
                (0, 60, 0.0, false),
                (0, 64, 0.0, false),
            ]
        );
    }

    #[test]
    fn tags_release_together_and_bad_notes_are_ignored() {
        let mut h = held();
        h.press(-1, 60, 1.0, 7);
        h.press(0, 200, 1.0, 7);
        assert!(h.is_empty());
        h.press(1, 60, 1.0, 7);
        h.press(1, 62, 1.0, 8);
        h.press(1, 64, 1.0, 7);
        assert_eq!(h.tags(), vec![7, 8]);
        assert!(h.has_tag(7) && h.is_held(1, 64));
        h.release_tag(7);
        assert_eq!(h.len(), 1);
        h.release_all();
        assert_eq!(h.into_sink().unwrap().len(), 6); // 3 on, 2 off for tag 7, 1 off at release_all()
    }

    #[test]
    fn ledger_remembers_the_resolved_key() {
        let mut l = KeyLedger::default();
        l.on(0, 61, 60); // snapped down
        l.on(0, 61, 62); // (a second press before the off)
        assert_eq!(l.off(0, 61, 61), 60); // oldest still open
        assert_eq!(l.off(0, 61, 61), 62);
        assert_eq!(l.off(0, 63, 63), 63); // none: the fallback
        assert!(l.is_empty());
    }
}
