//! Port of `src/core/DockingPolicy.h`: whether plugin and channel windows dock inside the main window as native
//! child windows (issue #116), without JUCE.
//!
//! The docking glue is Win32-only. Windows: docked by default, `LYNX_DOCKED_PLUGINS=0` turns it off. Linux / BSD
//! and macOS: the system's own windows by default unless `LYNX_DOCKED_PLUGINS=1`.

/// Whether docking is on for this platform and `LYNX_DOCKED_PLUGINS` value.
pub const fn docking_on(lynx_docked_plugins: &str, windows: bool) -> bool {
    if windows {
        // on by default; only an explicit "0" turns it off
        !matches_bytes(lynx_docked_plugins.as_bytes(), b"0")
    } else {
        // off by default; only an explicit "1" turns it on
        matches_bytes(lynx_docked_plugins.as_bytes(), b"1")
    }
}

const fn matches_bytes(a: &[u8], b: &[u8]) -> bool {
    if a.len() != b.len() {
        return false;
    }
    let mut i = 0;
    while i < a.len() {
        if a[i] != b[i] {
            return false;
        }
        i += 1;
    }
    true
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Derived from `tests/Rollup028Tests.inc` (the docking-policy case).
    #[test]
    fn rollup028_docking_policy() {
        // Windows: docked by default; explicit 0 opts out.
        assert!(docking_on("", true));
        assert!(docking_on("1", true));
        assert!(!docking_on("0", true));
        // Linux / macOS: detached by default; explicit 1 opts in.
        assert!(!docking_on("", false));
        assert!(docking_on("1", false));
        assert!(!docking_on("0", false));
    }

    /// The C++ is one expression: on Windows every value but exactly `"0"` is on; elsewhere only exactly
    /// `"1"` is. Near-misses and longer strings do not count.
    #[test]
    fn the_value_is_compared_exactly() {
        for v in ["", "0", "1", "00", "01", "10", "false", " 0", "0 ", "yes", "ON", "\u{ff11}"] {
            assert_eq!(docking_on(v, true), v != "0", "{v:?} on Windows");
            assert_eq!(docking_on(v, false), v == "1", "{v:?} elsewhere");
        }
    }

    // The C++ checked these at compile time too.
    const _: () = {
        assert!(docking_on("", true));
        assert!(!docking_on("", false));
        assert!(docking_on("00", true));
        assert!(!docking_on("00", false));
    };
}
