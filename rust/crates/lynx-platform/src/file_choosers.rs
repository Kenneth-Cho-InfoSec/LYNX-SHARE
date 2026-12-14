//! LYNX's file-chooser choice rules (issue #72): which dialog a chooser gets, the zenity/kdialog
//! program JUCE would run on Linux, its filter patterns in upper case too, and the fallback that
//! fires when a native dialog ends at once without a file. Port of the JUCE-free logic of
//! `src/ui/FileChoosers.h`; making and launching the `juce::FileChooser` itself is host glue.

use std::path::{Path, PathBuf};

/// A native dialog that ended sooner than this right after launch, without a file, never showed.
pub const QUICK_FAIL_MS: f64 = 1000.0;
/// How long `<program> --version` may take to answer (the C++ waits 5 s, then kills it).
pub const ANSWERS_TIMEOUT_MS: u64 = 5000;

/// `juce::FileBrowserComponent` flags (FileChooserMode): a save dialog lists the folder's files.
pub const SAVE_MODE: i32 = 2;
pub const CAN_SELECT_FILES: i32 = 4;

/// A save chooser only lists files with `canSelectFiles` set (JUCE's built-in one empties its
/// filter without it, which left the list blank).
pub fn chooser_flags(flags: i32) -> i32 {
    if flags & SAVE_MODE != 0 { flags | CAN_SELECT_FILES } else { flags }
}

/// What a chooser was made with, so the built-in one can open in its place after a fallback.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Made {
    pub title: String,
    pub filters: String,
    pub start: PathBuf,
    pub native: bool,
}

/// The program JUCE's native Linux chooser runs: kdialog in a KDE session or without zenity,
/// else zenity; none when neither is on PATH.
pub fn native_program(zenity: bool, kdialog: bool, kde_session: bool) -> Option<&'static str> {
    if kdialog && (kde_session || !zenity) {
        return Some("kdialog");
    }
    if zenity { Some("zenity") } else { None }
}

/// zenity/kdialog match filter patterns case-sensitively (JUCE's chooser does not), so each
/// pattern is listed in upper case too: `"*.wav;*.aif,*.flac"` hides no `LOOP.WAV`.
pub fn with_upper_case_filters(filters: &str) -> String {
    if filters.is_empty() || filters == "*" || filters == "*.*" {
        return filters.to_string();
    }
    let mut all: Vec<String> = Vec::new();
    for token in tokens(filters) {
        let t = token.trim();
        if t.is_empty() {
            continue;
        }
        for variant in [t.to_string(), t.to_uppercase()] {
            if !all.iter().any(|seen| seen == &variant) {
                all.push(variant);
            }
        }
    }
    all.join(";")
}

/// `juce::StringArray::fromTokens(filters, ";,", "\"")`: split on `;`/`,` outside double quotes.
fn tokens(filters: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut cur = String::new();
    let mut quoted = false;
    for c in filters.chars() {
        match c {
            '"' => quoted = !quoted,
            ';' | ',' if !quoted => out.push(std::mem::take(&mut cur)),
            _ => cur.push(c),
        }
    }
    out.push(cur);
    out
}

/// `LYNX_FILE_DIALOG`: "builtin"/"built-in"/"juce" forces the built-in chooser, "native" the
/// system's; anything else is no forcing.
pub fn forced_dialog(force: &str) -> Option<bool> {
    match force.trim().to_lowercase().as_str() {
        "builtin" | "built-in" | "juce" => Some(false),
        "native" => Some(true),
        _ => None,
    }
}

/// Whether new choosers use the system's dialog. A forced value wins everywhere; otherwise the
/// Linux/BSD fallback applies (broken this session, or no usable program), while other
/// platforms always keep their native dialogs (round 190rx).
pub fn use_native_dialog(forced: Option<bool>, broken: bool, linux_bsd: bool, program_usable: bool) -> bool {
    if let Some(forced) = forced {
        return forced;
    }
    if linux_bsd {
        !broken && program_usable
    } else {
        true
    }
}

/// The quick-fail fallback of `filechooser::watched`: a native dialog that ends without a file
/// less than a second after launch never showed, so the built-in one opens in its place and the
/// rest of the session uses it. Linux/BSD only; a forced-native dialog is never replaced.
pub fn quick_fail_replaces(launched_ms: f64, ended_ms: f64, got_file: bool, was_native: bool, forced_native: bool, linux_bsd: bool) -> bool {
    linux_bsd && was_native && !forced_native && !got_file && ended_ms - launched_ms < QUICK_FAIL_MS
}

/// An executable `name` in one of PATH's folders (what `which` finds, without needing `which`).
pub fn on_path(name: &str, path_env: &str) -> bool {
    path_env.split(':').any(|dir| {
        if dir.is_empty() {
            return false;
        }
        let candidate = Path::new(dir).join(name);
        candidate.is_file() && is_executable(&candidate)
    })
}

#[cfg(unix)]
fn is_executable(path: &Path) -> bool {
    use std::os::unix::fs::PermissionsExt;
    path.metadata().map(|m| m.permissions().mode() & 0o111 != 0).unwrap_or(false)
}

#[cfg(not(unix))]
fn is_executable(path: &Path) -> bool {
    path.is_file()
}

/// The program runs: `<name> --version` exits with 0 within the timeout.
pub fn answers(name: &str) -> bool {
    answers_with(name, ANSWERS_TIMEOUT_MS)
}

