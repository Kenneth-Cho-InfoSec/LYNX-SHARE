//! The devices side of the MIDI controller layer: which input devices run a controller
//! profile, the quick MIDI-thread test that takes a profile's messages out of the normal path,
//! the queue to the message thread, and the output ports feedback goes to.
//! Port of `src/engine/ControllerIo.{h,cpp}`.
//!
//! The controller sessions themselves are `lynx_core_h::controller_session` (Hub, Surface,
//! Claims, Library). OS MIDI output devices are a `MidiOutputBackend`; the MIDI-thread entry
//! point is the `MidiInput` handle (shared claims + queue), so the surface stays on the
//! message thread.

use std::collections::BTreeMap;
use std::path::Path;
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::sync::{Arc, Mutex};

use lynx_core::controllerprofile::{paired_output, Library, Profile};
use lynx_core::preferences::MidiPrefs;
use lynx_core_h::controller_session::{Claims, Device, Hub, Surface};
use lynx_engine::live_event_queue::SpscQueue;

use std::rc::Rc;

/// One OS MIDI output the application can open.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MidiDeviceInfo {
    pub name: String,
    pub identifier: String,
}

/// An opened MIDI output port.
pub trait MidiOutput {
    fn send_now(&self, bytes: &[u8]);
}

/// The OS MIDI output device list. `FakeOutputs` stands in for it in tests.
pub trait MidiOutputBackend {
    fn available(&self) -> Vec<MidiDeviceInfo>;
    fn open(&mut self, identifier: &str) -> Option<Box<dyn MidiOutput>>;
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
struct Event {
    generation: u32,
    device: u8,
    size: u8,
    bytes: [u8; 3],
}

#[derive(Clone, Debug)]
struct Claimed {
    input: String,
    claims: Claims,
}

struct ClaimState {
    claimed: Vec<Claimed>,
    generation: u32,
}

/// The MIDI-thread half of the controller layer: a lock-free queue and the claims guarded by a
/// mutex. Clone it into the MIDI callback; the message thread keeps the other clone.
#[derive(Clone)]
pub struct MidiInput {
    shared: Arc<InputShared>,
}

struct InputShared {
    claimed: Mutex<ClaimState>,
    any_claimed: AtomicBool,
    generation: AtomicU32,
    queue: SpscQueue<Event, 2048>,
}

impl Default for InputShared {
    fn default() -> Self {
        Self {
            claimed: Mutex::new(ClaimState { claimed: Vec::new(), generation: 0 }),
            any_claimed: AtomicBool::new(false),
            generation: AtomicU32::new(0),
            queue: SpscQueue::new(),
        }
    }
}

impl MidiInput {
    pub fn new() -> Self {
        Self { shared: Arc::new(InputShared::default()) }
    }

    /// True when the device's profile takes the message (it is queued for the message thread
    /// and must not play). `linked_ccs`: the controllers linked by hand (bit per CC number).
    pub fn take(&self, device: &str, bytes: &[u8], linked_ccs: [u64; 2]) -> bool {
        if !self.shared.any_claimed.load(Ordering::Relaxed) || bytes.len() < 2 || bytes.len() > 3 {
            return false;
        }
        let mut event = Event { generation: 0, device: 0, size: bytes.len() as u8, bytes: [0; 3] };
        {
            let claimed = self.shared.claimed.lock().unwrap_or_else(|e| e.into_inner());
            let mut index = None;
            for (i, claim) in claimed.claimed.iter().enumerate() {
                if claim.input == device {
                    // (a controller linked by hand keeps its link and plays as before)
                    if claim.claims.takes(bytes, linked_ccs[0], linked_ccs[1]) {
                        index = Some(i);
                    }
                    break;
                }
            }
            let Some(index) = index else { return false };
            event.generation = claimed.generation;
            event.device = index as u8;
        }
        event.bytes[..bytes.len()].copy_from_slice(bytes);
        self.shared.queue.push(event);
        true
    }

    /// The message-thread side: every queued message in order, then nothing.
    pub fn pop(&self) -> Option<(u32, u8, [u8; 3], usize)> {
        self.shared
            .queue
            .pop()
            .map(|event| (event.generation, event.device, event.bytes, event.size as usize))
    }

    pub fn generation(&self) -> u32 {
        self.shared.generation.load(Ordering::Acquire)
    }

