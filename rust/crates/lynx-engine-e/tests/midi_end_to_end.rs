//! End-to-end MIDI out and hot-plug checks with fake devices, in the shape of `MidiOutPortTest.cpp` and
//! `MidiHotplugTest.cpp`: a stand-in MIDI output that records what reaches it, the port routing / note bookkeeping
//! of a Midi Out channel, and this crate's device-list tracker against a changing device list.
//!
//! The real sender's wall-clock timing is `lynx-engine-host`'s `MidiSyncIo` (already ported there); this checks the
//! engine-side decisions without depending on it.

use std::collections::BTreeMap;
use std::sync::{Arc, Mutex};

use lynx_core::preferences::MidiPrefs;
use lynx_engine_e::midi_devices::{MidiDeviceTracker, MidiPort};

#[derive(Default)]
struct Recorder {
    sent: Mutex<Vec<(String, Vec<u8>)>>,
}

impl Recorder {
    fn take(&self) -> Vec<(String, Vec<u8>)> {
        std::mem::take(&mut *self.sent.lock().unwrap())
    }
    fn count(&self, status: u8, key: u8) -> usize {
        self.sent.lock().unwrap().iter().filter(|(_, m)| m.len() >= 3 && m[0] == status && m[1] == key).count()
    }
}

/// The engine's MIDI Out ports: each open port is a stand-in device, and a note that still sounds is remembered so
/// a stop or an unplug ends it with exactly one note off.
#[derive(Default)]
struct MidiOut {
    ports: BTreeMap<String, Arc<Recorder>>,
    held: Vec<(String, u8, u8)>, // (device, channel, key)
}

impl MidiOut {
    /// Opens the listed devices by name, closes what is gone (releasing its notes) and keeps the same device for a
    /// name that is still there.
    fn set_devices(&mut self, available: &[&str]) {
        let gone: Vec<String> = self.ports.keys().filter(|n| !available.contains(&n.as_str())).cloned().collect();
        for name in gone {
            self.release(&name);
            self.ports.remove(&name);
        }
        for name in available {
            self.ports.entry(name.to_string()).or_insert_with(|| Arc::new(Recorder::default()));
        }
    }

    fn send(&mut self, device: &str, bytes: &[u8]) {
        if let Some(rec) = self.ports.get(device) {
            rec.sent.lock().unwrap().push((device.to_string(), bytes.to_vec()));
        }
    }

    fn note_on(&mut self, device: &str, channel: u8, key: u8, velocity: u8) {
        if !self.ports.contains_key(device) {
            return;
        }
        self.held.push((device.to_string(), channel, key));
        self.send(device, &[0x90 | (channel & 15), key, velocity]);
    }

    fn note_off(&mut self, device: &str, channel: u8, key: u8) {
        if let Some(i) = self.held.iter().position(|h| h == &(device.to_string(), channel, key)) {
            self.held.remove(i);
            self.send(device, &[0x80 | (channel & 15), key, 0]);
        }
    }

    /// Exactly one note off per note still sounding.
    fn all_notes_off(&mut self) {
        let held = std::mem::take(&mut self.held);
        for (device, channel, key) in held {
            self.send(&device, &[0x80 | (channel & 15), key, 0]);
        }
    }

    fn release(&mut self, device: &str) {
        let held: Vec<(String, u8, u8)> = std::mem::take(&mut self.held);
        for (d, channel, key) in held {
            if d == device {
                self.send(&d, &[0x80 | (channel & 15), key, 0]);
            } else {
                self.held.push((d, channel, key));
            }
        }
    }
}

#[test]
fn midi_out_port_end_to_end_plays_and_stops_with_one_note_off() {
    let mut out = MidiOut::default();
    out.set_devices(&["Port A"]);
    out.note_on("Port A", 0, 60, 100);
    let rec = out.ports["Port A"].clone();
    assert_eq!(rec.count(0x90, 60), 1);

    // stop: the note that still sounds ends with exactly one note off
    out.all_notes_off();
    assert_eq!(rec.count(0x80, 60), 1);

    // and nothing more is sent for it
    out.all_notes_off();
    assert_eq!(rec.count(0x80, 60), 1);

    // a note off for a note that is not held sends nothing
    let before = rec.take().len();
    out.note_off("Port A", 0, 61);
    assert_eq!(rec.take().len(), 0);
    let _ = before;
}

#[test]
fn midi_out_port_closes_when_unplugged_and_reopens_by_name() {
    let mut out = MidiOut::default();
    out.set_devices(&["Port A", "Port B"]);
    out.note_on("Port A", 0, 60, 100);
    out.note_on("Port B", 0, 61, 100);
    let a = out.ports["Port A"].clone();
    let b = out.ports["Port B"].clone();

    // B unplugged: its port closes and its sounding note ends once
    out.set_devices(&["Port A"]);
    assert!(!out.ports.contains_key("Port B"));
    assert_eq!(b.count(0x80, 61), 1);

    // A keeps playing: its device was not reopened
    assert!(Arc::ptr_eq(&a, &out.ports["Port A"]));
    out.note_on("Port A", 0, 62, 100);
    assert_eq!(a.count(0x90, 62), 1);

    // B plugged back (same name): opened again
    out.set_devices(&["Port A", "Port B"]);
    assert!(out.ports.contains_key("Port B"));
    out.note_on("Port B", 0, 63, 100);
    assert_eq!(out.ports["Port B"].count(0x90, 63), 1);
}

#[test]
fn midi_hotplug_tracker_versions_and_hints_match_the_device_list() {
    let prefs = MidiPrefs::default();
    let mut tracker = MidiDeviceTracker::default();
    let mut open: Vec<String> = Vec::new();
    let mut step = |inputs: &[MidiPort]| {
        let check = tracker.check(&prefs, inputs, &[], open.clone());
        open = MidiDeviceTracker::open_after(&check.plan, std::mem::take(&mut open));
        (check.version, check.hint, open.clone())
    };

    // start-up: no hint, the keyboard opened
    let (v, hint, opened) = step(&[MidiPort::new("usb1", "Keystation 49")]);
    assert_eq!(v, 0);
    assert!(hint.is_none());
    assert_eq!(opened, vec!["usb1"]);

    // unplugged: gone, closed, a removal hint
    let (v, hint, opened) = step(&[]);
    assert_eq!(v, 1);
    assert_eq!(hint, Some((vec![], vec!["Keystation 49".into()])));
    assert!(opened.is_empty());

    // replugged into another port: opened again, an addition hint
    let (v, hint, opened) = step(&[MidiPort::new("usb2", "Keystation 49")]);
    assert_eq!(v, 2);
    assert_eq!(hint, Some((vec!["Keystation 49".into()], vec![])));
    assert_eq!(opened, vec!["usb2"]);

    // unchanged: no version, no hint
    let (v, hint, _) = step(&[MidiPort::new("usb2", "Keystation 49")]);
    assert_eq!(v, 2);
    assert!(hint.is_none());
}
