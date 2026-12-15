//! Whether plugin and channel windows (and the floating panels) dock inside the main window as
//! native child windows: the platform rule, without JUCE. Port of `core/DockingPolicy.h`.

// Windows: docked by default, `LYNX_DOCKED_PLUGINS=0` turns it off. Linux / BSD and macOS: detached
// unless `LYNX_DOCKED_PLUGINS=1`.
pub const fn docking_on(lynx_docked_plugins: &str, windows: bool) -> bool {
    if windows { !str_eq(lynx_docked_plugins, "0") } else { str_eq(lynx_docked_plugins, "1") }
}

// `str::eq` in a const fn (no allocation, no trait calls allowed in const on older paths).
const fn str_eq(a: &str, b: &str) -> bool {
    let (a, b) = (a.as_bytes(), b.as_bytes());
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

    // rollup028_docking_policy
    #[test]
    fn docking_policy() {
        assert!(docking_on("", true) && docking_on("1", true) && !docking_on("0", true));
        assert!(!docking_on("", false) && docking_on("1", false) && !docking_on("0", false));
        const _: () = assert!(docking_on("", true) && !docking_on("", false));
    }
}