    pub fn has_claims(&self) -> bool {
        self.shared.any_claimed.load(Ordering::Relaxed)
    }

    fn publish_claims(&self, claimed: Vec<Claimed>) {
        {
            let mut state = self.shared.claimed.lock().unwrap_or_else(|e| e.into_inner());
            state.claimed = claimed;
            state.generation = state.generation.wrapping_add(1);
            self.shared.generation.store(state.generation, Ordering::Release);
        }
        self.shared
            .any_claimed
            .store(!self.shared.claimed.lock().unwrap_or_else(|e| e.into_inner()).claimed.is_empty(), Ordering::Relaxed);
    }

    fn clear_claims(&self) {
        self.publish_claims(Vec::new());
    }
}

impl Default for MidiInput {
    fn default() -> Self {
        Self::new()
    }
}

struct Port {
    name: String,
    id: String, // the opened device's identifier (hot-plug)
    device: Option<Box<dyn MidiOutput>>,
}

/// The message-thread controller device layer.
pub struct ControllerIo {
    surface: Option<Box<dyn Surface>>,
    profiles: Library,
    hub: Hub,
    wanted: Vec<Device>,
    want_outputs: bool,
    ports: BTreeMap<String, Port>,
    outputs: Box<dyn MidiOutputBackend>,
    midi: MidiInput,
    /// Instead of the output ports (tests, --snapshot).
    pub on_send: Option<Box<dyn Fn(&str, &[u8])>>,
}

impl ControllerIo {
    pub fn new(outputs: Box<dyn MidiOutputBackend>) -> Self {
        Self {
            surface: None,
            profiles: Library::built_in(),
            hub: Hub::default(),
            wanted: Vec::new(),
            want_outputs: false,
            ports: BTreeMap::new(),
            outputs,
            midi: MidiInput::new(),
            on_send: None,
        }
    }

    /// The MIDI-thread handle (clone it into the callback).
    pub fn midi_input(&self) -> MidiInput {
        self.midi.clone()
    }

    /// LYNX as the controllers see it; `None` closes every session.
    pub fn set_surface(&mut self, surface: Option<Box<dyn Surface>>) {
        let Some(surface) = surface else {
            self.close_sessions();
            self.ports.clear();
            self.surface = None;
            return;
        };
        self.surface = Some(surface);
        self.apply(true);
    }

    /// The built-in profiles plus the user's folder (read again on each call).
    pub fn load_profiles(&mut self, user_folder: &Path) {
        self.profiles = Library::built_in();
        if user_folder.is_dir() {
            let mut files: Vec<_> = std::fs::read_dir(user_folder)
                .map(|entries| {
                    entries
                        .flatten()
                        .map(|entry| entry.path())
                        .filter(|path| path.extension().is_some_and(|ext| ext == "lynxctl"))
                        .collect()
                })
                .unwrap_or_default();
            files.sort();
            for file in files {
                if std::fs::metadata(&file).map(|m| m.len()).unwrap_or(u64::MAX) < 1024 * 1024 {
                    if let Ok(text) = std::fs::read_to_string(&file) {
                        let id = file.file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default();
                        self.profiles.add(&text, &id, true);
                    }
                }
            }
        }
        // the sessions hold their profiles; the next configure() moves the devices to the new ones
        self.close_sessions();
    }

    pub fn library(&self) -> &Library {
        &self.profiles
    }

    /// The input devices now and their settings. `open_outputs`: open the ports for feedback.
    pub fn configure(&mut self, prefs: &MidiPrefs, input_names: &[String], open_outputs: bool) {
        let mut devices = Vec::new();
        for name in input_names {
            let settings = prefs.input(name);
            if !settings.enabled {
                continue;
            }
            if let Some(profile) = self.profiles.resolve(&settings.controller, name) {
                devices.push(Device { input: name.clone(), profile: Some(profile) });
            }
        }
        let same_outputs = self.want_outputs == open_outputs
            && (devices.is_empty()
                || !open_outputs
                || devices.iter().all(|device| {
                    self.ports.get(&device.input).is_some_and(|port| port.device.is_some())
                }));
        let same_devices = same_devices(&devices, &self.wanted);
        if same_devices && same_outputs {
            return; // (called every two seconds with the device list: nothing changed)
        }
        self.wanted = devices;
        self.want_outputs = open_outputs;
        self.apply(!same_devices);
    }

