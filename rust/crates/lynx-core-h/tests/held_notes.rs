//! Ported from `tests/UiFixTests.inc` (the `HeldNotes.h` part).

use std::cell::RefCell;
use std::collections::HashMap;
use std::rc::Rc;

use lynx_core_h::held_notes::{HeldNotes, InputHeldNotes, KeyLedger, Sender, Target};

struct NoteLog {
    events: Rc<RefCell<Vec<(i32, i32, bool)>>>, // channel, key, on
}

impl NoteLog {
    fn new() -> Self {
        Self {
            events: Rc::new(RefCell::new(Vec::new())),
        }
    }

    fn sender(&self) -> Sender {
        let events = self.events.clone();
        Box::new(move |channel, key, _velocity, on| {
            events.borrow_mut().push((channel, key, on));
        })
    }

    fn events(&self) -> Vec<(i32, i32, bool)> {
        self.events.borrow().clone()
    }

    // every note-on has exactly one later note-off for the same channel and key
    fn balanced(&self) -> bool {
        let mut open: HashMap<(i32, i32), i32> = HashMap::new();
        for &(c, k, on) in self.events.borrow().iter() {
            let n = open.entry((c, k)).or_insert(0);
            *n += if on { 1 } else { -1 };
            if *n < 0 || *n > 1 {
                return false;
            }
        }
        open.values().all(|&n| n == 0)
    }
}

#[test]
fn held_notes_press_release_pairs() {
    let log = NoteLog::new();
    {
        let mut held = HeldNotes::new(Some(log.sender()));
        held.press(2, 60, 0.8, 0);
        assert!(held.is_held(2, 60) && held.size() == 1);
        held.release(2, 60);
        assert!(held.empty());
        held.release(2, 60); // a second release sends nothing
        assert_eq!(log.events().len(), 2);
        assert!(log.balanced());
    }
}

#[test]
fn held_notes_repeat_press_never_doubles() {
    let log = NoteLog::new();
    let mut held = HeldNotes::new(Some(log.sender()));
    // painting steps over the same row, key repeat, a click on a key already held
    held.press(0, 60, 0.8, 0);
    held.press(0, 60, 0.8, 0);
    held.press(0, 60, 0.8, 0);
    assert!(held.size() == 1);
    held.release_all();
    assert!(held.empty());
    assert!(log.balanced());
    assert_eq!(log.events().len(), 6);
}

#[test]
fn held_notes_release_all_on_gesture_end() {
    let log = NoteLog::new();
    {
        let mut held = HeldNotes::new(Some(log.sender()));
        // a vertical drag over the channel rack's steps: several rows pressed, the mouse released elsewhere
        for row in 0..5 {
            held.press(row, 60, 0.78, 0);
        }
        held.release_all();
        assert!(held.empty());
        assert!(log.balanced());

        // destroyed mid-gesture (window closed while a key is down): the destructor stops it
        held.press(7, 64, 0.8, 0);
    }
    assert!(log.balanced());
}

#[test]
fn held_notes_tags_release_their_notes() {
    let log = NoteLog::new();
    let mut held = HeldNotes::new(Some(log.sender()));
    // the typing piano: key 'Z' plays on channels 1 and 3, key 'X' on channel 1
    held.press(1, 48, 0.8, 'Z' as i32);
    held.press(3, 48, 0.8, 'Z' as i32);
    held.press(1, 50, 0.8, 'X' as i32);
    assert!(held.has_tag('Z' as i32) && held.has_tag('X' as i32));
    let mut tags = 0;
    held.for_each_tag(|_| tags += 1);
    assert_eq!(tags, 2);
    held.release_tag('Z' as i32);
    assert!(
        !held.has_tag('Z' as i32)
            && held.is_held(1, 50)
            && !held.is_held(3, 48)
    );
    held.release_tag('X' as i32);
    assert!(held.empty() && log.balanced());
}

#[test]
fn held_notes_off_goes_to_the_channel_that_started() {
    let log = NoteLog::new();
    let mut held = HeldNotes::new(Some(log.sender()));
    held.press(4, 72, 0.8, 0); // the Piano Roll previews on channel 4 ...
    // ... the user switches to channel 9 while the key is held; the release must still reach channel 4
    held.release_all();
    let events = log.events();
    assert!(events.len() == 2 && events[1].0 == 4 && events[1].1 == 72);
    assert!(!events[1].2);
}

#[test]
fn key_ledger_off_uses_the_snapped_key() {
    let mut ledger = KeyLedger::new();
    ledger.on(0, 61, 60); // C# snapped to C by the scale
    assert_eq!(ledger.off(0, 61, 62), 60); // the snap changed meanwhile (would give 62): the off still stops 60
    assert_eq!(ledger.off(0, 61, 62), 62); // nothing open: the fallback
    ledger.on(0, 61, 60);
    ledger.on(0, 61, 61);
    assert_eq!(ledger.off(0, 61, 0), 60);
    assert_eq!(ledger.off(0, 61, 0), 61);
    assert_eq!(ledger.size(), 0);
}

#[test]
fn input_held_notes_follow_the_note_on() {
    let mut held = InputHeldNotes::new();
    let mut out = [Target::new(); InputHeldNotes::MAX_TARGETS];
    let on = [Target::with(0, 60), Target::with(3, 60)];
    assert_eq!(held.note_on(60, &on, &mut out), 0);
    // the selection changed to channel 5 while the key was down: the note-off still goes to 0 and 3
    let n = held.note_off(60, &mut out);
    assert!(n == 2 && out[0].channel == 0 && out[1].channel == 3 && out[0].key == 60);
    assert_eq!(held.note_off(60, &mut out), 0); // a stray note-off stops nothing

    // two note-ons without a note-off between them: the first targets come back as stale
    held.note_on(64, &on[..1], &mut out);
    let again = [Target::with(5, 64)];
    assert!(held.note_on(64, &again, &mut out) == 1 && out[0].channel == 0);
    assert!(held.note_off(64, &mut out) == 1 && out[0].channel == 5);
    assert!(held.note_on(200, &on, &mut out) == 0 && held.note_off(-1, &mut out) == 0);
}
