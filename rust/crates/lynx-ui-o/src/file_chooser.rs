//! Non-drawing decisions of `src/ui/FileChoosers.h`: whether the system's file dialog is used, which program it needs,
//! the case-insensitive filters zenity / kdialog get, and when a native dialog that ended at once is taken for one that
//! never showed. Starting the dialog, the child process and the built-in chooser are the host's.

use std::path::Path;

/// JUCE's `FileBrowserComponent` bits (juce_FileBrowserComponent.h).
pub const OPEN_MODE: i32 = 1 << 2;
pub const SAVE_MODE: i32 = 1 << 3;
pub const CAN_SELECT_FILES: i32 = 1 << 4;
pub const CAN_SELECT_DIRECTORIES: i32 = 1 << 5;

/// A native dialog that ended sooner than this without a file never showed.
pub const QUICK_FAIL_MS: f64 = 1000.0;

/// Only Linux / BSD's dialogs (zenity, kdialog: a program that may not start) can fail without showing; Windows' and
/// macOS' own dialogs always show, and a quick empty answer there is the user's Cancel (round 190rx).
pub fn quick_fail_means_broken() -> bool {
    cfg!(any(
        target_os = "linux",
        target_os = "freebsd",
        target_os = "openbsd",
        target_os = "netbsd",
        target_os = "dragonfly"
    ))
}

/// `LYNX_FILE_DIALOG=builtin` / `=native` forces one; anything else leaves it to the platform.
pub fn forced_choice(value: Option<&str>) -> Option<bool> {
    match value.map(|v| v.trim().to_ascii_lowercase()) {
        Some(v) if v == "builtin" || v == "built-in" || v == "juce" => Some(false),
        Some(v) if v == "native" => Some(true),
        _ => None,
    }
}

/// Whether new choosers use the system's dialog. `usable`: the program JUCE would run is on PATH and answers `--version`
/// (checked once per run on Linux). `broken_this_session`: a native dialog already ended at once without a file.
pub fn native_dialogs(forced: Option<bool>, broken_this_session: bool, usable: bool) -> bool {
    if let Some(forced) = forced {
        return forced;
    }
    if quick_fail_means_broken() {
        !broken_this_session && usable
    } else {
        true
    }
}

/// An executable `name` in one of PATH's folders (what `which` would find, without needing `which`).
pub fn on_path(name: &str, path_env: &str, is_executable: impl Fn(&Path) -> bool) -> bool {
    path_env.split(':').filter(|d| !d.is_empty()).any(|dir| {
        let file = Path::new(dir).join(name);
        file.is_file() && is_executable(&file)
    })
}

/// The program JUCE's native chooser runs: kdialog in a KDE session or without zenity, else zenity. None when neither
/// is on PATH.
pub fn native_program(zenity: bool, kdialog: bool, kde_session: bool) -> Option<&'static str> {
    if kdialog && (kde_session || !zenity) {
        return Some("kdialog");
    }
    if zenity { Some("zenity") } else { None }
}

/// zenity's and kdialog's file filters match case-sensitively (JUCE's own chooser does not): each pattern also in
/// upper case.
pub fn with_upper_case(filters: &str) -> String {
    if filters.is_empty() || filters == "*" || filters == "*.*" {
        return filters.to_owned();
    }
    let mut all: Vec<String> = Vec::new();
    for f in filters.split([';', ',']).map(|f| f.trim_matches('"').trim()) {
        if f.is_empty() {
            continue;
        }
        for v in [f.to_owned(), f.to_uppercase()] {
            if !all.contains(&v) {
                all.push(v);
            }
        }
    }
    all.join(";")
}

/// A save dialog lists the folder's files, so you can see what's there and pick a name: JUCE's built-in chooser emptied
/// its file filter without `canSelectFiles`.
pub fn chooser_flags(flags: i32) -> i32 {
    if flags & SAVE_MODE != 0 { flags | CAN_SELECT_FILES } else { flags }
}

/// Whether the callback watches a native dialog for an at-once empty answer (`forced` = LYNX_FILE_DIALOG=native).
pub fn watches_for_quick_fail(info_native: bool, forced: bool) -> bool {
    info_native && !forced && quick_fail_means_broken()
}

/// A watched callback's answer: an empty result less than a second after launching means the dialog never showed.
pub fn quick_failed(empty_result: bool, elapsed_ms: f64) -> bool {
    empty_result && elapsed_ms < QUICK_FAIL_MS
}

#[cfg(test)]
mod tests {
    use super::*;

    // tests/Q1b190rxTests.inc (q1b190rx_native_file_dialogs_stay_native), the pure decisions
    #[test]
    fn q1b190rx_native_file_dialogs_stay_native() {
        // the quick-fail fallback is Linux / BSD only
        #[cfg(windows)]
        assert!(!quick_fail_means_broken());
        #[cfg(target_os = "macos")]
        assert!(!quick_fail_means_broken());
        #[cfg(target_os = "linux")]
        assert!(quick_fail_means_broken());
        // forced values
        assert_eq!(forced_choice(Some("builtin")), Some(false));
        assert_eq!(forced_choice(Some(" Built-In ")), Some(false));
        assert_eq!(forced_choice(Some("juce")), Some(false));
        assert_eq!(forced_choice(Some("native")), Some(true));
        assert_eq!(forced_choice(None), None);
        assert_eq!(forced_choice(Some("other")), None);
        // a broken session only turns native dialogs off where a quick fail means broken
        assert_eq!(native_dialogs(None, true, true), !quick_fail_means_broken());
        if !quick_fail_means_broken() {
            assert!(native_dialogs(None, true, false));
        }
        assert!(native_dialogs(Some(true), true, false)); // forced native wins
        assert!(!native_dialogs(Some(false), false, true));
        // the program: kdialog in a KDE session or without zenity
        assert_eq!(native_program(true, true, true), Some("kdialog"));
        assert_eq!(native_program(false, true, false), Some("kdialog"));
        assert_eq!(native_program(true, true, false), Some("zenity"));
        assert_eq!(native_program(false, true, true), Some("kdialog"));
        assert_eq!(native_program(false, false, true), None);
        // on PATH, searched directly
        assert!(on_path("zenity", "/a:/usr/bin:/b", |p| p == Path::new("/usr/bin/zenity")));
        assert!(!on_path("zenity", "/a:/b", |_| true));
        assert!(!on_path("zenity", "/usr/bin", |_| false));
        // filters in upper case too
        assert_eq!(with_upper_case("*.wav"), "*.wav;*.WAV");
        assert_eq!(with_upper_case("*.wav;*.mp3"), "*.wav;*.WAV;*.mp3;*.MP3");
        assert_eq!(with_upper_case("*"), "*");
        assert_eq!(with_upper_case(""), "");
        // a save dialog can select files
        assert_eq!(chooser_flags(SAVE_MODE | CAN_SELECT_DIRECTORIES), SAVE_MODE | CAN_SELECT_DIRECTORIES | CAN_SELECT_FILES);
        assert_eq!(chooser_flags(OPEN_MODE), OPEN_MODE);
        // the quick-fail watch
        assert!(quick_failed(true, 10.0));
        assert!(!quick_failed(false, 10.0));
        assert!(!quick_failed(true, QUICK_FAIL_MS));
        assert_eq!(watches_for_quick_fail(true, false), quick_fail_means_broken());
        assert!(!watches_for_quick_fail(true, true));
        assert!(!watches_for_quick_fail(false, false));
    }
}
