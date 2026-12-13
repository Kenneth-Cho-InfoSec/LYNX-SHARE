//! Port of the plugin-list part of `src/core/PluginCatalog.cpp`: combining 32- and 64-bit builds of one plugin.

use std::collections::BTreeMap;

/// One entry per plugin: "32+64" for a plugin with both builds ([identity, is32] items), else "32" or "64".
pub fn combined_bits(items: &[(String, bool)]) -> Vec<String> {
    let mut builds: BTreeMap<&str, i32> = BTreeMap::new(); // identity -> bit 1: a 32-bit build, bit 2: a 64-bit build
    for (key, is32) in items {
        *builds.entry(key).or_insert(0) |= if *is32 { 1 } else { 2 };
    }
    items
        .iter()
        .map(|(key, is32)| {
            let both = builds[key.as_str()] == 3;
            if both {
                if *is32 { String::new() } else { "32+64".to_owned() }
            } else if *is32 {
                "32".to_owned()
            } else {
                "64".to_owned()
            }
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    // tests/Bridge176aTests.inc: bridge176a_32_and_64_bit_builds_of_one_plugin_are_one_entry
    #[test]
    fn builds_of_one_plugin_are_one_entry() {
        let items: Vec<(String, bool)> = [
            ("VST|4c585632|LYNX Test Synth", true),
            ("VST|4c585632|LYNX Test Synth", false),
            ("VST|11111111|Old Delay", true),
            ("VST3|22222222|New EQ", false),
            ("VST3|4c585632|LYNX Test Synth", true),
        ]
        .iter()
        .map(|(k, b)| (k.to_string(), *b))
        .collect();
        let bits = combined_bits(&items);
        assert_eq!(bits.len(), items.len());
        assert!(bits[0].is_empty());
        assert_eq!(bits[1], "32+64");
        assert_eq!(bits[2], "32");
        assert_eq!(bits[3], "64");
        assert_eq!(bits[4], "32");
        assert!(combined_bits(&[]).is_empty());
    }
}
