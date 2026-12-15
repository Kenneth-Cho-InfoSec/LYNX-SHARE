//! The plugin-host adapter around the sandbox's plugin boundary: formats, the instance interface, the
//! `prepare` rules of `Bridge32Main.cpp`, and the `SandboxHost` implementation the child's message loop
//! uses.
//!
//! JUCE's `AudioPluginFormatManager` / `AudioPluginInstance` are the SDK boundary. [`PluginFormat`] and
//! [`AudioPluginInstance`] are what the bridge needs from them; [`FormatManager`] and [`PluginHost`] are
//! the portable host around that boundary (scanning, creating, preparing), and [`PluginHostAdapter`]
//! turns the host into `child::SandboxHost`.
//!
//! The MIDI / note state machine of a hosted instrument is `lynx-engine-f`'s (`PluginInstrument` over
//! its `HostedInstance`); the instance itself (audio, parameters, editor, callback lock) is exactly the
//! SDK glue that crate leaves outside, so it is not duplicated here.

use crate::audio::{AudioBuffer, SandboxPlugin, TimedParam};
use crate::base64;
use crate::child::{Opened, OpenRequest, ParamInfo, SandboxHost};
use crate::editor::{EditorHost, EditorWidget};
use crate::message::Message;
use crate::plugin::{PluginDescription, scan_result_xml};
use crate::remote::ChannelSet;
use crate::shared::{Midi, PositionInfo};

/// The bridge editor window's background (`sandboxhost::windowColour`, the default dark theme's bg1).
pub const WINDOW_COLOUR: u32 = 0xff1b1d22;

/// A plugin editor (JUCE's `AudioProcessorEditor`): only its window's state is asked for.
pub trait PluginEditor: Send {
    fn size(&self) -> (i32, i32);
    fn set_size(&mut self, width: i32, height: i32);
    fn set_visible(&mut self, visible: bool);
    fn is_visible(&self) -> bool;
    /// Linux: `WM_TRANSIENT_FOR` above `owner` across processes (`SandboxWindow::setOwner`). The default
    /// is the C++'s answer when the platform cannot: false, and the window stays always on top.
    fn set_transient_for(&mut self, _owner: i64) -> bool {
        false
    }
    /// FL's wrapper Settings › GUI scaling (`platform::setEditorScaling`): DPI awareness and logical
    /// pixel sizing, applied by the editor's window glue.
    fn set_scaling(&mut self, _dpi_aware: bool, _scale_dimensions: bool) {}
}

/// A plugin's bus layout (`AudioProcessor::BusesLayout`).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct BusLayout {
    pub inputs: Vec<ChannelSet>,
    pub outputs: Vec<ChannelSet>,
}

impl BusLayout {
    /// The layout with every input bus but the first disabled (the bridge has no side input).
    pub fn without_side_inputs(&self) -> Self {
        let mut layout = self.clone();
        for input in layout.inputs.iter_mut().skip(1) {
            *input = ChannelSet::canonical(0);
        }
        layout
    }
}

/// The portable part of `juce::AudioPluginInstance` the bridge calls.
pub trait AudioPluginInstance: Send {
    // `setRateAndBufferSizeDetails` is part of `prepare_to_play` here.
    fn prepare_to_play(&mut self, sample_rate: f64, block_size: i32);
    fn release_resources(&mut self);
    /// `midi` holds the input events and the plugin's output afterwards.
    fn process_block(&mut self, audio: &mut AudioBuffer<'_>, midi: &mut Vec<Midi>, timed: &[TimedParam]);
    fn get_state_information(&self) -> Vec<u8>;
    fn set_state_information(&mut self, data: &[u8]);
    fn get_latency_samples(&self) -> i32;
    fn set_latency_samples(&mut self, samples: i32);
    fn get_tail_length_seconds(&self) -> f64;
    fn accepts_midi(&self) -> bool;
    fn produces_midi(&self) -> bool;
    fn total_num_input_channels(&self) -> i32;
    fn total_num_output_channels(&self) -> i32;
    fn parameter_count(&self) -> usize;
    fn parameter_info(&self, index: usize) -> Option<ParamInfo>;
    fn set_parameter(&mut self, index: usize, value: f32);
    fn has_editor(&self) -> bool;
    /// The instance's name (`AudioPluginInstance::getName`) when it can be reported before the host
    /// decides whether this is the plugin that was asked for (`createRightInstance`); `None` for an
    /// instance whose format does not report a name, which is then accepted as the asked-for one.
    fn instance_name(&self) -> Option<&str> {
        None
    }
    fn create_editor(&mut self) -> Option<Box<dyn PluginEditor>>;
    fn buses_layout(&self) -> BusLayout;
    fn set_buses_layout(&mut self, layout: &BusLayout) -> bool;
    fn is_buses_layout_supported(&self, layout: &BusLayout) -> bool;
    fn enable_all_buses(&mut self);
    fn set_non_realtime(&mut self, offline: bool);
    fn reset(&mut self);
    fn set_play_head(&mut self, position: Option<&PositionInfo>);
}

/// A plugin format (JUCE's `AudioPluginFormat`): describes a module's types and creates an instance.
pub trait PluginFormat: Send + Sync {
    fn name(&self) -> &str;
    fn find_all_types_for_file(&self, file: &str, found: &mut Vec<PluginDescription>);
    fn create_plugin_instance(
        &self,
        description: &PluginDescription,
        sample_rate: f64,
        block_size: i32,
    ) -> Result<Box<dyn AudioPluginInstance>, String>;
}

/// JUCE's `AudioPluginFormatManager`: the formats this bridge has.
#[derive(Default)]
pub struct FormatManager {
    formats: Vec<Box<dyn PluginFormat>>,
}

impl FormatManager {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn add_format(&mut self, format: Box<dyn PluginFormat>) {
        self.formats.push(format);
    }

