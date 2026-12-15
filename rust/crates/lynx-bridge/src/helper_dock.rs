//! `src/platform/HelperDock.h` / `HelperDockMac.mm`, with the policy table of `src/core/HelperDock.h`: LYNX's
//! helper processes stay out of macOS's Dock and App Switcher.
//!
//! The 32-bit bridge is one of the helpers (`--lynx-plugin-host:<pipe>`), so the policy lives here too. The
//! same portable policy is in `lynx-platform-b`'s `helper_dock`; it is kept here as well because this crate
//! must build on its own (that crate currently has an unrelated compile error). Setting `NSApp`'s activation
//! policy is macOS glue and is `cfg(target_os = "macos")`.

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
}

/// JUCE's worker id of the plugin sandboxes (`engine/PluginSandbox.h` `pluginSandboxId`): the sandbox's
/// command line is `--<id>:<pipe name>`.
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

/// Splits a command line the way JUCE's `StringArray::fromTokens` does for LYNX's own flags: whitespace
/// separated, double quotes group, a backslash escapes inside them.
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

/// Called first in `initialise()`: a helper's command line gets its activation policy before any window or
/// event loop. Returns the policy's name (the policy is set on macOS only).
pub fn apply_helper_dock_policy(command_line: &str) -> &'static str {
    let args = tokens(command_line);
    let args: Vec<&str> = args.iter().map(String::as_str).collect();
    let policy = for_args(&args, PLUGIN_SANDBOX_ID);
    #[cfg(target_os = "macos")]
    if policy != Policy::Regular {
        // SAFETY: NSApp exists by the time initialise() runs (JUCE made it); the ObjC calls use documented selectors.
        unsafe { mac::set_activation_policy(policy) };
    }
    policy.name()
}

/// The activation policy macOS has for process `pid`: 0 regular (Dock + Cmd-Tab), 1 accessory, 2 prohibited;
/// -1 when it is no running application of LaunchServices.
pub fn activation_policy_of(pid: i32) -> i32 {
    #[cfg(target_os = "macos")]
    {
        // SAFETY: documented AppKit calls with a valid pid; a missing application is nil and returns -1.
        unsafe { mac::activation_policy_of(pid) }
    }
    #[cfg(not(target_os = "macos"))]
    {
        let _ = pid;
        -1
    }
}

#[cfg(target_os = "macos")]
mod mac {
    use super::Policy;
    use std::ffi::{c_char, c_void};

    unsafe extern "C" {
        fn objc_getClass(name: *const c_char) -> *mut c_void;
        fn sel_registerName(name: *const c_char) -> *mut c_void;
        fn objc_msgSend();
    }

    type MsgPtr = *mut c_void;
    type Shared = unsafe extern "C" fn(MsgPtr, MsgPtr) -> MsgPtr;
    type SetPolicy = unsafe extern "C" fn(MsgPtr, MsgPtr, i64) -> i8;
    type GetPolicy = unsafe extern "C" fn(MsgPtr, MsgPtr) -> i64;
    type Running = unsafe extern "C" fn(MsgPtr, MsgPtr, i32) -> MsgPtr;

    fn class(name: &str) -> MsgPtr {
        let c = std::ffi::CString::new(name).unwrap();
        // SAFETY: the runtime class name is a valid NUL-terminated string.
        unsafe { objc_getClass(c.as_ptr()) }
    }

    fn sel(name: &str) -> MsgPtr {
        let c = std::ffi::CString::new(name).unwrap();
        // SAFETY: the selector name is a valid NUL-terminated string.
        unsafe { sel_registerName(c.as_ptr()) }
    }

    pub unsafe fn set_activation_policy(policy: Policy) {
        // NSApplicationActivationPolicy: regular = 0, accessory = 1, prohibited = 2
        let value = match policy {
            Policy::Regular => 0,
            Policy::Accessory => 1,
            Policy::Prohibited => 2,
        };
        // SAFETY: NSApplication responds to sharedApplication and setActivationPolicy:; the signatures match ObjC's.
        let app = (std::mem::transmute::<*const (), Shared>(objc_msgSend as *const ()))(class("NSApplication"), sel("sharedApplication"));
        if !app.is_null() {
            (std::mem::transmute::<*const (), SetPolicy>(objc_msgSend as *const ()))(app, sel("setActivationPolicy:"), value);
        }
    }

