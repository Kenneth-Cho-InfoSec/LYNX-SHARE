//! Port of the JUCE-free logic of `src/ui/PluginWindow.cpp`: the crash prompt's text and buttons,
//! the separate-process hint and rule, the parameter targets "Link all parameters..." queues,
//! the wrapper settings page's tabs, the Processing menu, and the small window decisions
//! (module ownership, the build text, the latency line, MIDI port ids).
//! Opening windows, docking and the plugin host itself are host glue.

use lynx_core::midicontrols::CC_BASE;
use lynx_core::song::automation::{AutomationTarget, AutomationTargetKind};

/// "Always run this plugin in a separate process" is offered only when it can change something.
pub fn can_always_run_separately(plugin: &str, sandbox_enabled: bool, already_separate: bool) -> bool {
    !plugin.is_empty() && plugin != "?" && !sandbox_enabled && !already_separate
}

pub fn always_separate_hint() -> &'static str {
    "In a separate process a crash of the plugin cannot take LYNX SHARE down. Its window then opens on its own \
     (it cannot be docked)."
}

/// The main window's "Plugin crashed" prompt.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct CrashPrompt {
    pub title: String,
    pub message: String,
    pub buttons: Vec<String>,
    pub reload: bool,
    pub separate: bool,
}

/// `on_load`: it crashed on its saved settings, so there is no Reload (they would crash it again).
pub fn crash_prompt(plugin: &str, on_load: bool, can_separate: bool) -> CrashPrompt {
    let mut p = CrashPrompt {
        title: "Plugin crashed".to_owned(),
        reload: !on_load,
        separate: can_separate,
        ..Default::default()
    };
    p.message = format!("{plugin} crashed and was switched off.") + "\n\n"
        + "LYNX SHARE and your project kept running (an effect is bypassed, an instrument stays silent). Save your \
           project.";
    if p.reload {
        p.message.push(' ');
        p.message.push_str("Reload starts it again with the settings from the last save or backup.");
        p.buttons.push("Reload".to_owned());
    }
    if p.separate {
        p.message.push_str("\n\n");
        p.message.push_str(always_separate_hint());
        p.buttons.push(format!("Always run {plugin} in a separate process"));
    }
    p.buttons.push("Close".to_owned());
    p
}

/// The module path belongs to this plugin: its file, or a file inside its bundle (a .vst3 / .clap
/// folder). The C++ compares on Windows paths, ignoring case.
pub fn module_of_plugin(module: &str, file: &str) -> bool {
    if file.is_empty() {
        return false;
    }
    let module = module.to_lowercase();
    let file = file.to_lowercase();
    module == file || module.starts_with(&format!("{}\\", file.trim_end_matches(['\\', '/'])))
}

/// FL's Info › Type build text: "" where 32-bit plugins do not run, else the build and how it runs.
pub fn bits_text(bridge32_supported: bool, bridged32: bool, sandboxed_or_dead: bool) -> String {
    if !bridge32_supported {
        return String::new();
    }
    if bridged32 {
        return "  (32bit - bridged)".to_owned();
    }
    let how = if sandboxed_or_dead { "64bit - bridged" } else { "64bit - native" };
    format!("  ({how})")
}

/// A wrapper option row is hidden when it is "Make bridged" and the plugin is a 32-bit one
/// (a 32-bit plugin always runs bridged).
pub fn hidden_option(is_separate_process_option: bool, bridged32: bool) -> bool {
    is_separate_process_option && bridged32
}

/// The id a MIDI port shows in its combo box: the em dash is 1, port 0 is 2, … (-1: no port).
pub fn port_combo_id(port: i32) -> i32 {
    port + 2
}

/// The latency line of the wrapper's Settings page: a hand-set value, the plugin's report, or "none".
pub fn latency_text(override_ms: f32, reported_samples: i32, sample_rate: f64) -> String {
    let text = if override_ms >= 0.0 {
        format!("{} ms (set by hand)", decimals(override_ms as f64, 2))
    } else if reported_samples > 0 {
        format!(
            "{} samples ({} ms)",
            reported_samples,
            decimals(reported_samples as f64 * 1000.0 / sample_rate, 1)
        )
    } else {
        "none".to_owned()
    };
    text + "  \u{25be}"
}

/// A value with `digits` places, as JUCE's String(value, digits) rounds it.
fn decimals(value: f64, digits: u32) -> String {
    let scale = 10f64.powi(digits as i32);
    format!("{:.1$}", (value * scale).round() / scale, digits as usize)
}

