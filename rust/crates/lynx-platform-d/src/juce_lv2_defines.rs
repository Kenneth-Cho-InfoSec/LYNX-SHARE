//! Port of `src/plugin/lv2/JuceLV2Defines.h` (round 190ov): the LV2 URI of a LYNX plugin.
//!
//! The header itself only asserts that `JucePlugin_LV2URI` was set (by `cmake/LynxPlugins.cmake`, from
//! the CLAP id of `plugin/plugins.def`); the URI it names is
//! `https://lynx-share.com/plugins/lv2/<the id after "com.ka1-s.lynx.">`. It never changes once released:
//! hosts store it in their projects. `None` here is the C++ `#error` at build time.
//!
//! The same cmake pass (`cmake/LynxPlugins.cmake`, rounds 190ov/190pk) also fixes two more per-plugin
//! LV2 names, ported below: [`lv2_class`] (the effect's class from its VST3 category, else undefined so
//! JUCE writes `lv2:Plugin`) and [`lv2_bundle_name`] (the `<name>.lv2` bundle directory).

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

/// The LV2 plugin class `cmake/LynxPlugins.cmake` defines as `JucePlugin_LV2Class` for an effect
/// (round 190pk): the first of EQ, Dynamics, Reverb, Delay, Pitch (in that order) whose word starts a
/// `|`-segment of the VST3 category — the cmake regex `(^|[|])${word}`, prefix match, case-sensitive.
/// `None` for a synth, or no word matching: then the build defines nothing and JUCE's patched manifest
/// helper writes `lv2:Plugin` (`cmake/LynxPatchJuce.cmake`, fix 50). The caller applies the cmake gates
/// (a built==2 plugin on Linux); this is the category law alone.
pub fn lv2_class(is_synth: bool, category: &str) -> Option<&'static str> {
    if is_synth {
        return None;
    }
    const WORDS: [(&str, &str); 5] = [
        ("EQ", "lv2:EQPlugin"),
        ("Dynamics", "lv2:DynamicsPlugin"),
        ("Reverb", "lv2:ReverbPlugin"),
        ("Delay", "lv2:DelayPlugin"),
        ("Pitch", "lv2:PitchPlugin"),
    ];
    for (word, class) in WORDS {
        if category.split('|').any(|segment| segment.starts_with(word)) {
            return Some(class);
        }
    }
    None
}