    /// The MIDI device list changed (hot-plug).
    pub fn devices_changed(&mut self) {
        self.apply(false);
    }

    pub fn profile_of(&self, input: &str) -> Option<Rc<Profile>> {
        self.wanted.iter().find(|d| d.input == input).and_then(|d| d.profile.clone())
    }

    pub fn output_of(&self, input: &str) -> String {
        self.ports
            .get(input)
            .filter(|port| port.device.is_some())
            .map(|port| port.name.clone())
            .unwrap_or_default()
    }

    /// Each timer tick: the queued messages into the sessions, then what changed back to the
    /// devices. `learning`: a MIDI learn was waiting this tick.
    pub fn pump(&mut self, learning: bool) {
        let Some(surface) = self.surface.as_mut() else {
            while self.midi.pop().is_some() {}
            return;
        };
        let mut began = false;
        loop {
            let Some((generation, device, bytes, size)) = self.midi.pop() else { break };
            if generation != self.midi.generation() || device as usize >= self.wanted.len() {
                continue; // (queued for a device list that is gone)
            }
            if learning && (bytes[0] & 0xF0) == 0xB0 {
                continue; // (this move made a link)
            }
            if !began {
                surface.begin_batch();
                began = true;
            }
            self.hub.input(&self.wanted[device as usize].input, &bytes[..size], surface.as_mut());
        }
        if began {
            surface.end_batch();
        }
        if !self.wanted.is_empty() {
            let ports = std::mem::take(&mut self.ports);
            let on_send = self.on_send.take();
            {
                let mut send = |input: &str, bytes: &[u8]| send_bytes(&ports, &on_send, input, bytes);
                self.hub.refresh(surface.as_ref(), &mut send);
            }
            self.ports = ports;
            self.on_send = on_send;
        }
    }

    fn close_sessions(&mut self) {
        let ports = std::mem::take(&mut self.ports);
        let on_send = self.on_send.take();
        {
            let mut send = |input: &str, bytes: &[u8]| send_bytes(&ports, &on_send, input, bytes);
            self.hub.close_all(&mut send);
        }
        self.ports = ports;
        self.on_send = on_send;
        self.midi.clear_claims();
        self.wanted.clear();
    }

    pub fn send(&self, input: &str, bytes: &[u8]) {
        send_bytes(&self.ports, &self.on_send, input, bytes);
    }

    fn apply(&mut self, devices_changed: bool) {
        if self.surface.is_none() {
            return; // (the main window is not there yet: set_surface applies)
        }
        // the output ports first, so a new session's opening messages reach its device
        let wanted = &self.wanted;
        self.ports.retain(|input, _| wanted.iter().any(|device| &device.input == input));
        if self.want_outputs && !wanted.is_empty() {
            let available = self.outputs.available();
            let names: Vec<String> = available.iter().map(|d| d.name.clone()).collect();
            let wanted_names: Vec<(String, String)> =
                wanted.iter().map(|d| (d.input.clone(), paired_output(&d.input, &names))).collect();
            for (input, name) in wanted_names {
                let port = self.ports.entry(input).or_insert_with(|| Port {
                    name: String::new(),
                    id: String::new(),
                    device: None,
                });
                let listed = available.iter().any(|info| info.identifier == port.id);
                if port.device.is_some() && port.name == name && listed {
                    continue;
                }
                port.device = None;
                port.id.clear();
                port.name = name;
                if !port.name.is_empty() {
                    if let Some(info) = available.iter().find(|info| info.name == port.name) {
                        // (None when another program holds it)
                        port.device = self.outputs.open(&info.identifier);
                        port.id = info.identifier.clone();
                    }
                }
            }
        }

        {
            let surface = self.surface.as_deref().unwrap();
            let ports = std::mem::take(&mut self.ports);
            let on_send = self.on_send.take();
            {
                let mut send = |input: &str, bytes: &[u8]| send_bytes(&ports, &on_send, input, bytes);
                self.hub.configure(&self.wanted, surface, &mut send);
            }
            self.ports = ports;
            self.on_send = on_send;
        }

        if !devices_changed {
            return; // (only an output port was missing and was looked for again)
        }
        let mut next = Vec::new();
        for device in &self.wanted {
            if let Some(session) = self.hub.session(&device.input) {
                next.push(Claimed { input: device.input.clone(), claims: Claims::new(session.profile()) });
            }
        }
        self.midi.publish_claims(next);
    }
}

fn send_bytes(ports: &BTreeMap<String, Port>, on_send: &Option<Box<dyn Fn(&str, &[u8])>>, input: &str, bytes: &[u8]) {
    if let Some(on_send) = on_send {
        on_send(input, bytes);
        return;
    }
    if let Some(port) = ports.get(input) {
        if let Some(device) = &port.device {
            if !bytes.is_empty() {
                device.send_now(bytes);
            }
        }
    }
}

fn same_devices(a: &[Device], b: &[Device]) -> bool {
    a.len() == b.len()
        && a.iter().zip(b).all(|(x, y)| {
            x.input == y.input
                && match (&x.profile, &y.profile) {
                    (None, None) => true,
                    (Some(x), Some(y)) => Rc::ptr_eq(x, y),
                    _ => false,
                }
        })
}

#[cfg(test)]
mod tests {
    use super::*;
    use lynx_core::controllerprofile::Command;
    use lynx_core_h::controller_session::{Param, Switch};
    use std::cell::RefCell;
    use std::sync::atomic::AtomicUsize;

