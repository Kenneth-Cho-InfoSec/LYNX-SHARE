//! The whole child life over a named pipe: the parent creates the pipe the command line carries, the
//! child thread opens it and runs `run_plugin_worker` - `lynx-bridge`'s `Worker` dispatch over the
//! `AudioPluginInstance` adapter (`open` prepares the plugin and applies/captures its state,
//! `getState` / `setState`, `showEditor` / `hideEditor` drive the editor widget behind a fake
//! `EditorHost`), framed as JUCE frames it. The same calls run on Unix FIFOs, macOS FIFOs and
//! Windows named pipes; only the transport under `PipeChannel` differs.

use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use lynx_bridge::audio::{AudioBuffer, TimedParam};
use lynx_bridge::base64;
use lynx_bridge::child::ParamInfo;
use lynx_bridge::editor::EditorHost;
use lynx_bridge::message::Message;
use lynx_bridge::plugin::PluginDescription;
use lynx_bridge::plugin_host::{
    AudioPluginInstance, BusLayout, PluginEditor, PluginFormat, PluginHost, PluginHostAdapter,
};
use lynx_bridge::remote::ChannelSet;
use lynx_bridge::shared::{Midi, PositionInfo};
use lynx_bridge_b::host::{EditorWidgetHost, run_plugin_worker};
use lynx_bridge_b::pipe::PipeChannel;
use lynx_bridge_b::worker::WorkerExit;

type Log = Arc<Mutex<Vec<String>>>;

fn logged(log: &Log) -> Vec<String> {
    log.lock().unwrap().clone()
}

fn wait_for(log: &Log, want: &str) -> bool {
    let deadline = Instant::now() + Duration::from_secs(5);
    while Instant::now() < deadline {
        if logged(log).iter().any(|entry| entry == want) {
            return true;
        }
        std::thread::sleep(Duration::from_millis(5));
    }
    false
}

#[derive(Default)]
struct FakeEditor {
    visible: bool,
}

impl PluginEditor for FakeEditor {
    fn size(&self) -> (i32, i32) {
        (380, 96)
    }
    fn set_size(&mut self, _width: i32, _height: i32) {}
    fn set_visible(&mut self, visible: bool) {
        self.visible = visible;
    }
    fn is_visible(&self) -> bool {
        self.visible
    }
}

struct FakeInstance {
    state: Vec<u8>,
    layout: BusLayout,
    log: Log,
}