/// What one wrapper option row shows.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct OptionRowState {
    pub ticked: bool,
    pub enabled: bool,
}

/// One option toggle's state (`WrapperSettingsPage::refresh`): the buffer sub-options need fixed
/// buffers, "DPI aware" only works on Windows, and with Options › "Run plugins in a separate
/// process" on, "Make bridged" is ticked and cannot be changed.
pub fn wrapper_option_state(
    value: bool,
    needs_fixed: bool,
    fixed_buffers: bool,
    is_dpi_aware: bool,
    windows: bool,
    is_separate_process: bool,
    sandbox_all: bool,
) -> OptionRowState {
    let mut state = OptionRowState { ticked: value, enabled: !needs_fixed || fixed_buffers };
    if is_dpi_aware && !windows {
        state.enabled = false;
    }
    if is_separate_process && sandbox_all {
        state.ticked = true;
        state.enabled = false;
    }
    state
}

/// How many option rows a settings section has. A 32-bit plugin hides "Make bridged" on the
/// Processing page (`hide_separate`), as `WrapperSettingsPage::showTab` does.
pub fn wrapper_section_rows<'a>(
    options: impl IntoIterator<Item = (&'a str, bool)>,
    section: &str,
    hide_separate: bool,
) -> usize {
    options
        .into_iter()
        .filter(|(s, separate)| *s == section && !(hide_separate && *separate))
        .count()
}

/// The pitch-bend range box is only usable while the range is sent.
pub fn bend_range_enabled(send_bend_range: bool) -> bool {
    send_bend_range
}

/// The fixed-velocity box is only usable in the fixed velocity mode.
pub fn fixed_velocity_enabled(velocity_mode: i32, fixed_mode: i32) -> bool {
    velocity_mode == fixed_mode
}

/// One entry of the wrapper's Processing menu.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ProcessingNode {
    Item {
        text: String,
        enabled: bool,
        ticked: bool,
        action: Option<ProcessingAction>,
    },
    Sub {
        text: String,
        items: Vec<ProcessingNode>,
    },
}

/// What a Processing menu entry changes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ProcessingAction {
    FixedBuffers,
    MaxSizeBuffers,
    HostMaxBuffer,
    SeparateProcess,
    AlwaysSeparate,
    Threaded,
    AllowSmartDisable,
    MidiInPort(i32),
}

/// The plugin fields `pluginProcessingMenu` reads.
#[derive(Clone, Debug, PartialEq)]
pub struct ProcessingState {
    pub name: String,
    pub fixed_buffers: bool,
    pub max_size_buffers: bool,
    pub host_max_buffer: bool,
    pub separate_process: bool,
    pub threaded: bool,
    pub allow_smart_disable: bool,
    pub midi_in_port: i32,
}

impl Default for ProcessingState {
    fn default() -> Self {
        // FL's defaults: threaded and smart disable allowed, no MIDI input port.
        Self {
            name: String::new(),
            fixed_buffers: false,
            max_size_buffers: false,
            host_max_buffer: false,
            separate_process: false,
            threaded: true,
            allow_smart_disable: true,
            midi_in_port: -1,
        }
    }
}

fn processing_item(text: String, enabled: bool, ticked: bool, action: ProcessingAction) -> ProcessingNode {
    ProcessingNode::Item { text, enabled, ticked, action: Some(action) }
}

