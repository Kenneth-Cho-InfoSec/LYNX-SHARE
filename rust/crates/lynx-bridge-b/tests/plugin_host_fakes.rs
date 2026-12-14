//! The plugin-host adapter and state capture with fakes: a fake `PluginFormat` / `AudioPluginInstance` /
//! `PluginEditor` drive `lynx-bridge`'s `plugin_host` (formats, scanning, `prepare_plugin`, state) and
//! `PluginHostAdapter` (the child's `SandboxHost`), and the editor widget drives its `EditorHost`.

use std::sync::{Arc, Mutex};

use lynx_bridge::audio::{AudioBuffer, TimedParam};
use lynx_bridge::base64;
use lynx_bridge::child::{OpenRequest, ParamInfo, SandboxHost};
use lynx_bridge::editor::{EditorHost, EditorWidget, FakeEditorHost};
use lynx_bridge::plugin::PluginDescription;
use lynx_bridge::plugin_host::{
    AudioPluginInstance, BusLayout, PluginEditor, PluginFormat, PluginHost, PluginHostAdapter, open_message,
};
use lynx_bridge::remote::ChannelSet;
use lynx_bridge::shared::{Midi, PositionInfo};

/// What the fake instance was asked to do (a trait object's fields are not reachable from the test).
type Log = Arc<Mutex<Vec<String>>>;

fn logged(log: &Log) -> Vec<String> {
    log.lock().unwrap().clone()
}

#[derive(Default)]
struct FakeEditor {
    visible: bool,
    size: (i32, i32),
}

impl PluginEditor for FakeEditor {
    fn size(&self) -> (i32, i32) {
        self.size
    }
    fn set_size(&mut self, width: i32, height: i32) {
        self.size = (width, height);
    }
    fn set_visible(&mut self, visible: bool) {
        self.visible = visible;
    }
    fn is_visible(&self) -> bool {
        self.visible
    }
    fn set_transient_for(&mut self, _owner: i64) -> bool {
        true // this fake's platform owns the window above its owner (as X11 does)
    }
}

struct FakeInstance {
    log: Log,
    state: Vec<u8>,
    layout: BusLayout,
    side_input_supported: bool,
    params: Vec<ParamInfo>,
    has_editor: bool,
}

impl FakeInstance {
    fn new(log: Log, layout: BusLayout, side_input_supported: bool) -> Self {
        Self {
            log,
            state: b"saved".to_vec(),
            layout,
            side_input_supported,
            params: vec![
                ParamInfo { name: "Gain".into(), label: "dB".into(), default: 0.5, value: 0.75, steps: 0, discrete: false, id: "gain".into() },
                ParamInfo { name: "Mode".into(), steps: 2, discrete: true, id: "mode".into(), ..Default::default() },
            ],
            has_editor: true,
        }
    }

    fn note(&self, what: impl Into<String>) {
        self.log.lock().unwrap().push(what.into());
    }
}

