//! Live notes that something started and must stop again: UI previews (step clicks, the Piano Roll keyboard,
//! the typing piano, auditions) and keys held on a MIDI keyboard. Every note-on is matched by exactly one
//! note-off for the same channel and key, however the gesture ends (mouse released elsewhere, focus lost,
//! window hidden, the selected channel or the scale snap changed while the key was held).
//!
//! Port of `core/HeldNotes.h`.

/// `std::function<void (int channel, int key, float velocity, bool on)>`
pub type Sender = Box<dyn FnMut(i32, i32, f32, bool)>;

struct Held {
    channel: i32,
    key: i32,
    tag: i32,
}

pub struct HeldNotes {
    held: Vec<Held>,
    send: Option<Sender>,
}

impl HeldNotes {
    pub fn new(sender: Option<Sender>) -> Self {
        Self {
            held: Vec::new(),
            send: sender,
        }
    }

    pub fn set_sender(&mut self, sender: Option<Sender>) {
        self.send = sender;
    }

    fn emit(&mut self, channel: i32, key: i32, velocity: f32, on: bool) {
        if let Some(send) = self.send.as_mut() {
            send(channel, key, velocity, on);
        }
    }

    /// Starts a note. `tag` groups notes started together (the typing piano: the key code) so they can be
    /// released together. A note already held (same channel and key) is stopped first, never doubled.
    pub fn press(&mut self, channel: i32, key: i32, velocity: f32, tag: i32) {
        if channel < 0 || key < 0 || key > 127 {
            return;
        }

        self.release(channel, key);
        self.held.push(Held { channel, key, tag });
        self.emit(channel, key, velocity, true);
    }

    /// Stops one note (nothing happens if it is not held).
    pub fn release(&mut self, channel: i32, key: i32) {
        for i in 0..self.held.len() {
            if self.held[i].channel == channel && self.held[i].key == key {
                self.held.remove(i);
                self.emit(channel, key, 0.0, false);
                return;
            }
        }
    }

    /// Stops every note started with this tag.
    pub fn release_tag(&mut self, tag: i32) {
        let mut i = 0;
        while i < self.held.len() {
            if self.held[i].tag == tag {
                let h = self.held.remove(i);
                self.emit(h.channel, h.key, 0.0, false);
            } else {
                i += 1;
            }
        }
    }

    /// Stops everything (mouse up, focus lost, hidden, destroyed).
    pub fn release_all(&mut self) {
        let doomed = std::mem::take(&mut self.held);
        for h in doomed {
            self.emit(h.channel, h.key, 0.0, false);
        }
    }

    pub fn is_held(&self, channel: i32, key: i32) -> bool {
        self.held
            .iter()
            .any(|h| h.channel == channel && h.key == key)
    }

    pub fn has_tag(&self, tag: i32) -> bool {
        self.held.iter().any(|h| h.tag == tag)
    }

    pub fn for_each_tag(&self, mut f: impl FnMut(i32)) {
        let mut tags: Vec<i32> = Vec::new();
        for h in &self.held {
            if !tags.contains(&h.tag) {
                tags.push(h.tag);
            }
        }
        for t in tags {
            f(t);
        }
    }

    pub fn empty(&self) -> bool {
        self.held.is_empty()
    }

    pub fn size(&self) -> usize {
        self.held.len()
    }
}

impl Drop for HeldNotes {
    fn drop(&mut self) {
        self.release_all();
    }
}

/// The key a played note really started (after the scale snap), so its note-off stops that same key even when
/// the snap changed while the key was held. UI thread.
#[derive(Default)]
pub struct KeyLedger {
    entries: Vec<[i32; 3]>,
}

impl KeyLedger {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn on(&mut self, channel: i32, key: i32, resolved: i32) {
        self.entries.push([channel, key, resolved]);
    }

    /// the key the matching note-on started (the oldest one still open), or `fallback` if none
    pub fn off(&mut self, channel: i32, key: i32, fallback: i32) -> i32 {
        for i in 0..self.entries.len() {
            if self.entries[i][0] == channel && self.entries[i][1] == key {
                let r = self.entries[i][2];
                self.entries.remove(i);
                return r;
            }
        }
        fallback
    }

    pub fn size(&self) -> usize {
        self.entries.len()
    }
}

/// MIDI input: which channels and key each incoming note number started, so the note-off reaches them even if
/// the selected channels or the scale snap changed while the key was down. Fixed size, no allocation (the MIDI
/// thread uses it).
pub struct InputHeldNotes {
    notes: [Entry; 128],
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Target {
    pub channel: i32,
    pub key: i32,
}

impl Default for Target {
    fn default() -> Self {
        Self::new()
    }
}

impl Target {
    pub fn new() -> Self {
        Self { channel: -1, key: -1 }
    }

    pub fn with(channel: i32, key: i32) -> Self {
        Self { channel, key }
    }
}

#[derive(Clone, Copy)]
struct Entry {
    targets: [Target; InputHeldNotes::MAX_TARGETS],
    count: i32,
}

impl Default for Entry {
    fn default() -> Self {
        Self {
            targets: [Target::new(); InputHeldNotes::MAX_TARGETS],
            count: 0,
        }
    }
}

impl InputHeldNotes {
    pub const MAX_TARGETS: usize = 17;

    pub fn new() -> Self {
        Self {
            notes: [Entry::default(); 128],
        }
    }

    /// Remembers the targets of `note`. If the note was already down (no note-off came in between) the previous
    /// targets are returned in `stale` (they must be stopped first); returns how many.
    pub fn note_on(&mut self, note: i32, targets: &[Target], stale: &mut [Target]) -> i32 {
        if note < 0 || note > 127 {
            return 0;
        }

        let e = &mut self.notes[note as usize];
        let mut stale_count = 0;
        for i in 0..e.count as usize {
            stale[stale_count] = e.targets[i];
            stale_count += 1;
        }

        e.count = targets.len().min(Self::MAX_TARGETS) as i32;
        for i in 0..e.count as usize {
            e.targets[i] = targets[i];
        }
        stale_count as i32
    }

    /// The targets `note` started, kept (issue #108: an MPE note's expression goes where its note on went)
    pub fn targets_of(&self, note: i32, out: &mut [Target]) -> i32 {
        if note < 0 || note > 127 {
            return 0;
        }

        let e = &self.notes[note as usize];
        for i in 0..e.count as usize {
            out[i] = e.targets[i];
        }
        e.count
    }

    /// The targets `note` started (forgotten); returns how many. 0: the note was not down.
    pub fn note_off(&mut self, note: i32, out: &mut [Target]) -> i32 {
        if note < 0 || note > 127 {
            return 0;
        }

        let e = &mut self.notes[note as usize];
        let count = e.count;
        for i in 0..count as usize {
            out[i] = e.targets[i];
        }
        e.count = 0;
        count
    }
}

impl Default for InputHeldNotes {
    fn default() -> Self {
        Self::new()
    }
}
