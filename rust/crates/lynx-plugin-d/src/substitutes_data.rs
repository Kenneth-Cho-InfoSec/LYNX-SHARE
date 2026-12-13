//! Port of the DATA half of `src/core/PluginSubstitutes.{h,cpp}`: the substitute table model, the built-in table
//! ([`BUILT_IN_TABLE`], extracted verbatim from `PluginSubstitutes.cpp`'s `builtInTable`), its parser
//! (`parseSubstituteTable`), the device defaults the parser fills, and the registry (`pluginSubstitutes` /
//! `registerPluginSubstitutes`).
//!
//! The matcher/identity half lives in `lynx-core-e::plugin_substitutes` and the state-read helpers in
//! `lynx-core-e::foreign_state`; the per-product state translators stay with those makers. This crate defines its
//! own entry types (the C++ model) because `lynx-core-e` depends on this crate, not the other way round.

use std::collections::HashMap;
use std::sync::{Mutex, OnceLock};

use lynx_core::song::{EffectKind, MAX_EFFECT_PARAMS};

/// The built-in substitute table, verbatim from `core/PluginSubstitutes.cpp`.
pub const BUILT_IN_TABLE: &str = include_str!("substitutes_table.txt");

/// One parameter of the substitute taken from the original plugin's saved state.
#[derive(Clone, Debug, PartialEq)]
pub struct SubstituteParamMap {
    pub source: Source,
    pub index: i32,
    pub attribute: String,
    // target: a parameter of the LYNX effect (by position), or the slot's dry/wet (`to_slot_mix`)
    pub target: i32,
    pub to_slot_mix: bool,
    // linear map, clamped: in [in_lo, in_hi] -> out [out_lo, out_hi] (0..1 normalised parameter)
    pub in_lo: f32,
    pub in_hi: f32,
    pub out_lo: f32,
    pub out_hi: f32,
    // or a point list ("| curve x:y …": piecewise linear; "| steps x:y …": enumerations), x ascending
    pub shape: Shape,
    pub points: Vec<(f32, f32)>,
}