/// The wrapper's Processing menu: the buffer options (the sub-options need fixed buffers), the
/// separate-process choices, and the MIDI input port. `sandbox_all`: Options runs every plugin in
/// a separate process; `bridged32`: this plugin is a 32-bit one; `always_separate`: the plugin is
/// on "always in its own process" in every project.
pub fn processing_menu(
    state: &ProcessingState,
    sandbox_all: bool,
    bridged32: bool,
    always_separate: bool,
) -> Vec<ProcessingNode> {
    let mut menu = Vec::new();
    menu.push(processing_item(
        "Use fixed size buffers (adds latency)".to_owned(),
        true,
        state.fixed_buffers,
        ProcessingAction::FixedBuffers,
    ));
    menu.push(processing_item(
        "Process maximum size buffers (more latency, only when necessary)".to_owned(),
        state.fixed_buffers,
        state.fixed_buffers && state.max_size_buffers,
        ProcessingAction::MaxSizeBuffers,
    ));
    menu.push(processing_item(
        "Use maximum buffer size from host".to_owned(),
        state.fixed_buffers,
        state.fixed_buffers && state.host_max_buffer,
        ProcessingAction::HostMaxBuffer,
    ));
    if !bridged32 {
        menu.push(processing_item(
            if sandbox_all {
                "Run in a separate process (on for all plugins in Options)".to_owned()
            } else {
                "Run in a separate process".to_owned()
            },
            !sandbox_all,
            sandbox_all || state.separate_process,
            ProcessingAction::SeparateProcess,
        ));
    }
    if !sandbox_all && !bridged32 && !state.name.is_empty() {
        menu.push(processing_item(
            format!("Always run {} in a separate process", state.name),
            true,
            always_separate,
            ProcessingAction::AlwaysSeparate,
        ));
    }
    menu.push(processing_item(
        "Allow threaded processing".to_owned(),
        true,
        state.threaded,
        ProcessingAction::Threaded,
    ));
    menu.push(processing_item(
        "Allow smart disable".to_owned(),
        true,
        state.allow_smart_disable,
        ProcessingAction::AllowSmartDisable,
    ));
    let mut ports = vec![processing_item(
        "None".to_owned(),
        true,
        state.midi_in_port < 0,
        ProcessingAction::MidiInPort(-1),
    )];
    for port in 0..32 {
        ports.push(processing_item(
            format!("Port {port}"),
            true,
            state.midi_in_port == port,
            ProcessingAction::MidiInPort(port),
        ));
    }
    menu.push(ProcessingNode::Sub {
        text: if state.midi_in_port >= 0 {
            format!("MIDI input port ({})", state.midi_in_port)
        } else {
            "MIDI input port".to_owned()
        },
        items: ports,
    });
    menu
}

/// Every parameter of a plugin as an automation target (FL: every parameter of the plugin):
/// only channel / effect parameter targets, indexes below the MIDI CC block.
pub fn all_parameter_targets(base: AutomationTarget, parameter_count: usize) -> Vec<AutomationTarget> {
    if base.kind != AutomationTargetKind::ChannelParam && base.kind != AutomationTargetKind::EffectParam {
        return Vec::new();
    }
    let count = parameter_count.min(CC_BASE as usize);
    (0..count)
        .map(|i| AutomationTarget { param: i as i32, ..base })
        .collect()
}

/// The wrapper settings page's tabs.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum WrapperPage {
    #[default]
    Settings,
    Processing,
    Troubleshooting,
}

pub const WRAPPER_PAGES: [WrapperPage; 3] =
    [WrapperPage::Settings, WrapperPage::Processing, WrapperPage::Troubleshooting];

pub fn wrapper_page_name(page: WrapperPage) -> &'static str {
    match page {
        WrapperPage::Settings => "Settings",
        WrapperPage::Processing => "Processing",
        WrapperPage::Troubleshooting => "Troubleshooting",
    }
}

