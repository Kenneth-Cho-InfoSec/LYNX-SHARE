//! Port of `src/platform/HelperDock.h` / `HelperDockMac.mm` (issue #385, round 190ur), with the policy table of
//! `src/core/HelperDock.h`: LYNX's helper processes stay out of macOS's Dock and App Switcher.
//!
//! The policy:
//!  - accessory: no Dock icon, not in Cmd-Tab, but its windows can be clicked and typed into (the plugin sandbox,
//!    the scan child, the thumbnail editors, the updater copy);
//!  - prohibited: a pure background process (the Browser indexer, the self-test's crash children);
//!  - regular: LYNX itself.
//!
//! `NSApp`'s activation policy is set on macOS; elsewhere nothing changes and the policy is just reported. The async
//! re-apply after `finishLaunching` is the JUCE event-loop glue and is not part of this module.

/// The policy a helper's command line gets.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Policy {
    Regular,
    Accessory,
    Prohibited,
}

impl Policy {
    pub fn name(self) -> &'static str {
        match self {
            Policy::Regular => "regular",
            Policy::Accessory => "accessory",
            Policy::Prohibited => "prohibited",
        }
    }

    /// The AppKit NSApplicationActivationPolicy number: regular = 0, accessory = 1, prohibited = 2. Portable, so the
    /// mapping is tested on every OS (only macOS uses it).
    pub fn activation_policy_number(self) -> i64 {
        match self {
            Policy::Regular => 0,
            Policy::Accessory => 1,
            Policy::Prohibited => 2,
        }
    }
}

/// JUCE's worker id of the plugin sandboxes (`engine/PluginSandbox.h` `pluginSandboxId`): the sandbox's command line is
/// `--<id>:<pipe name>`.
pub const PLUGIN_SANDBOX_ID: &str = "lynx-plugin-host";

/// The helper a command line starts and its policy.
pub fn for_args(args: &[&str], sandbox_id: &str) -> Policy {
    let sandbox_prefix = format!("--{sandbox_id}:");
    for a in args {
        if !sandbox_id.is_empty() && a.starts_with(&sandbox_prefix) {
            return Policy::Accessory;
        }
        if matches!(*a, "--scan-one" | "--pluginthumbs" | "--apply-update") {
            return Policy::Accessory;
        }
        if matches!(*a, "--browser-indexer" | "--faulttest" | "--recoverychild") {
            return Policy::Prohibited;
        }
    }
    Policy::Regular
}

/// Splits a command line the way JUCE's `StringArray::fromTokens` does for LYNX's own flags: whitespace separated,
/// double quotes group, a backslash escapes inside them.
pub fn tokens(command_line: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut current = String::new();
    let mut quoted = false;
    let mut chars = command_line.chars().peekable();
    while let Some(c) = chars.next() {
        match c {
            '"' => quoted = !quoted,
            '\\' if quoted => {
                if let Some(next) = chars.next() {
                    current.push(next);
                }
            }
            c if c.is_whitespace() && !quoted => {
                if !current.is_empty() {
                    out.push(std::mem::take(&mut current));
                }
            }
            c => current.push(c),
        }
    }
    if !current.is_empty() {
        out.push(current);
    }
    out
}

/// The async re-apply is scheduled only for a non-regular policy (the C++ returns before `callAsync` for regular).
pub fn should_schedule_async_reapply(policy: Policy) -> bool {
    policy != Policy::Regular
}

/// The async re-apply's check (`HelperDockMac.mm`): set the policy again only when finishing the launch changed it.
pub fn needs_reapply(current: i64, wanted: i64) -> bool {
    current != wanted
}

/// Called first in `initialise()`: a helper's command line sets `NSApp`'s activation policy before any window or
/// event loop. Returns the policy's name.
pub fn apply_helper_dock_policy(command_line: &str) -> &'static str {
    let args = tokens(command_line);
    let args: Vec<&str> = args.iter().map(String::as_str).collect();
    let policy = for_args(&args, PLUGIN_SANDBOX_ID);
    #[cfg(target_os = "macos")]
    if policy != Policy::Regular {
        let number = policy.activation_policy_number();
        // SAFETY: NSApp exists by the time initialise() runs (JUCE made it); the ObjC calls use documented selectors,
        // and the second one runs on the main queue after finishLaunching.
        unsafe {
            crate::helper_dock_mac::set_activation_policy(number);
            crate::helper_dock_mac::reapply_activation_policy(number);
        }
    }
    policy.name()
}