    pub fn formats(&self) -> &[Box<dyn PluginFormat>] {
        &self.formats
    }

    pub fn format(&self, name: &str) -> Option<&dyn PluginFormat> {
        self.formats.iter().find(|f| f.name() == name).map(|f| &**f)
    }

    /// `createPluginInstance`: by the description's format name.
    pub fn create_plugin_instance(
        &self,
        description: &PluginDescription,
        sample_rate: f64,
        block_size: i32,
    ) -> Result<Box<dyn AudioPluginInstance>, String> {
        match self.format(&description.plugin_format_name) {
            Some(format) => format.create_plugin_instance(description, sample_rate, block_size),
            None => Err(format!("no plugin format named {}", description.plugin_format_name)),
        }
    }
}

/// The plugin host around the format manager and the known plugin list.
#[derive(Default)]
pub struct PluginHost {
    manager: FormatManager,
    known: Vec<PluginDescription>,
}

impl PluginHost {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn add_format(&mut self, format: Box<dyn PluginFormat>) {
        self.manager.add_format(format);
    }

    pub fn formats(&self) -> &FormatManager {
        &self.manager
    }

    pub fn known_types(&self) -> &[PluginDescription] {
        &self.known
    }

    /// `addPluginFile`: every format describes the module, the new types are remembered.
    pub fn add_plugin_file(&mut self, file: &str) -> usize {
        let mut found = Vec::new();
        for format in self.manager.formats() {
            format.find_all_types_for_file(file, &mut found);
        }
        let before = self.known.len();
        for description in found {
            let duplicate = self.known.iter().any(|k| {
                k.plugin_format_name == description.plugin_format_name
                    && k.file_or_identifier == description.file_or_identifier
                    && k.unique_id == description.unique_id
            });
            if !duplicate {
                self.known.push(description);
            }
        }
        self.known.len() - before
    }

    /// `PluginHost::scanOneFile`'s format part: the types of one format in one file.
    pub fn scan_one_file(&self, format_name: &str, file: &str) -> Vec<PluginDescription> {
        let mut found = Vec::new();
        if let Some(format) = self.manager.format(format_name) {
            format.find_all_types_for_file(file, &mut found);
        }
        found
    }

    /// The scan's answer file (`<PLUGINS>` XML).
    pub fn scan_one_xml(&self, format_name: &str, file: &str) -> String {
        scan_result_xml(&self.scan_one_file(format_name, file))
    }

    /// `createRightInstance` (`engine/PluginHost.cpp`): a shell that hands out another plugin than
    /// the one asked for — a Waves shell's first instance in a process comes up as another of its
    /// plugins — is created again (a VST3 only, up to three retries, the wrong ones kept alive until
    /// the right one exists); a non-VST3 mismatch is returned as it came up. When the name still does
    /// not match, the error is `createRightInstance`'s.
    pub fn create_right_instance(
        &self,
        description: &PluginDescription,
        sample_rate: f64,
        block_size: i32,
    ) -> Result<Box<dyn AudioPluginInstance>, String> {
        self.create_right_instance_traced(description, sample_rate, block_size, &mut |_| {})
    }

    /// `create_right_instance` with the C++'s `loadtrace::add` lines (`plugin_mismatch` /
    /// `plugin_mismatch_again`) delivered to `trace` instead of the load log.
    pub fn create_right_instance_traced(
        &self,
        description: &PluginDescription,
        sample_rate: f64,
        block_size: i32,
        trace: &mut dyn FnMut(&str),
    ) -> Result<Box<dyn AudioPluginInstance>, String> {
        let is_wrong = |instance: &dyn AudioPluginInstance| match instance.instance_name() {
            Some(name) => name != description.name,
            None => false,
        };
        let mut instance = self.manager.create_plugin_instance(description, sample_rate, block_size)?;
        if !is_wrong(&*instance) {
            return Ok(instance);
        }
        trace(&format!(
            "plugin_mismatch {} -> {}",
            description.name,
            instance.instance_name().unwrap_or_default()
        ));
        if description.plugin_format_name != "VST3" {
            return Ok(instance);
        }
        // the wrong ones stay alive until the right one exists (released first, the shell went back
        // to its first list)
        let mut wrong: Vec<Box<dyn AudioPluginInstance>> = Vec::new();
        for _ in 0..3 {
            if !is_wrong(&*instance) {
                break;
            }
            wrong.push(instance);
            instance = self.manager.create_plugin_instance(description, sample_rate, block_size)?;
            if is_wrong(&*instance) {
                trace(&format!(
                    "plugin_mismatch_again {} -> {}",
                    description.name,
                    instance.instance_name().unwrap_or_default()
                ));
            }
        }
        if is_wrong(&*instance) {
            return Err(format!(
                "{}: the plugin file handed out another plugin ({})",
                description.name,
                instance.instance_name().unwrap_or_default()
            ));
        }
        let _ = &wrong; // dropped with this call, as the C++ vector goes out of scope
        Ok(instance)
    }

