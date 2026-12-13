//! Port of `src/plugin/Lv2Entry.cpp` (Linux): one LV2 plugin, JUCE's LV2 wrapper around the catalog entry
//! `LYNX_EXPORT_INDEX`. The wrapper and the bundle's `.ttl` writer are JUCE glue; what is LYNX's is the build's flags
//! and identity, the LV2 URI (`src/plugin/lv2/JuceLV2Defines.h`, from the CLAP id), and `createPluginFilter`.

use lynx_platform::plugin_host::{
    build_flags as format_build_flags, create_plugin_filter, AudioProcessorHost, BuildFlags, PluginFormat,
    PluginIdentity, IDENTITY,
};
use crate::lv2_defines::lv2_uri;

pub const FORMAT: PluginFormat = PluginFormat::Lv2;
/// `JucePlugin_Enable_ARA`
pub const ENABLE_ARA: bool = false;

pub fn build_flags() -> BuildFlags {
    format_build_flags(FORMAT)
}

pub fn identity() -> PluginIdentity {
    IDENTITY
}

/// `JucePlugin_LV2URI` for a catalog entry: `https://lynx-share.com/plugins/lv2/<id after com.ka1-s.lynx.>`.
pub fn uri(clap_id: &str) -> Option<String> {
    lv2_uri(clap_id)
}

/// `createPluginFilter`: the processor of catalog entry `catalog_index`.
pub fn create_filter<H: AudioProcessorHost>(host: &H, catalog_index: usize) -> H::Processor {
    create_plugin_filter(host, catalog_index)
}

#[cfg(test)]
mod tests {
    use super::*;
    use lynx_platform::export_catalog::catalog;

    #[test]
    fn the_entry_builds_an_lv2_with_the_uri_of_its_clap_id() {
        let flags = build_flags();
        assert!(flags.lv2 && !flags.vst3 && !flags.standalone);
        assert!(!ENABLE_ARA);
        assert_eq!(identity().manufacturer_code, 0x4b613153);
        assert_eq!(uri("com.ka1-s.lynx.facet-eq").as_deref(), Some("https://lynx-share.com/plugins/lv2/facet-eq"));
        assert_eq!(uri("not-a-lynx-id"), None);
        // every catalog entry has a URI
        let entries = catalog().expect("plugins.def parses");
        assert!(entries.iter().all(|e| uri(&e.clap_id).is_some()));
    }
}
