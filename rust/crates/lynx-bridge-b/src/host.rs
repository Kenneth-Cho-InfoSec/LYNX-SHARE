//! The child host on this crate's transport: `lynx-bridge`'s plugin host (`AudioPluginInstance`
//! adapter, `prepare_plugin`, state capture, the editor widget) driven over this crate's pipe
//! (`pipe::PipeChannel`, JUCE framing) and worker loop (`worker::run_worker`).
//!
//! `lynx-bridge` owns the portable protocol: `child::Worker` (the `SandboxWorker` message loop),
//! `plugin_host::PluginHostAdapter` over the `AudioPluginInstance` boundary (`prepare_plugin`'s
//! stereo-and-no-side-input rules, base64 state capture) and `editor::EditorWidget` behind the
//! `EditorHost` trait. What was missing here is the glue to the real OS pipe: a message codec, the
//! dispatch that turns one pipe message into one `Worker::handle` plus its replies, and an editor
//! widget kept per plugin behind a caller-supplied [`EditorHost`] factory (the OS window).
//!
//! The parent side speaks the same bytes: [`message_to_tree`] / [`tree_to_message`] cross between
//! `lynx-bridge`'s `Message` and this crate's `wire::Tree` (both are the JUCE `ValueTree` stream;
//! property order differs, JUCE reads by name).

use lynx_bridge::child::{Control as ChildControl, OpenRequest, SandboxHost, Worker};
use lynx_bridge::editor::{EditorHost, EditorWidget};
use lynx_bridge::message::Message;
use lynx_bridge::plugin::PluginDescription as Description;
use lynx_bridge::plugin_host::{HostedPlugin, PluginHostAdapter};

use crate::wire;
use crate::worker::{Control, MessageCodec, WorkerChannel, WorkerExit, run_worker};

/// The codec of `lynx-bridge` messages over the pipe: the JUCE `ValueTree` stream, byte for byte.
pub struct JuceMessageCodec;

impl MessageCodec for JuceMessageCodec {
    type Message = Message;

    fn decode(&self, data: &[u8]) -> Option<Message> {
        Message::decode(data)
    }

    fn encode(&self, message: &Message) -> Vec<u8> {
        message.encode()
    }
}

/// A `lynx-bridge` message as this crate's [`wire::Tree`] (the C++-compatible tree the parent in
/// `tests/message_thread.rs` speaks); `None` for a value the stream cannot carry back.
pub fn message_to_tree(message: &Message) -> Option<wire::Tree> {
    wire::Tree::decode(&message.encode())
}

/// A [`wire::Tree`] as a `lynx-bridge` message; `None` when the tree uses a `var` type the sandbox
/// protocol never sends (binary, array, void, undefined).
pub fn tree_to_message(tree: &wire::Tree) -> Option<Message> {
    Message::decode(&tree.encode())
}

/// One hosted plugin plus its editor window: the `AudioPluginInstance` adapter's plugin, the
/// portable [`EditorWidget`] state and the OS window behind [`EditorHost`] (created on first show).
pub struct WidgetPlugin {
    pub hosted: HostedPlugin,
    pub widget: EditorWidget,
    pub window: Option<Box<dyn EditorHost>>,
    title: String,
}

impl WidgetPlugin {
    /// The plugin's descriptive name, from its description XML (the window title); "Plugin" when
    /// the description carries none.
    pub fn title(&self) -> &str {
        &self.title
    }

    /// The window's close button (`SandboxWindow::closeButtonPressed`): it only hides the window,
    /// the plugin keeps its editor and the window for the next show.
    pub fn close_button_pressed(&mut self) {
        if let Some(window) = self.window.as_mut() {
            self.widget.close_button_pressed(&mut **window);
        }
    }

    /// A key in the plugin's window (`SandboxWindow::keyPressed`, always consumed): `Some` is a key
    /// the editor left unused, to forward to the parent as a `key` message ([`unused_key_message`]);
    /// `None` was consumed here (Esc hides the window, an autorepeat of the held key is dropped).
    /// Before the first show there is no window and no key arrives, so nothing is forwarded.
    pub fn window_key_pressed(&mut self, key: lynx_bridge::parent::KeyPress) -> Option<lynx_bridge::parent::KeyPress> {
        match self.window.as_mut() {
            Some(window) => self.widget.key_pressed(&mut **window, key),
            None => None,
        }
    }

    /// `SandboxWindow::keyStateChanged`: once the held key is no longer down, the next press of it
    /// is a new one (holding Space must not toggle playback on and off).
    pub fn window_key_released(&mut self, still_down: bool) {
        self.widget.key_state_changed(still_down);
    }
}

/// The `key` message an unused key goes to the parent in (`SandboxWindow`'s `onUnusedKey`):
/// `code`, `mods` and `char`, in that order (`KeyPress::from_message` reads them back).
pub fn unused_key_message(key: &lynx_bridge::parent::KeyPress) -> wire::Tree {
    wire::Tree::new("key")
        .with("code", key.code)
        .with("mods", key.mods)
        .with("char", key.character as i32)
}

impl Drop for WidgetPlugin {
    fn drop(&mut self) {
        // the plugin goes: its window goes with it (the widget resets itself)
        if let Some(mut window) = self.window.take() {
            self.widget.close(&mut *window);
        }
    }
}

