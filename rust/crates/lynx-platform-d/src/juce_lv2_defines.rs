//! Port of `src/plugin/lv2/JuceLV2Defines.h` (round 190ov): the LV2 URI of a LYNX plugin.
//!
//! The header itself only asserts that `JucePlugin_LV2URI` was set (by `cmake/LynxPlugins.cmake`, from
//! the CLAP id of `plugin/plugins.def`); the URI it names is
//! `https://lynx-share.com/plugins/lv2/<the id after "com.ka1-s.lynx.">`. It never changes once released:
//! hosts store it in their projects. `None` here is the C++ `#error` at build time.
//!
//! The same cmake pass (`cmake/LynxPlugins.cmake`, rounds 190ov/190pk) also fixes two more per-plugin
//! LV2 names, ported below: [`lv2_class`] (the effect's class from its VST3 category, else undefined so
//! JUCE writes `lv2:Plugin`) and [`lv2_bundle_name`] (the `<name>.lv2` bundle directory). The pass's
//! reading of `src/plugin/plugins.def` itself is ported too, as cmake does it: the `file(STRINGS ...)`
//! built-line filter ([`is_cmake_built_line`]), the per-line parse regex with its fatal "can't read"
//! ([`parse_cmake_plugin_line`]), the `lv2_id` REGEX REPLACE run before it ([`lv2_id_from_cmake_line`]),
//! and the whole loop ([`lv2_plans`]: only `built == 2` lines get an LV2 bundle, at the index counting
//! the built (`1`/`2`) lines before them).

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

// ---------------------------------------------------------------- cmake/LynxPlugins.cmake: reading plugins.def

/// One `LYNX_PLUGIN (...)` line of `src/plugin/plugins.def` as the cmake pass's parse regex reads it:
/// `^LYNX_PLUGIN [(]"([^"]+)", ([01]), [^,]+, [^,]+, "[^"]+", (0x[0-9a-f]+), "([^"]+)", ([12])[)]$`.
/// The two kind tokens and the CLAP id are captured positionally here (cmake leaves them unnamed), so a
/// parsed line carries everything the LV2 pass uses.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct CmakePluginLine<'a> {
    /// `CMAKE_MATCH_1`: the exported name (`"LYNX Facet EQ"`).
    pub name: &'a str,
    /// `CMAKE_MATCH_2 == "1"`: an instrument (a synth), `0` an effect.
    pub instrument: bool,
    /// The effect-kind token (`facetEq`; meaningless on an instrument line, kept as written).
    pub effect_kind: &'a str,
    /// The instrument-kind token (`dx10`; meaningless on an effect line, kept as written).
    pub instrument_kind: &'a str,
    /// The CLAP id (`"com.ka1-s.lynx.facet-eq"`).
    pub clap_id: &'a str,
    /// `CMAKE_MATCH_3`: the VST3 code as written (`0x4c6e7846`, lowercase hex only).
    pub plugin_code: &'a str,
    /// `CMAKE_MATCH_4`: the VST3 category (`"Fx|EQ"`).
    pub category: &'a str,
    /// `CMAKE_MATCH_5`: `1` (CLAP only) or `2` (its own VST3, and on Linux LV2).
    pub built: u8,
}

/// The cmake pass's `file(STRINGS src/plugin/plugins.def ... REGEX "^LYNX_PLUGIN .*, [12][)]$")` filter:
/// a line is kept (and counted for the export index, and parse-checked) only when it starts
/// `LYNX_PLUGIN ` and ends `, 1)` or `, 2)`. `built == 0`, comment and malformed lines that miss the
/// suffix are skipped silently — never fatal. (`.` is any char but a newline, as in cmake's regex.)
pub fn is_cmake_built_line(line: &str) -> bool {
    match line.strip_prefix("LYNX_PLUGIN ") {
        Some(rest) if !rest.contains('\n') => rest.ends_with(", 1)") || rest.ends_with(", 2)"),
        _ => false,
    }
}

/// `[^"]+` up to the closing quote, then the `", "` the patterns all put after a quoted field.
fn quoted_field<'a>(s: &'a str) -> Option<(&'a str, &'a str)> {
    let end = s.find('"')?;
    if end == 0 {
        return None;
    }
    Some((&s[..end], s[end + 1..].strip_prefix(", ")?))
}

/// `[^,]+, ` — an unquoted field up to its comma (the comma and the one following space consumed).
fn comma_field<'a>(s: &'a str) -> Option<(&'a str, &'a str)> {
    let end = s.find(", ")?;
    // `[^,]+` cannot cross a comma, so the field is what's before the first comma and `" ,"` must be it.
    let field = &s[..end];
    if field.is_empty() || field.contains(',') {
        return None;
    }
    Some((field, &s[end + 2..]))
}