    pub unsafe fn activation_policy_of(pid: i32) -> i32 {
        // SAFETY: NSRunningApplication responds to runningApplicationWithProcessIdentifier:; a nil result is checked.
        let running = std::mem::transmute::<*const (), Running>(objc_msgSend as *const ());
        let app = running(class("NSRunningApplication"), sel("runningApplicationWithProcessIdentifier:"), pid);
        if app.is_null() {
            return -1;
        }
        // SAFETY: an NSRunningApplication responds to activationPolicy.
        match (std::mem::transmute::<*const (), GetPolicy>(objc_msgSend as *const ()))(app, sel("activationPolicy")) {
            0 => 0,
            1 => 1,
            2 => 2,
            _ => -1,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_support::Rng;

    // tests/HelperDock190urTests.inc
    #[test]
    fn helpers_are_not_regular_apps() {
        let id = "lynx-plugin-host";
        assert_eq!(for_args(&["LYNX", "--lynx-plugin-host:lynx_0a1b"], id), Policy::Accessory);
        assert_eq!(for_args(&["LYNX", "--scan-one", "VST", "a", "b"], id), Policy::Accessory);
        assert_eq!(for_args(&["LYNX", "--pluginthumbs", "/tmp/t"], id), Policy::Accessory);
        assert_eq!(for_args(&["LYNX", "--apply-update", "s", "C:/LYNX"], id), Policy::Accessory);
        assert_eq!(for_args(&["LYNX", "--browser-indexer"], id), Policy::Prohibited);
        assert_eq!(for_args(&["LYNX", "--faulttest"], id), Policy::Prohibited);
        assert_eq!(for_args(&["LYNX", "--recoverychild"], id), Policy::Prohibited);
        assert_eq!(for_args(&["LYNX"], id), Policy::Regular);
        assert_eq!(for_args(&["LYNX", "/a/--scan-one.lynx"], id), Policy::Regular);
        assert_eq!(for_args(&["LYNX", "--lynx-plugin-host"], id), Policy::Regular); // (JUCE's worker form has ":<pipe>")
        assert_eq!(for_args(&["LYNX", "--lynx-plugin-host:x"], ""), Policy::Regular);
        assert_eq!(Policy::Accessory.name(), "accessory");
    }

    #[test]
    fn command_lines_split_like_juce() {
        assert_eq!(
            tokens("LYNX --scan-one \"AudioUnit:Effects/aufx,dely,appl\" /tmp/r.xml"),
            vec!["LYNX", "--scan-one", "AudioUnit:Effects/aufx,dely,appl", "/tmp/r.xml"]
        );
        assert_eq!(tokens("\"/A/LYNX.app/Contents/MacOS/LYNX\" --lynx-plugin-host:x"), vec!["/A/LYNX.app/Contents/MacOS/LYNX", "--lynx-plugin-host:x"]);
        assert!(tokens("   ").is_empty());
    }

    #[test]
    fn the_first_matching_helper_flag_wins() {
        // forArgs returns from the loop at the first match: the order of the arguments decides.
        let id = "lynx-plugin-host";
        assert_eq!(for_args(&["--scan-one", "--faulttest"], id), Policy::Accessory);
        assert_eq!(for_args(&["--faulttest", "--scan-one"], id), Policy::Prohibited);
        assert_eq!(for_args(&["--lynx-plugin-host:x", "--browser-indexer"], id), Policy::Accessory);
        assert_eq!(for_args(&["--recoverychild", "--lynx-plugin-host:x"], id), Policy::Prohibited);
    }

    #[test]
    fn the_sandbox_prefix_is_exact_and_id_specific() {
        // `a.compare (0, prefix.size(), "--" + sandboxId + ":") == 0`, and only when the id is not empty.
        let id = "lynx-plugin-host";
        assert_eq!(for_args(&[], id), Policy::Regular);
        assert_eq!(for_args(&["LYNX", "--lynx-plugin-host:"], id), Policy::Accessory); // an empty pipe name is still the worker form
        assert_eq!(for_args(&["LYNX", "--lynx-plugin-hostx"], id), Policy::Regular);
        assert_eq!(for_args(&["LYNX", "--lynx-plugin-host:x"], "lynx"), Policy::Regular);
        assert_eq!(for_args(&["LYNX", "--other-host:x"], "other-host"), Policy::Accessory);
        // the other helper flags do not need the sandbox id
        assert_eq!(for_args(&["--browser-indexer"], ""), Policy::Prohibited);
        assert_eq!(for_args(&["--apply-update"], ""), Policy::Accessory);
    }

    #[test]
    fn quotes_join_and_escapes_stay_inside_them() {
        assert!(tokens("").is_empty());
        assert_eq!(tokens("ab\"c d\"e"), vec!["abc de"]); // a quoted part joins its neighbours
        assert_eq!(tokens("\"one two\""), vec!["one two"]);
        assert_eq!(tokens(r"C:\dir\file --x"), vec![r"C:\dir\file", "--x"]); // outside quotes a backslash is literal
        assert_eq!(tokens("\"a\\ b\" c"), vec!["a b", "c"]); // inside quotes it escapes the space
        assert_eq!(tokens("a\tb\nc"), vec!["a", "b", "c"]);
    }

    #[cfg(not(target_os = "macos"))]
    #[test]
    fn elsewhere_the_policy_is_only_reported() {
        assert_eq!(apply_helper_dock_policy("LYNX --scan-one x"), "accessory");
        assert_eq!(apply_helper_dock_policy("LYNX"), "regular");
        assert_eq!(activation_policy_of(std::process::id() as i32), -1);
    }

    /// One token rendered as a mix of bare and quoted segments; returns the token and its text.
    fn random_token(rng: &mut Rng) -> (String, String) {
        const BARE: &[char] = &['a', 'Z', '0', '-', ':', '/', '.', '_', '=', ',', 'é', '中'];
        const QUOTED: &[char] = &['a', ' ', '\t', '-', ':', '/', '.', '_', ',', 'é', '中'];
        let mut token = String::new();
        let mut text = String::new();
        for _ in 0..1 + rng.below(3) {
            let len = 1 + rng.below(4);
            if rng.chance(50) {
                let segment: String = (0..len).map(|_| *rng.pick(BARE)).collect();
                token.push_str(&segment);
                text.push_str(&segment);
            } else {
                let segment: String = (0..len).map(|_| *rng.pick(QUOTED)).collect();
                token.push_str(&segment);
                text.push('"');
                text.push_str(&segment);
                text.push('"');
            }
        }
        (token, text)
    }

    #[test]
    fn generated_command_lines_tokenize_back_to_their_parts() {
        const SPACES: &[char] = &[' ', '\t', '\n', '\r'];
        let mut rng = Rng::new(0x5EED_0003);
        for _ in 0..300 {
            let count = rng.below(5);
            let mut expected = Vec::new();
            let mut line = String::new();
            for i in 0..count {
                if i > 0 {
                    for _ in 0..1 + rng.below(2) {
                        line.push(*rng.pick(SPACES));
                    }
                }
                let (token, text) = random_token(&mut rng);
                expected.push(token);
                line.push_str(&text);
            }
            if rng.chance(50) {
                line.push(*rng.pick(SPACES));
            }
            assert_eq!(tokens(&line), expected, "{line:?}");
        }
    }

    #[test]
    fn arbitrary_command_lines_never_invent_characters() {
        const CHARS: &[char] = &['"', '\\', ' ', '\t', '\n', '\r', 'a', '-', ':', 'é', '\0', '中'];
        let mut rng = Rng::new(0x5EED_0004);
        for _ in 0..300 {
            let line: String = (0..rng.below(32)).map(|_| *rng.pick(CHARS)).collect();
            let split = tokens(&line);
            // quotes and escaping backslashes are dropped, never added
            let kept: usize = split.iter().map(|token| token.chars().count()).sum();
            assert!(kept <= line.chars().count(), "{line:?} -> {split:?}");
            // a second pass over the joined output keeps the tokens that are plain words
            if split.iter().all(|token| !token.is_empty() && token.chars().all(|c| !c.is_whitespace() && c != '"' && c != '\\')) {
                assert_eq!(tokens(&split.join(" ")), split);
            }
        }
    }
}