    /// `PluginHost::preparePlugin` as `Bridge32Main.cpp` uses it: all buses on, the first input / output
    /// stereo, side inputs disabled when the plugin takes that, rate and block size, then prepare.
    pub fn prepare_plugin(plugin: &mut dyn AudioPluginInstance, sample_rate: f64, block_size: i32) {
        plugin.enable_all_buses();
        let mut layout = plugin.buses_layout();
        if !layout.outputs.is_empty() {
            layout.outputs[0] = ChannelSet::canonical(2);
            if !layout.inputs.is_empty() {
                layout.inputs[0] = ChannelSet::canonical(2);
            }
        }
        // issue #109: no side input over the bridge (nothing feeds it there)
        let without_side = layout.without_side_inputs();
        if plugin.is_buses_layout_supported(&without_side) {
            plugin.set_buses_layout(&without_side);
        } else if !layout.outputs.is_empty() && plugin.is_buses_layout_supported(&layout) {
            plugin.set_buses_layout(&layout);
        }
        plugin.prepare_to_play(sample_rate, block_size);
    }

    /// `capturePluginState`: the state as base64.
    pub fn capture_plugin_state(plugin: &dyn AudioPluginInstance) -> String {
        base64::encode(&plugin.get_state_information())
    }
}

#[cfg(any(unix, windows))]
type SlotChannel = crate::os_channel::SandboxChannel;
#[cfg(not(any(unix, windows)))]
type SlotChannel = ();

/// The plugin of one sandbox slot, with its editor window's state: the [`EditorWidget`] over the
/// plugin's editor (`SandboxSlot`'s window), and the shared block's channel when the child opened it.
pub struct HostedPlugin {
    pub instance: Box<dyn AudioPluginInstance>,
    pub editor: Option<Box<dyn PluginEditor>>,
    pub widget: EditorWidget,
    /// The editor window's title (the plugin's name, `SandboxWindow (plugin->getName())`).
    pub title: String,
    pub channel: Option<SlotChannel>,
}

/// A plugin editor as the [`EditorHost`] the widget drives: the component operations delegate, and the
/// window operations with no component equivalent (always-on-top, raise) live in the widget's state —
/// a GUI build supplies them from its real top-level window.
struct EditorAdapter<'a>(&'a mut dyn PluginEditor);

impl EditorHost for EditorAdapter<'_> {
    fn create_window(&mut self, _title: &str, size: (i32, i32)) -> bool {
        // the editor already exists (`createEditorIfNeeded`): the window is centred at its size
        self.0.set_size(size.0, size.1);
        true
    }

    fn set_owner(&mut self, owner: i64) -> bool {
        // `SandboxWindow::setOwner`: macOS follows the active app and reports owned; Windows never
        // owns across processes (it would attach the input queues); elsewhere WM_TRANSIENT_FOR.
        #[cfg(target_os = "macos")]
        {
            let _ = owner;
            true
        }
        #[cfg(windows)]
        {
            let _ = owner;
            false
        }
        #[cfg(not(any(windows, target_os = "macos")))]
        {
            self.0.set_transient_for(owner)
        }
    }

    fn set_scaling(&mut self, dpi_aware: bool, scale_dimensions: bool) {
        self.0.set_scaling(dpi_aware, scale_dimensions);
    }

    fn set_always_on_top(&mut self, _on_top: bool) {}

    fn set_visible(&mut self, visible: bool) {
        self.0.set_visible(visible);
    }

    fn to_front(&mut self) {}

    fn close(&mut self) {
        self.0.set_visible(false);
    }

    fn window_visible(&self) -> bool {
        self.0.is_visible()
    }

    fn window_size(&self) -> (i32, i32) {
        self.0.size()
    }
}

impl HostedPlugin {
    pub fn new(instance: Box<dyn AudioPluginInstance>) -> Self {
        Self::with_parts(instance, String::new(), None)
    }

    pub fn with_parts(instance: Box<dyn AudioPluginInstance>, title: String, channel: Option<SlotChannel>) -> Self {
        Self { instance, editor: None, widget: EditorWidget::default(), title, channel }
    }

    /// A key in the editor window (`SandboxWindow::keyPressed`): `Some` is an unused key for the
    /// parent's `key` message, `None` was consumed here (Esc hides the window, autorepeats are dropped).
    pub fn editor_key(&mut self, key: crate::parent::KeyPress) -> Option<crate::parent::KeyPress> {
        let editor = self.editor.as_deref_mut()?;
        let mut adapter = EditorAdapter(editor);
        self.widget.key_pressed(&mut adapter, key)
    }

    /// `keyStateChanged` for the editor window.
    pub fn editor_key_released(&mut self, still_down: bool) {
        self.widget.key_state_changed(still_down);
    }
}

