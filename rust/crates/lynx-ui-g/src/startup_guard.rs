//! Port of `src/core/StartupGuard.h`: the rules of a safe start.
//!
//! Issue #433: when the last session ended before its start finished, the next start skips what it reads from that
//! session and from the plugins. When a safe start does not finish either, the next start is a clean start. This
//! module keeps the decision and the file-name rules; moving files and reading sessions is host glue.

use std::sync::atomic::{AtomicBool, Ordering};

/// The header line a session file has when its LYNX notes `finished_step`.
pub const HEADER_LINE: &str = "startupSteps=1";
/// The breadcrumb noted once the start is through.
pub const FINISHED_STEP: &str = "start-up finished";
/// The breadcrumb a safe start notes first.
pub const SAFE_START_STEP: &str = "safe start";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Why {
    None,
    /// `--safe-mode`.
    Asked,
    /// The last session ended before its start finished.
    UnfinishedStart,
    /// ... and it was a safe start itself: a clean start (the settings set aside).
    UnfinishedSafe,
}

/// True when the session file `text` notes its start, and its step texts never reached [`FINISHED_STEP`].
pub fn ended_before_start_finished(text: &str, steps: &[String]) -> bool {
    let mut notes = false;
    for line in text.split('\n') {
        let line = line.trim_end_matches(['\r', ' ']);
        if line == HEADER_LINE {
            notes = true;
            break;
        }
    }
    if !notes {
        return false; // an older LYNX's session: it cannot tell
    }
    !steps.iter().any(|step| step == FINISHED_STEP)
}

/// Whether this start is a safe start, and why. `unclean_session_text` / `unclean_steps`: the newest session that
/// ended without closing ("" / empty when none).
pub fn decide(asked_on_command_line: bool, unclean_session_text: &str, unclean_steps: &[String]) -> Why {
    if asked_on_command_line {
        return Why::Asked;
    }
    if !unclean_session_text.is_empty() && ended_before_start_finished(unclean_session_text, unclean_steps) {
        if unclean_steps.iter().any(|step| step == SAFE_START_STEP) {
            return Why::UnfinishedSafe;
        }
        return Why::UnfinishedStart;
    }
    Why::None
}

static ACTIVE: AtomicBool = AtomicBool::new(false);

/// This run is a safe start. Set once, before the engine and the window are made.
pub fn active() -> bool {
    ACTIVE.load(Ordering::Relaxed)
}

pub fn set_active(on: bool) {
    ACTIVE.store(on, Ordering::Relaxed);
}

/// The name a settings file is kept under while a safe start ignores it: `workspace.txt` ->
/// `workspace (before safe start).txt`.
pub fn set_aside_name(file_name: &str) -> String {
    match file_name.rfind('.') {
        Some(dot) if dot > 0 => {
            format!("{} (before safe start){}", &file_name[..dot], &file_name[dot..])
        }
        _ => format!("{file_name} (before safe start)"),
    }
}

/// The settings files a safe start sets aside: the window place and the panel layout.
pub fn set_aside_files() -> Vec<&'static str> {
    vec!["main-window.txt", "workspace.txt"]
}

/// A clean start keeps these top-level entries where they are; every other file moves into the clean start's folder.
/// The folders stay, except the Windows folder of the open windows' states.
pub fn kept_by_clean_start(name: &str, is_folder: bool) -> bool {
    if is_folder {
        return name != "Windows";
    }
    matches!(name, "language.txt" | "setup-done.txt" | "onboarding.txt" | "crash-history.log")
        || name.starts_with("session-running")
        || name.starts_with(".session-running")
}

