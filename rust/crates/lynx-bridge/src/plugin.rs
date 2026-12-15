//! `juce::PluginDescription`'s XML form and the 32-bit scan's result file (`PluginDescription::createXml`
//! / `loadFromXml`, `PluginHost::scanOneFile`'s `<PLUGINS>` output).
//!
//! The editor window's state is the host trait's: `child::SandboxHost` (`has_editor`, `show_editor`,
//! `hide_editor`) on the child side and `remote::RemoteEditorState` on the parent side.

use crate::xml::{XmlElement, parse};

/// One plugin as the bridge and the scan describe it (JUCE's fields, same XML attribute names).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct PluginDescription {
    pub name: String,
    pub descriptive_name: String,
    pub plugin_format_name: String,
    pub category: String,
    pub manufacturer_name: String,
    pub version: String,
    pub file_or_identifier: String,
    pub is_instrument: bool,
    pub last_file_mod_time: i64,
    pub last_info_update_time: i64,
    pub num_input_channels: i32,
    pub num_output_channels: i32,
    pub has_shared_container: bool,
    pub has_ara_extension: bool,
    pub deprecated_uid: u32,
    pub unique_id: u32,
}

impl PluginDescription {
    /// `createXml`: the `<PLUGIN .../>` element. An empty string attribute is left out, as JUCE's
    /// `XmlElement::setAttribute` does; the attribute order is this tree's (sorted), not JUCE's.
    pub fn create_xml(&self) -> XmlElement {
        let mut e = XmlElement::new("PLUGIN");
        let mut text = |name: &str, value: &str| {
            if !value.is_empty() {
                e.set_attribute(name, value);
            }
        };
        text("name", &self.name);
        if self.descriptive_name != self.name {
            text("descriptiveName", &self.descriptive_name);
        }
        text("format", &self.plugin_format_name);
        text("category", &self.category);
        text("manufacturer", &self.manufacturer_name);
        text("version", &self.version);
        text("file", &self.file_or_identifier);
        e.set_attribute("uniqueId", format!("{:x}", self.unique_id));
        e.set_attribute("isInstrument", if self.is_instrument { "1" } else { "0" });
        e.set_attribute("fileTime", format!("{:x}", self.last_file_mod_time));
        e.set_attribute("infoUpdateTime", format!("{:x}", self.last_info_update_time));
        e.set_attribute("numInputs", self.num_input_channels.to_string());
        e.set_attribute("numOutputs", self.num_output_channels.to_string());
        e.set_attribute("isShell", if self.has_shared_container { "1" } else { "0" });
        e.set_attribute("hasARAExtension", if self.has_ara_extension { "1" } else { "0" });
        e.set_attribute("uid", format!("{:x}", self.deprecated_uid));
        e
    }

    /// `loadFromXml`: false when the element is not a `<PLUGIN>`.
    pub fn load_from_xml(&mut self, xml: &XmlElement) -> bool {
        if !xml.has_tag_name("PLUGIN") {
            return false;
        }
        self.name = xml.get_string_attribute("name");
        self.descriptive_name = xml.get_string_attribute_or("descriptiveName", &self.name);
        self.plugin_format_name = xml.get_string_attribute("format");
        self.category = xml.get_string_attribute("category");
        self.manufacturer_name = xml.get_string_attribute("manufacturer");
        self.version = xml.get_string_attribute("version");
        self.file_or_identifier = xml.get_string_attribute("file");
        self.is_instrument = xml.get_bool_attribute("isInstrument", false);
        self.last_file_mod_time = xml.get_hex64_attribute("fileTime");
        self.last_info_update_time = xml.get_hex64_attribute("infoUpdateTime");
        self.num_input_channels = xml.get_int_attribute("numInputs");
        self.num_output_channels = xml.get_int_attribute("numOutputs");
        self.has_shared_container = xml.get_bool_attribute("isShell", false);
        self.has_ara_extension = xml.get_bool_attribute("hasARAExtension", false);
        self.deprecated_uid = xml.get_hex_attribute("uid");
        self.unique_id = xml.get_hex_attribute_or("uniqueId", "0");
        true
    }

    pub fn to_xml_string(&self) -> String {
        self.create_xml().to_string()
    }

    pub fn from_xml_string(text: &str) -> Option<Self> {
        let xml = parse(text)?;
        let mut description = Self::default();
        description.load_from_xml(&xml).then_some(description)
    }

    /// `isDuplicateOf`: the same module file and the same ids (JUCE's tie of file, deprecated uid,
    /// unique id).
    pub fn is_duplicate_of(&self, other: &Self) -> bool {
        self.file_or_identifier == other.file_or_identifier
            && self.deprecated_uid == other.deprecated_uid
            && self.unique_id == other.unique_id
    }

