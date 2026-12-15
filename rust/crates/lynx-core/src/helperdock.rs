//! Issue #385 (round 190ur): LYNX's helper processes stay out of macOS's Dock and App Switcher.
//! The policy each command line gets: accessory (no Dock icon, windows still usable), prohibited
//! (a pure background process) or regular (LYNX itself). Port of `core/HelperDock.h`.

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Policy {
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

// The helper a command line starts and its policy. `sandbox_id` is JUCE's worker id of the plugin
// sandboxes: JUCE passes "--<id>:<pipe name>".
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

#[cfg(test)]
mod tests {
    use super::*;

    fn args(list: &[&str]) -> Vec<String> {
        list.iter().map(|s| s.to_string()).collect()
    }

    // helperdock190ur_helpers_are_not_regular_apps
    #[test]
    fn helpers_are_not_regular_apps() {
        let id = "lynx-plugin-host";
        assert_eq!(for_args(&args(&["/A/LYNX.app/Contents/MacOS/LYNX", "--lynx-plugin-host:lynx_0a1b"]), id), Policy::Accessory);
        assert_eq!(for_args(&args(&["LYNX", "--scan-one", "AudioUnit", "AudioUnit:Effects/aufx,dely,appl", "/tmp/r.xml"]), id), Policy::Accessory);
        assert_eq!(for_args(&args(&["LYNX", "--pluginthumbs", "/tmp/t"]), id), Policy::Accessory);
        assert_eq!(for_args(&args(&["LYNX", "--apply-update", "s.exe", "C:/LYNX", "12", ""]), id), Policy::Accessory);
        assert_eq!(for_args(&args(&["LYNX", "--browser-indexer", "12", "/tmp/roots.txt"]), id), Policy::Prohibited);
        assert_eq!(for_args(&args(&["LYNX", "--faulttest", "plain", "/tmp/f"]), id), Policy::Prohibited);
        assert_eq!(for_args(&args(&["LYNX", "--recoverychild", "save", "/tmp/r"]), id), Policy::Prohibited);
        // LYNX's own starts stay regular apps (a Dock icon, ⌘Tab)
        assert_eq!(for_args(&args(&["LYNX"]), id), Policy::Regular);
        assert_eq!(for_args(&args(&["LYNX", "/Users/a/song.flp"]), id), Policy::Regular);
        assert_eq!(for_args(&args(&["LYNX", "/Users/a/--scan-one.lynx"]), id), Policy::Regular);
        assert_eq!(for_args(&args(&["LYNX", "--lynx-plugin-host"]), id), Policy::Regular); // (JUCE's worker form has ":<pipe>")
        assert_eq!(for_args(&args(&["LYNX", "--selftest", "/tmp/s.txt", "/tmp/s.lynx"]), id), Policy::Regular);
        assert_eq!(for_args(&args(&["LYNX", "--lynx-plugin-host:x"]), ""), Policy::Regular);
        assert_eq!(name(Policy::Accessory), "accessory");
    }
}
