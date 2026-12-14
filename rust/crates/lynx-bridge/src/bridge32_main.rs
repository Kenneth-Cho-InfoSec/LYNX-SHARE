//! The 32-bit bridge's command line and state machine (`src/bridge/Bridge32Main.cpp`).
//!
//! This is the translation unit's module (same name); `crate::bridge` is an alias for it.
//!
//! Already ported in `lynx-platform`'s `bridge` module: the x87 control word, command-line tokenizing, the
//! `--scan-one` arguments and the plugin-host / scan state machine. Re-exported here because this crate is the
//! bridge's home; the JUCE application, the plugin formats and the Windows process calls stay OS/JUCE.
//!
//! The portable `sandboxhost` helpers from `Bridge32Main.cpp` (open/prepare/captureState/windowColour/
//! windowIcon/x87ControlWord) live here too, over the bridge's trait-based plugin host.

pub use lynx_platform::bridge::*;

use crate::plugin::PluginDescription;
use crate::plugin_host::{AudioPluginInstance, FormatManager, PluginHost, WINDOW_COLOUR};

/// `sandboxhost::addFormats`: register the bridge's formats. The C++ adds VST2 then VST3; callers pass
/// the concrete format objects (JUCE-owned in the real bridge).
pub fn add_formats(manager: &mut FormatManager, formats: impl IntoIterator<Item = Box<dyn crate::plugin_host::PluginFormat>>) {
    for format in formats {
        manager.add_format(format);
    }
}

/// `sandboxhost::open`: create a plugin instance for `description` through `manager`.
pub fn open(
    manager: &FormatManager,
    description: &PluginDescription,
    sample_rate: f64,
    block_size: i32,
) -> Result<Box<dyn AudioPluginInstance>, String> {
    manager.create_plugin_instance(description, sample_rate, block_size)
}

/// `sandboxhost::prepare`: PluginHost.cpp's `preparePlugin` (all buses on, first in/out stereo, no side
/// input when supported, then rate/block/prepare).
pub fn prepare(plugin: &mut dyn AudioPluginInstance, sample_rate: f64, block_size: i32) {
    PluginHost::prepare_plugin(plugin, sample_rate, block_size);
}

/// `sandboxhost::captureState`: the plugin state as base64.
pub fn capture_state(plugin: &dyn AudioPluginInstance) -> String {
    PluginHost::capture_plugin_state(plugin)
}

/// `sandboxhost::windowColour()` (theme::colour::bg1 of the default dark theme).
pub fn window_colour() -> u32 {
    WINDOW_COLOUR
}

/// `sandboxhost::windowIcon()`: the C++ returns an empty image; no icon resource here.
pub fn window_icon() -> Option<Vec<u8>> {
    None
}

/// `sandboxhost::x87ControlWord()`: `LYNX_BRIDGE32_X87` (default "033F"). FL's bridge runs plugins with
/// 0x033F (all exceptions masked, 64-bit precision, round to nearest).
pub fn x87_control_word_from_env() -> u32 {
    let env = std::env::var("LYNX_BRIDGE32_X87").ok();
    x87_control_word(env.as_deref())
}

