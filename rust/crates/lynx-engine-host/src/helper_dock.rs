//! Port of `src/platform/HelperDock.h` (and the command-line policy of `src/core/HelperDock.h`):
//! LYNX's helper processes stay out of macOS's Dock and App Switcher.
//!
//! The policy decision is here; setting `NSApp`'s activation policy is behind [`DockHost`]
//! (macOS only, [`NoDock`] elsewhere: "regular", -1).

/// The helper a command line starts and its policy.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Policy {
    #[default]
    Regular,
    Accessory,
    Prohibited,
}

pub fn name(p: Policy) -> &'static str {
    match p {
        Policy::Regular => "regular",
        Policy::Accessory => "accessory",
        Policy::Prohibited => "prohibited",
    }
}

/// The policy's number (`NSApplicationActivationPolicy`): regular 0 (Dock + ⌘Tab), accessory 1,
/// prohibited 2.
pub fn policy_number(p: Policy) -> i32 {
    match p {
        Policy::Regular => 0,
        Policy::Accessory => 1,
        Policy::Prohibited => 2,
    }
}

/// Splits a command line into arguments (whitespace separated, single or double quotes keep spaces).
pub fn tokenize(command_line: &str) -> Vec<String> {
    let mut args = Vec::new();
    let mut current = String::new();
    let mut has = false;
    let mut quote: Option<char> = None;
    for ch in command_line.chars() {
        match quote {
            Some(q) if ch == q => quote = None,
            Some(_) => current.push(ch),
            None if ch == '"' || ch == '\'' => {
                quote = Some(ch);
                has = true;
            }
            None if ch.is_whitespace() => {
                if has {
                    args.push(std::mem::take(&mut current));
                    has = false;
                }
            }
            None => {
                current.push(ch);
                has = true;
            }
        }
    }
    if has {
        args.push(current);
    }
    args
}

/// The helper a command line starts and its policy. `sandbox_id` is JUCE's worker id of the plugin
/// sandboxes: JUCE passes `--<id>:<pipe name>`.
pub fn for_args(args: &[String], sandbox_id: &str) -> Policy {
    let sandbox_prefix = format!("--{sandbox_id}:");
    for a in args {
        if !sandbox_id.is_empty() && a.starts_with(&sandbox_prefix) {
            return Policy::Accessory;
        }
        if a == "--scan-one" || a == "--pluginthumbs" || a == "--apply-update" {
            return Policy::Accessory;
        }
        if a == "--browser-indexer" || a == "--faulttest" || a == "--recoverychild" {
            return Policy::Prohibited;
        }
    }
    Policy::Regular
}

/// The OS calls that set / read the activation policy.
pub trait DockHost {
    fn set_activation_policy(&self, policy: Policy);
    /// 0 regular, 1 accessory, 2 prohibited; -1 when it is no running application.
    fn activation_policy_of(&self, pid: i32) -> i32;
}

/// Not macOS: nothing changes.
pub struct NoDock;

impl DockHost for NoDock {
    fn set_activation_policy(&self, _policy: Policy) {}
    fn activation_policy_of(&self, _pid: i32) -> i32 {
        -1
    }
}

/// Called first in initialise(): a helper's command line sets NSApp's activation policy before any
/// window or event loop, and once more from the event loop's first message. Returns the policy's name.
pub fn apply_helper_dock_policy(host: &dyn DockHost, command_line: &str, sandbox_id: &str) -> &'static str {
    let policy = for_args(&tokenize(command_line), sandbox_id);
    if policy == Policy::Regular {
        return name(policy);
    }
    host.set_activation_policy(policy);
    name(policy)
}