/// `child::SandboxHost` over [`PluginHostAdapter`] that also drives the editor widget: `open`
/// creates and prepares the instance through the adapter (state applied, captured in the reply),
/// `show_editor` / `hide_editor` drive both the plugin's own editor and the [`EditorWidget`]
/// behind a fresh [`EditorHost`] from `make_window` (the OS window; tests pass a fake).
pub struct EditorWidgetHost {
    inner: PluginHostAdapter,
    make_window: Box<dyn FnMut() -> Box<dyn EditorHost> + Send>,
}

impl EditorWidgetHost {
    pub fn new(inner: PluginHostAdapter, make_window: impl FnMut() -> Box<dyn EditorHost> + Send + 'static) -> Self {
        Self { inner, make_window: Box::new(make_window) }
    }

    /// The wrapped adapter (its format manager / scanners).
    pub fn inner(&self) -> &PluginHostAdapter {
        &self.inner
    }

    pub fn inner_mut(&mut self) -> &mut PluginHostAdapter {
        &mut self.inner
    }
}

impl SandboxHost for EditorWidgetHost {
    type Plugin = WidgetPlugin;

    fn open(&mut self, request: OpenRequest<'_>) -> Result<(WidgetPlugin, lynx_bridge::child::Opened), String> {
        let title = Description::from_xml_string(request.description)
            .filter(|d| !d.name.is_empty())
            .map(|d| d.name)
            .unwrap_or_else(|| "Plugin".to_owned());
        // SandboxSlot::open: a failed open with no error of its own is "the plugin failed to open"
        let (hosted, opened) = self.inner.open(request).map_err(|error| {
            if error.is_empty() { "the plugin failed to open".to_owned() } else { error }
        })?;
        Ok((WidgetPlugin { hosted, widget: EditorWidget::default(), window: None, title }, opened))
    }

    fn capture_state(&mut self, plugin: &WidgetPlugin) -> String {
        self.inner.capture_state(&plugin.hosted)
    }

    fn set_state(&mut self, plugin: &mut WidgetPlugin, state: &str) {
        self.inner.set_state(&mut plugin.hosted, state);
    }

    fn has_editor(&self, plugin: &WidgetPlugin) -> bool {
        self.inner.has_editor(&plugin.hosted)
    }

    fn show_editor(&mut self, plugin: &mut WidgetPlugin, owner: i64, dpi_aware: bool, scale_dims: bool) {
        // SandboxSlot::handle: showEditor with no editor behind it does nothing - no window is made
        if !self.inner.has_editor(&plugin.hosted) {
            return;
        }
        // the plugin's own editor (created once by the adapter), then the window frame around it
        self.inner.show_editor(&mut plugin.hosted, owner, dpi_aware, scale_dims);
        if plugin.window.is_none() {
            plugin.window = Some((self.make_window)());
        }
        let size = plugin.hosted.editor.as_ref().map(|editor| editor.size()).unwrap_or((0, 0));
        let title = plugin.title.clone();
        if let Some(window) = plugin.window.as_mut() {
            plugin.widget.show(&mut **window, &title, size, owner, dpi_aware, scale_dims);
        }
    }

    fn hide_editor(&mut self, plugin: &mut WidgetPlugin) {
        self.inner.hide_editor(&mut plugin.hosted);
        if let Some(window) = plugin.window.as_mut() {
            if plugin.widget.visible {
                plugin.widget.hide(&mut **window);
            }
        }
    }
}

/// The worker process's whole life: this crate's message loop over the pipe (`channel`), with
/// `lynx-bridge`'s `Worker<EditorWidgetHost>` dispatching each message and its replies going back
/// out - `open` (prepare + state), `getState` / `setState`, `showEditor` / `hideEditor`, `crash`.
pub fn run_plugin_worker<C: WorkerChannel>(channel: &mut C, host: EditorWidgetHost) -> WorkerExit {
    let mut worker = Worker::new(host);
    run_worker(channel, &JuceMessageCodec, |message, outgoing| {
        let control = worker.handle(message);
        outgoing.extend(worker.take_outgoing());
        match control {
            ChildControl::Crash => Control::Crash,
            ChildControl::Quit => Control::Quit,
            ChildControl::None => Control::Continue,
        }
    })
}

/// Re-exported so a child `main` needs only this crate for the descriptor an `open` carries.
pub use lynx_bridge::plugin::PluginDescription as HostDescription;

#[cfg(test)]
mod tests {
    use super::*;
    use lynx_bridge::audio::{AudioBuffer, TimedParam};
    use lynx_bridge::child::ParamInfo;
    use lynx_bridge::editor::FakeEditorHost;
    use lynx_bridge::plugin_host::{AudioPluginInstance, BusLayout, PluginEditor, PluginFormat};
    use lynx_bridge::remote::ChannelSet;
    use lynx_bridge::shared::{Midi, PositionInfo};

    fn message() -> Message {
        let mut opened = Message::new("opened").with("ok", true).with("ins", 2).with("seq", 7);
        opened.append_child(Message::new("params").with_child(Message::new("p").with("name", "Gain")));
        opened
    }

