//! Port of `src/plugin/lv2/JuceLV2Defines.h` (round 190ov): the LV2 URI of a LYNX plugin.
//!
//! JUCE's LV2 wrapper reads its URI from `JucePlugin_LV2URI`, which `cmake/LynxPlugins.cmake` passes per plugin from
//! the CLAP id of `plugin/plugins.def`: `https://lynx-share.com/plugins/lv2/<the id after "com.ka1-s.lynx.">`. It never
//! changes once released: hosts store it in their projects.

pub const CLAP_ID_PREFIX: &str = "com.ka1-s.lynx.";
pub const LV2_URI_PREFIX: &str = "https://lynx-share.com/plugins/lv2/";

/// The LV2 URI for a CLAP id, or None when the id is not a LYNX plugin id (the C++ `#error` at build time).
pub fn lv2_uri(clap_id: &str) -> Option<String> {
    let suffix = clap_id.strip_prefix(CLAP_ID_PREFIX)?;
    if suffix.is_empty() {
        return None;
    }
    Some(format!("{LV2_URI_PREFIX}{suffix}"))
}

#[cfg(test)]
mod tests {
    use super::*;
    use lynx_platform::export_catalog::catalog;

    #[test]
    fn the_uri_follows_the_clap_id() {
        assert_eq!(lv2_uri("com.ka1-s.lynx.facet-eq").as_deref(), Some("https://lynx-share.com/plugins/lv2/facet-eq"));
        assert_eq!(lv2_uri("com.ka1-s.lynx."), None);
        assert_eq!(lv2_uri("com.other.plugin"), None);
        assert_eq!(lv2_uri(""), None);
    }

    #[test]
    fn every_catalog_entry_has_a_unique_uri() {
        let entries = catalog().expect("plugins.def parses");
        let mut uris: Vec<String> = entries.iter().filter_map(|e| lv2_uri(&e.clap_id)).collect();
        assert_eq!(uris.len(), entries.len());
        uris.sort_unstable();
        uris.dedup();
        assert_eq!(uris.len(), entries.len());
        assert!(uris.iter().all(|u| u.starts_with(LV2_URI_PREFIX)));
    }
}