impl Drop for HostedPlugin {
    fn drop(&mut self) {
        // `~SandboxSlot`: the window is destroyed with the plugin (the editor content goes with it)
        if self.widget.created {
            if let Some(editor) = self.editor.as_deref_mut() {
                let mut adapter = EditorAdapter(editor);
                self.widget.close(&mut adapter);
            }
        }
    }
}

impl SandboxPlugin for HostedPlugin {
    fn set_non_realtime(&mut self, offline: bool) {
        self.instance.set_non_realtime(offline);
    }

    fn prepare(&mut self, sample_rate: f64, block_size: i32) {
        self.instance.prepare_to_play(sample_rate, block_size);
    }

    fn reset(&mut self) {
        self.instance.reset();
    }

    fn parameter_count(&self) -> usize {
        self.instance.parameter_count()
    }

    fn set_parameter(&mut self, index: usize, value: f32) {
        self.instance.set_parameter(index, value);
    }

    fn process(&mut self, audio: &mut AudioBuffer<'_>, midi: &mut Vec<Midi>, timed: &[TimedParam]) {
        self.instance.process_block(audio, midi, timed);
    }

    fn latency_samples(&self) -> i32 {
        self.instance.get_latency_samples()
    }

    fn set_play_head(&mut self, position: Option<&PositionInfo>) {
        self.instance.set_play_head(position);
    }
}

/// `child::SandboxHost` over a [`PluginHost`]: opens a plugin from the `open` message's description XML,
/// keeps its editor and answers the message loop.
pub struct PluginHostAdapter {
    pub host: PluginHost,
}

impl PluginHostAdapter {
    pub fn new(host: PluginHost) -> Self {
        Self { host }
    }
}

impl SandboxHost for PluginHostAdapter {
    type Plugin = HostedPlugin;

    fn open(&mut self, request: OpenRequest<'_>) -> Result<(Self::Plugin, Opened), String> {
        crate::entry::apply_float_mode();
        // `SandboxSlot::open` first: the shared block must be there before the plugin is created
        // (an empty name is the in-process/test path, with no channel to open)
        #[cfg(any(unix, windows))]
        let channel = if request.shm.is_empty() {
            None
        } else {
            Some(crate::os_channel::SandboxChannel::open(request.shm).ok_or_else(|| "shared memory unavailable".to_owned())?)
        };
        #[cfg(not(any(unix, windows)))]
        let channel: Option<SlotChannel> = None;
        let description = PluginDescription::from_xml_string(request.description).ok_or_else(|| "invalid plugin description".to_owned())?;
        let title = description.name.clone();
        let mut instance = self.host.create_right_instance(&description, request.sample_rate, request.block_size)?;
        instance.set_play_head(None);
        PluginHost::prepare_plugin(&mut *instance, request.sample_rate, request.block_size);
        if !request.state.is_empty() {
            if let Some(state) = base64::decode(request.state) {
                instance.set_state_information(&state);
            }
        }
        let params: Vec<ParamInfo> = (0..instance.parameter_count()).filter_map(|i| instance.parameter_info(i)).collect();
        let opened = Opened {
            ins: instance.total_num_input_channels(),
            outs: instance.total_num_output_channels(),
            midi_in: instance.accepts_midi(),
            midi_out: instance.produces_midi(),
            editor: instance.has_editor(),
            tail: instance.get_tail_length_seconds(),
            latency: instance.get_latency_samples(),
            pid: std::process::id() as i32,
            state: PluginHost::capture_plugin_state(&*instance),
            params,
        };
        Ok((HostedPlugin::with_parts(instance, title, channel), opened))
    }

    fn capture_state(&mut self, plugin: &Self::Plugin) -> String {
        PluginHost::capture_plugin_state(&*plugin.instance)
    }

    fn set_state(&mut self, plugin: &mut Self::Plugin, state: &str) {
        if let Some(data) = base64::decode(state) {
            plugin.instance.set_state_information(&data);
        }
    }

    fn has_editor(&self, plugin: &Self::Plugin) -> bool {
        plugin.instance.has_editor()
    }

    fn show_editor(&mut self, plugin: &mut Self::Plugin, owner: i64, dpi_aware: bool, scale_dims: bool) {
        // `createEditorIfNeeded`, once; the window is created around it on the first show
        if plugin.editor.is_none() {
            plugin.editor = plugin.instance.create_editor();
        }
        if let Some(editor) = plugin.editor.as_deref_mut() {
            let size = editor.size();
            let mut adapter = EditorAdapter(editor);
            plugin.widget.show(&mut adapter, &plugin.title.clone(), size, owner, dpi_aware, scale_dims);
        }
    }

    fn hide_editor(&mut self, plugin: &mut Self::Plugin) {
        if let Some(editor) = plugin.editor.as_deref_mut() {
            let mut adapter = EditorAdapter(editor);
            plugin.widget.hide(&mut adapter);
        }
    }
}

/// The plugin host's stand-in process id (the C++ replies with `GetCurrentProcessId` / `getpid`).
pub fn process_id() -> i32 {
    std::process::id() as i32
}