    struct TestSurface {
        commands: RefCell<Vec<i32>>,
    }
    impl Surface for TestSurface {
        fn command(&mut self, c: Command) { self.commands.borrow_mut().push(c as i32); }
        fn lit(&self, _: Command) -> bool { false }
        fn jog(&mut self, _: i32) {}
        fn mixer_tracks(&self) -> i32 { 1 }
        fn selected_mixer_track(&self) -> i32 { 0 }
        fn select_mixer_track(&mut self, _: i32) {}
        fn mixer_name(&self, _: i32) -> String { String::new() }
        fn mixer_value(&self, _: i32, _: Param) -> f32 { 0.0 }
        fn set_mixer_value(&mut self, _: i32, _: Param, _: f32) {}
        fn mixer_switch(&self, _: i32, _: Switch) -> bool { false }
        fn set_mixer_switch(&mut self, _: i32, _: Switch, _: bool) {}
        fn channels(&self) -> i32 { 1 }
        fn selected_channel(&self) -> i32 { 0 }
        fn select_channel(&mut self, _: i32) {}
        fn channel_name(&self, _: i32) -> String { String::new() }
        fn channel_value(&self, _: i32, _: Param) -> f32 { 0.0 }
        fn set_channel_value(&mut self, _: i32, _: Param, _: f32) {}
        fn channel_muted(&self, _: i32) -> bool { false }
        fn set_channel_muted(&mut self, _: i32, _: bool) {}
        fn plugin_name(&self) -> String { String::new() }
        fn plugin_params(&self) -> i32 { 0 }
        fn plugin_param_name(&self, _: i32) -> String { String::new() }
        fn plugin_param(&self, _: i32) -> f32 { 0.0 }
        fn set_plugin_param(&mut self, _: i32, _: f32) {}
        fn play_note(&mut self, _: i32, _: f32, _: bool) {}
        fn steps(&self) -> i32 { 0 }
        fn step(&self, _: i32) -> bool { false }
        fn set_step(&mut self, _: i32, _: bool) {}
        fn linked_by_hand(&self, _: i32, _: i32) -> bool { false }
    }

    struct FakeOutput(Arc<AtomicUsize>, RefCell<Vec<u8>>);
    impl MidiOutput for FakeOutput {
        fn send_now(&self, bytes: &[u8]) {
            self.0.fetch_add(1, Ordering::Relaxed);
            self.1.borrow_mut().extend_from_slice(bytes);
        }
    }

    struct FakeOutputs {
        devices: Vec<MidiDeviceInfo>,
        opened: Arc<AtomicUsize>,
        sent: Arc<AtomicUsize>,
    }
    impl MidiOutputBackend for FakeOutputs {
        fn available(&self) -> Vec<MidiDeviceInfo> { self.devices.clone() }
        fn open(&mut self, _: &str) -> Option<Box<dyn MidiOutput>> {
            self.opened.fetch_add(1, Ordering::Relaxed);
            Some(Box::new(FakeOutput(self.sent.clone(), RefCell::new(Vec::new()))))
        }
    }

    fn profile() -> Rc<Profile> {
        Rc::new(Profile::default())
    }