/// The activation policy macOS has for process `pid`: 0 regular (Dock + Cmd-Tab), 1 accessory, 2 prohibited; -1 when
/// it is no running application of LaunchServices.
pub fn activation_policy_of(pid: i32) -> i32 {
    #[cfg(target_os = "macos")]
    {
        // SAFETY: documented AppKit calls with a valid pid; a missing application is nil and returns -1.
        unsafe { crate::helper_dock_mac::activation_policy_of(pid) }
    }
    #[cfg(not(target_os = "macos"))]
    {
        let _ = pid;
        -1
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    // tests/HelperDock190urTests.inc
    #[test]
    fn helpers_are_not_regular_apps() {
        let id = "lynx-plugin-host";
        assert_eq!(for_args(&["/A/LYNX.app/Contents/MacOS/LYNX", "--lynx-plugin-host:lynx_0a1b"], id), Policy::Accessory);
        assert_eq!(for_args(&["LYNX", "--scan-one", "AudioUnit", "AudioUnit:Effects/aufx,dely,appl", "/tmp/r.xml"], id), Policy::Accessory);
        assert_eq!(for_args(&["LYNX", "--pluginthumbs", "/tmp/t"], id), Policy::Accessory);
        assert_eq!(for_args(&["LYNX", "--apply-update", "s.exe", "C:/LYNX", "12", ""], id), Policy::Accessory);
        assert_eq!(for_args(&["LYNX", "--browser-indexer", "12", "/tmp/roots.txt"], id), Policy::Prohibited);
        assert_eq!(for_args(&["LYNX", "--faulttest", "plain", "/tmp/f"], id), Policy::Prohibited);
        assert_eq!(for_args(&["LYNX", "--recoverychild", "save", "/tmp/r"], id), Policy::Prohibited);
        // LYNX's own starts stay regular apps
        assert_eq!(for_args(&["LYNX"], id), Policy::Regular);
        assert_eq!(for_args(&["LYNX", "/Users/a/song.flp"], id), Policy::Regular);
        assert_eq!(for_args(&["LYNX", "/Users/a/--scan-one.lynx"], id), Policy::Regular);
        assert_eq!(for_args(&["LYNX", "--lynx-plugin-host"], id), Policy::Regular); // (JUCE's worker form has ":<pipe>")
        assert_eq!(for_args(&["LYNX", "--selftest", "/tmp/s.txt", "/tmp/s.lynx"], id), Policy::Regular);
        assert_eq!(for_args(&["LYNX", "--lynx-plugin-host:x"], ""), Policy::Regular);
        assert_eq!(Policy::Accessory.name(), "accessory");
    }

    #[test]
    fn the_activation_policy_numbers_match_appkit() {
        assert_eq!(Policy::Regular.activation_policy_number(), 0);
        assert_eq!(Policy::Accessory.activation_policy_number(), 1);
        assert_eq!(Policy::Prohibited.activation_policy_number(), 2);
    }

    #[test]
    fn command_lines_split_like_juce() {
        assert_eq!(tokens("LYNX --scan-one \"AudioUnit:Effects/aufx,dely,appl\" /tmp/r.xml"),
                   vec!["LYNX", "--scan-one", "AudioUnit:Effects/aufx,dely,appl", "/tmp/r.xml"]);
        assert_eq!(tokens("\"/A/LYNX.app/Contents/MacOS/LYNX\" --lynx-plugin-host:x"),
                   vec!["/A/LYNX.app/Contents/MacOS/LYNX", "--lynx-plugin-host:x"]);
        assert!(tokens("   ").is_empty());
    }

    #[test]
    fn the_async_reapply_is_for_helpers_whose_policy_changed() {
        assert!(!should_schedule_async_reapply(Policy::Regular));
        assert!(should_schedule_async_reapply(Policy::Accessory));
        assert!(should_schedule_async_reapply(Policy::Prohibited));
        assert!(!needs_reapply(1, 1));
        assert!(needs_reapply(0, 1)); // finishLaunching put the bundle's regular policy back
        assert!(needs_reapply(1, 2));
    }

    #[cfg(not(target_os = "macos"))]
    #[test]
    fn elsewhere_the_policy_is_only_reported() {
        assert_eq!(apply_helper_dock_policy("LYNX --scan-one x"), "accessory");
        assert_eq!(apply_helper_dock_policy("LYNX"), "regular");
        assert_eq!(activation_policy_of(std::process::id() as i32), -1);
    }
}