fn answers_with(name: &str, timeout_ms: u64) -> bool {
    let Ok(mut child) = std::process::Command::new(name)
        .arg("--version")
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .spawn()
    else {
        return false;
    };
    let start = std::time::Instant::now();
    loop {
        match child.try_wait() {
            Ok(Some(status)) => return status.success(),
            Ok(None) => {
                if start.elapsed().as_millis() as u64 >= timeout_ms {
                    let _ = child.kill();
                    return false;
                }
                std::thread::sleep(std::time::Duration::from_millis(5));
            }
            Err(_) => return false,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn upper_case_filters_keep_wildcards_and_dedupe() {
        // src/ui/FileChoosers.h: withUpperCase (issue #72)
        assert_eq!(with_upper_case_filters(""), "");
        assert_eq!(with_upper_case_filters("*"), "*");
        assert_eq!(with_upper_case_filters("*.*"), "*.*");
        assert_eq!(with_upper_case_filters("*.wav"), "*.wav;*.WAV");
        assert_eq!(with_upper_case_filters("*.wav;*.aif,*.flac"), "*.wav;*.WAV;*.aif;*.AIF;*.flac;*.FLAC");
        assert_eq!(with_upper_case_filters("*.wav;*.WAV"), "*.wav;*.WAV");
        assert_eq!(with_upper_case_filters(" *.wav ; ; *.aif "), "*.wav;*.WAV;*.aif;*.AIF");
        // a quoted pattern keeps its separator inside the quotes
        assert_eq!(with_upper_case_filters("\"*.w;v\""), "*.w;v;*.W;V");
    }

    #[test]
    fn native_program_prefers_kdialog_in_kde_or_without_zenity() {
        assert_eq!(native_program(true, true, true), Some("kdialog"));
        assert_eq!(native_program(false, true, false), Some("kdialog"));
        assert_eq!(native_program(true, true, false), Some("zenity"));
        assert_eq!(native_program(true, false, true), Some("zenity"));
        assert_eq!(native_program(false, false, true), None);
    }

    #[test]
    fn forced_dialog_reads_all_spellings() {
        assert_eq!(forced_dialog("builtin"), Some(false));
        assert_eq!(forced_dialog("built-in"), Some(false));
        assert_eq!(forced_dialog(" JUCE "), Some(false));
        assert_eq!(forced_dialog("Native"), Some(true));
        assert_eq!(forced_dialog(""), None);
        assert_eq!(forced_dialog("auto"), None);
    }

    #[test]
    fn native_dialog_choice_is_linux_only_fallback() {
        // round 190rx (Q1b190rxTests.inc): the quick-fail fallback is Linux/BSD only; a broken
        // session must not displace Windows/macOS native dialogs
        assert!(use_native_dialog(Some(true), true, true, false));
        assert!(!use_native_dialog(Some(false), false, false, true));
        assert!(!use_native_dialog(None, true, true, true));
        assert!(!use_native_dialog(None, false, true, false));
        assert!(use_native_dialog(None, false, true, true));
        assert!(use_native_dialog(None, true, false, false));
    }

    #[test]
    fn quick_fail_needs_a_fast_empty_native_answer() {
        // FileChoosers.h: watched() — empty results < 1 s after launch on a native dialog
        assert!(quick_fail_replaces(100.0, 900.0, false, true, false, true));
        assert!(!quick_fail_replaces(100.0, 1100.0, false, true, false, true)); // exactly 1 s: the user cancelled
        assert!(!quick_fail_replaces(100.0, 900.0, true, true, false, true)); // a file was picked
        assert!(!quick_fail_replaces(100.0, 900.0, false, false, false, true)); // already built-in
        assert!(!quick_fail_replaces(100.0, 900.0, false, true, true, true)); // forced native
        assert!(!quick_fail_replaces(100.0, 900.0, false, true, false, false)); // Windows/macOS: Esc is Cancel
    }

    #[test]
    fn save_mode_gains_can_select_files() {
        assert_eq!(chooser_flags(SAVE_MODE), SAVE_MODE | CAN_SELECT_FILES);
        assert_eq!(chooser_flags(1), 1);
        assert_eq!(chooser_flags(SAVE_MODE | CAN_SELECT_FILES), SAVE_MODE | CAN_SELECT_FILES);
    }

    #[test]
    fn on_path_finds_only_executables() {
        let dir = std::env::temp_dir().join(format!("lynx-filechoosers-{}", std::process::id()));
        std::fs::create_dir_all(&dir).expect("temp dir");
        let run = dir.join("runme");
        std::fs::write(&run, "#!/bin/sh\n").expect("script");
        let plain = dir.join("plain");
        std::fs::write(&plain, "x").expect("plain");
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            std::fs::set_permissions(&run, std::fs::Permissions::from_mode(0o755)).expect("chmod");
        }
        let path = dir.to_string_lossy();
        assert!(on_path("runme", &path));
        assert!(!on_path("plain", &path));
        assert!(!on_path("missing", &path));
        assert!(!on_path("runme", ""));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn answers_checks_the_exit_code() {
        assert!(!answers("lynx-no-such-program-190rx"));
        // coreutils `true` answers --version with exit 0; a script exiting 3 does not
        let dir = std::env::temp_dir().join(format!("lynx-answers-{}", std::process::id()));
        std::fs::create_dir_all(&dir).expect("temp dir");
        let fail = dir.join("failer");
        std::fs::write(&fail, "#!/bin/sh\nexit 3\n").expect("script");
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            std::fs::set_permissions(&fail, std::fs::Permissions::from_mode(0o755)).expect("chmod");
        }
        assert!(!answers_with(fail.to_str().expect("utf8"), 2000));
        let _ = std::fs::remove_dir_all(&dir);
    }
}