/// The clean start's folder name for a date (`2026-12-06 09-30`).
pub fn clean_start_folder(when: &str) -> String {
    format!("Settings before the clean start {when}")
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashSet;

    fn header() -> String {
        format!(
            "LYNX session\nversion=0.1.34\npid=7\nstart=1\nstarted=2026-12-05T21:04\n{HEADER_LINE}\n"
        )
    }

    fn steps(items: &[&str]) -> Vec<String> {
        items.iter().map(|s| s.to_string()).collect()
    }

    // tests/Startup190vuTests.inc: startup190vu_unfinished_start_makes_a_safe_start
    #[test]
    fn unfinished_start_makes_a_safe_start() {
        let header = header();
        assert_eq!(decide(false, &header, &[]), Why::UnfinishedStart);
        assert_eq!(
            decide(false, &header, &steps(&["UI not responding for 2 s", "UI responding again"])),
            Why::UnfinishedStart
        );
        assert_eq!(decide(false, &header, &steps(&[SAFE_START_STEP])), Why::UnfinishedSafe);
        assert_eq!(
            decide(
                false,
                &header,
                &steps(&[SAFE_START_STEP, "crashed: backtrace in autosave/crash 2026-12-05 22-00-34.txt"])
            ),
            Why::UnfinishedSafe
        );
        assert_eq!(decide(false, &header, &steps(&[SAFE_START_STEP, FINISHED_STEP])), Why::None);
        assert_eq!(
            decide(false, &header, &steps(&["crashed: backtrace in autosave/crash 2026-12-05 22-00-34.txt"])),
            Why::UnfinishedStart
        );
        assert_eq!(
            decide(false, &header, &steps(&[FINISHED_STEP, "crashed: backtrace in autosave"])),
            Why::None
        );
        // an older LYNX's session file has no startupSteps line: it cannot tell
        assert_eq!(decide(false, "LYNX session\nversion=0.1.33\npid=7\n", &[]), Why::None);
        // the exact line only, after trimming CR and trailing spaces
        assert!(!ended_before_start_finished("LYNX session\nstartupSteps=10\n", &[]));
        assert!(ended_before_start_finished("LYNX session\r\nstartupSteps=1 \r\n", &[]));
        // no unclean session: normal; --safe-mode: always
        assert_eq!(decide(false, "", &[]), Why::None);
        assert_eq!(decide(true, "", &[]), Why::Asked);
        assert_eq!(decide(true, &header, &steps(&[FINISHED_STEP])), Why::Asked);
    }

    // tests/Startup190vuTests.inc: startup190vu_clean_start_keeps_language_setup_and_folders
    #[test]
    fn clean_start_keeps_language_setup_and_folders() {
        for kept in ["language.txt", "setup-done.txt", "onboarding.txt", "crash-history.log", "session-running-42.txt"] {
            assert!(kept_by_clean_start(kept, false), "{kept}");
        }
        for moved in [
            "ui-options.txt",
            "workspace.txt",
            "main-window.txt",
            "plugins.xml",
            "new-project.txt",
            "recentes.txt",
            "keys.json",
        ] {
            assert!(!kept_by_clean_start(moved, false), "{moved}");
        }
        for folder in [
            "sessions",
            "autosave",
            "Presets",
            "JSFX pack",
            "Settings before the clean start 2026-12-06 09-00-00",
        ] {
            assert!(kept_by_clean_start(folder, true), "{folder}");
        }
        assert!(!kept_by_clean_start("Windows", true));
        assert_eq!(
            clean_start_folder("2026-12-06 09-00-00"),
            "Settings before the clean start 2026-12-06 09-00-00"
        );
    }

    // tests/Startup190vuTests.inc: startup190vu_set_aside_names
    #[test]
    fn set_aside_names() {
        assert_eq!(set_aside_name("workspace.txt"), "workspace (before safe start).txt");
        assert_eq!(set_aside_name("main-window.txt"), "main-window (before safe start).txt");
        assert_eq!(set_aside_name("noext"), "noext (before safe start)");
        let files = set_aside_files();
        assert_eq!(files.len(), 2);
        assert!(!files.contains(&"ui-options.txt")); // the settings themselves stay
        assert_eq!(files.iter().copied().collect::<HashSet<_>>(), HashSet::from(["main-window.txt", "workspace.txt"]));
    }
}