    /// `createIdentifierString`'s suffix: `-<hex hash of the file>-<hex uid>`.
    fn identifier_suffix(&self, uid: u32) -> String {
        format!("-{:x}-{:x}", juce_hash_code(&self.file_or_identifier) as u32, uid)
    }

    /// `createIdentifierString`: `"<format>-<name>-<hash of the file>-<id>"`, with the unique id, or
    /// the deprecated one when there is none.
    pub fn create_identifier_string(&self) -> String {
        let uid = if self.unique_id != 0 { self.unique_id } else { self.deprecated_uid };
        format!("{}-{}{}", self.plugin_format_name, self.name, self.identifier_suffix(uid))
    }

    /// `matchesIdentifierString`: the string ends with the suffix made from the unique id or from the
    /// deprecated one, ignoring case.
    pub fn matches_identifier_string(&self, identifier_string: &str) -> bool {
        let ends_with_ignore_case = |suffix: String| {
            identifier_string
                .get(identifier_string.len().saturating_sub(suffix.len())..)
                .is_some_and(|tail| tail.eq_ignore_ascii_case(&suffix))
        };
        ends_with_ignore_case(self.identifier_suffix(self.unique_id))
            || ends_with_ignore_case(self.identifier_suffix(self.deprecated_uid))
    }
}

/// `String::hashCode`: JUCE's 32-bit hash over the string's code points (31 × value + code point).
fn juce_hash_code(text: &str) -> i32 {
    let mut result: u32 = 0;
    for c in text.chars() {
        result = 31u32.wrapping_mul(result).wrapping_add(c as u32);
    }
    result as i32
}

/// The scan's result file: `<PLUGINS>` with one `<PLUGIN .../>` per found type.
pub fn scan_result_xml(descriptions: &[PluginDescription]) -> String {
    let mut root = XmlElement::new("PLUGINS");
    for description in descriptions {
        root.append_child(description.create_xml());
    }
    root.to_string()
}