/// [`CmakePluginLine`] from one line, or the cmake pass's fatal error text
/// (`src/plugin/plugins.def: can't read: <line>` — configure stops there). The regex is anchored and
/// every separator is exactly `", "`/`", "` as written: no spaces may be added or dropped, the
/// instrument is a single `0`/`1`, the code is `0x` plus lowercase hex, and `built` is `1` or `2`.
pub fn parse_cmake_plugin_line(line: &str) -> Result<CmakePluginLine<'_>, String> {
    let fail = || format!("src/plugin/plugins.def: can't read: {line}");
    fn parse<'a>(line: &'a str) -> Option<CmakePluginLine<'a>> {
        let rest = line.strip_prefix("LYNX_PLUGIN (\"")?;
        let (name, rest) = quoted_field(rest)?;
        let instrument = match rest.strip_prefix("1, ") {
            Some(r) => (true, r),
            None => (false, rest.strip_prefix("0, ")?),
        };
        let (effect_kind, rest) = comma_field(instrument.1)?;
        let (instrument_kind, rest) = comma_field(rest)?;
        let rest = rest.strip_prefix('"')?;
        let (clap_id, rest) = quoted_field(rest)?;
        let hex = rest.strip_prefix("0x")?;
        let digits = hex.bytes().take_while(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(b)).count();
        if digits == 0 {
            return None;
        }
        let plugin_code = &rest[..2 + digits];
        let rest = rest[2 + digits..].strip_prefix(", \"")?;
        let (category, rest) = quoted_field(rest)?;
        let built = match rest {
            "1)" => 1,
            "2)" => 2,
            _ => return None,
        };
        Some(CmakePluginLine { name, instrument: instrument.0, effect_kind, instrument_kind, clap_id, plugin_code, category, built })
    }
    parse(line).ok_or_else(fail)
}

/// The cmake pass's first regex over a line, as its `string(REGEX REPLACE ...)` behaves:
/// `^LYNX_PLUGIN [(]"[^"]+", [01], [^,]+, [^,]+, "com[.]ka1-s[.]lynx[.]([^"]+)", .*$` replaced by the
/// captured suffix. On no match `REGEX REPLACE` leaves the input unchanged, so this returns the whole
/// line — including for a non-LYNX CLAP id or an empty suffix, where the pass would go on to build the
/// URI from the whole line (the [`lv2_uri`] helper, which takes an id, stays strict instead).
pub fn lv2_id_from_cmake_line(line: &str) -> String {
    fn suffix<'a>(line: &'a str) -> Option<&'a str> {
        let rest = line.strip_prefix("LYNX_PLUGIN (\"")?;
        let (_, rest) = quoted_field(rest)?;
        let rest = rest.strip_prefix("1, ").or_else(|| rest.strip_prefix("0, "))?;
        let (_, rest) = comma_field(rest)?;
        let (_, rest) = comma_field(rest)?;
        let rest = rest.strip_prefix("\"com.ka1-s.lynx.")?;
        let end = rest.find('"')?;
        let suffix = &rest[..end];
        if suffix.is_empty() {
            return None;
        }
        // `", .*$`: the closing quote, one space, then anything without a newline.
        let tail = rest[end + 1..].strip_prefix(", ")?;
        if tail.contains('\n') {
            return None;
        }
        Some(suffix)
    }
    suffix(line).map(str::to_owned).unwrap_or_else(|| line.to_owned())
}

/// What the cmake pass builds for one `built == 2` line on Linux: the `lynx_lv2_<index>` target taking
/// `<bundle name>` as its output name into `<bundle name>.lv2/`, defined with `LYNX_EXPORT_INDEX`, the
/// name/instrument/code/category, `JucePlugin_LV2URI` and (effects only, when a class matched)
/// `JucePlugin_LV2Class`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Lv2Plan {
    /// The export index: the line's position among the built (`1`/`2`) lines, `built == 0` not counted.
    pub index: usize,
    pub name: String,
    pub instrument: bool,
    pub plugin_code: String,
    pub category: String,
    /// The [`lv2_id_from_cmake_line`] of the line (the whole line when its CLAP id is not a LYNX one).
    pub lv2_id: String,
    /// `JucePlugin_LV2URI`: [`LV2_URI_PREFIX`] + `lv2_id`, exactly as the pass defines it.
    pub lv2_uri: String,
    /// `JucePlugin_LV2Class`, or `None` when the pass defines nothing (JUCE writes `lv2:Plugin`).
    pub lv2_class: Option<&'static str>,
    /// The `OUTPUT_NAME`: [`lv2_bundle_name`] of the plugin name.
    pub bundle_name: String,
    /// The bundle directory name: `<bundle_name>.lv2`.
    pub bundle_directory: String,
    /// The cmake target name: `lynx_lv2_<index>`.
    pub target: String,
}

