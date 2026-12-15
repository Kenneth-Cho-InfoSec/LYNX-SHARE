//! Test profile and test mode (round 165i). Benchmarks and automated GUI runs must not touch the user's real LYNX
//! profile, and nothing may wait for a click on the user's desktop:
//!   LYNX_PROFILE_DIR=<absolute folder>  every user-data path of LYNX goes there: settings, autosave, sessions and crash
//!                                       markers / history, plugin list and scan files, caches (waveforms, PCM and
//!                                       time-stretch caches), and the Documents\LYNX folders (templates, mixer states…)
//!   LYNX_TEST_MODE=1                    no prompts: the "closed unexpectedly" notice / crash-report question, the
//!                                       Missing files dialog, the setup wizard, the project info shown on open and the
//!                                       background plugin scan at start are skipped and written to test-mode.log
//! The parsing lives here (no JUCE) so the tests can check it; platform/Paths.cpp applies it.
//!
//! Port of `core/TestProfile.h`.

/// The C `isspace` set the C++ uses on `unsigned char`s.
fn c_isspace(c: char) -> bool {
    matches!(c, ' ' | '\t' | '\n' | '\u{b}' | '\u{c}' | '\r')
}

/// The profile folder named by LYNX_PROFILE_DIR's value: only an absolute path counts (a relative one would depend on
/// the working directory); trailing separators are dropped.
pub fn profile_dir_from(value: Option<&str>) -> Option<String> {
    let value = value?;
    let mut s = value.to_owned();
    while s.ends_with(|c| c_isspace(c)) {
        s.pop();
    }
    let start = s.find(|c| !c_isspace(c)).unwrap_or(s.len());
    s = s[start..].to_owned();
    if s.len() >= 2 && s.starts_with('"') && s.ends_with('"') {
        s = s[1..s.len() - 1].to_owned();
    }
    let bytes = s.as_bytes();
    let absolute = (!s.is_empty() && (bytes[0] == b'/' || bytes[0] == b'\\'))
        || (s.len() >= 3
            && bytes[0].is_ascii_alphabetic()
            && bytes[1] == b':'
            && (bytes[2] == b'\\' || bytes[2] == b'/'));
    if !absolute {
        return None;
    }
    while s.len() > 1 && (s.ends_with('/') || s.ends_with('\\')) && !(s.len() == 3 && s.as_bytes()[1] == b':') {
        s.pop();
    }
    Some(s)
}

/// LYNX_TEST_MODE's value: on for anything but empty, "0", "false", "no", "off".
pub fn test_mode_from(value: Option<&str>) -> bool {
    let Some(value) = value else { return false };
    let s: String = value.chars().filter(|&c| !c_isspace(c)).map(|c| c.to_ascii_lowercase()).collect();
    !(s.is_empty() || s == "0" || s == "false" || s == "no" || s == "off")
}

#[cfg(test)]
mod tests {
    use super::*;

    // rea165i_test_profile_and_test_mode_parsing (tests/tests.cpp, round 165i)
    #[test]
    fn profile_dir_and_test_mode_match_the_cpp_test() {
        assert_eq!(profile_dir_from(None), None);
        assert_eq!(profile_dir_from(Some("")), None);
        assert_eq!(profile_dir_from(Some("relative/dir")), None); // only absolute folders
        assert_eq!(profile_dir_from(Some("C:relative")), None);
        assert_eq!(profile_dir_from(Some("/home/kenneth/lynx-profile/")), Some("/home/kenneth/lynx-profile".to_owned()));
        assert_eq!(
            profile_dir_from(Some("  \"C:\\Users\\me\\bench profile\\\" ")),
            Some("C:\\Users\\me\\bench profile".to_owned())
        );
        assert_eq!(profile_dir_from(Some("D:/x")), Some("D:/x".to_owned()));
        assert_eq!(profile_dir_from(Some("C:\\")), Some("C:\\".to_owned())); // a drive root keeps its separator

        assert!(!test_mode_from(None));
        assert!(!test_mode_from(Some("")));
        assert!(!test_mode_from(Some("0")));
        assert!(!test_mode_from(Some(" Off ")));
        assert!(!test_mode_from(Some("false")));
        assert!(test_mode_from(Some("1")));
        assert!(test_mode_from(Some("yes")));
    }

    #[test]
    fn profile_dir_edges_from_the_same_loops() {
        // whitespace only, a quoted relative path, quoted empty, a bare quote: none is an absolute folder
        assert_eq!(profile_dir_from(Some("  \t ")), None);
        assert_eq!(profile_dir_from(Some("\"relative/dir\"")), None);
        assert_eq!(profile_dir_from(Some("\"\"")), None);
        assert_eq!(profile_dir_from(Some("\"")), None);
        // a drive root keeps one separator however many were written; "/" keeps its only character
        assert_eq!(profile_dir_from(Some("C:////")), Some("C:/".to_owned()));
        assert_eq!(profile_dir_from(Some("//")), Some("/".to_owned()));
        assert_eq!(profile_dir_from(Some("/")), Some("/".to_owned()));
        assert_eq!(profile_dir_from(Some("\\server\\share\\")), Some("\\server\\share".to_owned()));
        // trailing space goes first, then the separator strip; inner spaces (quoted) survive both
        assert_eq!(profile_dir_from(Some("  /a b/c/  ")), Some("/a b/c".to_owned()));
        // a digit-led "drive" is not a drive
        assert_eq!(profile_dir_from(Some("1:/x")), None);
    }

    #[test]
    fn test_mode_edges_from_the_same_filter() {
        assert!(!test_mode_from(Some("NO")));
        assert!(!test_mode_from(Some("\tOff\n")));
        assert!(!test_mode_from(Some(" f a l s e "))); // all whitespace is removed before the compare
        // anything else is on, even a doubled zero (the compare is against the whole filtered string)
        assert!(test_mode_from(Some("00")));
        assert!(test_mode_from(Some("off0")));
        assert!(!test_mode_from(Some("   ")));
    }
}