/// The LV2 bundle name (`<name>.lv2`) from the plugin name: every byte that is not `[A-Za-z0-9]`
/// becomes `-` (the cmake `REGEX REPLACE "[^A-Za-z0-9]" "-"`). Byte-wise, as cmake's regex is: a
/// multi-byte UTF-8 character becomes one `-` per byte (`é` → `--`; verified against cmake).
pub fn lv2_bundle_name(name: &str) -> String {
    name.bytes().map(|b| if b.is_ascii_alphanumeric() { b as char } else { '-' }).collect()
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
    fn the_class_follows_the_cmake_category_law() {
        // cmake/LynxPlugins.cmake (round 190pk): first of EQ/Dynamics/Reverb/Delay/Pitch starting a segment
        assert_eq!(lv2_class(false, "Fx|EQ"), Some("lv2:EQPlugin"));
        assert_eq!(lv2_class(false, "Fx|Dynamics|EQ"), Some("lv2:EQPlugin")); // pair order beats segment order
        assert_eq!(lv2_class(false, "Fx|Dynamics|Mastering"), Some("lv2:DynamicsPlugin"));
        assert_eq!(lv2_class(false, "Fx|Reverb|Delay"), Some("lv2:ReverbPlugin"));
        assert_eq!(lv2_class(false, "Fx|Delay"), Some("lv2:DelayPlugin"));
        assert_eq!(lv2_class(false, "Fx|Pitch Shift"), Some("lv2:PitchPlugin")); // prefix of the segment
        assert_eq!(lv2_class(false, "Fx|Distortion|Dynamics"), Some("lv2:DynamicsPlugin"));
        assert_eq!(lv2_class(false, "EQ"), Some("lv2:EQPlugin")); // ^EQ
        assert_eq!(lv2_class(false, "Fx|EQXXX"), Some("lv2:EQPlugin")); // regex is a prefix match, no boundary
        assert_eq!(lv2_class(false, "Fx|Equalizer"), None); // Eq is not EQ (case-sensitive)
        // no word: JucePlugin_LV2Class stays undefined (the manifest helper writes lv2:Plugin)
        assert_eq!(lv2_class(false, "Fx|Distortion"), None);
        assert_eq!(lv2_class(false, ""), None);
        assert_eq!(lv2_class(false, "FxEQ"), None); // EQ starts no segment
        assert_eq!(lv2_class(false, "Fx|SubEQ"), None);
        assert_eq!(lv2_class(false, "fx|eq"), None); // case-sensitive
        // a synth never gets a class, whatever its category
        assert_eq!(lv2_class(true, "Instrument|Synth"), None);
        assert_eq!(lv2_class(true, "Fx|EQ"), None);
    }

    #[test]
    fn every_catalog_entry_classifies_as_the_table_says() {
        let entries = lynx_platform::export_catalog::catalog().expect("plugins.def parses");
        let class_of = |name: &str| {
            let e = entries.iter().find(|e| e.name == name).expect(name);
            lv2_class(e.instrument, &e.category)
        };
        assert_eq!(class_of("LYNX Facet EQ"), Some("lv2:EQPlugin"));
        assert_eq!(class_of("LYNX Ridge Strip"), Some("lv2:EQPlugin")); // Fx|Dynamics|EQ: EQ pair first
        assert_eq!(class_of("LYNX Apex Limiter"), Some("lv2:DynamicsPlugin"));
        assert_eq!(class_of("LYNX Horizon"), Some("lv2:ReverbPlugin")); // Fx|Reverb|Delay
        assert_eq!(class_of("LYNX Echoform"), Some("lv2:DelayPlugin"));
        assert_eq!(class_of("LYNX Tune"), Some("lv2:PitchPlugin")); // Fx|Pitch Shift
        assert_eq!(class_of("LYNX Ember Saturator"), None); // Fx|Distortion
        assert_eq!(class_of("LYNX FM10"), None); // a synth
        // the whole table, counted from plugins.def categories by the cmake law
        let count = |want: Option<&str>| entries.iter().filter(|e| lv2_class(e.instrument, &e.category) == want).count();
        assert_eq!(count(Some("lv2:EQPlugin")), 6);
        assert_eq!(count(Some("lv2:DynamicsPlugin")), 8);
        assert_eq!(count(Some("lv2:ReverbPlugin")), 6);
        assert_eq!(count(Some("lv2:DelayPlugin")), 4);
        assert_eq!(count(Some("lv2:PitchPlugin")), 2);
        assert_eq!(count(None), 19); // 9 classless effects + 10 synths
    }

    #[test]
    fn the_bundle_name_replaces_every_non_alphanumeric() {
        assert_eq!(lv2_bundle_name("LYNX Facet EQ"), "LYNX-Facet-EQ");
        assert_eq!(lv2_bundle_name("LYNX Hush De-esser"), "LYNX-Hush-De-esser");
        assert_eq!(lv2_bundle_name("A.B/C_D"), "A-B-C-D");
        assert_eq!(lv2_bundle_name(""), "");
        let entries = lynx_platform::export_catalog::catalog().expect("plugins.def parses");
        let mut names: Vec<String> = entries.iter().map(|e| lv2_bundle_name(&e.name)).collect();
        assert!(names.iter().all(|n| n.chars().all(|c| c.is_ascii_alphanumeric() || c == '-')));
        names.sort_unstable();
        names.dedup();
        assert_eq!(names.len(), entries.len(), "no two plugins share an LV2 bundle name");
    }

    #[test]
    fn class_adversarial_categories() {
        // expectations cross-checked against cmake itself (the `(^|[|])word` law, pair order EQ first)
        assert_eq!(lv2_class(false, "|EQ"), Some("lv2:EQPlugin")); // leading pipe
        assert_eq!(lv2_class(false, "EQ|"), Some("lv2:EQPlugin")); // trailing pipe
        assert_eq!(lv2_class(false, "|Dynamics"), Some("lv2:DynamicsPlugin"));
        assert_eq!(lv2_class(false, "|||"), None);
        assert_eq!(lv2_class(false, "|"), None);
        assert_eq!(lv2_class(false, "Fx|"), None);
        assert_eq!(lv2_class(false, "Fx| EQ"), None); // a space after the pipe blocks the regex
        assert_eq!(lv2_class(false, " EQ"), None);
        assert_eq!(lv2_class(false, "EQ "), Some("lv2:EQPlugin")); // prefix: what follows the word is free
        assert_eq!(lv2_class(false, "Pitch|EQ"), Some("lv2:EQPlugin")); // pair order beats segment order
        assert_eq!(lv2_class(false, "Delay|Reverb"), Some("lv2:ReverbPlugin"));
        assert_eq!(lv2_class(false, "Fx|Dynamic"), None); // one letter short of Dynamics
        assert_eq!(lv2_class(false, "Fx|Dynamicsx"), Some("lv2:DynamicsPlugin"));
        assert_eq!(lv2_class(false, "Fx|Eq"), None); // case variants never match
        assert_eq!(lv2_class(false, "Fx|eQ"), None);
        assert_eq!(lv2_class(false, "Fx|DYNAMICS"), None);
        assert_eq!(lv2_class(false, "É|EQ"), Some("lv2:EQPlugin")); // unicode segment before the pipe
        assert_eq!(lv2_class(false, "Fx|ÉQ"), None); // EQ not at a segment start
        assert_eq!(lv2_class(false, "🎛|Delay"), Some("lv2:DelayPlugin"));
        // very long segments: prefix match still, and no match stays no match
        let long_eq = format!("Fx|EQ{}", "x".repeat(100_000));
        assert_eq!(lv2_class(false, &long_eq), Some("lv2:EQPlugin"));
        let long_tail = format!("{}|Reverb", "x".repeat(100_000));
        assert_eq!(lv2_class(false, &long_tail), Some("lv2:ReverbPlugin"));
        let long_none = "x".repeat(100_000);
        assert_eq!(lv2_class(false, &long_none), None);
        assert_eq!(lv2_class(true, &long_eq), None); // the synth gate beats any length
    }

    #[test]
    fn bundle_name_adversarial_unicode_and_length() {
        // cmake's regex replace is byte-wise (verified with cmake -P): one '-' per UTF-8 byte
        assert_eq!(lv2_bundle_name("Música"), "M--sica");
        assert_eq!(lv2_bundle_name("日本"), "------");
        assert_eq!(lv2_bundle_name("😀"), "----");
        assert_eq!(lv2_bundle_name("café_x"), "caf---x");
        assert_eq!(lv2_bundle_name("🎛 Delay"), "-----Delay"); // 4 bytes + the space
        assert_eq!(lv2_bundle_name("A\r\nB\tC"), "A---B-C");
        let long = lv2_bundle_name(&"é".repeat(5_000));
        assert_eq!(long.len(), 10_000);
        assert!(long.bytes().all(|b| b == b'-'));
        assert_eq!(lv2_bundle_name(&"x".repeat(100_000)).len(), 100_000);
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