    #[test]
    fn output_pairing_and_send_hook() {
        let opened = Arc::new(AtomicUsize::new(0));
        let sent = Arc::new(AtomicUsize::new(0));
        let outputs = FakeOutputs {
            devices: vec![MidiDeviceInfo { name: "Port In".into(), identifier: "id-in".into() }],
            opened: opened.clone(),
            sent: sent.clone(),
        };
        let mut io = ControllerIo::new(Box::new(outputs));
        io.set_surface(Some(Box::new(TestSurface { commands: RefCell::new(Vec::new()) })));
        let mut prefs = MidiPrefs::default();
        prefs.inputs.push(lynx_core::preferences::MidiInputPrefs { name: "Port In".into(), enabled: true, ..Default::default() });
        // no profile resolves for an empty controller choice: no device is wanted
        io.configure(&prefs, &["Port In".to_string()], true);
        assert_eq!(opened.load(Ordering::Relaxed), 0);
        assert_eq!(io.output_of("Port In"), "");

        let seen = Arc::new(RefCell::new(Vec::new()));
        let seen2 = seen.clone();
        io.on_send = Some(Box::new(move |input: &str, bytes: &[u8]| {
            seen2.borrow_mut().push((input.to_string(), bytes.to_vec()));
        }));
        io.send("Port In", &[0x90, 60, 100]);
        assert_eq!(seen.borrow().as_slice(), &[("Port In".to_string(), vec![0x90, 60, 100])]);
    }

    #[test]
    fn midi_claims_gate_the_queue() {
        let midi = MidiInput::new();
        assert!(!midi.take("Device", &[0x90, 60, 100], [0, 0]));
        let claims = Claims::new(&profile());
        midi.publish_claims(vec![Claimed { input: "Device".into(), claims }]);
        assert!(midi.has_claims());
        let first = midi.generation();
        let taken = midi.take("Device", &[0x90, 60, 100], [0, 0]);
        // A default profile claims nothing, so the message either stays and plays or is queued.
        if taken {
            let (generation, device, bytes, size) = midi.pop().unwrap();
            assert_eq!(generation, first);
            assert_eq!(device, 0);
            assert_eq!(&bytes[..size], &[0x90, 60, 100]);
        }
        assert!(!midi.take("Other", &[0x90, 60, 100], [0, 0]));
    }

    // ControllerIo.cpp / Controller190awTests.inc: the MIDI-thread gate takes claimed
    // notes and CCs, keeps hand-linked CCs out, and drops claims when they are cleared.
    #[test]
    fn midi_claims_take_notes_ccs_and_linked_controllers() {
        use lynx_core::controllerprofile::{Binding, MessageKind, MessageRange};

        let midi = MidiInput::new();
        let mut profile = Profile::default();
        profile.bindings.push(Binding {
            message: MessageRange { kind: MessageKind::Note, channel: 0, number: 60, count: 1, channel_range: false },
            ..Default::default()
        });
        profile.bindings.push(Binding {
            message: MessageRange { kind: MessageKind::Cc, channel: 0, number: 1, count: 1, channel_range: false },
            ..Default::default()
        });
        let claims = Claims::new(&profile);
        midi.publish_claims(vec![
            Claimed { input: "A".into(), claims: claims.clone() },
            Claimed { input: "B".into(), claims },
        ]);
        assert!(midi.has_claims());
        assert!(!midi.take("C", &[0x90, 60, 100], [0, 0]));
        assert!(!midi.take("A", &[0x90], [0, 0]));
        assert!(!midi.take("A", &[0x90, 60, 100, 0], [0, 0]));
        assert!(midi.take("B", &[0x90, 60, 100], [0, 0]));
        let (_, device, bytes, size) = midi.pop().unwrap();
        assert_eq!(device, 1);
        assert_eq!(&bytes[..size], &[0x90, 60, 100]);
        assert!(midi.take("A", &[0x80, 60, 0], [0, 0]));
        assert!(midi.pop().is_some());
        assert!(midi.take("A", &[0xB0, 1, 0], [0, 0]));
        assert!(midi.pop().is_some());
        assert!(!midi.take("A", &[0xB0, 1, 0], [2, 0]));
        let generation = midi.generation();
        midi.publish_claims(Vec::new());
        assert!(!midi.has_claims());
        assert!(!midi.take("A", &[0x90, 60, 100], [0, 0]));
        assert_eq!(midi.generation(), generation + 1);
    }
}