    #[test]
    fn messages_cross_between_the_two_trees() {
        let tree = message_to_tree(&message()).unwrap();
        assert_eq!(tree.kind, "opened");
        assert_eq!(tree.get_int("ins"), Some(2));
        assert_eq!(tree.get_bool("ok"), Some(true));
        assert_eq!(tree.child_with_name("params").unwrap().children()[0].get_str("name"), Some("Gain"));
        assert_eq!(tree_to_message(&tree), Some(message()));
        // a tree with a binary value has no sandbox message form
        let binary = wire::Tree::new("opened").with("blob", wire::Value::Binary(vec![1, 2]));
        assert_eq!(tree_to_message(&binary), None);
        // and the codec round-trips the same bytes the pipe carries
        let codec = JuceMessageCodec;
        assert_eq!(codec.decode(&codec.encode(&message())), Some(message()));
    }

    #[test]
    fn the_widget_host_keeps_the_window_behind_the_trait() {
        use lynx_bridge::child::SandboxHost as _;
        use std::sync::{Arc, Mutex};
        use lynx_bridge::base64;
        use lynx_bridge::audio::{AudioBuffer, TimedParam};
        use lynx_bridge::child::ParamInfo;
        use lynx_bridge::plugin_host::{AudioPluginInstance, BusLayout, PluginEditor, PluginFormat};
        use lynx_bridge::remote::ChannelSet;
        use lynx_bridge::shared::{Midi, PositionInfo};

        #[derive(Default)]
        struct Ed {
            visible: bool,
        }
        impl PluginEditor for Ed {
            fn size(&self) -> (i32, i32) {
                (380, 96)
            }
            fn set_size(&mut self, _w: i32, _h: i32) {}
            fn set_visible(&mut self, v: bool) {
                self.visible = v;
            }
            fn is_visible(&self) -> bool {
                self.visible
            }
        }
        struct Inst {
            state: Vec<u8>,
        }
        impl AudioPluginInstance for Inst {
            fn prepare_to_play(&mut self, _r: f64, _b: i32) {}
            fn release_resources(&mut self) {}
            fn process_block(&mut self, _a: &mut AudioBuffer<'_>, _m: &mut Vec<Midi>, _t: &[TimedParam]) {}
            fn get_state_information(&self) -> Vec<u8> {
                self.state.clone()
            }
            fn set_state_information(&mut self, d: &[u8]) {
                self.state = d.to_vec();
            }
            fn get_latency_samples(&self) -> i32 {
                0
            }
            fn set_latency_samples(&mut self, _s: i32) {}
            fn get_tail_length_seconds(&self) -> f64 {
                0.0
            }
            fn accepts_midi(&self) -> bool {
                false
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
                0
            }
            fn parameter_info(&self, _i: usize) -> Option<ParamInfo> {
                None
            }
            fn set_parameter(&mut self, _i: usize, _v: f32) {}
            fn has_editor(&self) -> bool {
                true
            }
            fn create_editor(&mut self) -> Option<Box<dyn PluginEditor>> {
                Some(Box::new(Ed::default()))
            }
            fn buses_layout(&self) -> BusLayout {
                BusLayout { inputs: vec![ChannelSet::canonical(2)], outputs: vec![ChannelSet::canonical(2)] }
            }
            fn set_buses_layout(&mut self, _l: &BusLayout) -> bool {
                true
            }
            fn is_buses_layout_supported(&self, _l: &BusLayout) -> bool {
                true
            }
            fn enable_all_buses(&mut self) {}
            fn set_non_realtime(&mut self, _o: bool) {}
            fn reset(&mut self) {}
            fn set_play_head(&mut self, _p: Option<&PositionInfo>) {}
        }
        struct Fmt;
        impl PluginFormat for Fmt {
            fn name(&self) -> &str {
                "Fake"
            }
            fn find_all_types_for_file(&self, _f: &str, _found: &mut Vec<Description>) {}
            fn create_plugin_instance(
                &self,
                _d: &Description,
                _r: f64,
                _b: i32,
            ) -> Result<Box<dyn AudioPluginInstance>, String> {
                Ok(Box::new(Inst { state: b"saved".to_vec() }))
            }
        }

        let calls: Arc<Mutex<Vec<String>>> = Arc::new(Mutex::new(Vec::new()));
        let recorded = Arc::clone(&calls);
        let mut host = lynx_bridge::plugin_host::PluginHost::new();
        host.add_format(Box::new(Fmt));
        let mut widget_host = EditorWidgetHost::new(PluginHostAdapter::new(host), move || {
            Box::new(RecordingHost { log: Arc::clone(&recorded) }) as Box<dyn EditorHost>
        });

        struct RecordingHost {
            log: Arc<Mutex<Vec<String>>>,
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
            fn set_scaling(&mut self, dpi: bool, scale: bool) {
                self.log.lock().unwrap().push(format!("scaling {dpi} {scale}"));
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

        let description = Description {
            name: "Synth".into(),
            plugin_format_name: "Fake".into(),
            file_or_identifier: "/x.dll".into(),
            ..Default::default()
        };
        let xml = description.to_xml_string();
        let saved = base64::encode(b"restored");
        let request = OpenRequest { shm: "", description: &xml, sample_rate: 48000.0, block_size: 512, state: &saved };
        let (mut plugin, opened) = widget_host.open(request).unwrap();
        // prepare ran and the saved state was applied, then captured for the reply
        assert_eq!(plugin.hosted.instance.get_state_information(), b"restored");
        assert_eq!(opened.state, saved);
        assert_eq!(plugin.title(), "Synth");
        assert!(widget_host.has_editor(&plugin));

        widget_host.show_editor(&mut plugin, 99, false, true);
        assert!(plugin.widget.created && plugin.widget.visible);
        assert_eq!(plugin.widget.owner, Some(99));
        assert!(!plugin.widget.always_on_top);
        assert!(plugin.hosted.editor.as_ref().unwrap().is_visible());
        let log = calls.lock().unwrap().clone();
        assert!(log.contains(&"create Synth 380x96".to_owned()), "{log:?}");
        assert!(log.contains(&"owner 99".to_owned()), "{log:?}");

        widget_host.hide_editor(&mut plugin);
        assert!(plugin.widget.created && !plugin.widget.visible);
        // state capture goes through the adapter
        widget_host.set_state(&mut plugin, &base64::encode(b"new"));
        assert_eq!(widget_host.capture_state(&plugin), base64::encode(b"new"));

        drop(plugin); // closing the slot destroys the window exactly once
        assert_eq!(calls.lock().unwrap().iter().filter(|c| **c == "close").count(), 1);
        let _ = FakeEditorHost::working(); // the trait's own fake, for callers that prefer it
    }

    #[test]
    fn a_second_show_reuses_the_window_and_the_owner_follows() {
        use lynx_bridge::audio::{AudioBuffer, TimedParam};
        use lynx_bridge::child::ParamInfo;
        use lynx_bridge::plugin_host::{AudioPluginInstance, BusLayout, PluginEditor, PluginFormat};
        use lynx_bridge::remote::ChannelSet;
        use lynx_bridge::shared::{Midi, PositionInfo};
        use std::sync::atomic::{AtomicUsize, Ordering};
        use std::sync::{Arc, Mutex};

        #[derive(Default)]
        struct Ed {
            visible: bool,
        }
        impl PluginEditor for Ed {
            fn size(&self) -> (i32, i32) {
                (300, 80)
            }
            fn set_size(&mut self, _w: i32, _h: i32) {}
            fn set_visible(&mut self, v: bool) {
                self.visible = v;
            }
            fn is_visible(&self) -> bool {
                self.visible
            }
        }
        struct Inst {
            state: Vec<u8>,
        }
        impl AudioPluginInstance for Inst {
            fn prepare_to_play(&mut self, _r: f64, _b: i32) {}
            fn release_resources(&mut self) {}
            fn process_block(&mut self, _a: &mut AudioBuffer<'_>, _m: &mut Vec<Midi>, _t: &[TimedParam]) {}
            fn get_state_information(&self) -> Vec<u8> {
                self.state.clone()
            }
            fn set_state_information(&mut self, d: &[u8]) {
                self.state = d.to_vec();
            }
            fn get_latency_samples(&self) -> i32 {
                0
            }
            fn set_latency_samples(&mut self, _s: i32) {}
            fn get_tail_length_seconds(&self) -> f64 {
                0.0
            }
            fn accepts_midi(&self) -> bool {
                false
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
                0
            }
            fn parameter_info(&self, _i: usize) -> Option<ParamInfo> {
                None
            }
            fn set_parameter(&mut self, _i: usize, _v: f32) {}
            fn has_editor(&self) -> bool {
                true
            }
            fn create_editor(&mut self) -> Option<Box<dyn PluginEditor>> {
                Some(Box::new(Ed::default()))
            }
            fn buses_layout(&self) -> BusLayout {
                BusLayout { inputs: vec![ChannelSet::canonical(2)], outputs: vec![ChannelSet::canonical(2)] }
            }
            fn set_buses_layout(&mut self, _l: &BusLayout) -> bool {
                true
            }
            fn is_buses_layout_supported(&self, _l: &BusLayout) -> bool {
                true
            }
            fn enable_all_buses(&mut self) {}
            fn set_non_realtime(&mut self, _o: bool) {}
            fn reset(&mut self) {}
            fn set_play_head(&mut self, _p: Option<&PositionInfo>) {}
        }
        struct Fmt;
        impl PluginFormat for Fmt {
            fn name(&self) -> &str {
                "Fake"
            }
            fn find_all_types_for_file(&self, _f: &str, _found: &mut Vec<Description>) {}
            fn create_plugin_instance(&self, _d: &Description, _r: f64, _b: i32) -> Result<Box<dyn AudioPluginInstance>, String> {
                Ok(Box::new(Inst { state: b"saved".to_vec() }))
            }
        }

        struct LogHost {
            log: Arc<Mutex<Vec<String>>>,
        }
        impl EditorHost for LogHost {
            fn create_window(&mut self, title: &str, size: (i32, i32)) -> bool {
                self.log.lock().unwrap().push(format!("create {title} {}x{}", size.0, size.1));
                true
            }
            fn set_owner(&mut self, owner: i64) -> bool {
                self.log.lock().unwrap().push(format!("owner {owner}"));
                true
            }
            fn set_scaling(&mut self, dpi: bool, scale: bool) {
                self.log.lock().unwrap().push(format!("scaling {dpi} {scale}"));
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

        let calls: Arc<Mutex<Vec<String>>> = Arc::default();
        let windows = Arc::new(AtomicUsize::new(0));
        let window_calls = Arc::clone(&calls);
        let window_count = Arc::clone(&windows);
        let mut host = lynx_bridge::plugin_host::PluginHost::new();
        host.add_format(Box::new(Fmt));
        let mut widget_host = EditorWidgetHost::new(PluginHostAdapter::new(host), move || {
            window_count.fetch_add(1, Ordering::AcqRel);
            Box::new(LogHost { log: Arc::clone(&window_calls) }) as Box<dyn EditorHost>
        });

        let description = Description { name: "Synth".into(), plugin_format_name: "Fake".into(), file_or_identifier: "/x.dll".into(), ..Default::default() };
        let xml = description.to_xml_string();
        // an invalid base64 state is ignored, as `MemoryBlock::fromBase64Encoding` failing is in the C++
        let request = OpenRequest { shm: "", description: &xml, sample_rate: 48000.0, block_size: 512, state: "not base64!" };
        let (mut plugin, opened) = widget_host.open(request).unwrap();
        assert_eq!(plugin.hosted.instance.get_state_information(), b"saved");
        assert_eq!(opened.state, lynx_bridge::base64::encode(b"saved"));

        // showEditor: the window is created once; every show sets its owner / scaling, shows and raises it
        widget_host.show_editor(&mut plugin, 10, true, false);
        widget_host.show_editor(&mut plugin, 20, false, true);
        assert_eq!(windows.load(Ordering::Acquire), 1);
        let log = calls.lock().unwrap().clone();
        assert_eq!(log.iter().filter(|c| c.starts_with("create")).count(), 1, "{log:?}");
        assert!(log.contains(&"owner 10".to_owned()), "{log:?}");
        assert!(log.contains(&"owner 20".to_owned()), "{log:?}");
        assert!(log.contains(&"scaling true false".to_owned()), "{log:?}");
        assert!(log.contains(&"scaling false true".to_owned()), "{log:?}");
        assert_eq!(plugin.widget.owner, Some(20));
        assert!(!plugin.widget.dpi_aware && plugin.widget.scale_dimensions);
        assert_eq!(log.iter().filter(|c| **c == "front").count(), 2, "{log:?}");

        // hideEditor twice: the second is a no-op (the window is already hidden)
        widget_host.hide_editor(&mut plugin);
        widget_host.hide_editor(&mut plugin);
        assert_eq!(calls.lock().unwrap().iter().filter(|c| **c == "visible false").count(), 1);
        drop(plugin);
        assert_eq!(calls.lock().unwrap().iter().filter(|c| **c == "close").count(), 1);
    }

    #[test]
    fn a_failed_open_leaves_no_window() {
        use lynx_bridge::plugin_host::{AudioPluginInstance, PluginFormat};

        struct FailingFormat;
        impl PluginFormat for FailingFormat {
            fn name(&self) -> &str {
                "Fake"
            }
            fn find_all_types_for_file(&self, _f: &str, _found: &mut Vec<Description>) {}
            fn create_plugin_instance(&self, _d: &Description, _r: f64, _b: i32) -> Result<Box<dyn AudioPluginInstance>, String> {
                Err("the plugin failed to open".to_owned())
            }
        }

        let mut host = lynx_bridge::plugin_host::PluginHost::new();
        host.add_format(Box::new(FailingFormat));
        let mut widget_host = EditorWidgetHost::new(PluginHostAdapter::new(host), || -> Box<dyn EditorHost> {
            panic!("a failed open must not make a window")
        });
        let description = Description { name: "Synth".into(), plugin_format_name: "Fake".into(), file_or_identifier: "/x.dll".into(), ..Default::default() };
        let xml = description.to_xml_string();
        let request = OpenRequest { shm: "", description: &xml, sample_rate: 48000.0, block_size: 512, state: "" };
        assert_eq!(widget_host.open(request).err().as_deref(), Some("the plugin failed to open"));
    }

    #[test]
    fn an_empty_open_error_becomes_the_plugin_failed_to_open() {
        // SandboxSlot::open: fail (error.isEmpty() ? "the plugin failed to open" : error)
        use lynx_bridge::plugin_host::{AudioPluginInstance, PluginFormat};

        struct SilentFormat;
        impl PluginFormat for SilentFormat {
            fn name(&self) -> &str { "Fake" }
            fn find_all_types_for_file(&self, _f: &str, _found: &mut Vec<Description>) {}
            fn create_plugin_instance(&self, _d: &Description, _r: f64, _b: i32) -> Result<Box<dyn AudioPluginInstance>, String> {
                Err(String::new())
            }
        }

        let mut host = lynx_bridge::plugin_host::PluginHost::new();
        host.add_format(Box::new(SilentFormat));
        let mut widget_host = EditorWidgetHost::new(PluginHostAdapter::new(host), || -> Box<dyn EditorHost> {
            panic!("a failed open must not make a window")
        });
        let description = Description { name: "Synth".into(), plugin_format_name: "Fake".into(), file_or_identifier: "/x.dll".into(), ..Default::default() };
        let xml = description.to_xml_string();
        let request = OpenRequest { shm: "", description: &xml, sample_rate: 48000.0, block_size: 512, state: "" };
        assert_eq!(widget_host.open(request).err().as_deref(), Some("the plugin failed to open"));
    }

    #[test]
    fn show_editor_makes_no_window_for_a_plugin_without_an_editor() {
        // SandboxSlot::handle: `showEditor && plugin != nullptr && plugin->hasEditor()`
        use lynx_bridge::audio::{AudioBuffer, TimedParam};
        use lynx_bridge::child::ParamInfo;
        use lynx_bridge::plugin_host::{AudioPluginInstance, PluginFormat};
        use lynx_bridge::remote::ChannelSet;
        use lynx_bridge::shared::{Midi, PositionInfo};
        use std::sync::atomic::{AtomicUsize, Ordering};
        use std::sync::Arc;

        struct NoEditor;
        impl PluginFormat for NoEditor {
            fn name(&self) -> &str { "Fake" }
            fn find_all_types_for_file(&self, _f: &str, _found: &mut Vec<Description>) {}
            fn create_plugin_instance(&self, _d: &Description, _r: f64, _b: i32) -> Result<Box<dyn AudioPluginInstance>, String> {
                struct Inst;
                impl AudioPluginInstance for Inst {
                    fn prepare_to_play(&mut self, _: f64, _: i32) {}
                    fn release_resources(&mut self) {}
                    fn process_block(&mut self, _: &mut AudioBuffer<'_>, _: &mut Vec<Midi>, _: &[TimedParam]) {}
                    fn get_state_information(&self) -> Vec<u8> { Vec::new() }
                    fn set_state_information(&mut self, _: &[u8]) {}
                    fn get_latency_samples(&self) -> i32 { 0 }
                    fn set_latency_samples(&mut self, _: i32) {}
                    fn get_tail_length_seconds(&self) -> f64 { 0.0 }
                    fn accepts_midi(&self) -> bool { false }
                    fn produces_midi(&self) -> bool { false }
                    fn total_num_input_channels(&self) -> i32 { 2 }
                    fn total_num_output_channels(&self) -> i32 { 2 }
                    fn parameter_count(&self) -> usize { 0 }
                    fn parameter_info(&self, _i: usize) -> Option<ParamInfo> { None }
                    fn set_parameter(&mut self, _: usize, _: f32) {}
                    fn has_editor(&self) -> bool { false }
                    fn create_editor(&mut self) -> Option<Box<dyn lynx_bridge::plugin_host::PluginEditor>> { None }
                    fn buses_layout(&self) -> BusLayout { BusLayout { inputs: vec![ChannelSet::canonical(2)], outputs: vec![ChannelSet::canonical(2)] } }
                    fn set_buses_layout(&mut self, _l: &BusLayout) -> bool { true }
                    fn is_buses_layout_supported(&self, _l: &BusLayout) -> bool { true }
                    fn enable_all_buses(&mut self) {}
                    fn set_non_realtime(&mut self, _: bool) {}
                    fn reset(&mut self) {}
                    fn set_play_head(&mut self, _: Option<&PositionInfo>) {}
                }
                Ok(Box::new(Inst))
            }
        }

        let windows = Arc::new(AtomicUsize::new(0));
        let counted = Arc::clone(&windows);
        let mut host = lynx_bridge::plugin_host::PluginHost::new();
        host.add_format(Box::new(NoEditor));
        let mut widget_host = EditorWidgetHost::new(PluginHostAdapter::new(host), move || {
            counted.fetch_add(1, Ordering::AcqRel);
            Box::new(FakeEditorHost::working()) as Box<dyn EditorHost>
        });
        let description = Description { name: "Synth".into(), plugin_format_name: "Fake".into(), file_or_identifier: "/x.dll".into(), ..Default::default() };
        let xml = description.to_xml_string();
        let request = OpenRequest { shm: "", description: &xml, sample_rate: 48000.0, block_size: 512, state: "" };
        let (mut plugin, _) = widget_host.open(request).unwrap();
        widget_host.show_editor(&mut plugin, 99, true, false);
        assert_eq!(windows.load(Ordering::Acquire), 0);
        assert!(!plugin.widget.created && !plugin.widget.visible && plugin.window.is_none());
    }

    #[test]
    fn the_window_close_button_hides_and_unused_keys_are_forwarded() {
        // SandboxWindow: closeButtonPressed hides (the window stays), keyPressed always consumed -
        // Esc hides, an autorepeat of the held key is dropped, the rest goes to the parent as `key`
        use lynx_bridge::parent::KeyPress;

        let mut host = lynx_bridge::plugin_host::PluginHost::new();
        host.add_format(Box::new(PipeFmt));
        let mut widget_host = EditorWidgetHost::new(PluginHostAdapter::new(host), || Box::new(FakeEditorHost::working()));
        let description = Description { name: "Synth".into(), plugin_format_name: "Fake".into(), file_or_identifier: "/x.dll".into(), ..Default::default() };
        let xml = description.to_xml_string();
        let request = OpenRequest { shm: "", description: &xml, sample_rate: 48000.0, block_size: 512, state: "" };
        let (mut plugin, _) = widget_host.open(request).unwrap();
        let space = KeyPress { code: 32, mods: 1, character: 32 };
        // no window yet: nothing to press, nothing crashes
        assert_eq!(plugin.window_key_pressed(space), None);
        plugin.close_button_pressed();

        widget_host.show_editor(&mut plugin, 7, true, false);
        assert!(plugin.widget.created && plugin.widget.visible);
        // Space: forwarded once, then held (autorepeat), then new again after it is released
        assert_eq!(plugin.window_key_pressed(space), Some(space));
        assert_eq!(plugin.window_key_pressed(space), None);
        plugin.window_key_released(false);
        assert_eq!(plugin.window_key_pressed(space), Some(space));
        // the forwarded message is the C++ `key` tree, in code / mods / char order
        let message = unused_key_message(&space);
        assert_eq!(message.kind, "key");
        assert_eq!(message.properties().iter().map(|(k, _)| k.as_str()).collect::<Vec<_>>(), ["code", "mods", "char"]);
        assert_eq!(message.get_int("code"), Some(32));
        assert_eq!(message.get_int("mods"), Some(1));
        assert_eq!(message.get_int("char"), Some(32));
        assert_eq!(lynx_bridge::parent::KeyPress::from_message(&tree_to_message(&message).unwrap()), Some(space));
        // Esc hides like the close button; the window itself is kept either way
        let escape = KeyPress { code: 27, mods: 0, character: 27 };
        assert_eq!(plugin.window_key_pressed(escape), None);
        assert!(!plugin.widget.visible && plugin.widget.created && plugin.window.is_some());
        widget_host.show_editor(&mut plugin, 7, true, false);
        assert!(plugin.widget.visible);
        plugin.close_button_pressed();
        assert!(!plugin.widget.visible && plugin.widget.created && plugin.window.is_some());
    }

    /// A fake format for the whole-plugin pipe tests: one stereo instance with an editor.
    struct PipeFmt;
    impl PluginFormat for PipeFmt {
        fn name(&self) -> &str { "Fake" }
        fn find_all_types_for_file(&self, _: &str, _: &mut Vec<Description>) {}
        fn create_plugin_instance(&self, _: &Description, _: f64, _: i32) -> Result<Box<dyn AudioPluginInstance>, String> {
            Ok(Box::new(PipeInst { state: Vec::new() }))
        }
    }
    struct PipeInst { state: Vec<u8> }
    impl AudioPluginInstance for PipeInst {
        fn prepare_to_play(&mut self, _: f64, _: i32) {}
        fn release_resources(&mut self) {}
        fn process_block(&mut self, _: &mut AudioBuffer<'_>, _: &mut Vec<Midi>, _: &[TimedParam]) {}
        fn get_state_information(&self) -> Vec<u8> { self.state.clone() }
        fn set_state_information(&mut self, d: &[u8]) { self.state = d.to_vec(); }
        fn get_latency_samples(&self) -> i32 { 0 }
        fn set_latency_samples(&mut self, _: i32) {}
        fn get_tail_length_seconds(&self) -> f64 { 0.0 }
        fn accepts_midi(&self) -> bool { false }
        fn produces_midi(&self) -> bool { false }
        fn total_num_input_channels(&self) -> i32 { 2 }
        fn total_num_output_channels(&self) -> i32 { 2 }
        fn parameter_count(&self) -> usize { 0 }
        fn parameter_info(&self, _: usize) -> Option<ParamInfo> { None }
        fn set_parameter(&mut self, _: usize, _: f32) {}
        fn has_editor(&self) -> bool { true }
        fn create_editor(&mut self) -> Option<Box<dyn PluginEditor>> { Some(Box::new(PipeEd::default())) }
        fn buses_layout(&self) -> BusLayout { BusLayout { inputs: vec![ChannelSet::canonical(2)], outputs: vec![ChannelSet::canonical(2)] } }
        fn set_buses_layout(&mut self, _: &BusLayout) -> bool { true }
        fn is_buses_layout_supported(&self, _: &BusLayout) -> bool { true }
        fn enable_all_buses(&mut self) {}
        fn set_non_realtime(&mut self, _: bool) {}
        fn reset(&mut self) {}
        fn set_play_head(&mut self, _: Option<&PositionInfo>) {}
    }
    #[derive(Default)]
    struct PipeEd { visible: bool }
    impl PluginEditor for PipeEd {
        fn size(&self) -> (i32, i32) { (100, 50) }
        fn set_size(&mut self, _: i32, _: i32) {}
        fn set_visible(&mut self, v: bool) { self.visible = v; }
        fn is_visible(&self) -> bool { self.visible }
    }

    #[cfg(any(unix, windows))]
    #[test]
    fn run_plugin_worker_drives_the_child_loop_over_a_real_pipe() {
        use crate::pipe::PipeChannel;
        use crate::wire;
        use lynx_bridge::base64;

        let (mut parent, mut child) = PipeChannel::pair().unwrap();
        let mut host = lynx_bridge::plugin_host::PluginHost::new();
        host.add_format(Box::new(PipeFmt));
        let widget_host = EditorWidgetHost::new(PluginHostAdapter::new(host), || Box::new(FakeEditorHost::working()));
        let thread = std::thread::spawn(move || run_plugin_worker(&mut child, widget_host));

        let desc = Description { name: "Synth".into(), plugin_format_name: "Fake".into(), file_or_identifier: "/x.dll".into(), ..Default::default() };
        let open = wire::Tree::new("open")
            .with("slot", 0i32).with("seq", 1i32).with("shm", "").with("sampleRate", 48000.0).with("block", 512i32)
            .with("description", desc.to_xml_string()).with("state", base64::encode(b"hi"));
        parent.send_message(&open.encode());
        let opened = wire::Tree::decode(&parent.receive_timeout(2000).unwrap()).unwrap();
        assert_eq!(opened.kind, "opened");
        assert_eq!(opened.get_bool("ok"), Some(true));
        assert_eq!(opened.get_int("seq"), Some(1));
        assert_eq!(opened.get_str("state"), Some(base64::encode(b"hi").as_str()));

        parent.send_message(&wire::Tree::new("getState").with("slot", 0i32).with("seq", 2i32).encode());
        let state = wire::Tree::decode(&parent.receive_timeout(2000).unwrap()).unwrap();
        assert_eq!(state.kind, "state");
        assert_eq!(state.get_str("state"), Some(base64::encode(b"hi").as_str()));

        // showEditor / hideEditor have no reply (the C++ SandboxSlot::handle only acts)
        parent.send_message(&wire::Tree::new("showEditor").with("slot", 0i32).with("seq", 3i32).with("owner", 7i64).encode());
        parent.send_message(&wire::Tree::new("hideEditor").with("slot", 0i32).with("seq", 4i32).encode());

        // the parent going away ends the child (handleConnectionLost)
        drop(parent);
        assert_eq!(thread.join().unwrap(), crate::worker::WorkerExit::ConnectionLost);
    }

    #[test]
    fn the_tree_conversion_refuses_every_var_the_protocol_never_sends() {
        let accepted = wire::Tree::new("m")
            .with("i", 3i32)
            .with("big", wire::Value::Int64(3))
            .with("d", 0.5f64)
            .with("b", true)
            .with("s", "text");
        let message = tree_to_message(&accepted).unwrap();
        assert_eq!(message.kind, "m");
        assert_eq!(message.get_int("i"), Some(3));
        assert_eq!(message.get_str("s"), Some("text"));
        // the message goes back out as the same tree
        let tree = message_to_tree(&message).unwrap();
        assert_eq!(tree.get_int("big"), Some(3));
        assert_eq!(tree.get_f64("d"), Some(0.5));
        assert_eq!(tree.get_bool("b"), Some(true));

        for value in [
            wire::Value::Binary(vec![1, 2]),
            wire::Value::Array(vec![wire::Value::Int(1)]),
            wire::Value::Undefined,
            wire::Value::Void,
        ] {
            let tree = wire::Tree::new("m").with("v", value.clone());
            assert_eq!(tree_to_message(&tree), None, "{value:?}");
        }
    }

    #[cfg(any(unix, windows))]
    #[test]
    fn state_close_crash_and_junk_messages_over_the_pipe() {
        use crate::pipe::PipeChannel;
        use lynx_bridge::base64;

        let (mut parent, mut child) = PipeChannel::pair().unwrap();
        let mut host = lynx_bridge::plugin_host::PluginHost::new();
        host.add_format(Box::new(PipeFmt));
        let widget_host = EditorWidgetHost::new(PluginHostAdapter::new(host), || Box::new(FakeEditorHost::working()));
        let thread = std::thread::spawn(move || run_plugin_worker(&mut child, widget_host));

        let desc = Description { name: "Synth".into(), plugin_format_name: "Fake".into(), file_or_identifier: "/x.dll".into(), ..Default::default() };
        let open = wire::Tree::new("open")
            .with("slot", 0i32).with("seq", 1i32).with("shm", "").with("sampleRate", 48000.0).with("block", 512i32)
            .with("description", desc.to_xml_string()).with("state", base64::encode(b"hi"));
        parent.send_message(&open.encode());
        assert_eq!(wire::Tree::decode(&parent.receive_timeout(2000).unwrap()).unwrap().kind, "opened");

        parent.send_message(&wire::Tree::new("setState").with("slot", 0i32).with("seq", 2i32).with("state", base64::encode(b"new")).encode());
        let ok = wire::Tree::decode(&parent.receive_timeout(2000).unwrap()).unwrap();
        assert_eq!(ok.kind, "ok");
        assert_eq!(ok.get_int("seq"), Some(2));

        // junk that does not decode is dropped and the loop keeps going
        parent.send_message(&[0, 1, 2, 3]);
        parent.send_message(&wire::Tree::new("getState").with("slot", 0i32).with("seq", 3i32).encode());
        let state = wire::Tree::decode(&parent.receive_timeout(2000).unwrap()).unwrap();
        assert_eq!(state.get_str("state"), Some(base64::encode(b"new").as_str()));

        // close releases the slot: getState still answers, with no state
        parent.send_message(&wire::Tree::new("close").with("slot", 0i32).encode());
        parent.send_message(&wire::Tree::new("getState").with("slot", 0i32).with("seq", 4i32).encode());
        let state = wire::Tree::decode(&parent.receive_timeout(2000).unwrap()).unwrap();
        assert_eq!(state.kind, "state");
        assert_eq!(state.get_int("seq"), Some(4));
        assert_eq!(state.get_str("state"), None);

        // a crash ends the worker (the C++ aborts)
        parent.send_message(&wire::Tree::new("crash").encode());
        assert_eq!(thread.join().unwrap(), crate::worker::WorkerExit::Crash);
    }
}