impl AudioPluginInstance for FakeInstance {
    fn prepare_to_play(&mut self, sample_rate: f64, block_size: i32) {
        self.note(format!("prepare {sample_rate} {block_size}"));
    }
    fn release_resources(&mut self) {}
    fn process_block(&mut self, _audio: &mut AudioBuffer<'_>, _midi: &mut Vec<Midi>, _timed: &[TimedParam]) {}
    fn get_state_information(&self) -> Vec<u8> {
        self.state.clone()
    }
    fn set_state_information(&mut self, data: &[u8]) {
        self.state = data.to_vec();
        self.note(format!("set_state {}", String::from_utf8_lossy(data)));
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
        self.layout.inputs.iter().map(|c| c.channels as i32).sum()
    }
    fn total_num_output_channels(&self) -> i32 {
        self.layout.outputs.iter().map(|c| c.channels as i32).sum()
    }
    fn parameter_count(&self) -> usize {
        self.params.len()
    }
    fn parameter_info(&self, index: usize) -> Option<ParamInfo> {
        self.params.get(index).cloned()
    }
    fn set_parameter(&mut self, index: usize, value: f32) {
        self.note(format!("parameter {index} {value}"));
    }
    fn has_editor(&self) -> bool {
        self.has_editor
    }
    fn create_editor(&mut self) -> Option<Box<dyn PluginEditor>> {
        self.note("create_editor");
        self.has_editor.then(|| Box::new(FakeEditor { visible: false, size: (380, 96) }) as Box<dyn PluginEditor>)
    }
    fn buses_layout(&self) -> BusLayout {
        self.layout.clone()
    }
    fn set_buses_layout(&mut self, layout: &BusLayout) -> bool {
        if !self.is_buses_layout_supported(layout) {
            return false;
        }
        self.layout = layout.clone();
        true
    }
    fn is_buses_layout_supported(&self, layout: &BusLayout) -> bool {
        // only the side-input question is modelled here
        if layout.inputs.iter().skip(1).any(|input| input.channels == 0) { self.side_input_supported } else { true }
    }
    fn enable_all_buses(&mut self) {
        self.note("enable_all");
    }
    fn set_non_realtime(&mut self, offline: bool) {
        self.note(format!("non_realtime {offline}"));
    }
    fn reset(&mut self) {
        self.note("reset");
    }
    fn set_play_head(&mut self, position: Option<&PositionInfo>) {
        self.note(format!("play_head {}", position.is_some()));
    }
}

struct FakeFormat {
    name: &'static str,
    types: Vec<PluginDescription>,
    fail: bool,
    layout: BusLayout,
    side_input_supported: bool,
    log: Log,
}

impl PluginFormat for FakeFormat {
    fn name(&self) -> &str {
        self.name
    }
    fn find_all_types_for_file(&self, file: &str, found: &mut Vec<PluginDescription>) {
        for description in &self.types {
            if description.file_or_identifier == file {
                found.push(description.clone());
            }
        }
    }
    fn create_plugin_instance(
        &self,
        _description: &PluginDescription,
        _sample_rate: f64,
        _block_size: i32,
    ) -> Result<Box<dyn AudioPluginInstance>, String> {
        if self.fail {
            return Err("cannot load the module".to_owned());
        }
        Ok(Box::new(FakeInstance::new(Arc::clone(&self.log), self.layout.clone(), self.side_input_supported)))
    }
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

fn stereo_layout() -> BusLayout {
    BusLayout { inputs: vec![ChannelSet::canonical(2)], outputs: vec![ChannelSet::canonical(2)] }
}

fn fake_host(layout: BusLayout, side_input_supported: bool, fail: bool) -> (PluginHost, Log) {
    let log: Log = Arc::new(Mutex::new(Vec::new()));
    let mut host = PluginHost::new();
    host.add_format(Box::new(FakeFormat {
        name: "Fake",
        types: vec![description()],
        fail,
        layout,
        side_input_supported,
        log: Arc::clone(&log),
    }));
    (host, log)
}

fn open_request(message: &lynx_bridge::message::Message) -> OpenRequest<'_> {
    OpenRequest {
        shm: message.get_str("shm").unwrap(),
        description: message.get_str("description").unwrap(),
        sample_rate: message.get_f64("sampleRate").unwrap(),
        block_size: message.get_int("blockSize").unwrap() as i32,
        state: message.get_str("state").unwrap(),
    }
}

fn open_error(adapter: &mut PluginHostAdapter, request: OpenRequest<'_>) -> String {
    match adapter.open(request) {
        Err(why) => why,
        Ok(_) => panic!("the plugin opened"),
    }
}

#[test]
fn formats_describe_and_create_plugins_by_name() {
    let (host, _) = fake_host(stereo_layout(), true, false);
    let manager = host.formats();
    assert!(manager.format("Fake").is_some());
    assert!(manager.format("VST3").is_none());
    let instance = manager.create_plugin_instance(&description(), 48_000.0, 512).unwrap();
    assert_eq!(instance.total_num_output_channels(), 2);
    let missing = manager.create_plugin_instance(
        &PluginDescription { plugin_format_name: "VST3".into(), ..Default::default() },
        48_000.0,
        512,
    );
    assert!(matches!(missing, Err(ref why) if why == "no plugin format named VST3"));
}

#[test]
fn a_module_is_described_once_and_the_scan_round_trips() {
    let (mut host, _) = fake_host(stereo_layout(), true, false);
    assert_eq!(host.add_plugin_file("/plugins/fake.dll"), 1);
    assert_eq!(host.add_plugin_file("/plugins/fake.dll"), 0); // already known
    assert_eq!(host.add_plugin_file("/plugins/other.dll"), 0); // the format knows nothing there
    assert_eq!(host.known_types().len(), 1);
    assert_eq!(host.scan_one_file("Fake", "/plugins/fake.dll").len(), 1);
    let xml = host.scan_one_xml("Fake", "/plugins/fake.dll");
    let parsed = lynx_bridge::plugin::parse_scan_result(&xml).unwrap();
    assert_eq!(parsed.len(), 1);
    assert_eq!(parsed[0].name, "Synth");
    assert_eq!(parsed[0].plugin_format_name, "Fake");
}

#[test]
fn prepare_plugin_follows_the_bridge_rules() {
    let log: Log = Arc::new(Mutex::new(Vec::new()));
    let mut layout = stereo_layout();
    layout.inputs.push(ChannelSet::canonical(2)); // a side input
    layout.outputs.push(ChannelSet::canonical(1));
    let mut instance = FakeInstance::new(Arc::clone(&log), layout, true);
    PluginHost::prepare_plugin(&mut instance, 44_100.0, 256);
    assert_eq!(instance.layout.outputs[0], ChannelSet::canonical(2)); // the first output is stereo
    assert_eq!(instance.layout.inputs[0], ChannelSet::canonical(2));
    assert_eq!(instance.layout.inputs[1], ChannelSet::canonical(0)); // no side input
    assert_eq!(logged(&log), ["enable_all", "prepare 44100 256"]);

    // a plugin that only takes the full layout keeps it
    let log: Log = Arc::new(Mutex::new(Vec::new()));
    let mut layout = stereo_layout();
    layout.inputs.push(ChannelSet::canonical(2));
    let mut instance = FakeInstance::new(log, layout, false);
    PluginHost::prepare_plugin(&mut instance, 44_100.0, 256);
    assert_eq!(instance.layout.inputs[1], ChannelSet::canonical(2));
}

#[test]
fn the_state_is_captured_as_base64() {
    let instance = FakeInstance::new(Arc::default(), stereo_layout(), true);
    assert_eq!(PluginHost::capture_plugin_state(&instance), base64::encode(b"saved"));
    assert_eq!(base64::decode(&PluginHost::capture_plugin_state(&instance)).unwrap(), b"saved");
}

#[test]
fn the_adapter_opens_captures_and_edits_a_plugin() {
    let (host, log) = fake_host(stereo_layout(), true, false);
    let mut adapter = PluginHostAdapter::new(host);
    let state = base64::encode(b"saved");
    let message = open_message(&description(), "", 48_000.0, 4096, &state);
    let (mut plugin, opened) = adapter.open(open_request(&message)).unwrap();
    assert_eq!(opened.ins, 2);
    assert_eq!(opened.outs, 2);
    assert!(opened.midi_in);
    assert!(!opened.midi_out);
    assert!(opened.editor);
    assert_eq!(opened.tail, 1.5);
    assert_eq!(opened.latency, 64);
    assert_eq!(opened.pid, std::process::id() as i32);
    assert_eq!(opened.state, base64::encode(b"saved"));
    assert_eq!(opened.params.len(), 2);
    assert_eq!(opened.params[0].id, "gain");
    assert_eq!(logged(&log), ["play_head false", "enable_all", "prepare 48000 4096", "set_state saved"]);

    assert_eq!(adapter.capture_state(&plugin), base64::encode(b"saved"));
    adapter.set_state(&mut plugin, &base64::encode(b"new"));
    assert!(logged(&log).contains(&"set_state new".to_owned()));

    assert!(adapter.has_editor(&plugin));
    adapter.show_editor(&mut plugin, 77, false, true);
    assert!(plugin.widget.visible);
    // Windows never owns a window across processes; X11 and macOS do
    #[cfg(windows)]
    assert_eq!(plugin.widget.owner, None);
    #[cfg(not(windows))]
    assert_eq!(plugin.widget.owner, Some(77));
    assert!(!plugin.widget.dpi_aware);
    assert!(plugin.widget.scale_dimensions);
    assert!(!plugin.widget.always_on_top); // owned above LYNX
    adapter.show_editor(&mut plugin, 77, false, true);
    assert_eq!(logged(&log).iter().filter(|l| *l == "create_editor").count(), 1); // created once
    adapter.hide_editor(&mut plugin);
    assert!(!plugin.widget.visible);
    // owner 0: no cross-process owner, so it stays above every program
    adapter.show_editor(&mut plugin, 0, true, false);
    assert!(plugin.widget.always_on_top);
}

#[test]
fn a_failed_open_keeps_the_error() {
    let (host, _) = fake_host(stereo_layout(), true, true);
    let mut adapter = PluginHostAdapter::new(host);
    let message = open_message(&description(), "", 48_000.0, 512, "");
    assert_eq!(open_error(&mut adapter, open_request(&message)), "cannot load the module");
    let bad = OpenRequest { shm: "", description: "<not a plugin>", sample_rate: 48_000.0, block_size: 512, state: "" };
    assert_eq!(open_error(&mut adapter, bad), "invalid plugin description");
}

#[test]
fn the_editor_widget_owns_the_window_or_floats_it() {
    let mut host = FakeEditorHost::working();
    let mut widget = EditorWidget::default();
    assert!(widget.show(&mut host, "Synth", (400, 300), 12, false, true));
    assert_eq!(widget.owner, Some(12));
    assert!(!widget.always_on_top);
    widget.hide(&mut host);
    assert!(widget.created && !widget.visible);
    widget.close(&mut host);
    assert_eq!(widget, EditorWidget::default());

    // a platform that cannot own a window across processes: always on top
    struct Unownable(FakeEditorHost);
    impl EditorHost for Unownable {
        fn create_window(&mut self, title: &str, size: (i32, i32)) -> bool {
            self.0.create_window(title, size)
        }
        fn set_owner(&mut self, owner: i64) -> bool {
            self.0.set_owner(owner);
            false
        }
        fn set_scaling(&mut self, dpi: bool, scale: bool) {
            self.0.set_scaling(dpi, scale);
        }
        fn set_always_on_top(&mut self, on_top: bool) {
            self.0.set_always_on_top(on_top);
        }
        fn set_visible(&mut self, visible: bool) {
            self.0.set_visible(visible);
        }
        fn to_front(&mut self) {
            self.0.to_front();
        }
        fn close(&mut self) {
            self.0.close();
        }
        fn window_visible(&self) -> bool {
            self.0.window_visible()
        }
        fn window_size(&self) -> (i32, i32) {
            self.0.window_size()
        }
    }
    let mut host = Unownable(FakeEditorHost::working());
    let mut widget = EditorWidget::default();
    assert!(widget.show(&mut host, "Synth", (10, 10), 12, true, false));
    assert_eq!(widget.owner, None);
    assert!(widget.always_on_top);
}
