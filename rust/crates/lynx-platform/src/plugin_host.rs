//! Port of the LYNX logic of the plugin entries (`src/plugin/Vst3Entry.cpp`, `Lv2Entry.cpp`, `ClapEntry.cpp`,
//! `LinkAnchor.cpp`): the entry only asks the host for the catalog entry's processor. The JUCE `AudioProcessor`
//! adapter is the host; [`AudioProcessorHost`] is the minimal trait it must provide.

/// The formats LYNX's plugins are built as.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PluginFormat {
    Vst3,
    Lv2,
    Clap,
}

/// The shared identity of the VST3 / LV2 / CLAP builds (the `JucePlugin_*` values of the entries).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PluginIdentity {
    pub manufacturer: &'static str,
    pub manufacturer_website: &'static str,
    pub manufacturer_email: &'static str,
    /// 'Ka1S'
    pub manufacturer_code: u32,
    pub description: &'static str,
    pub cf_bundle_identifier: &'static str,
    pub aax_identifier: &'static str,
    pub version_code: u32,
    pub version: &'static str,
    pub vst_num_midi_inputs: i32,
    pub vst_num_midi_outputs: i32,
}

pub const IDENTITY: PluginIdentity = PluginIdentity {
    manufacturer: "Ka1-S",
    manufacturer_website: "https://lynx-share.com",
    manufacturer_email: "",
    manufacturer_code: 0x4b613153, // 'Ka1S'
    description: "LYNX SHARE plugin",
    cf_bundle_identifier: "com.ka1-s.lynx",
    aax_identifier: "com.ka1-s.lynx",
    version_code: 0x00000100,
    version: "0.1.0",
    vst_num_midi_inputs: 16,
    vst_num_midi_outputs: 16,
};

/// What a format's build turns on.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct BuildFlags {
    pub vst3: bool,
    pub lv2: bool,
    pub standalone: bool,
    pub editor_requires_keyboard_focus: bool,
    pub produces_midi_output: bool,
    pub is_midi_effect: bool,
}

pub fn build_flags(format: PluginFormat) -> BuildFlags {
    BuildFlags {
        vst3: format == PluginFormat::Vst3,
        lv2: format == PluginFormat::Lv2,
        standalone: false,
        editor_requires_keyboard_focus: false,
        produces_midi_output: false,
        is_midi_effect: false,
    }
}

/// The host side of a plugin entry: it makes the processor of a catalog entry. In the C++ this is
/// `juce::AudioProcessor* createPluginFilter()` calling `plugexport::makeProcessorAt (LYNX_EXPORT_INDEX)`.
pub trait AudioProcessorHost {
    type Processor;
    fn make_processor_at(&self, catalog_index: usize) -> Self::Processor;
}

/// `createPluginFilter` for catalog entry `index`.
pub fn create_plugin_filter<H: AudioProcessorHost>(host: &H, index: usize) -> H::Processor {
    host.make_processor_at(index)
}

#[cfg(test)]
mod tests {
    use super::*;

    struct TestHost(std::cell::RefCell<Vec<usize>>);
    impl AudioProcessorHost for TestHost {
        type Processor = usize;
        fn make_processor_at(&self, catalog_index: usize) -> usize {
            self.0.borrow_mut().push(catalog_index);
            catalog_index * 2
        }
    }

    #[test]
    fn the_entry_asks_the_host_for_its_catalog_index() {
        let host = TestHost(std::cell::RefCell::new(Vec::new()));
        assert_eq!(create_plugin_filter(&host, 7), 14);
        assert_eq!(*host.0.borrow(), vec![7]);
    }

    #[test]
    fn format_flags_and_identity() {
        assert_eq!(build_flags(PluginFormat::Vst3), BuildFlags { vst3: true, lv2: false, standalone: false, editor_requires_keyboard_focus: false, produces_midi_output: false, is_midi_effect: false });
        assert!(build_flags(PluginFormat::Lv2).lv2 && !build_flags(PluginFormat::Lv2).vst3);
        assert!(!build_flags(PluginFormat::Clap).vst3 && !build_flags(PluginFormat::Clap).lv2);
        assert_eq!(IDENTITY.manufacturer, "Ka1-S");
        assert_eq!(IDENTITY.manufacturer_code, 0x4b613153);
        assert_eq!(IDENTITY.vst_num_midi_inputs, 16);
    }
}
