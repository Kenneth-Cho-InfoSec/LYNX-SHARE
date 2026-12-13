//! Port of `src/plugin/Vst3Entry.cpp`: one VST3 plugin, JUCE's wrapper around the catalog entry
//! `LYNX_EXPORT_INDEX` (compiled once per plugin). The wrapper itself is JUCE glue; what is LYNX's is the build's
//! flags and identity, and `createPluginFilter` asking the host for the catalog entry's processor.

use lynx_platform::plugin_host::{
    build_flags as format_build_flags, create_plugin_filter, AudioProcessorHost, BuildFlags, PluginFormat,
    PluginIdentity, IDENTITY,
};

pub const FORMAT: PluginFormat = PluginFormat::Vst3;
/// `JUCE_VST3_CAN_REPLACE_VST2`
pub const CAN_REPLACE_VST2: bool = false;
/// `JucePlugin_Enable_ARA`
pub const ENABLE_ARA: bool = false;
/// `JucePlugin_Vst3ComponentFlags`
pub const COMPONENT_FLAGS: u32 = 0;

pub fn build_flags() -> BuildFlags {
    format_build_flags(FORMAT)
}

pub fn identity() -> PluginIdentity {
    IDENTITY
}

/// `JucePlugin_VSTUniqueID` is `JucePlugin_PluginCode`: the plugin's VST3 code from the table.
pub fn unique_id(plugin_code: u32) -> u32 {
    plugin_code
}

/// `createPluginFilter`: the processor of catalog entry `catalog_index`.
pub fn create_filter<H: AudioProcessorHost>(host: &H, catalog_index: usize) -> H::Processor {
    create_plugin_filter(host, catalog_index)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::RefCell;

    struct TestHost(RefCell<Vec<usize>>);
    impl AudioProcessorHost for TestHost {
        type Processor = usize;
        fn make_processor_at(&self, catalog_index: usize) -> usize {
            self.0.borrow_mut().push(catalog_index);
            catalog_index + 100
        }
    }

    #[test]
    fn the_entry_builds_a_vst3_and_asks_for_its_catalog_entry() {
        let flags = build_flags();
        assert!(flags.vst3 && !flags.lv2 && !flags.standalone);
        assert!(!CAN_REPLACE_VST2 && !ENABLE_ARA && COMPONENT_FLAGS == 0);
        assert_eq!(identity().manufacturer, "Ka1-S");
        assert_eq!(unique_id(0x4c6e7846), 0x4c6e7846);
        let host = TestHost(RefCell::new(Vec::new()));
        assert_eq!(create_filter(&host, 3), 103);
        assert_eq!(*host.0.borrow(), vec![3]);
    }
}
