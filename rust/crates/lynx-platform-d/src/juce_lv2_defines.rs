//! Port of `src/plugin/lv2/JuceLV2Defines.h` (round 190ov): the LV2 URI of a LYNX plugin.
//!
//! The header itself only asserts that `JucePlugin_LV2URI` was set (by `cmake/LynxPlugins.cmake`, from
//! the CLAP id of `plugin/plugins.def`); the URI it names is
//! `https://lynx-share.com/plugins/lv2/<the id after "com.ka1-s.lynx.">`. It never changes once released:
//! hosts store it in their projects. `None` here is the C++ `#error` at build time.

/// The CLAP id prefix of every LYNX plugin (`plugin/plugins.def`).
pub const CLAP_ID_PREFIX: &str = "com.ka1-s.lynx.";
/// The URI prefix the cmake pass puts in front of the suffix.
pub const LV2_URI_PREFIX: &str = "https://lynx-share.com/plugins/lv2/";

/// The part of a LYNX CLAP id after `com.ka1-s.lynx.`, or `None` when the id is not a LYNX plugin id
/// (empty suffix included).
pub fn lv2_suffix(clap_id: &str) -> Option<&str> {
    match clap_id.strip_prefix(CLAP_ID_PREFIX) {
        Some(suffix) if !suffix.is_empty() => Some(suffix),
        _ => None,
    }
}

/// The LV2 URI for a CLAP id (`JucePlugin_LV2URI`), or `None` when the id is not a LYNX plugin id.
pub fn lv2_uri(clap_id: &str) -> Option<String> {
    Some(format!("{LV2_URI_PREFIX}{}", lv2_suffix(clap_id)?))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_uri_follows_the_clap_id() {
        assert_eq!(lv2_uri("com.ka1-s.lynx.facet-eq").as_deref(), Some("https://lynx-share.com/plugins/lv2/facet-eq"));
        assert_eq!(lv2_suffix("com.ka1-s.lynx.facet-eq"), Some("facet-eq"));
        assert_eq!(lv2_uri("com.ka1-s.lynx."), None); // empty after the prefix: the #error case
        assert_eq!(lv2_uri("com.other.plugin"), None);
        assert_eq!(lv2_uri("com.ka1-s.lynx"), None); // no trailing dot: not the prefix
        assert_eq!(lv2_uri(""), None);
    }

    #[test]
    fn every_catalog_entry_has_a_unique_uri() {
        let entries = lynx_platform::export_catalog::catalog().expect("plugins.def parses");
        let mut uris: Vec<String> = entries.iter().filter_map(|e| lv2_uri(&e.clap_id)).collect();
        assert_eq!(uris.len(), entries.len(), "every catalog id is a LYNX CLAP id");
        uris.sort_unstable();
        uris.dedup();
        assert_eq!(uris.len(), entries.len(), "no two plugins share an LV2 URI (hosts store it per project)");
        assert!(uris.iter().all(|u| u.starts_with(LV2_URI_PREFIX)));
    }
}