/// The activation policy macOS has for process `pid`.
pub fn activation_policy_of(host: &dyn DockHost, pid: i32) -> i32 {
    host.activation_policy_of(pid)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Mutex;

    #[test]
    fn arguments_are_tokenized() {
        assert_eq!(tokenize("a  b\tc"), vec!["a", "b", "c"]);
        assert_eq!(tokenize("--x \"a b\" 'c d'"), vec!["--x", "a b", "c d"]);
        assert_eq!(tokenize("  "), Vec::<String>::new());
    }

    #[test]
    fn helpers_get_their_policy() {
        let args = |s: &str| tokenize(s);
        assert_eq!(for_args(&args("lynx file.flp"), ""), Policy::Regular);
        assert_eq!(for_args(&args("--scan-one"), ""), Policy::Accessory);
        assert_eq!(for_args(&args("--pluginthumbs --browser-indexer"), ""), Policy::Accessory); // first wins
        assert_eq!(for_args(&args("--browser-indexer"), ""), Policy::Prohibited);
        assert_eq!(for_args(&args("--faulttest"), ""), Policy::Prohibited);
        assert_eq!(for_args(&args("--recoverychild"), ""), Policy::Prohibited);
        assert_eq!(for_args(&args("--apply-update x"), ""), Policy::Accessory);
        assert_eq!(for_args(&args("--lynx-plugin-host:pipe"), "lynx-plugin-host"), Policy::Accessory);
        assert_eq!(for_args(&args("--lynx-plugin-host:pipe"), ""), Policy::Regular);
        assert_eq!(name(Policy::Accessory), "accessory");
        assert_eq!(policy_number(Policy::Prohibited), 2);
    }

    // Port of tests/HelperDock190urTests.inc `helperdock190ur_helpers_are_not_regular_apps`
    // (the sources-grep case is C++-only and not ported).
    #[test]
    fn helperdock190ur_helpers_are_not_regular_apps() {
        let id = "lynx-plugin-host";
        let a = |v: &[&str]| for_args(&v.iter().map(|s| s.to_string()).collect::<Vec<_>>(), id);
        assert_eq!(a(&["/A/LYNX.app/Contents/MacOS/LYNX", "--lynx-plugin-host:lynx_0a1b"]), Policy::Accessory);
        assert_eq!(a(&["LYNX", "--scan-one", "AudioUnit", "AudioUnit:Effects/aufx,dely,appl", "/tmp/r.xml"]), Policy::Accessory);
        assert_eq!(a(&["LYNX", "--pluginthumbs", "/tmp/t"]), Policy::Accessory);
        assert_eq!(a(&["LYNX", "--apply-update", "s.exe", "C:/LYNX", "12", ""]), Policy::Accessory);
        assert_eq!(a(&["LYNX", "--browser-indexer", "12", "/tmp/roots.txt"]), Policy::Prohibited);
        assert_eq!(a(&["LYNX", "--faulttest", "plain", "/tmp/f"]), Policy::Prohibited);
        assert_eq!(a(&["LYNX", "--recoverychild", "save", "/tmp/r"]), Policy::Prohibited);
        // LYNX's own starts stay regular apps (a Dock icon, ⌘Tab)
        assert_eq!(a(&["LYNX"]), Policy::Regular);
        assert_eq!(a(&["LYNX", "/Users/a/song.flp"]), Policy::Regular);
        assert_eq!(a(&["LYNX", "/Users/a/--scan-one.lynx"]), Policy::Regular);
        assert_eq!(a(&["LYNX", "--lynx-plugin-host"]), Policy::Regular); // (JUCE's worker form has ":<pipe>")
        assert_eq!(a(&["LYNX", "--selftest", "/tmp/s.txt", "/tmp/s.lynx"]), Policy::Regular);
        assert_eq!(for_args(&tokenize("LYNX --lynx-plugin-host:x"), ""), Policy::Regular);
        assert_eq!(name(Policy::Accessory), "accessory");
    }

    struct FakeHost(Mutex<Vec<Policy>>);
    impl DockHost for FakeHost {
        fn set_activation_policy(&self, policy: Policy) {
            self.0.lock().unwrap().push(policy);
        }
        fn activation_policy_of(&self, pid: i32) -> i32 {
            pid
        }
    }

    #[test]
    fn applying_sets_only_helpers() {
        let host = FakeHost(Mutex::new(Vec::new()));
        assert_eq!(apply_helper_dock_policy(&host, "lynx", ""), "regular");
        assert!(host.0.lock().unwrap().is_empty());
        assert_eq!(apply_helper_dock_policy(&host, "--browser-indexer", ""), "prohibited");
        assert_eq!(*host.0.lock().unwrap(), vec![Policy::Prohibited]);
        assert_eq!(activation_policy_of(&host, 42), 42);
        let none = NoDock;
        assert_eq!(apply_helper_dock_policy(&none, "--scan-one", ""), "accessory");
        assert_eq!(activation_policy_of(&none, 42), -1);
    }
}
