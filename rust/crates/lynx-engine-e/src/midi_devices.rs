//! Port of the MIDI hot-plug bookkeeping of `src/engine/AudioEngine.cpp` and `src/core/Preferences.cpp`:
//! `planMidiInputs`, `diffMidiDevices` and the device-list version / change hint.
//!
//! A MIDI input turned off in the MIDI settings is closed, so other programs can use it. An input that was open and
//! is no longer listed (unplugged) is closed at once. A device that comes back under another identifier is reopened
//! (the old handle may be dead); the settings follow the device's name. The version counts up only when the list
//! changed, and the first list gives no hint.

use lynx_core::preferences::MidiPrefs;

// (the C++ MidiPort; the Rust preferences crate has no type for it yet)
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MidiPort {
    pub id: String,
    pub name: String,
}

impl MidiPort {
    pub fn new(id: impl Into<String>, name: impl Into<String>) -> Self {
        Self { id: id.into(), name: name.into() }
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct MidiInputPlan {
    pub open: Vec<String>,
    pub reopen: Vec<String>,
    pub close: Vec<String>,
    pub gone: Vec<String>,
}

/// Decides what to do with the MIDI inputs: `available` now, the ids open before (`previous` = last check's
/// available ids, `open_ids` = the handles open now, including vanished ones still open).
pub fn plan_midi_inputs(prefs: &MidiPrefs, available: &[MidiPort], previous: &[String], open_ids: &[String]) -> MidiInputPlan {
    let contains = |list: &[String], id: &str| list.iter().any(|x| x == id);
    let mut plan = MidiInputPlan::default();
    for port in available {
        let wanted = prefs.input(&port.name).enabled;
        let is_open = contains(open_ids, &port.id);
        if wanted && !is_open {
            plan.open.push(port.id.clone());
        } else if wanted && !contains(previous, &port.id) {
            plan.reopen.push(port.id.clone());
        } else if !wanted && is_open {
            plan.close.push(port.id.clone());
        }
    }
    for id in open_ids {
        if !available.iter().any(|p| &p.id == id) && !plan.gone.contains(id) {
            plan.gone.push(id.clone());
        }
    }
    plan
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct MidiDeviceChange {
    pub changed: bool,
    pub added: Vec<String>,
    pub removed: Vec<String>,
}

/// What was plugged in or out since the last check (by port and by name).
pub fn diff_midi_devices(before: &[MidiPort], after: &[MidiPort]) -> MidiDeviceChange {
    let has_name = |list: &[MidiPort], name: &str| list.iter().any(|p| p.name == name);
    let has_port = |list: &[MidiPort], port: &MidiPort| list.iter().any(|p| p.id == port.id && p.name == port.name);
    let add_once = |list: &mut Vec<String>, name: &str| {
        if !list.iter().any(|x| x == name) {
            list.push(name.to_string());
        }
    };
    let mut change = MidiDeviceChange::default();
    for p in after {
        change.changed = change.changed || !has_port(before, p);
        if !has_name(before, &p.name) {
            add_once(&mut change.added, &p.name);
        }
    }
    for p in before {
        change.changed = change.changed || !has_port(after, p);
        if !has_name(after, &p.name) {
            add_once(&mut change.removed, &p.name);
        }
    }
    change
}

/// What one device check found.
#[derive(Clone, Debug, Default)]
pub struct MidiCheck {
    pub plan: MidiInputPlan,
    pub change: MidiDeviceChange,
    pub first_list: bool,
    pub version: i32,
    /// the names to tell the UI about: set only when the version went up and something was plugged in or out
    pub hint: Option<(Vec<String>, Vec<String>)>,
}

/// The engine's state between checks (`lastMidiInputIds`, `lastMidiPorts`, `midiPortsKnown`, `midiDeviceListVersion`).
#[derive(Default)]
pub struct MidiDeviceTracker {
    last_input_ids: Vec<String>,
    last_ports: Vec<MidiPort>,
    ports_known: bool,
    pub version: i32,
}

impl MidiDeviceTracker {
    /// Opens / closes / reopens the inputs a check asks for and returns the plan.
    pub fn check(&mut self, prefs: &MidiPrefs, inputs: &[MidiPort], outputs: &[MidiPort], mut open: Vec<String>) -> MidiCheck {
        // an input that was open and is no longer listed is closed at once
        for id in &self.last_input_ids {
            if !inputs.iter().any(|p| &p.id == id) && open.contains(id) {
                open.push(id.clone());
            }
        }
        let plan = plan_midi_inputs(prefs, inputs, &self.last_input_ids, &open);
        let erase = |open: &mut Vec<String>, id: &String| open.retain(|x| x != id);
        for id in plan.close.iter().chain(&plan.gone).chain(&plan.reopen) {
            erase(&mut open, id);
        }
        for id in plan.reopen.iter().chain(&plan.open) {
            if !open.contains(id) {
                open.push(id.clone());
            }
        }

        self.last_input_ids = inputs.iter().map(|p| p.id.clone()).collect();

        let mut ports: Vec<MidiPort> = inputs.iter().map(|p| MidiPort::new(format!("in:{}", p.id), &p.name)).collect();
        ports.extend(outputs.iter().map(|p| MidiPort::new(format!("out:{}", p.id), &p.name)));
        let change = diff_midi_devices(&self.last_ports, &ports);
        let first_list = !std::mem::replace(&mut self.ports_known, true);
        self.last_ports = ports;

        let mut hint = None;
        if change.changed && !first_list {
            self.version += 1;
            if !change.added.is_empty() || !change.removed.is_empty() {
                hint = Some((change.added.clone(), change.removed.clone()));
            }
        }
        MidiCheck { plan, change, first_list, version: self.version, hint }
    }

    /// The ids open now, for the next check (the caller keeps them; this is the engine's `open` set).
    pub fn open_after(plan: &MidiInputPlan, mut open: Vec<String>) -> Vec<String> {
        open.retain(|id| !plan.close.contains(id) && !plan.gone.contains(id) && !plan.reopen.contains(id));
        for id in plan.reopen.iter().chain(&plan.open) {
            if !open.contains(id) {
                open.push(id.clone());
            }
        }
        open
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use lynx_core::preferences::{MidiInputPrefs, MidiPrefs};

    fn port(id: &str, name: &str) -> MidiPort {
        MidiPort::new(id, name)
    }

    fn check(prefs: &MidiPrefs, available: &[MidiPort], open: &mut Vec<String>, previous: &mut Vec<String>) -> MidiInputPlan {
        let plan = plan_midi_inputs(prefs, available, previous, open);
        open.retain(|id| !plan.close.contains(id) && !plan.gone.contains(id) && !plan.reopen.contains(id));
        for id in plan.reopen.iter().chain(&plan.open) {
            open.push(id.clone());
        }
        *previous = available.iter().map(|p| p.id.clone()).collect();
        plan
    }

    fn deliver(id: &str, available: &[MidiPort], open: &[String], messages: &mut i32, lost_messages: &mut i32) {
        let is_open = open.iter().any(|x| x == id);
        let there = available.iter().any(|p| p.id == id);
        if is_open && there {
            *messages += 1;
        } else if is_open {
            *lost_messages += 1;
        }
    }

    #[test]
    fn midi_hotplug_simulation_opens_closes_and_reopens_by_name() {
        let mut prefs = MidiPrefs::default();
        prefs.set_input(&MidiInputPrefs { name: "Pads".into(), enabled: false, ..Default::default() });

        let mut open: Vec<String> = Vec::new();
        let mut previous: Vec<String> = Vec::new();
        let mut messages = 0;
        let mut lost_messages = 0;

        let start = vec![port("usb1#kbd", "Keystation 49"), port("usb2#pads", "Pads")];
        let plan = check(&prefs, &start, &mut open, &mut previous);
        assert_eq!(plan.open, vec!["usb1#kbd"]); // Pads is off
        assert!(plan.gone.is_empty());
        deliver("usb1#kbd", &start, &open, &mut messages, &mut lost_messages);

        // the keyboard is unplugged while a note plays: its handle is closed at the next check
        let unplugged = vec![port("usb2#pads", "Pads")];
        deliver("usb1#kbd", &unplugged, &open, &mut messages, &mut lost_messages); // (between the unplug and the check: the handle is still open)
        let plan = check(&prefs, &unplugged, &mut open, &mut previous);
        assert_eq!(plan.gone, vec!["usb1#kbd"]);
        assert!(plan.open.is_empty() && plan.close.is_empty());
        assert!(open.is_empty());
        deliver("usb1#kbd", &unplugged, &open, &mut messages, &mut lost_messages); // after the check: nothing waits on the dead handle any more
        assert_eq!(lost_messages, 1);

        // plugged back into another USB port: another identifier, same name, opened again (the setting is by name)
        let back = vec![port("usb3#kbd", "Keystation 49"), port("usb2#pads", "Pads")];
        let plan = check(&prefs, &back, &mut open, &mut previous);
        assert_eq!(plan.open, vec!["usb3#kbd"]);
        assert!(plan.gone.is_empty());
        deliver("usb3#kbd", &back, &open, &mut messages, &mut lost_messages);
        assert_eq!(messages, 2);

        // unplugged and back in the same port between two checks: reopened (the old handle may be dead)
        previous = vec!["usb2#pads".to_string()];
        let plan = check(&prefs, &back, &mut open, &mut previous);
        assert_eq!(plan.reopen, vec!["usb3#kbd"]);

        // the turned-off device never opens, plugged in or out
        for list in [&start, &unplugged, &back] {
            check(&prefs, list, &mut open, &mut previous);
            assert!(!open.iter().any(|x| x == "usb2#pads"));
        }
        // a gone device is listed once
        assert_eq!(plan_midi_inputs(&prefs, &[], &[], &["x".into(), "x".into()]).gone, vec!["x"]);
    }

    #[test]
    fn midi_device_list_changes_name_what_was_plugged_in_and_out() {
        let a = vec![port("in:1", "Keystation 49"), port("out:1", "Keystation 49"), port("in:2", "Pads")];
        assert_eq!(diff_midi_devices(&a, &a), MidiDeviceChange::default());
        let mut c = diff_midi_devices(&a, &[port("in:1", "Keystation 49"), port("out:1", "Keystation 49")]);
        assert!(c.changed && c.added.is_empty() && c.removed == vec!["Pads"]);
        c = diff_midi_devices(&[port("in:1", "Keystation 49")], &a);
        assert!(c.changed && c.added == vec!["Pads"] && c.removed.is_empty()); // (its output: same name, not new)
        // another port: changed (the ports are opened again) but nothing new for the hint
        c = diff_midi_devices(&a, &[port("in:7", "Keystation 49"), port("out:7", "Keystation 49"), port("in:2", "Pads")]);
        assert!(c.changed && c.added.is_empty() && c.removed.is_empty());
        c = diff_midi_devices(&[], &a);
        assert!(c.added == vec!["Keystation 49", "Pads"] && c.removed.is_empty());
    }

    #[test]
    fn midi_device_tracker_version_and_hints_match_the_hotplug_self_test() {
        let prefs = MidiPrefs::default();
        let mut tracker = MidiDeviceTracker::default();
        let mut open: Vec<String> = Vec::new();
        let mut step = |devices: &[(bool, bool, &str, &str)], expect_version: i32, expect_hints: Option<(&[&str], &[&str])>| {
            let inputs: Vec<MidiPort> = devices.iter().filter(|d| d.0).map(|d| port(&format!("in-{}", d.3), d.2)).collect();
            let outputs: Vec<MidiPort> = devices.iter().filter(|d| d.1).map(|d| port(&format!("out-{}", d.3), d.2)).collect();
            let check = tracker.check(&prefs, &inputs, &outputs, open.clone());
            open = MidiDeviceTracker::open_after(&check.plan, std::mem::take(&mut open));
            assert_eq!(check.version, expect_version);
            match expect_hints {
                Some((added, removed)) => {
                    let (a, r) = check.hint.expect("a hint");
                    assert_eq!(a, added);
                    assert_eq!(r, removed);
                }
                None => assert!(check.hint.is_none(), "unexpected hint {:?}", check.hint),
            }
        };

        // start-up: no hint
        step(&[(true, true, "Keystation 49", "usb1"), (true, false, "Pads", "usb2")], 0, None);
        // pads unplugged
        step(&[(true, true, "Keystation 49", "usb1")], 1, Some((&[], &["Pads"])));
        // pads back in another port: same name -> added for the hint (its old port is gone)
        step(&[(true, true, "Keystation 49", "usb1"), (true, false, "Pads", "usb3")], 2, Some((&["Pads"], &[])));
        // keyboard moved to another port: changed, no hint (nothing new by name)
        step(&[(true, true, "Keystation 49", "usb4"), (true, false, "Pads", "usb3")], 3, None);
        // one in, one out
        step(&[(true, false, "Pads", "usb3"), (true, true, "Drum pad", "usb5")], 4, Some((&["Drum pad"], &["Keystation 49"])));
        // everything unplugged
        step(&[], 5, Some((&[], &["Pads", "Drum pad"])));
        // still nothing: no change, no hint
        step(&[], 5, None);
    }
}