/// The page of a tab index (0 Settings, 1 Processing, 2 Troubleshooting; anything else Settings).
pub fn wrapper_page_at(tab: i32) -> WrapperPage {
    match tab {
        1 => WrapperPage::Processing,
        2 => WrapperPage::Troubleshooting,
        _ => WrapperPage::Settings,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn wrapper_pages() {
        assert_eq!(WRAPPER_PAGES.len(), 3);
        assert_eq!(wrapper_page_at(0), WrapperPage::Settings);
        assert_eq!(wrapper_page_at(1), WrapperPage::Processing);
        assert_eq!(wrapper_page_at(2), WrapperPage::Troubleshooting);
        assert_eq!(wrapper_page_at(9), WrapperPage::Settings);
        assert_eq!(wrapper_page_name(WrapperPage::Processing), "Processing");
    }

    #[test]
    fn separate_process_rule() {
        assert!(can_always_run_separately("Surge XT", false, false));
        assert!(!can_always_run_separately("", false, false));
        assert!(!can_always_run_separately("?", false, false));
        assert!(!can_always_run_separately("Surge XT", true, false));
        assert!(!can_always_run_separately("Surge XT", false, true));
    }

    #[test]
    fn crash_prompt_text_and_buttons() {
        let p = crash_prompt("Surge XT", false, true);
        assert_eq!(p.title, "Plugin crashed");
        assert!(p.reload && p.separate);
        assert!(p.message.starts_with("Surge XT crashed and was switched off."));
        assert!(p.message.contains(always_separate_hint()));
        assert_eq!(
            p.buttons,
            vec!["Reload", "Always run Surge XT in a separate process", "Close"]
        );

        // on load there is no Reload; without the separate option only Close is left
        let q = crash_prompt("Pad", true, false);
        assert!(!q.reload && !q.separate);
        assert_eq!(q.buttons, vec!["Close"]);
        assert!(!q.message.contains("Reload starts it again"));
    }

    #[test]
    fn parameter_targets() {
        let base = AutomationTarget {
            kind: AutomationTargetKind::EffectParam,
            index: 2,
            slot: 3,
            param: 0,
        };
        let targets = all_parameter_targets(base, 3);
        assert_eq!(targets.len(), 3);
        assert_eq!(targets[2], AutomationTarget { param: 2, ..base });
        // MIDI CC indexes are not plugin parameters
        assert_eq!(all_parameter_targets(base, CC_BASE as usize + 10).len(), CC_BASE as usize);
        // a target that is not a parameter gets nothing
        let none = AutomationTarget { kind: AutomationTargetKind::MixerVolume, ..base };
        assert!(all_parameter_targets(none, 5).is_empty());
    }

    /// Derived from `PluginWindow.cpp`'s `moduleOfPlugin`: the plugin's file, or a file in its bundle.
    #[test]
    fn a_module_belongs_to_its_plugin_file_or_bundle() {
        assert!(module_of_plugin("C:\\Plugins\\Serum.vst3", "C:\\Plugins\\Serum.vst3"));
        assert!(module_of_plugin("c:\\plugins\\serum.VST3", "C:\\Plugins\\Serum.vst3")); // case differs
        assert!(!module_of_plugin("C:/Plugins/Serum.vst3", "C:\\Plugins\\Serum.vst3")); // the C++ compares the path text as it is
        assert!(module_of_plugin("C:\\Plugins\\Serum.vst3\\Contents\\x64\\Serum.dll", "C:\\Plugins\\Serum.vst3\\"));
        assert!(!module_of_plugin("C:\\Plugins\\Serum2.vst3", "C:\\Plugins\\Serum.vst3")); // not a prefix of another name
        assert!(!module_of_plugin("C:\\Plugins\\Serum.vst3x\\a.dll", "C:\\Plugins\\Serum.vst3"));
        assert!(!module_of_plugin("C:\\Plugins\\Serum.vst3", "")); // no file: nothing belongs to it
    }

    /// Derived from the wrapper Settings page's `bitsText`.
    #[test]
    fn the_build_text_says_how_the_plugin_runs() {
        assert_eq!(bits_text(false, false, false), "");
        assert_eq!(bits_text(true, true, false), "  (32bit - bridged)");
        assert_eq!(bits_text(true, false, false), "  (64bit - native)");
        assert_eq!(bits_text(true, false, true), "  (64bit - bridged)");
        assert!(hidden_option(true, true));
        assert!(!hidden_option(true, false));
        assert!(!hidden_option(false, true));
    }

    /// Derived from `inPort.setSelectedId (ref->midiInPort + 2)`.
    #[test]
    fn midi_ports_map_to_combo_ids() {
        assert_eq!(port_combo_id(-1), 1);
        assert_eq!(port_combo_id(0), 2);
        assert_eq!(port_combo_id(31), 33);
    }

    /// Derived from the Settings page's latency line.
    #[test]
    fn latency_text_prefers_a_hand_set_value() {
        assert_eq!(latency_text(-1.0, 480, 48000.0), "480 samples (10.0 ms)  \u{25be}");
        assert_eq!(latency_text(12.5, 480, 48000.0), "12.50 ms (set by hand)  \u{25be}");
        assert_eq!(latency_text(-1.0, 0, 48000.0), "none  \u{25be}");
        assert_eq!(latency_text(0.0, 0, 48000.0), "0.00 ms (set by hand)  \u{25be}");
    }

    fn item_text(n: &ProcessingNode) -> &str {
        match n {
            ProcessingNode::Item { text, .. } | ProcessingNode::Sub { text, .. } => text,
        }
    }

    /// Derived from `pluginProcessingMenu` in `PluginWindow.cpp`.
    #[test]
    fn processing_menu_follows_the_plugin_options() {
        let s = ProcessingState::default();
        let menu = processing_menu(&s, false, false, false);
        assert_eq!(menu.len(), 7);
        assert_eq!(item_text(&menu[0]), "Use fixed size buffers (adds latency)");
        // the buffer sub-options need fixed buffers
        for i in 1..=2 {
            assert!(matches!(menu[i], ProcessingNode::Item { enabled: false, ticked: false, .. }));
        }
        assert!(matches!(menu[3], ProcessingNode::Item { enabled: true, ticked: false, .. }));
        // no "Always run" for an unnamed plugin
        assert_eq!(item_text(&menu[4]), "Allow threaded processing");
        assert!(matches!(menu[4], ProcessingNode::Item { ticked: true, .. }));
        assert_eq!(item_text(&menu[5]), "Allow smart disable");

        let mut fixed = s.clone();
        fixed.fixed_buffers = true;
        fixed.max_size_buffers = true;
        let menu = processing_menu(&fixed, false, false, false);
        assert!(matches!(menu[1], ProcessingNode::Item { enabled: true, ticked: true, .. }));
        assert!(matches!(menu[2], ProcessingNode::Item { enabled: true, ticked: false, .. }));

        // Options runs every plugin in a separate process: the item says so and cannot be changed
        let menu = processing_menu(&s, true, false, false);
        assert!(matches!(&menu[3], ProcessingNode::Item { text, enabled: false, ticked: true, .. }
            if text == "Run in a separate process (on for all plugins in Options)"));

        // a named plugin, always separate: its own item, ticked
        let mut named = s.clone();
        named.name = "Serum".into();
        let menu = processing_menu(&named, false, false, true);
        assert_eq!(item_text(&menu[4]), "Always run Serum in a separate process");
        assert!(matches!(menu[4], ProcessingNode::Item { ticked: true, .. }));

        // a 32-bit plugin always runs bridged: neither separate-process item
        let menu = processing_menu(&named, false, true, true);
        assert!(!menu.iter().any(|n| item_text(n).starts_with("Run in a separate")));
        assert!(!menu.iter().any(|n| item_text(n).starts_with("Always run")));
        assert_eq!(menu.len(), 6);

        // the MIDI port submenu: None and 32 ports, the current one ticked
        let mut port = s.clone();
        port.midi_in_port = 5;
        let menu = processing_menu(&port, false, false, false);
        let Some(ProcessingNode::Sub { text, items }) = menu.last() else { panic!("no port submenu") };
        assert_eq!(text, "MIDI input port (5)");
        assert_eq!(items.len(), 33);
        assert!(matches!(&items[0], ProcessingNode::Item { text, ticked: false, .. } if text == "None"));
        assert!(matches!(&items[6], ProcessingNode::Item { text, ticked: true, .. } if text == "Port 5"));
    }

    /// Derived from `WrapperSettingsPage::refresh` and `showTab` in `PluginWindow.cpp`.
    #[test]
    fn wrapper_option_rows_follow_the_plugin() {
        // an ordinary option is its value, always usable
        assert_eq!(
            wrapper_option_state(true, false, false, false, true, false, false),
            OptionRowState { ticked: true, enabled: true }
        );
        // the buffer sub-options need fixed buffers
        assert_eq!(
            wrapper_option_state(true, true, false, false, true, false, false),
            OptionRowState { ticked: true, enabled: false }
        );
        assert_eq!(
            wrapper_option_state(false, true, true, false, true, false, false),
            OptionRowState { ticked: false, enabled: true }
        );
        // DPI aware is Windows' only
        assert!(!wrapper_option_state(false, false, false, true, false, false, false).enabled);
        assert!(wrapper_option_state(false, false, false, true, true, false, false).enabled);
        // every plugin in a separate process: Make bridged is on and locked
        assert_eq!(
            wrapper_option_state(false, false, false, false, true, true, true),
            OptionRowState { ticked: true, enabled: false }
        );
        assert_eq!(
            wrapper_option_state(false, false, false, false, true, true, false),
            OptionRowState { ticked: false, enabled: true }
        );

        let options = [("Processing", true), ("Processing", false), ("MIDI", false), ("GUI", false), ("GUI", false)];
        assert_eq!(wrapper_section_rows(options, "MIDI", false), 1);
        assert_eq!(wrapper_section_rows(options, "GUI", false), 2);
        assert_eq!(wrapper_section_rows(options, "Processing", false), 2);
        assert_eq!(wrapper_section_rows(options, "Processing", true), 1); // 32-bit: Make bridged hidden
        assert_eq!(wrapper_section_rows(options, "Nope", false), 0);

        assert!(bend_range_enabled(true) && !bend_range_enabled(false));
        assert!(fixed_velocity_enabled(2, 2) && !fixed_velocity_enabled(1, 2));
    }
}
