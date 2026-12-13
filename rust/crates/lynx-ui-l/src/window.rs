//! Port of the JUCE-free logic of `src/ui/PluginWindow.cpp`: the crash prompt's text and buttons,
//! the separate-process hint and rule, and the parameter targets "Link all parameters..." queues.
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
}