impl Default for SubstituteParamMap {
    fn default() -> Self {
        Self {
            source: Source::Vst2,
            index: 0,
            attribute: String::new(),
            target: 0,
            to_slot_mix: false,
            in_lo: 0.0,
            in_hi: 1.0,
            out_lo: 0.0,
            out_hi: 1.0,
            shape: Shape::Linear,
            points: Vec::new(),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum Source {
    #[default]
    Vst2, // FL's VST2 state: float parameter `index` of the current program, 0..1
    Xml,  // attribute `attribute` of the first element of a JUCE XML state
    Waves, // value `index` of the active setup of a Waves "PresetChunkXMLTree" (real-world units)
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum Shape {
    #[default]
    Linear,
    Curve,
    Steps,
}

/// One entry of the substitute table.
#[derive(Clone, Debug, PartialEq)]
pub struct SubstituteEntry {
    pub key: String,     // stable id of the entry ("valhalla-vintageverb")
    pub product: String, // the third-party product, for display
    pub vendor: String,
    pub instrument: bool, // reserved: the loader substitutes effects only

    // what identifies the product
    pub vst2_ids: Vec<u32>,
    pub vst3_class_ids: Vec<[u8; 16]>, // TUID as laid out in memory (FL's record 0x34)
    pub clap_ids: Vec<String>,
    pub names: Vec<String>,      // pluginNameKey of plugin / file names
    pub waves_names: Vec<String>, // pluginNameKey of a WaveShell sub-plugin's <PluginName>

    // the LYNX effect and its default preset
    pub effect: EffectKind,
    pub preset: Vec<(i32, f32)>, // parameter position -> normalised value, over a fresh slot of `effect`
    pub replaced_preset: Vec<(i32, f32)>,
    pub mix: f32, // slot dry/wet of the substitute
    pub params: Vec<SubstituteParamMap>,
    pub translator: String, // a built-in state translator's name, run after the maps by its maker
    pub vst2_params: i32,   // VST2 parameters per program; 0 = unknown
}

impl Default for SubstituteEntry {
    fn default() -> Self {
        Self {
            key: String::new(),
            product: String::new(),
            vendor: String::new(),
            instrument: false,
            vst2_ids: Vec::new(),
            vst3_class_ids: Vec::new(),
            clap_ids: Vec::new(),
            names: Vec::new(),
            waves_names: Vec::new(),
            effect: EffectKind::Eq,
            preset: Vec::new(),
            replaced_preset: Vec::new(),
            mix: 1.0,
            params: Vec::new(),
            translator: String::new(),
            vst2_params: 0,
        }
    }
}

/// A `default = <name> | <items>` line of an entry: what the substitute starts from for that device name.
#[derive(Clone, Debug, PartialEq)]
pub struct DeviceDefault {
    pub name_key: String,
    pub preset: Vec<(i32, f32)>,
    pub slot_mix: f32,
}

impl Default for DeviceDefault {
    fn default() -> Self {
        Self { name_key: String::new(), preset: Vec::new(), slot_mix: 1.0 }
    }
}

fn device_defaults() -> &'static Mutex<HashMap<String, Vec<DeviceDefault>>> {
    static D: OnceLock<Mutex<HashMap<String, Vec<DeviceDefault>>>> = OnceLock::new();
    D.get_or_init(|| Mutex::new(HashMap::new()))
}

/// The device defaults registered for an entry key (filled by the parser, as in C++).
pub fn device_defaults_for(key: &str) -> Vec<DeviceDefault> {
    device_defaults().lock().unwrap().get(key).cloned().unwrap_or_default()
}

/// `pluginNameKey` (core/FlPluginDb.cpp): the name in lower case, letters and digits only, with the
/// architecture / format suffixes FL and vendors append dropped.
pub fn plugin_name_key(name: &str) -> String {
    let mut key: String = name.to_lowercase().chars().filter(|c| c.is_ascii_alphanumeric()).collect();
    loop {
        let mut again = false;
        for suffix in ["x64", "x8664", "64bit", "64", "vst3", "vst", "clap"] {
            if key.len() > suffix.len() + 2 && key.ends_with(suffix) {
                key.truncate(key.len() - suffix.len());
                again = true;
            }
        }
        if !again {
            break;
        }
    }
    key
}

/// A name key without the channel-layout words Waves and others append ("RComp Stereo", "L2 Mono").
pub fn match_key(name: &str) -> String {
    let mut key = plugin_name_key(name);
    loop {
        let mut again = false;
        for suffix in ["stereo", "mono"] {
            if key.len() >= suffix.len() + 2 && key.ends_with(suffix) {
                key.truncate(key.len() - suffix.len());
                again = true;
            }
        }
        if !again {
            break;
        }
    }
    key
}

fn lower_trim(s: &str) -> String {
    s.trim().to_ascii_lowercase()
}

/// The effect whose UI name is `name` (case-insensitive); the plugin/parallel slots are not effects.
pub fn effect_kind_named(name: &str) -> Option<EffectKind> {
    let wanted = lower_trim(name);
    for kind in lynx_effect_registry::all_kinds() {
        if kind == EffectKind::Plugin || kind == EffectKind::Parallel {
            continue;
        }
        if lynx_effect_registry::effect_name(kind).to_ascii_lowercase() == wanted {
            return Some(kind);
        }
    }
    None
}

/// The index of a parameter of `kind` by name (case-insensitive), -1 when it has none.
pub fn param_named(kind: EffectKind, name: &str) -> i32 {
    let wanted = lower_trim(name);
    for i in 0..lynx_effect_registry::param_count(kind) {
        if lynx_effect_registry::param_name(kind, i).unwrap_or_default().to_ascii_lowercase() == wanted {
            return i as i32;
        }
    }
    -1
}

fn trim(s: &str) -> String {
    s.trim().to_string()
}

fn split_list(s: &str, separator: char) -> Vec<String> {
    s.split(separator).map(|item| item.trim().to_string()).filter(|item| !item.is_empty()).collect()
}

fn parse_float(s: &str) -> Option<f32> {
    let v: f32 = s.parse().ok()?;
    v.is_finite().then_some(v)
}

fn parse_hex16(s: &str) -> Option<[u8; 16]> {
    let mut hex = String::new();
    for c in s.chars() {
        if c.is_ascii_hexdigit() {
            hex.push(c);
        } else if c != '-' && c != ' ' {
            return None;
        }
    }
    if hex.len() != 32 {
        return None;
    }
    let mut out = [0u8; 16];
    for i in 0..16 {
        out[i] = u8::from_str_radix(&hex[i * 2..i * 2 + 2], 16).ok()?;
    }
    Some(out)
}

/// "StEB" (four characters, as VST2 IDs are usually written) or a number ("0x53744542", "1400128834").
fn parse_vst2_id(s: &str) -> Option<u32> {
    let b = s.as_bytes();
    if b.len() == 4 && !(b[0] == b'0' && (b[1] == b'x' || b[1] == b'X')) {
        return Some(((b[0] as u32) << 24) | ((b[1] as u32) << 16) | ((b[2] as u32) << 8) | b[3] as u32);
    }
    let v = if let Some(hex) = s.strip_prefix("0x").or_else(|| s.strip_prefix("0X")) {
        u64::from_str_radix(hex, 16).ok()?
    } else {
        s.parse::<u64>().ok()?
    };
    if v > 0xFFFF_FFFF {
        return None;
    }
    Some(v as u32)
}

/// "<source> -> <target> [| inLo inHi outLo outHi]"; source = vst2:<n> | xml:<attribute> | waves:<n>; target =
/// "mix" or a parameter name of the LYNX effect.
fn parse_map(text: &str, kind: EffectKind) -> Option<SubstituteParamMap> {
    let mut out = SubstituteParamMap::default();
    let arrow = text.find("->")?;
    let source = trim(&text[..arrow]);
    let mut rest = text[arrow + 2..].to_string();
    let mut range = String::new();
    if let Some(bar) = rest.find('|') {
        range = rest[bar + 1..].to_string();
        rest.truncate(bar);
    }
    let target = trim(&rest);

    let colon = source.find(':')?;
    let ty = lower_trim(&source[..colon]);
    let arg = trim(&source[colon + 1..]);
    if arg.is_empty() {
        return None;
    }
    match ty.as_str() {
        "xml" => {
            out.source = Source::Xml;
            out.attribute = arg;
        }
        "vst2" | "waves" => {
            out.source = if ty == "vst2" { Source::Vst2 } else { Source::Waves };
            let index = parse_float(&arg)?;
            if index < 0.0 || index != index.floor() {
                return None;
            }
            out.index = index as i32;
        }
        _ => return None,
    }

    if target == "mix" {
        // lower case: the slot's dry/wet ("Mix" is an effect parameter, e.g. of LYNX's reverbs)
        out.to_slot_mix = true;
    } else {
        out.target = param_named(kind, &target);
        if out.target < 0 {
            return None;
        }
    }

    let words = split_list(&range, ' ');
    if !words.is_empty() && (words[0].to_ascii_lowercase() == "curve" || words[0].to_ascii_lowercase() == "steps") {
        out.shape = if words[0].to_ascii_lowercase() == "curve" { Shape::Curve } else { Shape::Steps };
        for w in &words[1..] {
            let colon = w.find(':')?;
            let x = parse_float(&w[..colon])?;
            let y = parse_float(&w[colon + 1..])?;
            if let Some(last) = out.points.last() {
                if x <= last.0 {
                    return None; // x must ascend
                }
            }
            out.points.push((x, y));
        }
        let need = if out.shape == Shape::Curve { 2 } else { 1 };
        return (out.points.len() >= need).then_some(out);
    }
    if !range.is_empty() {
        let mut v = Vec::new();
        for token in split_list(&range, ' ') {
            v.push(parse_float(&token)?);
        }
        if v.len() != 4 || v[0] == v[1] {
            return None;
        }
        out.in_lo = v[0];
        out.in_hi = v[1];
        out.out_lo = v[2];
        out.out_hi = v[3];
    }
    Some(out)
}

/// The translator names the parser accepts: the raw translators of PluginSubstitutes.cpp
/// (`rawTranslatorNamed`) and the FabFilter ones (`fabfilter::translatorNamed`).
const TRANSLATOR_NAMES: &[&str] = &[
    "slate-infinity-eq", "eiosis-aireq", "fitted-map", "soundtoys-echoboy", "soundtoys-littlealterboy",
    "soundtoys-decapitator", "soundtoys-panman", "soundtoys-factory", "waves-s1-imager", "waves-h-delay",
    "waves-ns1", "waves-doubler", "waves-ssl-channel", "ssl-vocalstrip-2", "harrison-strip", "lustrous-plates",
    "vcc-channel", "ssl-guitarstrip", "ssl-drumstrip", "auto-tune-pro", "waves-tune", "fresh-air", "waves-rcomp",
    "waves-deesser", "waves-cla-2a", "waves-cla-76", "waves-l2", "waves-ssl-g-channel", "waves-rchannel",
    "waves-api-550", "waves-api-560", "waves-req", "waves-q10", "waves-puigtec", "waves-c4", "waves-rvox",
    "waves-rdeesser", "waves-c6", "waves-api-2500", "waves-maxxbass", "waves-rbass", "waves-vitamin",
    "waves-ar-plates", "waves-atlas", "waves-supertap", "waves-sslcomp", "waves-sslcomp-bus", "waves-reverb",
    "kilohearts", "waves-scheps-omni", "pro-l2", "pro-r2", "pro-ds", "pro-q4", "pro-c3", "pro-mb", "pro-g",
    "saturn2", "timeless3",
];

/// Parses entries in the table format (docs/PLUGIN_FALLBACK.md). Returns the entries and the count of lines it
/// could not use. Entries whose LYNX effect name is unknown are dropped (counted as errors). As in C++, parsing
/// also fills the device-defaults map (`default = …` lines).
pub fn parse_substitute_table(text: &str) -> (Vec<SubstituteEntry>, i32) {
    let mut entries: Vec<SubstituteEntry> = Vec::new();
    let mut bad: i32 = 0;
    let mut current: Option<SubstituteEntry> = None;
    let mut lynx_name = String::new();
    let (mut preset_items, mut replaced_items, mut map_items, mut default_items): (
        Vec<String>,
        Vec<String>,
        Vec<String>,
        Vec<String>,
    ) = (Vec::new(), Vec::new(), Vec::new(), Vec::new());
    let mut entry_bad = false;

    macro_rules! finish {
        () => {
            if let Some(mut cur) = current.take() {
                let kind = effect_kind_named(&lynx_name);
                if kind.is_none() || entry_bad || cur.key.is_empty() {
                    bad += 1;
                } else {
                    let kind = kind.unwrap();
                    cur.effect = kind;
                    for (list, items) in [(0, &preset_items), (1, &replaced_items)] {
                        for item in items {
                            let eq = item.rfind('=');
                            let mut index = eq.map_or(-1, |e| param_named(kind, item[..e].trim()));
                            // "#<index>" names a hidden parameter (past the effect's info)
                            if index < 0 {
                                if let Some(e) = eq {
                                    if e > 1 && item.starts_with('#') {
                                        if let Some(at) = parse_float(item[1..e].trim()) {
                                            if at == at.floor()
                                                && at >= lynx_effect_registry::param_count(kind) as f32
                                                && at < MAX_EFFECT_PARAMS as f32
                                            {
                                                index = at as i32;
                                            }
                                        }
                                    }
                                }
                            }
                            let value = eq.and_then(|e| parse_float(item[e + 1..].trim()));
                            if index < 0 || value.is_none() {
                                bad += 1;
                                continue;
                            }
                            let pair = (index, value.unwrap().clamp(0.0, 1.0));
                            if list == 0 {
                                cur.preset.push(pair);
                            } else {
                                cur.replaced_preset.push(pair);
                            }
                        }
                    }
                    for item in &map_items {
                        match parse_map(item, kind) {
                            Some(m) => cur.params.push(m),
                            None => bad += 1,
                        }
                    }
                    let mut defaults: Vec<DeviceDefault> = Vec::new();
                    for line in &default_items {
                        let bar = line.find('|');
                        let mut d = DeviceDefault::default();
                        if let Some(b) = bar {
                            d.name_key = match_key(line[..b].trim());
                        }
                        if d.name_key.is_empty() {
                            bad += 1;
                            continue;
                        }
                        for item in split_list(&line[bar.unwrap() + 1..], ';') {
                            let eq = item.rfind('=');
                            let value = eq.and_then(|e| parse_float(item[e + 1..].trim()));
                            if eq.is_some_and(|e| item[..e].trim() == "mix") && value.is_some() {
                                d.slot_mix = value.unwrap().clamp(0.0, 1.0);
                                continue;
                            }
                            let index = eq.map_or(-1, |e| param_named(kind, item[..e].trim()));
                            if index < 0 || value.is_none() {
                                bad += 1;
                                continue;
                            }
                            d.preset.push((index, value.unwrap().clamp(0.0, 1.0)));
                        }
                        defaults.push(d);
                    }
                    {
                        let mut map = device_defaults().lock().unwrap();
                        if defaults.is_empty() {
                            map.remove(&cur.key);
                        } else {
                            map.insert(cur.key.clone(), defaults);
                        }
                    }
                    if cur.product.is_empty() {
                        cur.product = cur.key.clone();
                    }
                    entries.push(cur);
                }
            }
        };
    }

    for raw_line in text.lines() {
        let line = raw_line.trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        if line.starts_with('[') && line.ends_with(']') {
            finish!();
            let mut e = SubstituteEntry::default();
            e.key = trim(&line[1..line.len() - 1]);
            current = Some(e);
            lynx_name.clear();
            preset_items.clear();
            replaced_items.clear();
            map_items.clear();
            default_items.clear();
            entry_bad = false;
            continue;
        }
        let Some(eq) = line.find('=') else {
            bad += 1;
            continue;
        };
        if current.is_none() {
            bad += 1;
            continue;
        }
        let key = lower_trim(&line[..eq]);
        let value = trim(line[eq + 1..].trim());
        let e = current.as_mut().unwrap();
        match key.as_str() {
            "product" => e.product = value,
            "vendor" => e.vendor = value,
            "role" => {
                if value.to_ascii_lowercase() == "instrument" {
                    e.instrument = true;
                } else if value.to_ascii_lowercase() != "effect" {
                    entry_bad = true;
                }
            }
            "lynx" => lynx_name = value,
            "vst2" => {
                for item in split_list(&value, ';') {
                    match parse_vst2_id(&item) {
                        Some(id) => e.vst2_ids.push(id),
                        None => bad += 1,
                    }
                }
            }
            "vst3" => {
                for item in split_list(&value, ';') {
                    match parse_hex16(&item) {
                        Some(id) => e.vst3_class_ids.push(id),
                        None => bad += 1,
                    }
                }
            }
            "clap" => e.clap_ids.extend(split_list(&value, ';')),
            "names" => {
                for item in split_list(&value, ';') {
                    let k = match_key(&item);
                    if !k.is_empty() {
                        e.names.push(k);
                    }
                }
            }
            "waves" => {
                for item in split_list(&value, ';') {
                    let k = match_key(&item);
                    if !k.is_empty() {
                        e.waves_names.push(k);
                    }
                }
            }
            "preset" => preset_items.extend(split_list(&value, ';')),
            "replaced" => replaced_items.extend(split_list(&value, ';')),
            "default" => default_items.push(value),
            "mix" => match parse_float(&value) {
                Some(v) => e.mix = v.clamp(0.0, 1.0),
                None => bad += 1,
            },
            "map" => map_items.push(value),
            "translate" => {
                if TRANSLATOR_NAMES.contains(&value.as_str()) {
                    e.translator = value;
                } else {
                    bad += 1;
                }
            }
            "vst2params" => {
                let ok = parse_float(&value).is_some_and(|v| (1.0..=100000.0).contains(&v) && v == v.floor());
                if ok {
                    e.vst2_params = parse_float(&value).unwrap() as i32;
                } else {
                    bad += 1;
                }
            }
            _ => bad += 1,
        }
    }
    finish!();
    (entries, bad)
}

fn registry() -> &'static Mutex<Vec<SubstituteEntry>> {
    static R: OnceLock<Mutex<Vec<SubstituteEntry>>> = OnceLock::new();
    R.get_or_init(|| Mutex::new(parse_substitute_table(BUILT_IN_TABLE).0))
}

/// The table in use: the built-in entries plus the registered ones (later registrations win on the same key).
pub fn plugin_substitutes() -> Vec<SubstituteEntry> {
    registry().lock().unwrap().clone()
}

/// Adds entries (table text) — the hook other LYNX modules use to offer themselves as substitutes. Returns how
/// many entries were added.
pub fn register_substitutes(table_text: &str) -> usize {
    let (added, _) = parse_substitute_table(table_text);
    let count = added.len();
    let mut entries = registry().lock().unwrap();
    for entry in added {
        entries.retain(|e| e.key != entry.key);
        // later registrations win: they go first, so a matcher meets them before the built-in ones
        entries.insert(0, entry);
    }
    count
}

#[cfg(test)]
mod tests {
    use super::*;

    // tests/SubstituteTests.inc: substitute_builtin_table_parses
    #[test]
    fn builtin_table_parses() {
        let (entries, errors) = parse_substitute_table(BUILT_IN_TABLE);
        assert_eq!(errors, 0, "built-in table errors");
        assert!(entries.len() >= 20, "{}", entries.len());
        for e in &entries {
            assert!(!e.key.is_empty() && !e.product.is_empty(), "{}", e.key);
            assert_ne!(e.effect, EffectKind::Plugin);
            assert_ne!(e.effect, EffectKind::Parallel);
            assert!(!e.instrument, "{}", e.key);
            assert!(
                !e.vst2_ids.is_empty() || !e.vst3_class_ids.is_empty() || !e.names.is_empty() || !e.waves_names.is_empty() || !e.clap_ids.is_empty(),
                "{}",
                e.key
            );
        }
        assert!(plugin_substitutes().iter().any(|e| e.key == "valhalla-vintageverb"));
    }

    #[test]
    fn sample_table_errors_and_maps() {
        let (parsed, errors) = parse_substitute_table(
            "[a]\nlynx = Reeverb 2\npreset = Dry=0; Nope=1; Wet=x\nmap = xml:Mix -> mix\nmap = vst2:x -> Wet\n\
             bogus line\nfoo = bar\n[b]\nlynx = No such effect\n[c]\nlynx = Compressor\nvst2 = StEB; 0x10; 12345678901\n\
             vst3 = 00112233445566778899aabbccddeeff; 0011\nnames = FabFilter Pro-C 2 (Stereo)\n",
        );
        assert_eq!(parsed.len(), 2);
        assert_eq!(parsed[0].key, "a");
        assert_eq!(parsed[1].key, "c");
        assert_eq!(errors, 8); // Nope, Wet=x, vst2:x, bogus line, foo, entry b, 12345678901, 0011
        assert_eq!(parsed[0].effect, EffectKind::Reeverb2);
        assert_eq!(parsed[0].preset.len(), 1);
        assert_eq!(parsed[0].preset[0].0, 10);
        assert_eq!(parsed[0].params.len(), 1);
        assert!(parsed[0].params[0].to_slot_mix);
        assert_eq!(parsed[1].vst2_ids, vec![0x53744542u32, 0x10]);
        assert_eq!(parsed[1].vst3_class_ids.len(), 1);
        assert_eq!(parsed[1].vst3_class_ids[0][15], 0xff);
        assert_eq!(parsed[1].names, vec!["fabfilterproc2".to_string()]);
    }

    // tests/SubstituteTests.inc: substitute_table_reaches_the_newest_effects
    #[test]
    fn table_reaches_the_newest_effects() {
        for kind in [EffectKind::FacetEq, EffectKind::ApexLimiter] {
            let text = format!("[k]\nnames = X\nlynx = {}\n", lynx_effect_registry::effect_name(kind));
            let (t, errors) = parse_substitute_table(&text);
            assert_eq!(errors, 0);
            assert_eq!(t.len(), 1);
            assert_eq!(t[0].effect, kind);
        }
        assert_eq!(plugin_name_key("Serum_x64"), "serum");
        assert_eq!(match_key("RComp Stereo"), match_key("RComp"));
        assert_eq!(match_key("L2 Mono"), "l2");
    }

    #[test]
    fn maps_curves_steps_and_defaults() {
        let (parsed, errors) = parse_substitute_table(
            "[t]\nproduct = Test\nlynx = Compressor\nvst2 = TsT1\nmix = 0.5\n\
             map = vst2:3 -> Threshold | 0 100 -20 0\n\
             map = waves:1 -> Ratio | curve 0:0.2 50:0.5 100:1\n\
             map = xml:On -> Limiter | steps 0:0 1:1\n\
             map = vst2:4 -> mix\n\
             default = Meep | Threshold=0.5; mix=0.4\n",
        );
        assert_eq!(errors, 0, "{errors}");
        assert_eq!(parsed.len(), 1);
        let e = &parsed[0];
        assert_eq!(e.mix, 0.5);
        assert_eq!(e.params.len(), 4);
        assert_eq!(e.params[0].in_lo, 0.0);
        assert_eq!(e.params[0].in_hi, 100.0);
        assert_eq!(e.params[1].points.len(), 3);
        assert_eq!(e.params[2].shape, Shape::Steps);
        assert!(e.params[3].to_slot_mix);
        let defaults = device_defaults_for("t");
        assert_eq!(defaults.len(), 1);
        assert_eq!(defaults[0].name_key, "meep");
        assert_eq!(defaults[0].slot_mix, 0.4);
        // a later registration of the same key wins and lands first
        let before = plugin_substitutes().iter().position(|x| x.key == "t").map(|_| ()).is_none();
        assert!(before);
        assert_eq!(register_substitutes("[t]\nlynx = Compressor\nvst2 = TsT1\n"), 1);
        assert_eq!(plugin_substitutes()[0].key, "t");
    }
}