impl AudioPluginInstance for FakeInstance {
    fn prepare_to_play(&mut self, sample_rate: f64, block_size: i32) {
        self.log.lock().unwrap().push(format!("prepare {sample_rate} {block_size}"));
    }
    fn release_resources(&mut self) {}
    fn process_block(&mut self, _audio: &mut AudioBuffer<'_>, _midi: &mut Vec<Midi>, _timed: &[TimedParam]) {}
    fn get_state_information(&self) -> Vec<u8> {
        self.state.clone()
    }
    fn set_state_information(&mut self, data: &[u8]) {
        self.state = data.to_vec();
    }
    fn get_latency_samples(&self) -> i32 {
        64
    }
    fn set_latency_samples(&mut self, _samples: i32) {}
    fn get_tail_length_seconds(&self) -> f64 {
        1.5
    }
    fn accepts_midi(&self) -> bool {
        true
    }
    fn produces_midi(&self) -> bool {
        false
    }
    fn total_num_input_channels(&self) -> i32 {
        2
    }
    fn total_num_output_channels(&self) -> i32 {
        2
    }
    fn parameter_count(&self) -> usize {
        1
    }
    fn parameter_info(&self, index: usize) -> Option<ParamInfo> {
        (index == 0).then(|| ParamInfo { name: "Gain".into(), default: 0.5, value: 0.75, id: "gain".into(), ..Default::default() })
    }
    fn set_parameter(&mut self, _index: usize, _value: f32) {}
    fn has_editor(&self) -> bool {
        true
    }
    fn create_editor(&mut self) -> Option<Box<dyn PluginEditor>> {
        Some(Box::new(FakeEditor::default()))
    }
    fn buses_layout(&self) -> BusLayout {
        self.layout.clone()
    }
    fn set_buses_layout(&mut self, layout: &BusLayout) -> bool {
        self.layout = layout.clone();
        true
    }
    fn is_buses_layout_supported(&self, _layout: &BusLayout) -> bool {
        true
    }
    fn enable_all_buses(&mut self) {}
    fn set_non_realtime(&mut self, _offline: bool) {}
    fn reset(&mut self) {}
    fn set_play_head(&mut self, _position: Option<&PositionInfo>) {}
}

struct FakeFormat {
    log: Log,
}

impl PluginFormat for FakeFormat {
    fn name(&self) -> &str {
        "Fake"
    }
    fn find_all_types_for_file(&self, _file: &str, _found: &mut Vec<PluginDescription>) {}
    fn create_plugin_instance(
        &self,
        _description: &PluginDescription,
        _sample_rate: f64,
        _block_size: i32,
    ) -> Result<Box<dyn AudioPluginInstance>, String> {
        Ok(Box::new(FakeInstance {
            state: b"saved".to_vec(),
            layout: BusLayout { inputs: vec![ChannelSet::canonical(2)], outputs: vec![ChannelSet::canonical(2)] },
            log: Arc::clone(&self.log),
        }))
    }
}

/// The OS window, faked: records every call the editor widget makes.
struct RecordingHost {
    log: Log,
}

impl EditorHost for RecordingHost {
    fn create_window(&mut self, title: &str, size: (i32, i32)) -> bool {
        self.log.lock().unwrap().push(format!("create {title} {}x{}", size.0, size.1));
        true
    }
    fn set_owner(&mut self, owner: i64) -> bool {
        self.log.lock().unwrap().push(format!("owner {owner}"));
        true
    }
    fn set_scaling(&mut self, dpi_aware: bool, scale_dimensions: bool) {
        self.log.lock().unwrap().push(format!("scaling {dpi_aware} {scale_dimensions}"));
    }
    fn set_always_on_top(&mut self, on_top: bool) {
        self.log.lock().unwrap().push(format!("on_top {on_top}"));
    }
    fn set_visible(&mut self, visible: bool) {
        self.log.lock().unwrap().push(format!("visible {visible}"));
    }
    fn to_front(&mut self) {
        self.log.lock().unwrap().push("front".to_owned());
    }
    fn close(&mut self) {
        self.log.lock().unwrap().push("close".to_owned());
    }
    fn window_visible(&self) -> bool {
        false
    }
    fn window_size(&self) -> (i32, i32) {
        (0, 0)
    }
}

fn unique_pipe_name() -> String {
    static NEXT: AtomicU32 = AtomicU32::new(0);
    format!("lynx-bridge-worker-test-{}-{}", std::process::id(), NEXT.fetch_add(1, Ordering::Relaxed))
}

fn description() -> PluginDescription {
    PluginDescription {
        name: "Synth".into(),
        plugin_format_name: "Fake".into(),
        file_or_identifier: "/plugins/fake.dll".into(),
        unique_id: 7,
        ..Default::default()
    }
}

/// Parent end already created; the child thread opens its end and runs the worker until it ends.
fn spawn_worker(name: &str, instance_log: Log, window_log: Log) -> std::thread::JoinHandle<WorkerExit> {
    let name = name.to_owned();
    std::thread::spawn(move || {
        let mut channel = PipeChannel::open_named(&name).unwrap();
        let mut host = PluginHost::new();
        host.add_format(Box::new(FakeFormat { log: instance_log }));
        let recorded = window_log;
        let widget_host = EditorWidgetHost::new(PluginHostAdapter::new(host), move || {
            Box::new(RecordingHost { log: Arc::clone(&recorded) }) as Box<dyn EditorHost>
        });
        run_plugin_worker(&mut channel, widget_host)
    })
}

fn send(parent: &mut PipeChannel, message: &Message) {
    assert!(parent.send_message(&message.encode()));
}

fn receive(parent: &mut PipeChannel) -> Message {
    Message::decode(&parent.receive_timeout(5000).unwrap()).unwrap()
}

#[test]
fn a_plugin_lives_over_the_named_pipe() {
    let name = unique_pipe_name();
    let mut parent = PipeChannel::create_named(&name).unwrap();
    let instance_log: Log = Arc::new(Mutex::new(Vec::new()));
    let window_log: Log = Arc::new(Mutex::new(Vec::new()));
    let child = spawn_worker(&name, Arc::clone(&instance_log), Arc::clone(&window_log));

    // open: the adapter creates the instance, prepares it (stereo, no side input, rate/block) and
    // applies the saved state; the reply carries the captured state and the parameter list
    let open = Message::new("open")
        .with("slot", 0)
        .with("seq", 7)
        .with("shm", "")
        .with("description", description().to_xml_string())
        .with("sampleRate", 48000.0)
        .with("blockSize", 512)
        .with("state", base64::encode(b"restored"));
    send(&mut parent, &open);
    let opened = receive(&mut parent);
    assert_eq!(opened.kind, "opened");
    assert_eq!(opened.get_int("seq"), Some(7));
    assert_eq!(opened.get_bool("ok"), Some(true));
    assert_eq!(opened.get_int("ins"), Some(2));
    assert_eq!(opened.get_int("outs"), Some(2));
    assert_eq!(opened.get_bool("midiIn"), Some(true));
    assert_eq!(opened.get_bool("editor"), Some(true));
    assert_eq!(opened.get_int("latency"), Some(64));
    assert_eq!(opened.get_f64("tail"), Some(1.5));
    assert_eq!(opened.get_str("state"), Some(base64::encode(b"restored").as_str()));
    let params = opened.child_with_name("params").unwrap();
    assert_eq!(params.children().len(), 1);
    assert_eq!(params.children()[0].get_str("name"), Some("Gain"));
    assert_eq!(params.children()[0].get_str("id"), Some("gain"));
    assert!(logged(&instance_log).contains(&"prepare 48000 512".to_owned()));

    // setState then getState: the state round-trips through the adapter as base64
    send(&mut parent, &Message::new("setState").with("slot", 0).with("seq", 2).with("state", base64::encode(b"new")));
    let ok = receive(&mut parent);
    assert_eq!(ok.kind, "ok");
    assert_eq!(ok.get_int("seq"), Some(2));
    send(&mut parent, &Message::new("getState").with("slot", 0).with("seq", 3));
    let state = receive(&mut parent);
    assert_eq!(state.kind, "state");
    assert_eq!(state.get_int("seq"), Some(3));
    assert_eq!(state.get_str("state"), Some(base64::encode(b"new").as_str()));

    // showEditor / hideEditor: the widget owns the window above the parent and raises it
    send(&mut parent, &Message::new("showEditor").with("slot", 0).with("owner", 99).with("dpiAware", false).with("scaleDims", true));
    assert!(wait_for(&window_log, "create Synth 380x96"), "{:?}", logged(&window_log));
    assert!(wait_for(&window_log, "owner 99"), "{:?}", logged(&window_log));
    assert!(logged(&window_log).contains(&"on_top false".to_owned()));
    send(&mut parent, &Message::new("hideEditor").with("slot", 0));
    assert!(wait_for(&window_log, "visible false"), "{:?}", logged(&window_log));

    // the parent goes: the child sees the connection lost and its thread ends
    drop(parent);
    assert_eq!(child.join().unwrap(), WorkerExit::ConnectionLost);
}

#[test]
fn a_crash_over_the_named_pipe_ends_the_worker_as_a_crash() {
    let name = unique_pipe_name();
    let mut parent = PipeChannel::create_named(&name).unwrap();
    let child = spawn_worker(&name, Arc::new(Mutex::new(Vec::new())), Arc::new(Mutex::new(Vec::new())));
    send(&mut parent, &Message::new("crash"));
    assert_eq!(child.join().unwrap(), WorkerExit::Crash);
}
