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
        let app = (std::mem::transmute::<_, Shared>(objc_msgSend))(class("NSApplication"), sel("sharedApplication"));
        if !app.is_null() {
            (std::mem::transmute::<_, SetPolicy>(objc_msgSend))(app, sel("setActivationPolicy:"), value);
        }
    }

    pub unsafe fn activation_policy_of(pid: i32) -> i32 {
        // SAFETY: NSRunningApplication responds to runningApplicationWithProcessIdentifier:; a nil result is checked.
        let running = std::mem::transmute::<_, Running>(objc_msgSend);
        let app = running(class("NSRunningApplication"), sel("runningApplicationWithProcessIdentifier:"), pid);
        if app.is_null() {
            return -1;
        }
        // SAFETY: an NSRunningApplication responds to activationPolicy.
        match (std::mem::transmute::<_, GetPolicy>(objc_msgSend))(app, sel("activationPolicy")) {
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

    #[cfg(not(target_os = "macos"))]
    #[test]
    fn elsewhere_the_policy_is_only_reported() {
        assert_eq!(apply_helper_dock_policy("LYNX --scan-one x"), "accessory");
        assert_eq!(apply_helper_dock_policy("LYNX"), "regular");
        assert_eq!(activation_policy_of(std::process::id() as i32), -1);
    }
}