/// Reads [`scan_result_xml`]; `None` when the file is not a `<PLUGINS>` tree.
pub fn parse_scan_result(text: &str) -> Option<Vec<PluginDescription>> {
    let root = parse(text)?;
    if !root.has_tag_name("PLUGINS") {
        return None;
    }
    let mut out = Vec::new();
    for child in root.children() {
        let mut description = PluginDescription::default();
        if description.load_from_xml(child) {
            out.push(description);
        }
    }
    Some(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn synth() -> PluginDescription {
        PluginDescription {
            name: "LYNX Test Synth".into(),
            descriptive_name: "LYNX Test Synth (32-bit)".into(),
            plugin_format_name: "VST".into(),
            category: "Instrument".into(),
            manufacturer_name: "LYNX".into(),
            version: "1.2".into(),
            file_or_identifier: "C:\\Plugins\\synth.dll".into(),
            is_instrument: true,
            last_file_mod_time: 0x1234,
            last_info_update_time: 0x5678,
            num_input_channels: 0,
            num_output_channels: 2,
            has_shared_container: false,
            has_ara_extension: true,
            deprecated_uid: 0x1111,
            unique_id: 0x4c58_5632,
        }
    }

    #[test]
    fn a_description_round_trips_through_its_xml() {
        let d = synth();
        let back = PluginDescription::from_xml_string(&d.to_xml_string()).unwrap();
        assert_eq!(back, d);
    }

    #[test]
    fn the_attribute_names_are_juce_s() {
        // a description written by the C++ PluginDescription::createXml
        let xml = "<PLUGIN name=\"N\" descriptiveName=\"D\" format=\"VST3\" category=\"Fx\" manufacturer=\"M\" \
                   version=\"1\" file=\"/x.vst3\" uniqueId=\"4c585632\" isInstrument=\"1\" fileTime=\"ff\" \
                   infoUpdateTime=\"e\" numInputs=\"2\" numOutputs=\"2\" isShell=\"1\" hasARAExtension=\"1\" uid=\"1\"/>";
        let d = PluginDescription::from_xml_string(xml).unwrap();
        assert_eq!(d.name, "N");
        assert_eq!(d.descriptive_name, "D");
        assert_eq!(d.plugin_format_name, "VST3");
        assert_eq!(d.category, "Fx");
        assert_eq!(d.manufacturer_name, "M");
        assert_eq!(d.version, "1");
        assert_eq!(d.file_or_identifier, "/x.vst3");
        assert_eq!(d.unique_id, 0x4c58_5632);
        assert!(d.is_instrument);
        assert_eq!(d.last_file_mod_time, 0xff);
        assert_eq!(d.last_info_update_time, 0xe);
        assert_eq!(d.num_input_channels, 2);
        assert_eq!(d.num_output_channels, 2);
        assert!(d.has_shared_container);
        assert!(d.has_ara_extension);
        assert_eq!(d.deprecated_uid, 1);
        // and back: the same attributes
        let again = d.create_xml();
        assert_eq!(again.get_string_attribute("format"), "VST3");
        assert_eq!(again.get_string_attribute("uniqueId"), "4c585632");
    }

    #[test]
    fn empty_strings_are_left_out_as_juce_does() {
        let d = PluginDescription { name: "x".into(), ..Default::default() };
        let xml = d.create_xml();
        assert_eq!(xml.get_string_attribute("name"), "x");
        assert_eq!(xml.attribute_count(), 10); // name, uniqueId, 2 bools, 2 times, 2 ints, uid (empty strings left out)
        assert!(!xml.to_string().contains("manufacturer"));
        // descriptiveName is only written when it differs from name
        let d = PluginDescription { name: "x".into(), descriptive_name: "x".into(), ..Default::default() };
        assert!(!d.create_xml().to_string().contains("descriptiveName"));
    }

    #[test]
    fn the_scan_result_wraps_the_found_types() {
        let list = vec![
            synth(),
            PluginDescription { name: "Delay".into(), descriptive_name: "Delay".into(), plugin_format_name: "VST".into(), ..Default::default() },
        ];
        let text = scan_result_xml(&list);
        assert!(text.starts_with("<PLUGINS>"));
        let parsed = parse_scan_result(&text).unwrap();
        assert_eq!(parsed, list);
        assert_eq!(parse_scan_result("<PLUGINS/>").unwrap(), vec![]);
    }

    #[test]
    fn juce_value_readers_fill_the_description() {
        // String::getHexValue32 skips non-hex characters; getIntValue reads the leading number
        let d = PluginDescription::from_xml_string(
            "<PLUGIN uniqueId=\"zz4c585632\" uid=\"0x10\" numInputs=\"2 channels\" isInstrument=\"true\"/>",
        )
        .unwrap();
        assert_eq!(d.unique_id, 0x4c58_5632);
        assert_eq!(d.deprecated_uid, 0x10);
        assert_eq!(d.num_input_channels, 2);
        assert!(d.is_instrument);
        // "on" is not a JUCE true word
        let d = PluginDescription::from_xml_string("<PLUGIN hasARAExtension=\"on\"/>").unwrap();
        assert!(!d.has_ara_extension);
    }

    #[test]
    fn the_identifier_string_follows_juce() {
        let d = synth();
        // "<format>-<name>-<hex hash of the file>-<hex unique id>" (hash of "C:\\Plugins\\synth.dll")
        assert_eq!(d.create_identifier_string(), "VST-LYNX Test Synth-36948591-4c585632");
        assert!(d.matches_identifier_string(&d.create_identifier_string()));
        // only the suffix is compared, ignoring case
        assert!(d.matches_identifier_string("anything-36948591-4C585632"));
        assert!(!d.matches_identifier_string("anything-36948591"));
        assert!(!d.matches_identifier_string("anything-12345678-4c585632"));
        // the deprecated id matches too, and is the id when there is no unique one
        assert!(d.matches_identifier_string("anything-36948591-1111"));
        let mut old = d.clone();
        old.unique_id = 0;
        assert_eq!(old.create_identifier_string(), "VST-LYNX Test Synth-36948591-1111");
        // an empty file and id: hash 0, id 0
        let bare = PluginDescription { name: "N".into(), plugin_format_name: "VST".into(), ..Default::default() };
        assert_eq!(bare.create_identifier_string(), "VST-N-0-0");
        // non-ASCII text hashes by code point, and a non-matching tail never panics
        assert!(!bare.matches_identifier_string("é-0"));
    }

    #[test]
    fn duplicates_are_the_same_file_and_ids() {
        let a = synth();
        assert!(a.is_duplicate_of(&a.clone()));
        let mut other = a.clone();
        other.name = "another name".into(); // not part of JUCE's identity
        assert!(a.is_duplicate_of(&other));
        other.file_or_identifier = "C:\\Plugins\\other.dll".into();
        assert!(!a.is_duplicate_of(&other));
        let mut other = a.clone();
        other.deprecated_uid += 1;
        assert!(!a.is_duplicate_of(&other));
        let mut other = a.clone();
        other.unique_id += 1;
        assert!(!a.is_duplicate_of(&other));
    }

    #[test]
    fn malformed_or_foreign_xml_is_refused() {
        assert_eq!(PluginDescription::from_xml_string("<A/>"), None);
        assert_eq!(PluginDescription::from_xml_string("<PLUGIN"), None);
        assert_eq!(parse_scan_result("<OTHER/>"), None);
        assert_eq!(parse_scan_result(""), None);
    }
}