/// The message a caller sends to open a plugin in the child (the reverse of `PluginHostAdapter::open`).
pub fn open_message(description: &PluginDescription, shm: &str, sample_rate: f64, block_size: i32, state: &str) -> Message {
    Message::new("open")
        .with("slot", 0)
        .with("shm", shm)
        .with("description", description.to_xml_string())
        .with("sampleRate", sample_rate)
        .with("blockSize", block_size)
        .with("state", state)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::shared::SharedBlock;
    use crate::test_support::Rng;

    #[derive(Default)]
    struct FakeEditor {
        visible: bool,
        size: (i32, i32),
        transient_for: Option<i64>,
        scaling: Option<(bool, bool)>,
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
        fn set_transient_for(&mut self, owner: i64) -> bool {
            self.transient_for = Some(owner);
            true // this fake's platform owns the window above its owner (Linux X11)
        }
        fn set_scaling(&mut self, dpi_aware: bool, scale_dimensions: bool) {
            self.scaling = Some((dpi_aware, scale_dimensions));
        }
    }

    // `alive` is only held (its guard counts the instance down when it drops), never read.
    #[allow(dead_code)]
    struct FakeInstance {
        state: Vec<u8>,
        latency: i32,
        layout: BusLayout,
        supported: Vec<BusLayout>,
        prepared: Option<(f64, i32)>,
        enabled_buses: bool,
        params: Vec<ParamInfo>,
        editor: bool,
        editor_created: usize,
        reset: usize,
        play_head: bool,
        offline: Option<bool>,
        gain: f32,
        /// The name `createRightInstance` compares with the description's; `None` stands for an
        /// instance that does not report a name.
        reported_name: Option<String>,
        alive: Option<AliveGuard>,
    }

    /// Counts a scripted instance down when it is dropped (a guard field, so the struct-update
    /// syntax the other tests use keeps working).
    struct AliveGuard(std::sync::Arc<std::sync::atomic::AtomicI32>);

    impl Drop for AliveGuard {
        fn drop(&mut self) {
            self.0.fetch_sub(1, std::sync::atomic::Ordering::SeqCst);
        }
    }

    impl Default for FakeInstance {
        fn default() -> Self {
            Self {
                state: b"saved".to_vec(),
                latency: 64,
                layout: BusLayout { inputs: vec![ChannelSet::canonical(2), ChannelSet::canonical(2)], outputs: vec![ChannelSet::canonical(2)] },
                supported: vec![BusLayout { inputs: vec![ChannelSet::canonical(2), ChannelSet::canonical(0)], outputs: vec![ChannelSet::canonical(2)] }],
                prepared: None,
                enabled_buses: false,
                params: vec![
                    ParamInfo { name: "Gain".into(), default: 0.5, value: 0.75, id: "gain".into(), ..Default::default() },
                    ParamInfo { name: "Mode".into(), discrete: true, steps: 2, id: "mode".into(), ..Default::default() },
                ],
                editor: true,
                editor_created: 0,
                reset: 0,
                play_head: false,
                offline: None,
                gain: 0.5,
                reported_name: Some("Synth".to_owned()),
                alive: None,
            }
        }
    }

    impl AudioPluginInstance for FakeInstance {
        fn prepare_to_play(&mut self, sample_rate: f64, block_size: i32) {
            self.prepared = Some((sample_rate, block_size));
        }
        fn release_resources(&mut self) {}
        fn process_block(&mut self, audio: &mut AudioBuffer<'_>, midi: &mut Vec<Midi>, timed: &[TimedParam]) {
            for c in 0..audio.channels() {
                for sample in audio.channel_mut(c) {
                    *sample *= self.gain;
                }
            }
            midi.push(Midi { offset: 0, size: 3, bytes: [0x90, 60, self.gain as u8] });
            let _ = timed;
        }
        fn get_state_information(&self) -> Vec<u8> {
            self.state.clone()
        }
        fn set_state_information(&mut self, data: &[u8]) {
            self.state = data.to_vec();
        }
        fn get_latency_samples(&self) -> i32 {
            self.latency
        }
        fn set_latency_samples(&mut self, samples: i32) {
            self.latency = samples;
        }
        fn get_tail_length_seconds(&self) -> f64 {
            1.5
        }
        fn accepts_midi(&self) -> bool {
            true
        }
        fn produces_midi(&self) -> bool {
            true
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
            if index == 0 {
                self.gain = value;
            }
        }
        fn has_editor(&self) -> bool {
            self.editor
        }
        fn instance_name(&self) -> Option<&str> {
            self.reported_name.as_deref()
        }
        fn create_editor(&mut self) -> Option<Box<dyn PluginEditor>> {
            self.editor_created += 1;
            Some(Box::new(FakeEditor::default()))
        }
        fn buses_layout(&self) -> BusLayout {
            self.layout.clone()
        }
        fn set_buses_layout(&mut self, layout: &BusLayout) -> bool {
            self.layout = layout.clone();
            true
        }
        fn is_buses_layout_supported(&self, layout: &BusLayout) -> bool {
            self.supported.contains(layout)
        }
        fn enable_all_buses(&mut self) {
            self.enabled_buses = true;
        }
        fn set_non_realtime(&mut self, offline: bool) {
            self.offline = Some(offline);
        }
        fn reset(&mut self) {
            self.reset += 1;
        }
        fn set_play_head(&mut self, position: Option<&PositionInfo>) {
            self.play_head = position.is_some();
        }
    }

    struct FakeFormat;

    impl PluginFormat for FakeFormat {
        fn name(&self) -> &str {
            "VST"
        }
        fn find_all_types_for_file(&self, file: &str, found: &mut Vec<PluginDescription>) {
            found.push(PluginDescription { name: "Synth".into(), descriptive_name: "Synth".into(), plugin_format_name: "VST".into(), file_or_identifier: file.into(), unique_id: 1, num_output_channels: 2, ..Default::default() });
        }
        fn create_plugin_instance(
            &self,
            _description: &PluginDescription,
            _sample_rate: f64,
            _block_size: i32,
        ) -> Result<Box<dyn AudioPluginInstance>, String> {
            Ok(Box::new(FakeInstance::default()))
        }
    }

    /// A format handing out scripted instances (the shell of `createRightInstance`'s comment):
    /// `Ok(Some(name))` a named instance, `Ok(None)` one that reports no name, `Err(..)` a failed
    /// creation. Records how many instances were alive at each creation.
    struct ScriptedFormat {
        format_name: String,
        script: std::sync::Mutex<std::collections::VecDeque<Result<Option<String>, String>>>,
        alive_at_create: std::sync::Arc<std::sync::Mutex<Vec<i32>>>,
        alive: std::sync::Arc<std::sync::atomic::AtomicI32>,
    }

    impl ScriptedFormat {
        fn new(format_name: &str, script: Vec<Result<Option<String>, String>>) -> (Self, std::sync::Arc<std::sync::Mutex<Vec<i32>>>) {
            let alive_at_create = std::sync::Arc::new(std::sync::Mutex::new(Vec::new()));
            (
                Self {
                    format_name: format_name.to_owned(),
                    script: std::sync::Mutex::new(script.into()),
                    alive_at_create: std::sync::Arc::clone(&alive_at_create),
                    alive: std::sync::Arc::new(std::sync::atomic::AtomicI32::new(0)),
                },
                alive_at_create,
            )
        }
    }

    impl PluginFormat for ScriptedFormat {
        fn name(&self) -> &str {
            &self.format_name
        }
        fn find_all_types_for_file(&self, _file: &str, _found: &mut Vec<PluginDescription>) {}
        fn create_plugin_instance(
            &self,
            _description: &PluginDescription,
            _sample_rate: f64,
            _block_size: i32,
        ) -> Result<Box<dyn AudioPluginInstance>, String> {
            self.alive_at_create.lock().unwrap().push(self.alive.load(std::sync::atomic::Ordering::SeqCst));
            match self.script.lock().unwrap().pop_front().expect("script exhausted")? {
                reported_name => {
                    self.alive.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
                    Ok(Box::new(FakeInstance {
                        reported_name,
                        alive: Some(AliveGuard(std::sync::Arc::clone(&self.alive))),
                        ..Default::default()
                    }))
                }
            }
        }
    }

    fn scripted_host(script: Vec<Result<Option<String>, String>>, format_name: &str) -> (PluginHost, std::sync::Arc<std::sync::Mutex<Vec<i32>>>) {
        // the manager looks the format up by the description's format name, so the fake registers
        // under the name the test's description carries
        let (format, alive_at_create) = ScriptedFormat::new(format_name, script);
        let mut host = PluginHost::new();
        host.add_format(Box::new(format));
        (host, alive_at_create)
    }

    fn host() -> PluginHost {
        let mut host = PluginHost::new();
        host.add_format(Box::new(FakeFormat));
        host
    }

    fn description() -> PluginDescription {
        PluginDescription { name: "Synth".into(), descriptive_name: "Synth".into(), plugin_format_name: "VST".into(), file_or_identifier: "C:\\synth.dll".into(), unique_id: 1, ..Default::default() }
    }

    #[test]
    fn a_format_scans_and_creates() {
        let mut host = host();
        assert_eq!(host.add_plugin_file("C:\\synth.dll"), 1);
        assert_eq!(host.add_plugin_file("C:\\synth.dll"), 0); // the same type again
        assert_eq!(host.known_types().len(), 1);
        assert_eq!(host.scan_one_file("VST", "C:\\synth.dll").len(), 1);
        assert_eq!(host.scan_one_file("CLAP", "C:\\synth.dll").len(), 0);
        assert!(host.scan_one_xml("VST", "C:\\synth.dll").starts_with("<PLUGINS>"));
        assert!(host.create_right_instance(&description(), 48000.0, 512).is_ok());
        let mut wrong = description();
        wrong.plugin_format_name = "AU".into();
        assert_eq!(host.create_right_instance(&wrong, 48000.0, 512).err().as_deref(), Some("no plugin format named AU"));
    }

    #[test]
    fn create_right_instance_retries_a_vst3_shell_until_it_hands_out_the_right_plugin() {
        // PluginHost.cpp createRightInstance: the first instance is another plugin; created again,
        // it is the right one. The wrong one stays alive until the right one exists.
        let (host, alive_at_create) = scripted_host(vec![Ok(Some("Other".into())), Ok(Some("Synth".into()))], "VST3");
        let mut description = description();
        description.plugin_format_name = "VST3".into();
        let mut traces: Vec<String> = Vec::new();
        let instance = host
            .create_right_instance_traced(&description, 48000.0, 512, &mut |line| traces.push(line.to_owned()))
            .unwrap();
        assert_eq!(instance.instance_name(), Some("Synth"));
        assert_eq!(traces, vec!["plugin_mismatch Synth -> Other"]);
        assert_eq!(*alive_at_create.lock().unwrap(), vec![0, 1]);
    }

    #[test]
    fn create_right_instance_gives_up_after_three_retries_on_a_vst3() {
        let (host, alive_at_create) = scripted_host(vec![Ok(Some("Other".into())); 4], "VST3");
        let mut description = description();
        description.plugin_format_name = "VST3".into();
        let mut traces: Vec<String> = Vec::new();
        let error = host
            .create_right_instance_traced(&description, 48000.0, 512, &mut |line| traces.push(line.to_owned()))
            .err()
            .unwrap();
        assert_eq!(error, "Synth: the plugin file handed out another plugin (Other)");
        assert_eq!(
            traces,
            vec![
                "plugin_mismatch Synth -> Other",
                "plugin_mismatch_again Synth -> Other",
                "plugin_mismatch_again Synth -> Other",
                "plugin_mismatch_again Synth -> Other",
            ]
        );
        assert_eq!(*alive_at_create.lock().unwrap(), vec![0, 1, 2, 3]); // one creation + three retries
    }

    #[test]
    fn create_right_instance_returns_a_non_vst3_mismatch_without_retrying() {
        // createRightInstance: `if (description.pluginFormatName != "VST3") return instance;`
        let (host, _) = scripted_host(vec![Ok(Some("Other".into()))], "VST");
        let mut description = description();
        description.plugin_format_name = "VST".into();
        let instance = host.create_right_instance(&description, 48000.0, 512).unwrap();
        assert_eq!(instance.instance_name(), Some("Other"));
    }

    #[test]
    fn create_right_instance_propagates_a_failed_retry() {
        let (host, _) = scripted_host(vec![Ok(Some("Other".into())), Err("boom".into())], "VST3");
        let mut description = description();
        description.plugin_format_name = "VST3".into();
        assert_eq!(host.create_right_instance(&description, 48000.0, 512).err().as_deref(), Some("boom"));
        // a first creation that fails is returned as it is, with no retry either
        let (host, alive_at_create) = scripted_host(vec![Err("nope".into())], "VST3");
        assert_eq!(host.create_right_instance(&description, 48000.0, 512).err().as_deref(), Some("nope"));
        assert_eq!(*alive_at_create.lock().unwrap(), vec![0]);
    }

    #[test]
    fn create_right_instance_accepts_an_instance_that_reports_no_name() {
        // Formats that do not report a name keep the plain createPluginInstance behaviour.
        let (host, alive_at_create) = scripted_host(vec![Ok(None)], "VST3");
        let mut description = description();
        description.plugin_format_name = "VST3".into();
        let instance = host.create_right_instance(&description, 48000.0, 512).unwrap();
        assert_eq!(instance.instance_name(), None);
        assert_eq!(*alive_at_create.lock().unwrap(), vec![0]);
    }

    #[test]
    fn prepare_enables_buses_and_disables_side_inputs() {
        let mut instance = FakeInstance::default();
        PluginHost::prepare_plugin(&mut instance, 48000.0, 512);
        assert!(instance.enabled_buses);
        assert_eq!(instance.prepared, Some((48000.0, 512)));
        // the side input was disabled (the layout the fake supports)
        assert_eq!(instance.layout.inputs.len(), 2);
        assert_eq!(instance.layout.inputs[1].channels, 0);
        assert_eq!(instance.layout.outputs[0], ChannelSet::canonical(2));
    }

    #[test]
    fn prepare_falls_back_to_the_full_layout() {
        let mut instance = FakeInstance { supported: vec![], ..Default::default() };
        PluginHost::prepare_plugin(&mut instance, 44100.0, 256);
        // nothing was supported: the layout stays as it was, but prepare still runs
        assert_eq!(instance.prepared, Some((44100.0, 256)));
        assert_eq!(instance.layout.inputs[1].channels, 2);
    }

    #[test]
    fn the_host_adapter_opens_a_plugin_and_answers_the_child_protocol() {
        let mut adapter = PluginHostAdapter::new(host());
        // the shared block is opened before the description is even parsed (`SandboxSlot::open`)
        #[cfg(any(unix, windows))]
        {
            let request = OpenRequest { shm: "lynx-bridge-no-such-channel", description: "x", sample_rate: 48000.0, block_size: 512, state: "" };
            assert_eq!(adapter.open(request).err().as_deref(), Some("shared memory unavailable"));
        }
        // the description is XML, not an arbitrary string
        let request = OpenRequest { shm: "", description: "x", sample_rate: 48000.0, block_size: 512, state: "" };
        assert_eq!(adapter.open(request).err().as_deref(), Some("invalid plugin description"));
        let xml = description().to_xml_string();
        let saved = base64::encode(b"restored");
        let request = OpenRequest { shm: "", description: &xml, sample_rate: 48000.0, block_size: 512, state: &saved };
        let (mut plugin, opened) = adapter.open(request).unwrap();
        assert_eq!(opened.ins, 2);
        assert_eq!(opened.outs, 2);
        assert!(opened.midi_in && opened.midi_out && opened.editor);
        assert_eq!(opened.latency, 64);
        assert_eq!(opened.tail, 1.5);
        assert_eq!(opened.params.len(), 2);
        assert_eq!(opened.state, base64::encode(b"restored")); // the state was applied
        assert_eq!(plugin.instance.get_state_information(), b"restored");
        assert_eq!(adapter.capture_state(&plugin), base64::encode(b"restored"));
        adapter.set_state(&mut plugin, &base64::encode(b"new"));
        assert_eq!(plugin.instance.get_state_information(), b"new");
        adapter.set_state(&mut plugin, "not base64!"); // ignored, as JUCE returns false
        assert_eq!(plugin.instance.get_state_information(), b"new");
        assert!(adapter.has_editor(&plugin));
        adapter.show_editor(&mut plugin, 99, false, true);
        // the real widget state: created once, owned above 99, not always on top, scaling applied
        assert!(plugin.widget.created && plugin.widget.visible);
        assert_eq!(plugin.widget.owner, Some(99));
        assert!(!plugin.widget.always_on_top);
        assert_eq!((plugin.widget.dpi_aware, plugin.widget.scale_dimensions), (false, true));
        assert_eq!(plugin.title, "Synth");
        assert!(plugin.editor.as_ref().unwrap().is_visible());
        adapter.hide_editor(&mut plugin);
        assert!(plugin.widget.created && !plugin.widget.visible);
        assert!(!plugin.editor.as_ref().unwrap().is_visible());
        adapter.show_editor(&mut plugin, 0, true, false);
        assert!(plugin.widget.always_on_top); // no owner: always on top
        assert_eq!(plugin.widget.owner, None);
        // an unused key is forwarded once; Esc hides the window (and is not forwarded)
        let space = crate::parent::KeyPress { code: 32, mods: 0, character: 32 };
        assert_eq!(plugin.editor_key(space), Some(space));
        assert_eq!(plugin.editor_key(space), None); // autorepeat of the held key
        plugin.editor_key_released(false);
        assert_eq!(plugin.editor_key(crate::parent::KeyPress { code: 27, mods: 0, character: 27 }), None);
        assert!(!plugin.widget.visible);
    }

    #[test]
    fn an_open_with_a_real_channel_keeps_it_with_the_plugin() {
        #[cfg(any(unix, windows))]
        {
            use crate::os_channel::SandboxChannel;
            let name = format!("lynx-bridge-host-test-{}", std::process::id());
            let parent = SandboxChannel::create(&name).unwrap();
            let mut adapter = PluginHostAdapter::new(host());
            let xml = description().to_xml_string();
            let request = OpenRequest { shm: &name, description: &xml, sample_rate: 48000.0, block_size: 512, state: "" };
            let (plugin, _opened) = adapter.open(request).unwrap();
            assert!(plugin.channel.is_some());
            assert!(plugin.channel.as_ref().unwrap().block().is_valid());
            drop(parent);
        }
    }

    #[test]
    fn a_hosted_plugin_is_an_audio_plugin() {
        let mut plugin = HostedPlugin::new(Box::new(FakeInstance::default()));
        let mut shared = SharedBlock::new();
        shared.frames = 2;
        shared.channels = 1;
        shared.audio[0][..2].copy_from_slice(&[1.0, 2.0]);
        crate::audio::process_block(&mut shared, &mut plugin, 48000.0, 512, 1, &crate::shared::ParamQueue::default(), false);
        // the fake instance scaled the block by its gain (0.5) and sent one MIDI event back
        assert_eq!(shared.midi_out_count, 1);
        assert_eq!(shared.latency, 64);
        assert_eq!(&shared.audio[0][..2], &[0.5, 1.0]);
        plugin.instance.set_parameter(0, 0.25);
        assert_eq!(plugin.parameter_count(), 2);
    }

    #[test]
    fn the_open_message_carries_the_description() {
        let message = open_message(&description(), "shm1", 48000.0, 512, "abc");
        assert_eq!(message.kind, "open");
        assert_eq!(message.get_str("shm"), Some("shm1"));
        assert_eq!(message.get_f64("sampleRate"), Some(48000.0));
        assert_eq!(message.get_int("blockSize"), Some(512));
        assert_eq!(message.get_str("state"), Some("abc"));
        let parsed = PluginDescription::from_xml_string(message.get_str("description").unwrap()).unwrap();
        assert_eq!(parsed.name, "Synth");
        assert_eq!(process_id(), std::process::id() as i32);
    }

    #[test]
    fn state_capture_and_restore_round_trip_generated_bytes() {
        let mut rng = Rng::new(0x5EED_0006);
        let mut adapter = PluginHostAdapter::new(host());
        let mut plugin = HostedPlugin::new(Box::new(FakeInstance::default()));
        for _ in 0..100 {
            let state: Vec<u8> = (0..rng.below(64)).map(|_| rng.byte()).collect();
            plugin.instance.set_state_information(&state);

            let captured = adapter.capture_state(&plugin);
            // a fresh plugin restored from the captured text holds exactly the same state
            let mut restored = HostedPlugin::new(Box::new(FakeInstance::default()));
            adapter.set_state(&mut restored, &captured);
            assert_eq!(restored.instance.get_state_information(), state);
            assert_eq!(adapter.capture_state(&restored), captured);
        }
    }
}