/// `scanOneFile`: describe a module's plugins into `output` (XML). Returns the number found, or an error
/// when the result file could not be written.
pub fn scan_one_file(
    host: &PluginHost,
    format_name: &str,
    file: &str,
    output: &std::path::Path,
) -> std::io::Result<usize> {
    let found = host.scan_one_file(format_name, file);
    let xml = crate::plugin::scan_result_xml(&found);
    std::fs::write(output, xml)?;
    Ok(found.len())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::plugin_host::{AudioPluginInstance, BusLayout, FormatManager, PluginEditor, PluginFormat, PluginHost};
    use crate::remote::ChannelSet;
    use crate::audio::{AudioBuffer, TimedParam};
    use crate::child::ParamInfo;
    use crate::shared::{Midi, PositionInfo};

    #[test]
    fn the_bridge_state_machine_is_reachable_from_here() {
        let mut machine = BridgeMachine::from_command_line("LYNX-bridge32.exe --scan-one VST3 C:\\x.dll out.xml");
        assert_eq!(
            machine.start(),
            BridgeAction::Scan { format: "VST3".into(), file: "C:\\x.dll".into(), result: "out.xml".into() }
        );
        assert_eq!(machine.scan_finished(), BridgeAction::Terminate(0));
        let mut machine = BridgeMachine::from_command_line("LYNX-bridge32.exe --lynx-plugin-host:pipe");
        assert!(matches!(machine.start(), BridgeAction::RunSandbox(_)));
        assert_eq!(machine.sandbox_finished(false), BridgeAction::Terminate(2));
    }

    #[derive(Clone)]
    struct FakeFormat {
        name: &'static str,
        descriptions: Vec<PluginDescription>,
    }
    impl PluginFormat for FakeFormat {
        fn name(&self) -> &str { self.name }
        fn find_all_types_for_file(&self, file: &str, found: &mut Vec<PluginDescription>) {
            found.extend(self.descriptions.iter().filter(|d| d.file_or_identifier == file).cloned());
        }
        fn create_plugin_instance(&self, description: &PluginDescription, _sr: f64, _bs: i32) -> Result<Box<dyn AudioPluginInstance>, String> {
            if description.name == "bad" { return Err("boom".into()); }
            Ok(Box::new(FakeInstance::default()))
        }
    }

    #[derive(Default)]
    struct FakeInstance {
        layout: BusLayout,
        prepared: Option<(f64, i32)>,
        state: Vec<u8>,
        /// The plugin refuses a layout whose side input buses are disabled.
        needs_side_input: bool,
    }
    impl AudioPluginInstance for FakeInstance {
        fn prepare_to_play(&mut self, sample_rate: f64, block_size: i32) { self.prepared = Some((sample_rate, block_size)); }
        fn release_resources(&mut self) {}
        fn process_block(&mut self, _audio: &mut AudioBuffer<'_>, _midi: &mut Vec<Midi>, _timed: &[TimedParam]) {}
        fn get_state_information(&self) -> Vec<u8> { self.state.clone() }
        fn set_state_information(&mut self, data: &[u8]) { self.state = data.to_vec(); }
        fn get_latency_samples(&self) -> i32 { 0 }
        fn set_latency_samples(&mut self, _samples: i32) {}
        fn get_tail_length_seconds(&self) -> f64 { 0.0 }
        fn accepts_midi(&self) -> bool { false }
        fn produces_midi(&self) -> bool { false }
        fn total_num_input_channels(&self) -> i32 { 2 }
        fn total_num_output_channels(&self) -> i32 { 2 }
        fn parameter_count(&self) -> usize { 0 }
        fn parameter_info(&self, _index: usize) -> Option<ParamInfo> { None }
        fn set_parameter(&mut self, _index: usize, _value: f32) {}
        fn has_editor(&self) -> bool { false }
        fn create_editor(&mut self) -> Option<Box<dyn PluginEditor>> { None }
        fn buses_layout(&self) -> BusLayout { self.layout.clone() }
        fn set_buses_layout(&mut self, layout: &BusLayout) -> bool { self.layout = layout.clone(); true }
        fn is_buses_layout_supported(&self, layout: &BusLayout) -> bool {
            !self.needs_side_input || layout.inputs.iter().skip(1).all(|bus| bus.channels != 0)
        }
        fn enable_all_buses(&mut self) {}
        fn set_non_realtime(&mut self, _offline: bool) {}
        fn reset(&mut self) {}
        fn set_play_head(&mut self, _position: Option<&PositionInfo>) {}
    }

    fn desc(name: &str, format: &str, file: &str) -> PluginDescription {
        PluginDescription { name: name.into(), plugin_format_name: format.into(), file_or_identifier: file.into(), ..Default::default() }
    }

    #[test]
    fn sandboxhost_helpers_match_the_cpp_bridge() {
        assert_eq!(window_colour(), 0xff1b1d22);
        assert_eq!(window_icon(), None);
        // default env word is 033F unless overridden
        let word = x87_control_word_from_env();
        if std::env::var("LYNX_BRIDGE32_X87").is_err() { assert_eq!(word, 0x033F); }

        let mut manager = FormatManager::new();
        add_formats(&mut manager, vec![
            Box::new(FakeFormat { name: "VST", descriptions: vec![desc("synth", "VST", "s.vst")] }) as Box<dyn PluginFormat>,
            Box::new(FakeFormat { name: "VST3", descriptions: vec![desc("synth3", "VST3", "s.vst3")] }) as Box<dyn PluginFormat>,
        ]);
        assert_eq!(manager.formats().len(), 2);

        let mut plugin = open(&manager, &desc("synth", "VST", "s.vst"), 48000.0, 512).unwrap();
        prepare(&mut *plugin, 48000.0, 512);
        assert_eq!(capture_state(&*plugin), ""); // empty state -> empty base64

        let err = open(&manager, &desc("bad", "VST", "s.vst"), 48000.0, 512).err().unwrap();
        assert_eq!(err, "boom");
    }

    #[test]
    fn incomplete_scan_one_arguments_are_usage_and_do_nothing() {
        for line in [
            "LYNX-bridge32.exe --scan-one",
            "LYNX-bridge32.exe --scan-one VST",
            "LYNX-bridge32.exe --scan-one VST C:\\x.dll",
        ] {
            let mut machine = BridgeMachine::from_command_line(line);
            assert_eq!(machine.mode, BridgeMode::Usage, "{line}");
            assert_eq!(machine.start(), BridgeAction::None, "{line}");
            assert_eq!(machine.exit_code(), None, "{line}");
        }
    }

    #[test]
    fn scan_one_takes_the_first_flag_and_ignores_extra_arguments() {
        let mut machine = BridgeMachine::from_command_line(
            "LYNX-bridge32.exe --scan-one VST3 a.dll out.xml extra --scan-one VST b.dll other.xml",
        );
        assert_eq!(
            machine.start(),
            BridgeAction::Scan { format: "VST3".into(), file: "a.dll".into(), result: "out.xml".into() }
        );
        // quoted arguments lose their quotes, spaces included
        let mut machine = BridgeMachine::from_command_line(
            "LYNX-bridge32.exe --scan-one VST3 \"C:\\Program Files\\a.dll\" \"out file.xml\"",
        );
        assert_eq!(
            machine.start(),
            BridgeAction::Scan {
                format: "VST3".into(),
                file: "C:\\Program Files\\a.dll".into(),
                result: "out file.xml".into()
            }
        );
        // the flag must be a token of its own: inside a quoted argument it is not one
        let machine = BridgeMachine::from_command_line("LYNX-bridge32.exe \"--scan-one VST a b\"");
        assert!(matches!(machine.mode, BridgeMode::PluginHost { .. }));
    }

    #[test]
    fn the_state_machine_exit_codes_follow_the_cpp() {
        // scan-one: the answer is written, then the process ends with 0
        let mut machine = BridgeMachine::from_command_line("LYNX-bridge32.exe --scan-one VST a.dll out.xml");
        assert_eq!(machine.exit_code(), None);
        machine.start();
        assert_eq!(machine.scan_finished(), BridgeAction::Terminate(0));
        assert_eq!(machine.exit_code(), Some(0));
        assert_eq!(machine.scan_finished(), BridgeAction::None); // finished stays finished
        assert_eq!(machine.start(), BridgeAction::None);

        // plugin host: 0 when the worker returns, 2 when it fails
        let mut machine = BridgeMachine::from_command_line("LYNX-bridge32.exe --plugin-host");
        machine.start();
        assert_eq!(machine.sandbox_finished(true), BridgeAction::Terminate(0));
        assert_eq!(machine.exit_code(), Some(0));

        let mut machine = BridgeMachine::from_command_line("LYNX-bridge32.exe --plugin-host");
        machine.start();
        assert_eq!(machine.sandbox_finished(false), BridgeAction::Terminate(2));
        assert_eq!(machine.exit_code(), Some(2));
        assert_eq!(machine.sandbox_finished(true), BridgeAction::None);

        // shutdown before any work ends quietly with 0
        let mut machine = BridgeMachine::from_command_line("LYNX-bridge32.exe --plugin-host");
        assert_eq!(machine.shutdown(), BridgeAction::Terminate(0));
        assert_eq!(machine.exit_code(), Some(0));

        // an empty command line is still the plugin host's
        let mut machine = BridgeMachine::from_command_line("");
        assert_eq!(machine.start(), BridgeAction::RunSandbox(String::new()));
    }

    #[test]
    fn sandboxhost_open_reports_a_missing_format() {
        let manager = FormatManager::new();
        let err = open(&manager, &desc("synth", "VST", "s.vst"), 48000.0, 512).err().unwrap();
        assert_eq!(err, "no plugin format named VST");
    }

    #[test]
    fn sandboxhost_prepare_uses_stereo_and_disables_side_inputs() {
        let mut plugin = FakeInstance {
            layout: BusLayout {
                inputs: vec![ChannelSet::canonical(1), ChannelSet::canonical(2)],
                outputs: vec![ChannelSet::canonical(1)],
            },
            ..Default::default()
        };
        prepare(&mut plugin, 44100.0, 256);
        assert_eq!(plugin.prepared, Some((44100.0, 256)));
        assert_eq!(plugin.layout.outputs[0], ChannelSet::canonical(2));
        assert_eq!(plugin.layout.inputs[0], ChannelSet::canonical(2));
        assert_eq!(plugin.layout.inputs[1], ChannelSet::canonical(0)); // no side input over the bridge

        // a plugin that needs its side input keeps the full layout
        let mut plugin = FakeInstance {
            layout: BusLayout {
                inputs: vec![ChannelSet::canonical(1), ChannelSet::canonical(2)],
                outputs: vec![ChannelSet::canonical(1)],
            },
            needs_side_input: true,
            ..Default::default()
        };
        prepare(&mut plugin, 96000.0, 4096);
        assert_eq!(plugin.prepared, Some((96000.0, 4096)));
        assert_eq!(plugin.layout.inputs[0], ChannelSet::canonical(2));
        assert_eq!(plugin.layout.inputs[1], ChannelSet::canonical(2));
    }

    #[test]
    fn sandboxhost_capture_state_is_base64() {
        let mut plugin = FakeInstance::default();
        assert_eq!(capture_state(&plugin), ""); // empty state -> empty base64
        plugin.set_state_information(b"LXV2\x00\x01");
        assert_eq!(capture_state(&plugin), crate::base64::encode(b"LXV2\x00\x01"));
    }

    #[test]
    fn scan_one_file_with_a_missing_plugin_or_format_writes_an_empty_tree() {
        let mut host = PluginHost::new();
        host.add_format(Box::new(FakeFormat { name: "VST", descriptions: vec![desc("synth", "VST", "s.vst")] }));
        let out = std::env::temp_dir().join(format!("lynx-bridge-scanone-empty-{}.xml", std::process::id()));

        // a plugin path the format does not know: no types, but the answer file is still written
        assert_eq!(scan_one_file(&host, "VST", "missing.dll", &out).unwrap(), 0);
        assert_eq!(std::fs::read_to_string(&out).unwrap(), "<PLUGINS/>");

        // an unknown format name: same
        assert_eq!(scan_one_file(&host, "VST3", "s.vst", &out).unwrap(), 0);
        assert_eq!(std::fs::read_to_string(&out).unwrap(), "<PLUGINS/>");
        let _ = std::fs::remove_file(&out);

        // an output path that cannot be written is an error, not a silent success
        let missing = std::env::temp_dir()
            .join(format!("lynx-bridge-no-such-dir-{}", std::process::id()))
            .join("out.xml");
        assert!(scan_one_file(&host, "VST", "s.vst", &missing).is_err());
    }

    #[test]
    fn scan_one_file_escapes_the_description_xml() {
        let mut host = PluginHost::new();
        host.add_format(Box::new(FakeFormat {
            name: "VST",
            descriptions: vec![desc("A & B <x>", "VST", "odd&name.vst")],
        }));
        let out = std::env::temp_dir().join(format!("lynx-bridge-scanone-escape-{}.xml", std::process::id()));
        assert_eq!(scan_one_file(&host, "VST", "odd&name.vst", &out).unwrap(), 1);
        let text = std::fs::read_to_string(&out).unwrap();
        let _ = std::fs::remove_file(&out);
        let found = crate::plugin::parse_scan_result(&text).unwrap();
        assert_eq!(found[0].name, "A & B <x>");
        assert_eq!(found[0].file_or_identifier, "odd&name.vst");
    }

    #[test]
    fn scan_one_file_writes_the_juce_xml_result() {
        let mut host = PluginHost::new();
        host.add_format(Box::new(FakeFormat { name: "VST", descriptions: vec![desc("synth", "VST", "s.vst")] }));
        let out = std::env::temp_dir().join(format!("lynx-bridge-scanone-{}.xml", std::process::id()));
        let n = scan_one_file(&host, "VST", "s.vst", &out).unwrap();
        assert_eq!(n, 1);
        let text = std::fs::read_to_string(&out).unwrap();
        let _ = std::fs::remove_file(&out);
        let found = crate::plugin::parse_scan_result(&text).unwrap();
        assert_eq!(found.len(), 1);
        assert_eq!(found[0].name, "synth");
        assert_eq!(found[0].plugin_format_name, "VST");
    }
}