/// The plan for one line at export `index`, or `Ok(None)` when the line is built `1` (CLAP only, no
/// LV2). The `lv2_id` extraction runs before the parse, as in cmake; a line the parse regex rejects
/// is the fatal error, `built` value notwithstanding.
pub fn lv2_plan_for_line(index: usize, line: &str) -> Result<Option<Lv2Plan>, String> {
    let lv2_id = lv2_id_from_cmake_line(line);
    let parsed = parse_cmake_plugin_line(line)?;
    if parsed.built != 2 {
        return Ok(None);
    }
    let bundle_name = lv2_bundle_name(parsed.name);
    Ok(Some(Lv2Plan {
        index,
        name: parsed.name.to_owned(),
        instrument: parsed.instrument,
        plugin_code: parsed.plugin_code.to_owned(),
        category: parsed.category.to_owned(),
        lv2_uri: format!("{LV2_URI_PREFIX}{lv2_id}"),
        lv2_class: lv2_class(parsed.instrument, parsed.category),
        bundle_directory: format!("{bundle_name}.lv2"),
        target: format!("lynx_lv2_{index}"),
        bundle_name,
        lv2_id,
    }))
}

/// The whole cmake loop over the lines of `src/plugin/plugins.def`: only [`is_cmake_built_line`] lines
/// are seen (the rest never reach the parse, so a malformed `built == 0` line cannot fail the pass);
/// each seen line takes the next export index, whether or not it gets an LV2 bundle; the first
/// unparseable seen line is the fatal error. Returns a plan per `built == 2` line, in file order.
pub fn lv2_plans(lines: &[&str]) -> Result<Vec<Lv2Plan>, String> {
    let mut plans = Vec::new();
    let mut index = 0;
    for line in lines.iter().filter(|line| is_cmake_built_line(line)) {
        if let Some(plan) = lv2_plan_for_line(index, line)? {
            plans.push(plan);
        }
        index += 1;
    }
    Ok(plans)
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
        assert_eq!(lv2_bundle_name("A\r\nB\tC"), "A--B-C");
        let long = lv2_bundle_name(&"é".repeat(5_000));
        assert_eq!(long.len(), 10_000);
        assert!(long.bytes().all(|b| b == b'-'));
        assert_eq!(lv2_bundle_name(&"x".repeat(100_000)).len(), 100_000);
    }

    const FACET: &str = "LYNX_PLUGIN (\"LYNX Facet EQ\", 0, facetEq, dx10, \"com.ka1-s.lynx.facet-eq\", 0x4c6e7846, \"Fx|EQ\", 2)";

    #[test]
    fn the_strings_filter_keeps_only_built_lines() {
        // cmake file(STRINGS ... REGEX "^LYNX_PLUGIN .*, [12][)]$"): exactly this shape, nothing else
        assert!(is_cmake_built_line(FACET));
        assert!(is_cmake_built_line("LYNX_PLUGIN garbage, 1)")); // the filter alone never parses
        assert!(is_cmake_built_line("LYNX_PLUGIN , 2)")); // `.*` may be empty
        assert!(!is_cmake_built_line(&FACET.replace(", 2)", ", 0)"))); // built 0 is never seen by the pass
        assert!(!is_cmake_built_line(&FACET.replace(", 2)", ", 3)"))); // [12] only
        assert!(!is_cmake_built_line(&FACET.replace(", 2)", ",2)"))); // the pattern wants ", "
        assert!(!is_cmake_built_line(&format!("{FACET} "))); // $ after the parenthesis
        assert!(!is_cmake_built_line(&format!(" {FACET}"))); // ^ at the line start
        assert!(!is_cmake_built_line(&FACET.replace("LYNX_PLUGIN (", "LYNX_PLUGIN(")));
        assert!(!is_cmake_built_line("// LYNX_PLUGIN (x, 2)")); // a comment carrying the shape
        assert!(!is_cmake_built_line(""));
        assert!(!is_cmake_built_line("LYNX_PLUGIN"));
    }

    #[test]
    fn the_parse_regex_reads_a_line_as_cmake_does() {
        let p = parse_cmake_plugin_line(FACET).expect(FACET);
        assert_eq!(p.name, "LYNX Facet EQ");
        assert!(!p.instrument);
        assert_eq!(p.effect_kind, "facetEq");
        assert_eq!(p.instrument_kind, "dx10");
        assert_eq!(p.clap_id, "com.ka1-s.lynx.facet-eq");
        assert_eq!(p.plugin_code, "0x4c6e7846");
        assert_eq!(p.category, "Fx|EQ");
        assert_eq!(p.built, 2);
        // a name may carry commas (it is quoted [^"]+); the unquoted tokens may not
        let named = "LYNX_PLUGIN (\"A, B\", 1, eq, tetra, \"com.ka1-s.lynx.a-b\", 0x1, \"Instrument|Synth\", 1)";
        let p = parse_cmake_plugin_line(named).expect(named);
        assert_eq!(p.name, "A, B");
        assert!(p.instrument && p.built == 1);
    }

    #[test]
    fn the_parse_regex_rejects_what_cmake_calls_unreadable() {
        let bad = [
            FACET.replace("0x4c6e7846", "0X4c6e7846"), // 0x lowercase only
            FACET.replace("0x4c6e7846", "0x4C6E7846"), // hex lowercase only
            FACET.replace("0x4c6e7846", "0x"),         // [0-9a-f]+ needs a digit
            FACET.replace("0x4c6e7846", "4c6e7846"),   // the 0x prefix is literal
            FACET.replace("LYNX Facet EQ", ""),        // [^"]+ needs a char
            FACET.replace(", 0, facetEq", ", 2, facetEq"), // [01] only
            FACET.replace(", 0, facetEq", ", true, facetEq"),
            FACET.replace("facetEq,", ","),            // [^,]+ needs a char
            FACET.replace("com.ka1-s.lynx.facet-eq", ""),
            FACET.replace("\"Fx|EQ\"", "\"\""),       // empty category: [^"]+
            FACET.replace(", 2)", ", 0)"),             // built is [12] in the regex (the strings filter hides this)
            FACET.replace(", 2)", ", 12)"),
            FACET.replace(", 2)", ", 2) "),
            FACET.replace("facetEq, dx10", "facetEq,dx10"), // separators are exactly ", "
            FACET.replace("LYNX_PLUGIN (", "LYNX_PLUGIN  ("),
            FACET.replace(")", ""),                    // the closing parenthesis is literal
            String::new(),
            FACET.replace("LYNX_PLUGIN", "lyNX_PLUGIN"),
        ];
        for line in &bad {
            assert_eq!(parse_cmake_plugin_line(line), Err(format!("src/plugin/plugins.def: can't read: {line}")), "{line}");
        }
    }

    #[test]
    fn lv2_id_extraction_is_the_regex_replace_passthrough() {
        assert_eq!(lv2_id_from_cmake_line(FACET), "facet-eq");
        // no match: REGEX REPLACE returns the input unchanged (the pass then builds the URI from the line)
        let foreign = FACET.replace("com.ka1-s.lynx.facet-eq", "com.example.facet-eq");
        assert_eq!(lv2_id_from_cmake_line(&foreign), foreign);
        let empty = FACET.replace("com.ka1-s.lynx.facet-eq", "com.ka1-s.lynx.");
        assert_eq!(lv2_id_from_cmake_line(&empty), empty); // ([^"]+) needs a char after the prefix
        let tight = FACET.replace("facet-eq\", 0x", "facet-eq\",0x");
        assert_eq!(lv2_id_from_cmake_line(&tight), tight); // ", " after the id is literal
        let upper = FACET.replace(", 0, facetEq", ", 9, facetEq");
        assert_eq!(lv2_id_from_cmake_line(&upper), upper); // ([01]) in this regex too
        assert_eq!(lv2_id_from_cmake_line("not a plugin line"), "not a plugin line");
    }

    #[test]
    fn the_lv2_loop_counts_built_lines_and_plans_only_built2() {
        let fm10 = "LYNX_PLUGIN (\"LYNX FM10\", 1, eq, dx10, \"com.ka1-s.lynx.fm10\", 0x4c6e7831, \"Instrument|Synth\", 2)";
        let prism1 = "LYNX_PLUGIN (\"LYNX Prism Multiband\", 0, prismMultiband, dx10, \"com.ka1-s.lynx.prism-multiband\", 0x4c6e7849, \"Fx|Dynamics\", 1)";
        let osc0 = "LYNX_PLUGIN (\"LYNX Osc Trio\", 1, eq, threeosc, \"com.ka1-s.lynx.osc-trio\", 0x4c6e7832, \"Instrument|Synth\", 0)";
        let broken0 = "LYNX_PLUGIN (broken, 0)"; // filtered out: never fatal
        let comment = "// built 0 = not compiled";
        let lines: Vec<&str> = vec![comment, osc0, FACET, prism1, broken0, fm10];
        let plans = lv2_plans(&lines).expect("the loop");
        assert_eq!(plans.len(), 2);
        // the index counts built (1/2) lines only: FACET is 0 though two lines precede it, FM10 is 2 (the built-1 Prism took 1)
        assert_eq!(plans[0].index, 0);
        assert_eq!(plans[0].name, "LYNX Facet EQ");
        assert_eq!(plans[0].target, "lynx_lv2_0");
        assert_eq!(plans[0].lv2_id, "facet-eq");
        assert_eq!(plans[0].lv2_uri, "https://lynx-share.com/plugins/lv2/facet-eq");
        assert_eq!(plans[0].lv2_class, Some("lv2:EQPlugin"));
        assert_eq!(plans[0].bundle_name, "LYNX-Facet-EQ");
        assert_eq!(plans[0].bundle_directory, "LYNX-Facet-EQ.lv2");
        assert!(!plans[0].instrument && plans[0].plugin_code == "0x4c6e7846" && plans[0].category == "Fx|EQ");
        assert_eq!(plans[1].index, 2);
        assert_eq!(plans[1].lv2_uri, "https://lynx-share.com/plugins/lv2/fm10");
        assert_eq!(plans[1].lv2_class, None); // a synth's class is never defined
        assert_eq!(plans[1].bundle_directory, "LYNX-FM10.lv2");
        // a built-1 line is seen (and counted) but gets no plan
        assert_eq!(lv2_plan_for_line(7, prism1), Ok(None));
        // a seen line the parse regex rejects stops the loop with cmake's fatal text
        let broken2 = FACET.replace("0x4c6e7846", "0x4C6E7846");
        assert_eq!(lv2_plans(&[FACET, &broken2]), Err(format!("src/plugin/plugins.def: can't read: {broken2}")));
        // a non-LYNX clap id parses fine and the URI is built from the whole line, as cmake does
        let foreign = FACET.replace("com.ka1-s.lynx.facet-eq", "com.example.facet-eq");
        let plan = lv2_plan_for_line(0, &foreign).expect("foreign parses").expect("built 2");
        assert_eq!(plan.lv2_id, foreign);
        assert_eq!(plan.lv2_uri, format!("https://lynx-share.com/plugins/lv2/{foreign}"));
    }

    #[test]
    fn the_real_plugins_def_plans_every_built2_line() {
        // the same file the cmake pass reads (src/plugin/plugins.def, one entry per line)
        let text = include_str!("../../../../src/plugin/plugins.def");
        let lines: Vec<&str> = text.lines().collect();
        let plans = lv2_plans(&lines).expect("plugins.def parses as cmake reads it");
        let entries = lynx_platform::export_catalog::catalog().expect("plugins.def parses");
        let built2: Vec<_> = entries.iter().filter(|e| e.built == 2).collect();
        assert_eq!(plans.len(), built2.len());
        assert_eq!(plans.len(), 11); // Facet, FM10, Apex, Crest, Atrium, Echoform, Tune, Model, Fourfold, Wavecoil, Duoloom
        // the index of a plan is its entry's position among the built (built != 0) lines
        let index_of: Vec<usize> = entries.iter().filter(|e| e.built != 0).map(|e| entries.iter().position(|x| x.name == e.name).unwrap()).collect();
        for (plan, entry) in plans.iter().zip(&built2) {
            assert_eq!(plan.name, entry.name);
            assert_eq!(plan.instrument, entry.instrument);
            assert_eq!(plan.category, entry.category);
            assert_eq!(plan.index, index_of[entries.iter().filter(|e| e.built != 0).position(|e| e.name == entry.name).unwrap()]);
            assert_eq!(plan.lv2_uri, lv2_uri(&entry.clap_id).expect("a LYNX clap id"));
            assert_eq!(plan.lv2_class, lv2_class(entry.instrument, &entry.category));
            assert_eq!(plan.bundle_name, lv2_bundle_name(&entry.name));
            assert_eq!(plan.target, format!("lynx_lv2_{}", plan.index));
        }
        let facet = plans.iter().find(|p| p.name == "LYNX Facet EQ").unwrap();
        assert_eq!(facet.plugin_code, "0x4c6e7846");
        let fm10 = plans.iter().find(|p| p.name == "LYNX FM10").unwrap();
        assert!(fm10.instrument && fm10.lv2_class.is_none() && fm10.bundle_directory == "LYNX-FM10.lv2");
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
