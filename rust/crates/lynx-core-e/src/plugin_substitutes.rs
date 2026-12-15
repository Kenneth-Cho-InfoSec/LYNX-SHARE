//! LYNX's stand-ins for missing third-party plugins: the data model, the table parser and the
//! parameter translation. Port of `core/PluginSubstitutes.{h,cpp}` (the model, `parseMap`,
//! `parseSubstituteTable`, `makeSubstituteSlot` with the pure named state translators, and the
//! `foreignToText` binary record).
//!
//! Name lookups (`effectKindNamed` / `paramNamed`) come from `lynx-effect-registry`; the VST2
//! state reader is `lynx-core-d::flwrapper::parse_fl_vst2_state`; XML / Waves reading is in
//! `foreign_state`. The translator registries (`RAW_TRANSLATOR_NAMES` /
//! `FABFILTER_TRANSLATOR_NAMES`) hold every name the C++ knows; `raw_translator_named` runs the
//! implemented pure entries (Soundtoys, Auto-Tune Pro/EFX, Waves Tune, Fresh Air), the rest are
//! recognised by the parser but not applied yet.

use lynx_core::song::mixer::{EffectKind, EffectSlot, MAX_EFFECT_PARAMS};
use lynx_core::song::{ForeignPlugin, ForeignPluginFormat};

use crate::foreign_state;

// One parameter of the substitute taken from the original plugin's saved state.
#[derive(Clone, Debug, PartialEq)]
pub struct SubstituteParamMap {
    pub source: Source,
    pub index: i32,
    pub attribute: String,
    // target: a parameter of the LYNX effect (by position), or the slot's dry/wet (`toSlotMix`)
    pub target: i32,
    pub to_slot_mix: bool,
    // linear map, clamped: in [in_lo, in_hi] -> out [out_lo, out_hi] (0..1 normalised parameter)
    pub in_lo: f32,
    pub in_hi: f32,
    pub out_lo: f32,
    pub out_hi: f32,
    // or a point list, x ascending (piecewise linear / the y of the last point whose x <= the value)
    pub shape: Shape,
    pub points: Vec<(f32, f32)>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum Source {
    #[default]
    Vst2, // FL's VST2 state: float parameter `index` of the current program, 0..1
    Xml,   // attribute `attribute` of the first element of a JUCE XML state
    Waves, // value `index` of the active setup of a Waves "PresetChunkXMLTree" (real-world units)
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum Shape {
    #[default]
    Linear,
    Curve,
    Steps,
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

// One device's own default preset (`default = <name> | <items>` in the table; round 190ca):
// applied over the entry preset when that device is replaced, with its own slot mix.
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

// One entry of the substitute table.
#[derive(Clone, Debug, PartialEq)]
pub struct SubstituteEntry {
    pub key: String,     // stable id of the entry ("valhalla-vintageverb")
    pub product: String, // the third-party product, for display
    pub vendor: String,
    pub instrument: bool, // reserved: the loader substitutes effects only

    // what identifies the product
    pub vst2_ids: Vec<u32>,
    pub vst3_class_ids: Vec<[u8; 16]>,
    pub clap_ids: Vec<String>,
    pub names: Vec<String>,
    pub waves_names: Vec<String>,

    // the LYNX effect and its default preset
    pub effect: EffectKind,
    pub preset: Vec<(i32, f32)>,
    pub replaced_preset: Vec<(i32, f32)>,
    pub mix: f32,
    pub params: Vec<SubstituteParamMap>,
    pub translator: String,
    pub vst2_params: i32,
    pub defaults: Vec<DeviceDefault>,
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
            defaults: Vec::new(),
        }
    }
}

// What a substitute is matched on and translated from: the original plugin's identity and its
// own saved state.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct PluginIdentity {
    pub format: lynx_core::song::ForeignPluginFormat,
    pub name: String,
    pub path: String,
    pub vst2_id: u32,
    pub class_id: [u8; 16],
    pub has_class_id: bool,
    pub clap_id: String,
    pub state: Vec<u8>,
}

// The mapped value of the original's parameter (0..1, clamped).
pub fn map_value(m: &SubstituteParamMap, value: f64) -> f32 {
    match m.shape {
        Shape::Steps => {
            let mut y = m.points.first().map(|p| p.1).unwrap_or(0.0);
            for &(px, py) in &m.points {
                if value >= px as f64 - 1e-6 {
                    y = py;
                }
            }
            y.clamp(0.0, 1.0)
        }
        Shape::Curve => {
            let p = &m.points;
            if p.is_empty() {
                return 0.0;
            }
            if value <= p[0].0 as f64 {
                return p[0].1.clamp(0.0, 1.0);
            }
            for i in 1..p.len() {
                if value <= p[i].0 as f64 {
                    let t = (value - p[i - 1].0 as f64) / (p[i].0 as f64 - p[i - 1].0 as f64);
                    return ((p[i - 1].1 as f64 + t * (p[i].1 as f64 - p[i - 1].1 as f64)) as f32).clamp(0.0, 1.0);
                }
            }
            p[p.len() - 1].1.clamp(0.0, 1.0)
        }
        Shape::Linear => {
            let mut u = (value - m.in_lo as f64) / (m.in_hi as f64 - m.in_lo as f64);
            u = u.clamp(0.0, 1.0);
            (m.out_lo as f64 + u * (m.out_hi as f64 - m.out_lo as f64)) as f32
        }
    }
}

// The effect registry's name lookups (case-insensitive, trimmed, as the C++ does).
pub fn effect_kind_named(name: &str) -> Option<EffectKind> {
    let wanted = name.trim().to_ascii_lowercase();
    lynx_effect_registry::all_kinds().find(|&k| {
        k != EffectKind::Plugin
            && k != EffectKind::Parallel
            && lynx_effect_registry::effect_name(k).to_ascii_lowercase() == wanted
    })
}

pub fn param_named(kind: EffectKind, name: &str) -> i32 {
    let wanted = name.trim().to_ascii_lowercase();
    for i in 0..lynx_effect_registry::param_count(kind) {
        if lynx_effect_registry::param_name(kind, i).is_some_and(|n| n.to_ascii_lowercase() == wanted) {
            return i as i32;
        }
    }
    -1
}

fn trim(s: &str) -> &str {
    s.trim_matches(|c: char| c.is_whitespace())
}

fn split_list(s: &str, separator: char) -> Vec<String> {
    s.split(separator).map(trim).filter(|x| !x.is_empty()).map(str::to_string).collect()
}

// A name key without the channel-layout words Waves and others append ("RComp Stereo", "L2 Mono").
pub fn match_key(name: &str) -> String {
    let mut key = lynx_core_d::flplugindb::plugin_name_key(name);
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

fn parse_float(s: &str) -> Option<f32> {
    s.parse::<f32>().ok().filter(|v| v.is_finite())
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
        out[i] = u8::from_str_radix(&hex[2 * i..2 * i + 2], 16).ok()?;
    }
    Some(out)
}

// "StEB" (four characters, as VST2 IDs are usually written) or a number ("0x53744542", "1400128834";
// a leading 0 is octal, as `std::stoull(..., 0)` reads it).
fn parse_vst2_id(s: &str) -> Option<u32> {
    let b = s.as_bytes();
    if b.len() == 4 && !(b[0] == b'0' && (b[1] == b'x' || b[1] == b'X')) {
        return Some(((b[0] as u32) << 24) | ((b[1] as u32) << 16) | ((b[2] as u32) << 8) | b[3] as u32);
    }
    let (digits, radix) = if let Some(d) = s.strip_prefix("0x").or_else(|| s.strip_prefix("0X")) {
        (d, 16)
    } else if s.len() > 1 && s.starts_with('0') {
        (s, 8)
    } else {
        (s, 10)
    };
    if digits.is_empty() || !digits.chars().all(|c| c.is_digit(radix)) {
        return None;
    }
    u64::from_str_radix(digits, radix).ok().and_then(|v| u32::try_from(v).ok())
}

// "<source> -> <target> [| inLo inHi outLo outHi]"; source = vst2:<n> | xml:<attribute> | waves:<n>;
// target = "mix" or a parameter name of the LYNX effect.
fn parse_map(text: &str, kind: EffectKind) -> Option<SubstituteParamMap> {
    let arrow = text.find("->")?;
    let source = trim(&text[..arrow]);
    let rest_full = &text[arrow + 2..];
    let (rest, range) = match rest_full.find('|') {
        Some(bar) => (&rest_full[..bar], &rest_full[bar + 1..]),
        None => (rest_full, ""),
    };
    let target = trim(rest);
    let colon = source.find(':')?;
    let ty = source[..colon].to_ascii_lowercase();
    let arg = trim(&source[colon + 1..]);
    if arg.is_empty() {
        return None;
    }
    let mut m = SubstituteParamMap::default();
    match ty.as_str() {
        "xml" => {
            m.source = Source::Xml;
            m.attribute = arg.to_string();
        }
        "vst2" | "waves" => {
            m.source = if ty == "vst2" { Source::Vst2 } else { Source::Waves };
            let index = parse_float(arg)?;
            if index < 0.0 || index != index.floor() {
                return None;
            }
            m.index = index as i32;
        }
        _ => return None,
    }
    if target == "mix" {
        m.to_slot_mix = true;
    } else {
        m.target = param_named(kind, target);
        if m.target < 0 {
            return None;
        }
    }
    let range = trim(range);
    let words = split_list(range, ' ');
    if !words.is_empty() && (words[0].eq_ignore_ascii_case("curve") || words[0].eq_ignore_ascii_case("steps")) {
        m.shape = if words[0].eq_ignore_ascii_case("curve") { Shape::Curve } else { Shape::Steps };
        for word in &words[1..] {
            let colon = word.find(':')?;
            let (x, y) = (parse_float(&word[..colon])?, parse_float(&word[colon + 1..])?);
            if m.points.last().is_some_and(|p| x <= p.0) {
                return None; // x must ascend
            }
            m.points.push((x, y));
        }
        let enough = if m.shape == Shape::Curve { m.points.len() >= 2 } else { !m.points.is_empty() };
        return enough.then_some(m);
    }
    if !range.is_empty() {
        let mut v = Vec::new();
        for token in split_list(range, ' ') {
            v.push(parse_float(&token)?);
        }
        if v.len() != 4 || v[0] == v[1] {
            return None;
        }
        (m.in_lo, m.in_hi, m.out_lo, m.out_hi) = (v[0], v[1], v[2], v[3]);
    }
    Some(m)
}

// Parses entries in the table format (docs/PLUGIN_FALLBACK.md). Lines it can't use are skipped and
// counted in the returned error count. Entries whose LYNX effect name is unknown are dropped
// (counted as errors).
pub fn parse_substitute_table(text: &str) -> (Vec<SubstituteEntry>, i32) {
    struct Pending {
        entry: SubstituteEntry,
        lynx_name: String,
        preset_items: Vec<String>,
        replaced_items: Vec<String>,
        map_items: Vec<String>,
        default_items: Vec<String>,
        bad: bool,
    }
    fn preset_index(kind: EffectKind, item: &str) -> Option<(i32, f32)> {
        let eq = item.rfind('=')?;
        let mut index = param_named(kind, &item[..eq]);
        // "#<index>" names a hidden parameter (past the effect's info, e.g. Echoform's revision)
        if index < 0 && eq > 1 && item.starts_with('#') {
            if let Some(at) = parse_float(trim(&item[1..eq])) {
                if at == at.floor() && at >= lynx_effect_registry::param_count(kind) as f32 && at < MAX_EFFECT_PARAMS as f32 {
                    index = at as i32;
                }
            }
        }
        if index < 0 {
            return None;
        }
        parse_float(trim(&item[eq + 1..])).map(|v| (index, v.clamp(0.0, 1.0)))
    }

    let mut entries = Vec::new();
    let mut bad = 0i32;
    let mut current: Option<Pending> = None;
    let mut finish = |p: Pending, entries: &mut Vec<SubstituteEntry>, bad: &mut i32| {
        let Some(kind) = effect_kind_named(&p.lynx_name) else {
            *bad += 1;
            return;
        };
        if p.bad || p.entry.key.is_empty() {
            *bad += 1;
            return;
        }
        let mut e = p.entry;
        e.effect = kind;
        for (index, value) in p.preset_items.iter().filter_map(|i| preset_index(kind, i)) {
            e.preset.push((index, value));
        }
        for item in &p.preset_items {
            if preset_index(kind, item).is_none() {
                *bad += 1;
            }
        }
        for (index, value) in p.replaced_items.iter().filter_map(|i| preset_index(kind, i)) {
            e.replaced_preset.push((index, value));
        }
        for item in &p.replaced_items {
            if preset_index(kind, item).is_none() {
                *bad += 1;
            }
        }
        for item in &p.map_items {
            match parse_map(item, kind) {
                Some(m) => e.params.push(m),
                None => *bad += 1,
            }
        }
        for line in &p.default_items {
            let mut d = DeviceDefault::default();
            let Some(bar) = line.find('|') else {
                *bad += 1;
                continue;
            };
            d.name_key = match_key(trim(&line[..bar]));
            if d.name_key.is_empty() {
                *bad += 1;
                continue;
            }
            for item in split_list(&line[bar + 1..], ';') {
                let Some(eq) = item.rfind('=') else {
                    *bad += 1;
                    continue;
                };
                if trim(&item[..eq]) == "mix" {
                    match parse_float(trim(&item[eq + 1..])) {
                        Some(v) => d.slot_mix = v.clamp(0.0, 1.0),
                        None => *bad += 1,
                    }
                    continue;
                }
                match preset_index(kind, &item).filter(|_| param_named(kind, &item[..eq]) >= 0) {
                    Some(pair) => d.preset.push(pair),
                    None => *bad += 1,
                }
            }
            e.defaults.push(d);
        }
        if e.product.is_empty() {
            e.product = e.key.clone();
        }
        entries.push(e);
    };

    for raw_line in text.split('\n') {
        let line = trim(raw_line);
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        if line.starts_with('[') && line.ends_with(']') {
            if let Some(p) = current.take() {
                finish(p, &mut entries, &mut bad);
            }
            let mut e = SubstituteEntry::default();
            e.key = trim(&line[1..line.len() - 1]).to_string();
            current = Some(Pending { entry: e, lynx_name: String::new(), preset_items: Vec::new(), replaced_items: Vec::new(), map_items: Vec::new(), default_items: Vec::new(), bad: false });
            continue;
        }
        let Some(eq) = line.find('=') else {
            bad += 1;
            continue;
        };
        let Some(p) = current.as_mut() else {
            bad += 1;
            continue;
        };
        let key = trim(&line[..eq]).to_ascii_lowercase();
        let value = trim(&line[eq + 1..]).to_string();
        match key.as_str() {
            "product" => p.entry.product = value,
            "vendor" => p.entry.vendor = value,
            "role" => {
                if value.eq_ignore_ascii_case("instrument") {
                    p.entry.instrument = true;
                } else if !value.eq_ignore_ascii_case("effect") {
                    p.bad = true;
                }
            }
            "lynx" => p.lynx_name = value,
            "vst2" => {
                for item in split_list(&value, ';') {
                    match parse_vst2_id(&item) {
                        Some(id) => p.entry.vst2_ids.push(id),
                        None => bad += 1,
                    }
                }
            }
            "vst3" => {
                for item in split_list(&value, ';') {
                    match parse_hex16(&item) {
                        Some(id) => p.entry.vst3_class_ids.push(id),
                        None => bad += 1,
                    }
                }
            }
            "clap" => p.entry.clap_ids.extend(split_list(&value, ';')),
            "names" => p.entry.names.extend(split_list(&value, ';').iter().map(|n| match_key(n)).filter(|k| !k.is_empty())),
            "waves" => p.entry.waves_names.extend(split_list(&value, ';').iter().map(|n| match_key(n)).filter(|k| !k.is_empty())),
            "preset" => p.preset_items.extend(split_list(&value, ';')),
            "replaced" => p.replaced_items.extend(split_list(&value, ';')),
            "default" => p.default_items.push(value),
            "mix" => match parse_float(&value) {
                Some(v) => p.entry.mix = v.clamp(0.0, 1.0),
                None => bad += 1,
            },
            "map" => p.map_items.push(value),
            // The C++ validates the name against its translator registries (either one).
            "translate" => {
                if translator_known(&value) {
                    p.entry.translator = value;
                } else {
                    bad += 1;
                }
            }
            "vst2params" => match parse_float(&value) {
                Some(v) if v >= 1.0 && v <= 100000.0 && v == v.floor() => p.entry.vst2_params = v as i32,
                _ => bad += 1,
            },
            _ => bad += 1,
        }
    }
    if let Some(p) = current.take() {
        finish(p, &mut entries, &mut bad);
    }
    (entries, bad)
}

// --- named state translators (C++ `rawTranslatorNamed` / `fabfilter::translatorNamed`) -------
// A translator reads the original plug-in's saved state and writes the stand-in slot's
// parameters, returning how many it set (0 = state not recognised, slot unchanged).

pub type RawTranslator = fn(&[u8], &mut EffectSlot) -> i32;

// Every name the C++ raw registry knows (PluginSubstitutes.cpp rawTranslatorNamed).
pub const RAW_TRANSLATOR_NAMES: &[&str] = &[
    "slate-infinity-eq",
    "eiosis-aireq",
    "fitted-map",
    "soundtoys-echoboy",
    "soundtoys-littlealterboy",
    "soundtoys-decapitator",
    "soundtoys-panman",
    "soundtoys-factory",
    "waves-s1-imager",
    "waves-h-delay",
    "waves-ns1",
    "waves-doubler",
    "waves-ssl-channel",
    "ssl-vocalstrip-2",
    "harrison-strip",
    "lustrous-plates",
    "vcc-channel",
    "ssl-guitarstrip",
    "ssl-drumstrip",
    "auto-tune-pro",
    "waves-tune",
    "fresh-air",
    "waves-rcomp",
    "waves-deesser",
    "waves-cla-2a",
    "waves-cla-76",
    "waves-l2",
    "waves-ssl-g-channel",
    "waves-rchannel",
    "waves-api-550",
    "waves-api-560",
    "waves-req",
    "waves-q10",
    "waves-puigtec",
    "waves-c4",
    "waves-rvox",
    "waves-rdeesser",
    "waves-c6",
    "waves-api-2500",
    "waves-maxxbass",
    "waves-rbass",
    "waves-vitamin",
    "waves-ar-plates",
    "waves-atlas",
    "waves-supertap",
    "waves-sslcomp",
    "waves-sslcomp-bus",
    "waves-reverb",
    "kilohearts",
    "waves-scheps-omni",
];

// Every name the C++ FabFilter registry knows (FabFilterStates.cpp translatorNamed). Their
// parameter layouts live with the DSP engines, so none is applied here yet.
pub const FABFILTER_TRANSLATOR_NAMES: &[&str] = &["pro-l2", "pro-r2", "pro-ds", "pro-q4", "pro-c3", "pro-mb", "pro-g", "saturn2", "timeless3"];

pub fn raw_translator_known(name: &str) -> bool {
    RAW_TRANSLATOR_NAMES.contains(&name)
}

pub fn fabfilter_translator_known(name: &str) -> bool {
    FABFILTER_TRANSLATOR_NAMES.contains(&name)
}

// The table parser's check (PluginSubstitutes.cpp): a `translate =` name must be known to
// either registry.
pub fn translator_known(name: &str) -> bool {
    raw_translator_known(name) || fabfilter_translator_known(name)
}

// The implemented raw translators: the Soundtoys family (soundtoys.rs) and the pitch
// correctors / Fresh Air below, whose readers are already ported. A known name with no entry
// here is not run (its parameter laws live with the DSP engines).
pub fn raw_translator_named(name: &str) -> Option<RawTranslator> {
    Some(match name {
        "soundtoys-echoboy" => crate::soundtoys::translate_soundtoys_echo_boy,
        "soundtoys-littlealterboy" => crate::soundtoys::translate_soundtoys_alter_boy,
        "soundtoys-decapitator" => crate::soundtoys::translate_soundtoys_decapitator,
        "soundtoys-panman" => crate::soundtoys::translate_soundtoys_pan_man,
        "soundtoys-factory" => crate::soundtoys::translate_soundtoys_factory,
        "auto-tune-pro" => translate_auto_tune_pro,
        "waves-tune" => translate_waves_tune,
        "fresh-air" => translate_fresh_air,
        "waves-rcomp" => translate_waves_rcomp,
        "waves-deesser" => translate_waves_deesser,
        "waves-cla-2a" => translate_waves_cla_2a,
        "waves-l2" => translate_waves_l2,
        "waves-sslcomp" => translate_waves_sslcomp,
        "waves-sslcomp-bus" => translate_waves_sslcomp_bus,
        "waves-ssl-channel" => translate_waves_ssl_channel,
        "waves-ssl-g-channel" => translate_waves_ssl_g,
        "waves-c4" => translate_waves_c4,
        "waves-q10" => translate_waves_q10,
        "waves-req" => translate_waves_req,
        "waves-puigtec" => translate_waves_puigtec,
        "waves-api-560" => translate_waves_api560,
        "waves-rvox" => translate_waves_rvox,
        "waves-rdeesser" => translate_waves_rdeesser,
        "waves-c6" => translate_waves_c6,
        "waves-api-2500" => translate_waves_api2500,
        "waves-maxxbass" => translate_waves_maxxbass,
        "waves-rbass" => translate_waves_rbass,
        "waves-vitamin" => translate_waves_vitamin,
        "waves-ns1" => translate_waves_ns1,
        "waves-s1-imager" => translate_waves_s1_imager,
        "waves-cla-76" => translate_waves_cla76,
        "waves-doubler" => translate_waves_doubler,
        "waves-h-delay" => translate_waves_h_delay,
        "waves-supertap" => translate_waves_supertap,
        "waves-rchannel" => translate_waves_rchannel,
        "waves-atlas" => translate_waves_atlas,
        "waves-ar-plates" => translate_waves_ar_plates,
        "waves-reverb" => translate_waves_reverb,
        _ => return None,
    })
}

// LynxTune.h Param indices (key, scale, ..., breathiness = count - 1, wavesLaw = count).
const TUNE_KEY: usize = 0;
const TUNE_SCALE: usize = 1;
const TUNE_RETUNE: usize = 2;
const TUNE_HUMANIZE: usize = 3;
const TUNE_FORMANT_PRESERVE: usize = 4;
const TUNE_FORMANT_SHIFT: usize = 5;
const TUNE_TRANSPOSE: usize = 6;
const TUNE_REFERENCE: usize = 7;
const TUNE_RANGE: usize = 8;
const TUNE_MIX: usize = 11;
const TUNE_TRACKING: usize = 12;
const TUNE_NOTE_C: usize = 13;
const TUNE_FLEX_TUNE: usize = 25;
const TUNE_NATURAL_VIBRATO: usize = 26;
const TUNE_BYPASS_C: usize = 27;
const TUNE_IGNORE_VIBRATO: usize = 39;
const TUNE_VIBRATO_SHAPE: usize = 40;
const TUNE_VIBRATO_RATE: usize = 41;
const TUNE_VIBRATO_DEPTH: usize = 42;
const TUNE_VIBRATO_DELAY: usize = 43;
const TUNE_VIBRATO_ONSET: usize = 44;
const TUNE_MORE_SCALES: usize = 45;
const TUNE_SPEED_LINK: usize = 48;
const TUNE_SPEED: usize = 49;
const TUNE_CORRECTION: usize = 54;
const TUNE_THROAT_LENGTH: usize = 89;
const TUNE_VIBRATO_AMPLITUDE: usize = 90;
const TUNE_VIBRATO_FORMANT: usize = 91;
const TUNE_VIBRATO_VARIATION: usize = 92;
const TUNE_TRANSPOSE_IN_SCALE: usize = 93;
const TUNE_SCALE_TRANSPOSE: usize = 94;
const TUNE_WAVES_LAW: usize = 96;

// LynxTune.cpp laws the translators read with.
fn tune_throat_value(percent: f64) -> f32 {
    let percent = percent.clamp(50.0, 180.0);
    (if percent < 100.0 {
        0.5 * (percent / 50.0).log2()
    } else {
        0.5 + 0.5 * (percent / 100.0).ln() / 1.8f64.ln()
    }) as f32
}

fn tune_speed_value(ms: f64) -> f32 {
    let ms = ms.clamp(0.1, 800.0);
    if ms <= 50.0 {
        (0.5 * (ms - 0.1) / 49.9) as f32
    } else if ms <= 120.0 {
        (0.5 + (2.0 / 3.0 - 0.5) * (ms - 50.0) / 70.0) as f32
    } else {
        (2.0 / 3.0 + (ms - 120.0) / 680.0 / 3.0) as f32
    }
}

fn tune_scale_transpose_value(steps: i32) -> f32 {
    (steps.clamp(-7, 7) + 7) as f32 / 14.0
}

// Fresh Air: its two air amounts drive Aether's dynamic air model one to one; Trim (the float
// at 2526 of the state, -12..0 dB) becomes the output. (C++ translateFreshAir; MixSuite.h
// aether::air = 0, harmonics = 2, mix = 5, output = 6, dynamic = 7, midAir = 8, highAir = 9)
pub fn translate_fresh_air(state: &[u8], slot: &mut EffectSlot) -> i32 {
    let Some((mid, high)) = fresh_air_amounts(state) else { return 0 };
    if slot.kind != EffectKind::Aether {
        return 0;
    }
    slot.params[7] = 1.0; // dynamic
    slot.params[8] = mid;
    slot.params[9] = high;
    slot.params[0] = 0.0; // air
    slot.params[2] = 0.0; // harmonics
    slot.params[5] = 1.0; // mix
    let trim_db = f32::from_le_bytes(state[2526..2530].try_into().unwrap());
    let trim_db = if trim_db.is_finite() && (-12.0..=0.0).contains(&trim_db) { trim_db } else { 0.0 };
    slot.params[6] = (trim_db + 12.0) / 24.0; // output
    3
}

fn waves_value(rw: &[f64], i: usize) -> Option<f64> {
    rw.get(i).copied().filter(|v| v.is_finite())
}

fn log_norm(v: f64, lo: f64, hi: f64) -> f32 {
    ((v / lo).ln() / (hi / lo).ln()).clamp(0.0, 1.0) as f32
}

fn lin_norm(v: f64, lo: f64, hi: f64) -> f32 {
    ((v - lo) / (hi - lo)).clamp(0.0, 1.0) as f32
}

// Renaissance Compressor (28 RealWorld values): 0 release ms, 1 threshold dB, 2 gain dB,
// 8 attack ms, 9 ratio, 17 ARC/manual, 26 mix %, 27 trim dB. Compressor's "vintage program"
// voicing takes them as they are; the hidden RComp ranges / Renaissance law follow.
// (C++ translateWavesRComp; Effects.h compressorRenLaw = 20)
pub fn translate_waves_rcomp(state: &[u8], slot: &mut EffectSlot) -> i32 {
    let rw = foreign_state::waves_real_world_params(state);
    let (Some(threshold), Some(ratio)) = (waves_value(&rw, 1), waves_value(&rw, 9)) else { return 0 };
    if slot.kind != EffectKind::Compressor {
        return 0;
    }
    let v = |i: usize, fallback: f64| waves_value(&rw, i).unwrap_or(fallback);
    let p = &mut slot.params;
    p[0] = lin_norm(threshold, -60.0, 0.0);
    p[1] = lin_norm(ratio, 1.0, 20.0);
    p[2] = log_norm(v(8, 0.5), 0.1, 100.0);
    p[3] = log_norm(v(0, 160.0), 10.0, 1000.0);
    p[4] = lin_norm(v(2, 0.0), 0.0, 24.0);
    p[5] = 0.0;
    p[6] = (v(26, 100.0) / 100.0).clamp(0.0, 1.0) as f32; // mix %
    p[7] = lin_norm(v(27, 0.0), -18.0, 18.0); // trim dB
    p[8] = 1.0; // vintage voicing
    p[9] = if v(17, 0.0) >= 0.5 { 1.0 } else { 0.0 };
    p[10] = if v(22, 0.0) >= 0.5 { 1.0 } else { 0.0 };
    p[11] = if v(16, 0.0) >= 0.5 { 1.0 } else { 0.0 };
    p[12] = 1.0; // output limiter
    // the reference's own ranges: ratio 0.5..50, gain -30..+30 dB, attack 0.5..500 ms, release 5..5000 ms
    let r = ratio.clamp(0.5, 50.0);
    p[13] = 1.0;
    p[14] = (if r >= 1.0 { 0.625 * (1.0 - r.ln() / 50.0f64.ln()) } else { 0.625 + 0.375 * r.ln() / 0.5f64.ln() }) as f32;
    p[15] = lin_norm(v(2, 0.0), -30.0, 30.0);
    p[16] = log_norm(v(8, 16.0), 0.5, 500.0);
    p[17] = log_norm(v(0, 160.0), 5.0, 5000.0);
    p[20] = 1.0; // compressorRenLaw
    6
}

// Waves DeEsser: frequency (0), threshold dB (2), monitor/listen (10), side-chain filter (13),
// split/wideband mode (14) from its RealWorld list, on Hush's classic split voicing.
// (C++ translateWavesDeEsser; MixSuite.h hush::Param frequency=0, threshold=1, mode=3,
// detector=4, listen=5, output=8, voicing=9)
pub fn translate_waves_deesser(state: &[u8], slot: &mut EffectSlot) -> i32 {
    let rw = foreign_state::waves_real_world_params(state);
    let Some(hz) = waves_value(&rw, 0) else { return 0 };
    if slot.kind != EffectKind::HushDeEsser {
        return 0;
    }
    let p = &mut slot.params;
    p[9] = 1.0; // voicing: classic split
    p[0] = log_norm(hz, 2000.0, 16000.0); // frequency
    p[8] = 0.5; // output
    let mut n = 1;
    if let Some(t) = waves_value(&rw, 2) {
        p[1] = lin_norm(t, -80.0, 0.0); // threshold (classic law)
        n += 1;
    }
    if let Some(m) = waves_value(&rw, 14) {
        p[3] = if m >= 0.5 { 1.0 } else { 0.0 }; // mode
        n += 1;
    }
    if let Some(d) = waves_value(&rw, 13) {
        // 17.1 trial stores HighPass 1 / BandPass 0; 2 = band-pass as before
        p[4] = if d < 0.5 || d >= 1.5 { 1.0 } else { 0.0 }; // detector
        n += 1;
    }
    if let Some(l) = waves_value(&rw, 10) {
        p[5] = if l >= 0.5 { 1.0 } else { 0.0 }; // listen
        n += 1;
    }
    n
}

// CLA-2A (208 RealWorld values): 38 gain, 74 peak reduction, 112 comp(0)/limit, 153 Hi Freq,
// 206 trim dB, 204 mix %, 207 auto makeup, 140 analog, 17 VU display. Glow Leveler's "opto
// classic" voicing reads the dials 0..100 one to one. (C++ translateWavesCla2a; MixSuite.h
// glow::Param peakReduction=0, gain=1, mode=2, emphasis=3, mix=4, trim=5, autoMakeup=6,
// voicing=7, optoLaw=8, analog=9, releaseLaw=10, makeupRef=11, vuDisplay=12, cellLaw=15)
pub fn translate_waves_cla_2a(state: &[u8], slot: &mut EffectSlot) -> i32 {
    let rw = foreign_state::waves_real_world_params(state);
    let (Some(gain), Some(reduction)) = (waves_value(&rw, 38), waves_value(&rw, 74)) else { return 0 };
    if slot.kind != EffectKind::GlowLeveler {
        return 0;
    }
    let v = |i: usize, fallback: f64| waves_value(&rw, i).unwrap_or(fallback);
    let p = &mut slot.params;
    p[7] = 1.0; // voicing: opto classic
    p[1] = (gain / 100.0).clamp(0.0, 1.0) as f32;
    p[0] = (reduction / 100.0).clamp(0.0, 1.0) as f32;
    p[2] = if v(112, 0.0) >= 0.5 { 1.0 } else { 0.0 }; // mode: limit
    p[3] = (v(153, 50.0) / 100.0).clamp(0.0, 1.0) as f32; // emphasis (Hi Freq)
    p[5] = lin_norm(v(206, 0.0), -18.0, 18.0); // trim dB
    p[4] = (v(204, 100.0) / 100.0).clamp(0.0, 1.0) as f32; // mix %
    p[6] = if v(207, 0.0) >= 0.5 { 1.0 } else { 0.0 }; // auto makeup
    p[9] = match v(140, 2.0).round() as i64 { 0 => 0.5, 1 => 1.0, _ => 0.0 }; // analog: 50 Hz / 60 Hz / off
    p[8] = 1.0; // optoLaw
    p[10] = 1.0; // releaseLaw (round 165w measured release)
    p[11] = p[0]; // makeupRef: the peak-reduction dial (round 165x)
    p[12] = match v(17, 1.0).round() as i64 { 0 => 0.5, 2 => 1.0, _ => 0.0 }; // vuDisplay: GR / Out / In
    p[15] = 1.0; // cellLaw (round 190lf)
    8
}

// Waves L2 (16 RealWorld values): 0 release ms, 1 threshold dB, 2 ceiling dB, 8 quantize,
// 11 IDR dither, 12 IDR shaping, 13 ARC. Limiter's L2 law: Gain = ceiling - threshold (the
// make-up/limiting), Ceiling = ceiling, ARC = its programme-dependent release.
// (C++ translateWavesL2; LimiterLaw.h lawParam=3 = 1/16, arcParam=4, trimParam=5,
// ditherBitsParam=6, ditherTypeParam=7, ditherShapeParam=8)
pub fn translate_waves_l2(state: &[u8], slot: &mut EffectSlot) -> i32 {
    let rw = foreign_state::waves_real_world_params(state);
    let (Some(threshold), Some(ceiling)) = (waves_value(&rw, 1), waves_value(&rw, 2)) else { return 0 };
    if slot.kind != EffectKind::Limiter || foreign_state::waves_plugin_name(state) != "L2" {
        return 0; // L1 / L3 / L4: their own lists
    }
    let arc = waves_value(&rw, 13).unwrap_or(1.0) >= 0.5;
    let release_ms = waves_value(&rw, 0).unwrap_or(10.0).clamp(10.0, 1000.0);
    let ceiling_db = ceiling.clamp(-12.0, 0.0);
    let gain_db = ceiling_db - threshold.clamp(-30.0, 0.0);
    let p = &mut slot.params;
    p[0] = lin_norm(ceiling_db, -12.0, 0.0);
    p[1] = lin_norm(gain_db.max(0.0), 0.0, 24.0);
    p[2] = log_norm(release_ms, 10.0, 1000.0);
    p[3] = 1.0 / 16.0; // l2LawValue
    p[4] = if arc { 1.0 } else { 0.0 };
    p[5] = ((-gain_db).max(0.0) / 24.0) as f32; // trim: max(-gainDb, 0) / 24
    // IDR requantizer (round 190mg): 8 Quantize 0..4 = 24/22/20/18/16 bits, 11 dither, 12 shaping
    let quantize = waves_value(&rw, 8).unwrap_or(0.0).round().clamp(0.0, 4.0) as i64;
    p[6] = ((24 - 2 * quantize) as f32) / 32.0;
    p[7] = ((waves_value(&rw, 11).unwrap_or(1.0).round().clamp(0.0, 2.0) as i64 + 1) as f32) / 4.0;
    p[8] = ((waves_value(&rw, 12).unwrap_or(2.0).round().clamp(0.0, 3.0) as i64 + 1) as f32) / 8.0;
    6
}

// SSLComp (22 RealWorld values): 0 threshold (console dB), 1 ratio step, 3 attack step,
// 4 release step, 5 make-up dB, 19 mix %. Compressor's classic voicing: threshold moved by
// -23 dB to dBFS, Auto release = 600 ms. (C++ translateWavesSslComp, round 190jh)
pub fn translate_waves_sslcomp(state: &[u8], slot: &mut EffectSlot) -> i32 {
    let rw = foreign_state::waves_real_world_params(state);
    let (Some(threshold), Some(_ratio)) = (waves_value(&rw, 0), waves_value(&rw, 1)) else { return 0 };
    if slot.kind != EffectKind::Compressor || foreign_state::waves_plugin_name(state) != "SSLComp" {
        return 0;
    }
    const RATIOS: [f64; 3] = [2.0, 4.0, 10.0];
    const ATTACKS: [f64; 6] = [0.1, 0.3, 1.0, 3.0, 10.0, 30.0];
    const RELEASES: [f64; 5] = [100.0, 300.0, 600.0, 1200.0, 600.0]; // last: Auto
    let pick = |i: usize, fallback: f64, count: i64| waves_value(&rw, i).unwrap_or(fallback).round().clamp(0.0, (count - 1) as f64) as usize;
    let p = &mut slot.params;
    p[0] = lin_norm(threshold - 23.0, -60.0, 0.0);
    p[1] = lin_norm(RATIOS[pick(1, 1.0, 3)], 1.0, 20.0);
    p[2] = log_norm(ATTACKS[pick(3, 2.0, 6)], 0.1, 100.0);
    p[3] = log_norm(RELEASES[pick(4, 3.0, 5)], 10.0, 1000.0);
    p[4] = lin_norm(waves_value(&rw, 5).unwrap_or(0.0), 0.0, 24.0);
    p[5] = 0.0;
    p[6] = (waves_value(&rw, 19).unwrap_or(100.0) / 100.0).clamp(0.0, 1.0) as f32;
    7
}

// SSLComp -> Crest Compressor's Bus style with the console law (round 190kt; plus 8 IN on,
// 20 trim dB, 21 side-chain high-pass Hz). Per ratio step: threshold = knob + cubic(knob),
// loop gain and knee linear in the knob (fitted on demo probes). (C++ translateWavesSslCompBus;
// DynamicsSuite.h dyn::crest Param style=0, threshold=1, ratio=2, knee=3, range=4, attack=5,
// release=6, autoRelease=7, hold=8, lookahead=9, maxLookahead=10, character=11, stereoLink=16,
// sc1Shape=18 (+5/band), oversampling=33, autoGain=34, mix=35, input=36, output=37,
// autoThreshold=39, linkMode=40, voicing=50, busLaw=52)
pub fn translate_waves_sslcomp_bus(state: &[u8], slot: &mut EffectSlot) -> i32 {
    let rw = foreign_state::waves_real_world_params(state);
    let (Some(threshold), Some(ratio)) = (waves_value(&rw, 0), waves_value(&rw, 1)) else { return 0 };
    if slot.kind != EffectKind::CrestCompressor || foreign_state::waves_plugin_name(state) != "SSLComp" {
        return 0;
    }
    // (off, q1, q2, q3, loop, loopT, knee, kneeT) per ratio step 2:1 / 4:1 / 10:1
    const FITS: [[f64; 8]; 3] = [
        [-35.4220, 0.2569, -0.0006, -0.2269, 2.6844, -0.0974, 10.0000, 0.6599],
        [-26.5435, 0.4816, 0.0122, -0.2725, 4.3253, -0.5199, 2.7142, -0.9498],
        [-22.0192, 0.4841, -0.0060, -0.2320, 14.5155, 0.1545, 1.5414, 0.3730],
    ];
    const ATTACK_MS: [f64; 6] = [0.047, 0.988, 1.645, 8.435, 30.81, 111.0];
    const RELEASE_MS: [f64; 5] = [85.8, 127.6, 264.3, 560.5, 26.66]; // last: Auto's fast capacitor
    let pick = |i: usize, fallback: f64, count: i64| waves_value(&rw, i).unwrap_or(fallback).round().clamp(0.0, (count - 1) as f64) as usize;
    let f = &FITS[pick(1, 1.0, 3)];
    let t = threshold.clamp(-15.0, 15.0);
    let u = t / 15.0;
    let thr = t + f[0] + f[1] * t + f[2] * t * u + f[3] * t * u * u;
    let compression_in = waves_value(&rw, 8).unwrap_or(1.0) >= 0.5;
    let release = pick(4, 3.0, 5);
    let ratio_value = |r: f64| ((r.max(1.0).ln() / 100.0f64.ln()).powf(1.0 / 2.2)).clamp(0.0, 1.0) as f32; // crest::ratioLawValue
    let p = &mut slot.params;
    p[0] = 9.0 / 10.0; // style: bus (Style::bus = 9 of 11 styles)
    p[50] = 0.0; // voicing
    p[52] = 1.0; // busLaw (console law)
    p[1] = ((thr + 60.0) / 60.0).clamp(0.0, 1.0) as f32;
    p[2] = if compression_in { ratio_value(1.0 + f[4] * (1.0 + f[5] * u)) } else { 0.0 };
    p[3] = (f[6] * (1.0 + f[7] * u) * 8.685889638065035 / 2.0 / 72.0).clamp(0.0, 1.0) as f32; // knee: nepers -> knob
    p[4] = 1.0; // range
    p[5] = log_norm(ATTACK_MS[pick(3, 2.0, 6)], 0.005, 250.0); // crest::attackValue
    p[6] = log_norm(RELEASE_MS[release], 10.0, 2500.0); // crest::releaseValue
    p[7] = if release == 4 { 1.0 } else { 0.0 }; // autoRelease
    p[8] = 0.0; // hold
    p[9] = 0.0; // lookahead
    p[10] = 0.0; // maxLookahead
    p[11] = 0.0; // character
    p[33] = 0.0; // oversampling
    p[34] = 0.0; // autoGain
    p[39] = 0.0; // autoThreshold
    p[16] = 1.0; // stereoLink
    p[40] = 0.0; // linkMode: stereo (0 of 5)
    // consoleMix: make-up on the compressed path only, blended at mix, then trim on both
    crest_console_mix(p, waves_value(&rw, 19).unwrap_or(100.0) / 100.0, waves_value(&rw, 5).unwrap_or(0.0), waves_value(&rw, 20).unwrap_or(0.0));
    for b in 0..3 {
        p[18 + b * 5] = 0.0; // scShape: off (facet::Shape::off = 0)
    }
    let hp = waves_value(&rw, 21).unwrap_or(20.0);
    if hp > 20.5 {
        p[18] = 0.5; // sc1Shape: lowCut (facet enum 4 / 8)
        p[19] = ((hp / 10.0).ln() / 3000.0f64.ln()).clamp(0.0, 1.0) as f32; // sc1Freq: facet::hzValue
        p[22] = 0.125; // sc1Slope: 12 dB/oct (facet slopes[1] / 8)
    }
    22
}

// The E-channel mid-band Q dial from its Q value (VoiceMatch.cpp echannel::dialFromQ over
// VoiceMatchTables.inc qText[21]: 3.5 at dial 0 .. 0.1 at dial 1, piecewise linear).
fn dial_from_q(q: f64) -> f64 {
    const Q_TEXT: [f64; 21] = [
        3.5, 3.25, 3.0, 2.75, 2.5, 2.25, 2.0, 1.88, 1.75, 1.63, 1.5, 1.37, 1.25, 1.13, 1.0, 0.88, 0.75, 0.62, 0.5, 0.3, 0.1,
    ];
    let q = q.clamp(Q_TEXT[20], Q_TEXT[0]);
    for i in 0..20 {
        if q <= Q_TEXT[i] && q >= Q_TEXT[i + 1] {
            return (i as f64 + (Q_TEXT[i] - q) / (Q_TEXT[i] - Q_TEXT[i + 1])) / 20.0;
        }
    }
    1.0
}

// SSL E-Channel (57 RealWorld values) -> Ridge Strip's "E" voicing, the console's dials one to
// one in the strip's units. (C++ translateWavesSslChannel; MixSuite.h ridge::Param input=0,
// hpf=1, lpf=2, lfGain=3, lfFreq=4, lfBell=5, lmfGain=6, lmfFreq=7, lmfQ=8, hmfGain=9,
// hmfFreq=10, hmfQ=11, hfGain=12, hfFreq=13, hfBell=14, curve=15, eqOn=16, compRatio=17,
// compThreshold=18, compRelease=19, compFastAttack=20, gateRange=21, gateThreshold=22,
// gateRelease=23, gateFastAttack=24, expander=25, dynOn=26, order=27, filtersToSidechain=28,
// output=29, phase=30, compMix=31, voicing=32, filterSplit=33, analog=69, eqToSidechain=75)
pub fn translate_waves_ssl_channel(state: &[u8], slot: &mut EffectSlot) -> i32 {
    let rw = foreign_state::waves_real_world_params(state);
    if slot.kind != EffectKind::RidgeStrip || rw.len() < 31 {
        return 0;
    }
    let at = |i: usize, fallback: f64| waves_value(&rw, i).unwrap_or(fallback);
    let gain = |db: f64| lin_norm(db, -15.0, 15.0);
    let p = &mut slot.params;
    p[32] = 1.0; // voicing: E
    p[15] = 0.0; // curve
    p[0] = lin_norm(at(40, 0.0), -20.0, 20.0); // input
    p[29] = lin_norm(at(30, 0.0), -20.0, 20.0); // output
    p[30] = if at(39, 0.0) > 0.5 { 1.0 } else { 0.0 }; // phase
    let hp = at(27, 0.0);
    p[1] = if hp >= 16.5 { log_norm(hp.min(350.0), 16.0, 350.0).max(1e-4) } else { 0.0 }; // hpf
    let lpk = at(28, 30.0);
    // Ridge's low-pass law runs 22 kHz (dial 0) .. 3 kHz (dial 1), log
    p[2] = if lpk < 25.0 { ((22000.0 / (lpk * 1000.0)).ln() / (22000.0_f64 / 3000.0).ln()).clamp(0.0, 1.0).max(1e-4) as f32 } else { 0.0 };
    p[3] = gain(at(14, 0.0)); // lfGain
    p[4] = log_norm(at(15, 60.0), 30.0, 450.0); // lfFreq
    p[5] = if at(13, 0.0) > 0.5 { 1.0 } else { 0.0 }; // lfBell
    p[6] = gain(at(16, 0.0)); // lmfGain
    p[7] = log_norm(at(17, 0.5) * 1000.0, 200.0, 2500.0); // lmfFreq
    p[8] = (1.0 - dial_from_q(at(18, 2.5))) as f32; // lmfQ
    p[9] = gain(at(19, 0.0)); // hmfGain
    p[10] = log_norm(at(20, 3.5) * 1000.0, 600.0, 7000.0); // hmfFreq
    p[11] = (1.0 - dial_from_q(at(21, 1.5))) as f32; // hmfQ
    p[12] = gain(at(23, 0.0)); // hfGain
    p[13] = log_norm(at(24, 8.0) * 1000.0, 1500.0, 16000.0); // hfFreq
    p[14] = if at(22, 0.0) > 0.5 { 1.0 } else { 0.0 }; // hfBell
    p[16] = if at(25, 0.0) > 0.5 { 0.0 } else { 1.0 }; // eqOn
    let ratio = at(1, 1.0).max(1.0);
    p[17] = if ratio >= 99.0 { 1.0 } else { ((ratio - 1.0) / 19.0).clamp(0.0, 0.998).sqrt() as f32 }; // compRatio
    p[18] = lin_norm(at(0, 0.0), -20.0, 10.0); // compThreshold
    p[19] = log_norm(at(3, 0.4).clamp(0.1, 4.0), 0.1, 4.0); // compRelease
    p[20] = if at(2, 2.0) == 1.0 { 1.0 } else { 0.0 }; // compFastAttack
    p[21] = lin_norm(at(6, 0.0), 0.0, 40.0); // gateRange
    p[22] = lin_norm(at(5, -30.0), -30.0, 10.0); // gateThreshold
    p[23] = log_norm(at(9, 0.2).clamp(0.1, 4.0), 0.1, 4.0); // gateRelease
    p[24] = if at(8, 0.0) > 0.5 { 1.0 } else { 0.0 }; // gateFastAttack
    p[25] = if at(7, 0.0) > 0.5 { 0.0 } else { 1.0 }; // expander
    p[26] = if at(11, 0.0) > 0.5 { 0.0 } else { 1.0 }; // dynOn
    p[27] = if at(12, 0.0) > 0.5 { 0.0 } else { 1.0 }; // order: on = dynamics before EQ
    p[33] = if at(29, 1.0) == 1.0 { 1.0 } else { 0.0 }; // filterSplit
    p[28] = 0.0; // filtersToSidechain
    p[31] = 1.0; // compMix
    p[69] = if at(31, 0.0) > 0.5 { 1.0 } else { 0.0 }; // analog
    p[75] = if at(26, 0.0) > 0.5 { 1.0 } else { 0.0 }; // eqToSidechain (Dyn S.C.)
    32
}

// Ridge's G-channel law indices (MixSuite.h ridge::Param): gEqLaw 93, gLfGain … gHmfGain 94 … 99,
// gLmfDiv3 / gHmfX3 108 / 109, gHmfKHz … gHfKHz 136 … 139.
const G_EQ_LAW: usize = 93;
const G_LF_GAIN: usize = 94;
const G_LF_HZ: usize = 95;
const G_LMF_GAIN: usize = 96;
const G_LMF_KHZ: usize = 97;
const G_LMF_Q: usize = 98;
const G_HMF_GAIN: usize = 99;
const G_LMF_DIV3: usize = 108;
const G_HMF_X3: usize = 109;
const G_HMF_KHZ: usize = 136;
const G_HMF_Q: usize = 137;
const G_HF_GAIN: usize = 138;
const G_HF_KHZ: usize = 139;

// The G-channel band scales (MixSuite.cpp gch::): linear dB over ±20, log over each band's range,
// Q linear 0.1 … 3.5.
fn gch_gain_value(db: f64) -> f32 {
    lin_norm(db, -20.0, 20.0)
}
fn gch_q_value(q: f64) -> f32 {
    ((q - 0.1) / 3.4).clamp(0.0, 1.0) as f32
}

// SSL G-Channel (57 RealWorld values) -> Ridge Strip. Runs the E-Channel translation first (its
// E fields stay), then clears the LF / HF bell switches, applies the ÷3 / ×3 mid-band switches
// and sets the G law's own bands. (C++ translateWavesSslG, round 190mm / 190mt)
pub fn translate_waves_ssl_g(state: &[u8], slot: &mut EffectSlot) -> i32 {
    let n = translate_waves_ssl_channel(state, slot);
    if n == 0 {
        return 0;
    }
    let rw = foreign_state::waves_real_world_params(state);
    let at = |i: usize, fallback: f64| waves_value(&rw, i).unwrap_or(fallback);
    let p = &mut slot.params;
    p[5] = 0.0; // lfBell
    p[14] = 0.0; // hfBell
    if at(55, 0.0) > 0.5 {
        p[7] = log_norm(at(17, 0.5) * 1000.0 / 3.0, 200.0, 2500.0); // lmfFreq ÷3
    }
    if at(56, 0.0) > 0.5 {
        p[10] = log_norm(at(20, 3.5) * 3000.0, 600.0, 7000.0); // hmfFreq ×3
    }
    let div3 = at(55, 0.0) > 0.5;
    let x3 = at(56, 0.0) > 0.5;
    p[G_EQ_LAW] = 1.0;
    p[G_LF_GAIN] = gch_gain_value(at(14, 0.0));
    p[G_LF_HZ] = log_norm(at(15, 60.0), 30.0, 450.0);
    p[G_LMF_GAIN] = gch_gain_value(at(16, 0.0));
    p[G_LMF_KHZ] = log_norm(at(17, 0.5), 0.2, 2.5);
    p[G_LMF_Q] = gch_q_value(at(18, 2.5));
    p[G_HMF_GAIN] = gch_gain_value(at(19, 0.0));
    p[G_HMF_KHZ] = log_norm(at(20, 3.5), 0.6, 7.0);
    p[G_HMF_Q] = gch_q_value(at(21, 1.5));
    p[G_HF_GAIN] = gch_gain_value(at(23, 0.0));
    p[G_HF_KHZ] = log_norm(at(24, 8.0), 1.5, 16.0);
    p[G_LMF_DIV3] = if div3 { 1.0 } else { 0.0 };
    p[G_HMF_X3] = if x3 { 1.0 } else { 0.0 };
    n + 2
}

// Prism Multiband's parameter layout (DynamicsSuite.h dyn::prism::Global / Field): four legacy bands
// of 10 fields, then the globals. Only the C4 translation's indices are transcribed here.
const PRISM_MIX: usize = 45;
const PRISM_INPUT: usize = 46;
const PRISM_OUTPUT: usize = 47;
const PRISM_BAND_COUNT: usize = 76;
const PRISM_BAND_LAYOUT: usize = 123;
const PRISM_C4_LAW: usize = 159;
const PRISM_C4_Q: usize = 160;
const PRISM_XOVER0: usize = 40;
const PRISM_F_THRESHOLD: usize = 0;
const PRISM_F_RANGE: usize = 2;
const PRISM_F_MODE: usize = 3;
const PRISM_F_KNEE: usize = 4;
const PRISM_F_ATTACK: usize = 5;
const PRISM_F_RELEASE: usize = 6;
const PRISM_F_LEVEL: usize = 7;
const PRISM_F_ENABLED: usize = 8;
const PRISM_F_SOLO: usize = 9;
const PRISM_FIELDS_PER_BAND: usize = 10;

fn prism_param(band: usize, field: usize) -> usize {
    band * PRISM_FIELDS_PER_BAND + field
}

// Prism's value laws (DynamicsSuite.cpp prism::), transcribed for the C4 translation.
fn prism_threshold_value(db: f64) -> f32 {
    let u = 1.0 - (-db / 90.0).clamp(0.0, 1.0);
    (u * u) as f32
}
fn prism_crossover_value(hz: f64) -> f32 {
    log_norm(hz.clamp(30.0, 18000.0), 30.0, 18000.0)
}
fn prism_band_count_value(n: i32) -> f32 {
    ((n.clamp(1, 6) - 1) as f64 / 5.0) as f32
}
fn prism_c4_attack_value(ms: f64) -> f32 {
    ((ms.max(0.5) / 0.5).ln() / 1000f64.ln()).clamp(0.0, 1.0) as f32
}
fn prism_c4_release_value(ms: f64) -> f32 {
    ((ms.max(5.0) / 5.0).ln() / 1000f64.ln()).clamp(0.0, 1.0) as f32
}
fn prism_c4_law_value(opto: bool) -> f32 {
    if opto { 0.25 } else { 0.125 }
}
fn prism_c4_q_value(q: f64) -> f32 {
    ((q - 0.1) / 0.65).clamp(0.0, 1.0) as f32
}

// Waves C4 (70 RealWorld values: 0 / 1 / 2 crossovers Hz, 3 crossover Q, 7 output dB; band b at
// 14 + 14 b: +2 solo, +3 bypass, +4 gain dB, +5 threshold dB, +6 range dB, +7 knee, +8 attack ms,
// +9 release ms, +11 behaviour) -> Prism Multiband's four bands, with the hidden C4 law.
// (C++ translateWavesC4, round 190mg)
pub fn translate_waves_c4(state: &[u8], slot: &mut EffectSlot) -> i32 {
    let rw = foreign_state::waves_real_world_params(state);
    if slot.kind != EffectKind::PrismMultiband || rw.len() < 70 || waves_value(&rw, 0).is_none() || waves_value(&rw, 19).is_none() {
        return 0;
    }
    let v = |i: usize, fallback: f64| waves_value(&rw, i).unwrap_or(fallback);
    let set = |p: &mut [f32], k: usize, x: f32| p[k] = x.clamp(0.0, 1.0);
    {
        let p = &mut slot.params;
        set(p, PRISM_BAND_LAYOUT, 0.0);
        set(p, PRISM_BAND_COUNT, prism_band_count_value(4));
        const DEFAULTS_HZ: [f64; 3] = [92.0, 4000.0, 11071.0];
        for k in 0..3 {
            set(p, PRISM_XOVER0 + k, prism_crossover_value(v(k, DEFAULTS_HZ[k])));
        }
    }
    let mut opto = false;
    for b in 0..4 {
        let at = |f: usize, fallback: f64| v(14 + 14 * b + f, fallback);
        let p = &mut slot.params;
        set(p, prism_param(b, PRISM_F_THRESHOLD), prism_threshold_value(at(5, -30.0).clamp(-90.0, 0.0)));
        set(p, prism_param(b, PRISM_F_RANGE), ((at(6, -8.0).clamp(-30.0, 30.0) + 30.0) / 60.0) as f32);
        set(p, prism_param(b, PRISM_F_KNEE), (at(7, 0.5).clamp(0.0, 0.75) * 64.0 / 48.0) as f32);
        set(p, prism_param(b, PRISM_F_ATTACK), prism_c4_attack_value(at(8, 10.0)));
        set(p, prism_param(b, PRISM_F_RELEASE), prism_c4_release_value(at(9, 50.0)));
        set(p, prism_param(b, PRISM_F_LEVEL), ((at(4, 0.0).clamp(-30.0, 30.0) + 30.0) / 60.0) as f32);
        set(p, prism_param(b, PRISM_F_MODE), 0.0);
        set(p, prism_param(b, PRISM_F_ENABLED), if at(3, 0.0) >= 0.5 { 0.0 } else { 1.0 });
        set(p, prism_param(b, PRISM_F_SOLO), if at(2, 0.0) >= 0.5 { 1.0 } else { 0.0 });
        opto = opto || at(11, 0.0) >= 0.5;
    }
    let p = &mut slot.params;
    set(p, PRISM_MIX, 1.0);
    set(p, PRISM_INPUT, 0.5);
    set(p, PRISM_OUTPUT, ((v(7, 0.0).clamp(-36.0, 36.0) + 36.0) / 72.0) as f32);
    p[PRISM_C4_LAW] = prism_c4_law_value(opto);
    p[PRISM_C4_Q] = prism_c4_q_value(v(3, 0.6));
    40
}

// Compressor's hidden Vox / API-2500 law indices (Effects.h): after the named parameters and
// compressorRenLaw (20): Vox law / gate / gate release / gain, then the API law's eleven values.
const COMP_VOX_LAW: usize = 21;
const COMP_VOX_GATE: usize = 22;
const COMP_VOX_GATE_RELEASE: usize = 23;
const COMP_VOX_GAIN: usize = 24;
const COMP_API_LAW: usize = 25;
const COMP_API_THRESHOLD: usize = 26;
const COMP_API_RATIO: usize = 27;
const COMP_API_ATTACK: usize = 28;
const COMP_API_RELEASE: usize = 29;
const COMP_API_VAR: usize = 30;
const COMP_API_KNEE: usize = 31;
const COMP_API_THRUST: usize = 32;
const COMP_API_FEEDBACK: usize = 33;
const COMP_API_MANUAL: usize = 34;
const COMP_API_MAKEUP: usize = 35;
const COMP_API_DRY: usize = 36;
const COMP_API_TRIM: usize = 37;

// Renaissance Vox (RealWorld: 0 compression dB (-36..0), 1 gate dB (-80 = off), 2 gate release ms,
// 7 output gain dB) -> Compressor's hidden Vox law, on the vintage voicing: the threshold knob is
// parameter 0, the first four of the set being the threshold / gate / release / gain.
// (C++ translateWavesRVox, round 190mm (dyn))
pub fn translate_waves_rvox(state: &[u8], slot: &mut EffectSlot) -> i32 {
    let rw = foreign_state::waves_real_world_params(state);
    let Some(comp) = waves_value(&rw, 0) else { return 0 };
    if slot.kind != EffectKind::Compressor {
        return 0;
    }
    let v = |i: usize, fallback: f64| waves_value(&rw, i).unwrap_or(fallback);
    let p = &mut slot.params;
    p[0] = lin_norm(comp.clamp(-36.0, 0.0), -60.0, 0.0);
    p[8] = 1.0; // the vintage voicing (its laws)
    let gate = v(1, -80.0).clamp(-80.0, 0.0);
    p[COMP_VOX_GATE] = if gate > -79.95 { ((gate + 80.0) / 80.0).max(1e-4) as f32 } else { 0.0 };
    p[COMP_VOX_GATE_RELEASE] = lin_norm(v(2, 130.0), 10.0, 250.0);
    p[COMP_VOX_GAIN] = (-v(7, 0.0) / 36.0).clamp(0.0, 1.0) as f32;
    p[COMP_VOX_LAW] = 1.0;
    4
}

// Hush De-esser's hidden Renaissance de-esser law indices (MixSuite.h hush::): after `count` (27)
// and the timing / vocal-revision hiddens (27, 28): law, threshold, range, frequency, band-pass,
// wide-band.
const HUSH_ESS_LAW: usize = 29;
const HUSH_ESS_THRESHOLD: usize = 30;
const HUSH_ESS_RANGE: usize = 31;
const HUSH_ESS_FREQ: usize = 32;
const HUSH_ESS_BAND_PASS: usize = 33;
const HUSH_ESS_WIDE_BAND: usize = 34;

// Renaissance DeEsser (RealWorld: 0 threshold dB, 1 range dB, 11 frequency Hz, 13 filter type
// (0 high-pass, 1 band-pass), 14 mode (0 split, 1 wide-band); monitor, 15, is not translated) ->
// Hush's hidden Renaissance law, in the reference's own units.
// (C++ translateWavesRDeEsser, round 190mm (dyn))
pub fn translate_waves_rdeesser(state: &[u8], slot: &mut EffectSlot) -> i32 {
    let rw = foreign_state::waves_real_world_params(state);
    let (Some(thr), Some(hz)) = (waves_value(&rw, 0), waves_value(&rw, 11)) else { return 0 };
    if slot.kind != EffectKind::HushDeEsser {
        return 0;
    }
    let v = |i: usize, fallback: f64| waves_value(&rw, i).unwrap_or(fallback);
    let p = &mut slot.params;
    p[HUSH_ESS_LAW] = 1.0;
    p[HUSH_ESS_THRESHOLD] = (-thr / 80.0).clamp(0.0, 1.0) as f32;
    p[HUSH_ESS_RANGE] = (-v(1, -16.0) / 48.0).clamp(0.0, 1.0) as f32;
    p[HUSH_ESS_FREQ] = lin_norm(hz, 2000.0, 16000.0);
    p[HUSH_ESS_BAND_PASS] = if v(13, 0.0) >= 0.5 { 1.0 } else { 0.0 };
    p[HUSH_ESS_WIDE_BAND] = if v(14, 0.0) >= 0.5 { 1.0 } else { 0.0 };
    5
}

// Prism's C6 floating-band layout (DynamicsSuite.h dyn::prism::): c6Float0 follows c4Q (161),
// eight fields per band (on, freq, width, threshold, range, gain, attack, release).
const PRISM_C6_FLOAT0: usize = 161;
const PRISM_C6_ON: usize = 0;
const PRISM_C6_FREQ: usize = 1;
const PRISM_C6_WIDTH: usize = 2;
const PRISM_C6_THR: usize = 3;
const PRISM_C6_RANGE: usize = 4;
const PRISM_C6_GAIN: usize = 5;
const PRISM_C6_ATT: usize = 6;
const PRISM_C6_REL: usize = 7;

fn prism_c6_param(band: usize, field: usize) -> usize {
    PRISM_C6_FLOAT0 + 8 * band + field
}
fn prism_c6_freq_value(hz: f64) -> f32 {
    (((hz.max(16.0) / 16.0).ln() / (21357.0f64 / 16.0).ln()).clamp(0.0, 1.0)) as f32
}
fn prism_c6_width_value(q: f64) -> f32 {
    (((q.max(0.35) / 0.35).ln() / (60.0f64 / 0.35).ln()).clamp(0.0, 1.0)) as f32
}

// Waves C6 (123 RealWorld values; the C4's layout for its four crossover bands, plus the two
// floating bands 1 and 6 at 14 + 14 * (4 + f), whose frequency and Q are 98 / 99 and 102 / 103) ->
// Prism's C4 law plus its hidden floating bands.
// (C++ translateWavesC6, round 190mm (dyn))
pub fn translate_waves_c6(state: &[u8], slot: &mut EffectSlot) -> i32 {
    let rw = foreign_state::waves_real_world_params(state);
    if slot.kind != EffectKind::PrismMultiband
        || rw.len() < 104
        || waves_value(&rw, 0).is_none()
        || waves_value(&rw, 19).is_none()
    {
        return 0;
    }
    if translate_waves_c4(state, slot) == 0 {
        return 0;
    }
    let v = |i: usize, fallback: f64| waves_value(&rw, i).unwrap_or(fallback);
    const FREQ_AT: [usize; 2] = [98, 102];
    for (f, &freq_at) in FREQ_AT.iter().enumerate() {
        let at = |fld: usize, fallback: f64| v(14 + 14 * (4 + f) + fld, fallback);
        let range = at(6, 0.0).clamp(-30.0, 30.0);
        let gain = at(4, 0.0).clamp(-30.0, 30.0);
        let on = at(3, 0.0) < 0.5 && (range != 0.0 || gain != 0.0);
        let p = &mut slot.params;
        let mut set = |k: usize, x: f32| p[k] = x.clamp(0.0, 1.0);
        set(prism_c6_param(f, PRISM_C6_ON), if on { 1.0 } else { 0.0 });
        if !on {
            continue;
        }
        set(prism_c6_param(f, PRISM_C6_FREQ), prism_c6_freq_value(v(freq_at, if f == 0 { 1000.0 } else { 5003.0 })));
        set(prism_c6_param(f, PRISM_C6_WIDTH), prism_c6_width_value(v(freq_at + 1, 1.65)));
        set(prism_c6_param(f, PRISM_C6_THR), prism_threshold_value(at(5, 0.0).clamp(-90.0, 0.0)));
        set(prism_c6_param(f, PRISM_C6_RANGE), ((range + 30.0) / 60.0) as f32);
        set(prism_c6_param(f, PRISM_C6_GAIN), ((gain + 30.0) / 60.0) as f32);
        set(prism_c6_param(f, PRISM_C6_ATT), prism_c4_attack_value(at(8, 16.03)));
        set(prism_c6_param(f, PRISM_C6_REL), prism_c4_release_value(at(9, 160.31)));
    }
    50
}

// Waves API-2500 (RealWorld: 0 threshold (+10..-20), 1 ratio step (1.5, 2, 3, 4, 6, 10, inf),
// 2 attack step, 3 release step (6 = variable), 5 in, 7 thrust, 8 knee, 11 variable release s,
// 12 type (1 = old / feedback), 13 make-up (0 = auto), 14 make-up dB, 37 mix %, 39 trim dB) ->
// Compressor's hidden bus-compressor law, with no vintage voicing (no latency).
// (C++ translateWavesApi2500, round 190mm (dyn))
pub fn translate_waves_api2500(state: &[u8], slot: &mut EffectSlot) -> i32 {
    let rw = foreign_state::waves_real_world_params(state);
    let (Some(thr), Some(ratio)) = (waves_value(&rw, 0), waves_value(&rw, 1)) else { return 0 };
    if slot.kind != EffectKind::Compressor || foreign_state::waves_plugin_name(state) != "API-2500" {
        return 0;
    }
    let v = |i: usize, fallback: f64| waves_value(&rw, i).unwrap_or(fallback);
    let p = &mut slot.params;
    p[8] = 0.0; // no vintage voicing (no latency)
    let mut put = |k: usize, x: f64| p[k] = x.clamp(0.0, 1.0) as f32;
    put(COMP_API_LAW, 1.0);
    put(COMP_API_THRESHOLD, (10.0 - thr.clamp(-20.0, 10.0)) / 30.0);
    put(COMP_API_RATIO, ratio.clamp(0.0, 6.0).round() / 6.0);
    put(COMP_API_ATTACK, v(2, 3.0).clamp(0.0, 6.0).round() / 6.0);
    put(COMP_API_RELEASE, v(3, 6.0).clamp(0.0, 6.0).round() / 6.0);
    put(COMP_API_VAR, (v(11, 0.5).clamp(0.05, 3.0) - 0.05) / 2.95);
    put(COMP_API_KNEE, (2.0 - v(8, 2.0).clamp(0.0, 2.0).round()) / 2.0);
    put(COMP_API_THRUST, v(7, 0.0).clamp(0.0, 2.0).round() / 2.0);
    put(COMP_API_FEEDBACK, if v(12, 0.0) >= 0.5 { 1.0 } else { 0.0 });
    put(COMP_API_MANUAL, if v(13, 0.0) >= 0.5 { 1.0 } else { 0.0 });
    let mk = v(14, 0.0).clamp(-24.0, 24.0);
    let trim = v(39, 0.0).clamp(-18.0, 18.0);
    put(COMP_API_MAKEUP, if mk == 0.0 { 0.0 } else { ((mk + 24.0) / 48.0).max(1e-4) });
    put(COMP_API_TRIM, if trim == 0.0 { 0.0 } else { ((trim + 18.0) / 36.0).max(1e-4) });
    let compression_in = v(5, 1.0) >= 0.5;
    put(COMP_API_DRY, if compression_in { 1.0 - v(37, 100.0).clamp(0.0, 100.0) / 100.0 } else { 1.0 });
    12
}

// Low Lifter's hidden bass-law indices (LowLifterFl.h lowlifter::BassLawParam, after its 15 named
// parameters) and its value laws (LowLifterFl.cpp): levels as (dB + 72) / 96, the crossover log
// over 16..1000 Hz.
const BASS_LAW: usize = 15;
const BASS_MAXX: usize = 16;
const BASS_FREQ: usize = 17;
const BASS_INPUT: usize = 18;
const BASS_ORIG: usize = 19;
const BASS_HARM: usize = 20;
const BASS_OUT: usize = 21;

fn bass_level_value(db: f64) -> f32 {
    if db <= -71.9 { 0.0 } else { ((db + 72.0) / 96.0).clamp(1e-4, 1.0) as f32 }
}
fn bass_freq_value(hz: f64) -> f32 {
    (((hz.max(16.0) / 16.0).ln() / (1000.0f64 / 16.0).ln()).clamp(1e-4, 1.0)) as f32
}

// Waves MaxxBass (RealWorld: 0 input gain dB, 1 frequency Hz, 12 original-bass gain dB,
// 13 harmonics gain dB (-144 = off); decay, response, ratio and the high-pass move only the
// harmonics and are not translated) -> Low Lifter's hidden bass law in the MaxxBass role, its own
// look-ahead off. (C++ translateWavesMaxxBass, round 190mm (dyn))
pub fn translate_waves_maxxbass(state: &[u8], slot: &mut EffectSlot) -> i32 {
    let rw = foreign_state::waves_real_world_params(state);
    let Some(hz) = waves_value(&rw, 1) else { return 0 };
    if slot.kind != EffectKind::FlLowLifter || foreign_state::waves_plugin_name(state) != "MaxxBass" {
        return 0;
    }
    let v = |i: usize, fallback: f64| waves_value(&rw, i).unwrap_or(fallback);
    let p = &mut slot.params;
    p[4] = 0.0; // Low Lifter's own look-ahead off (the law has no latency)
    p[BASS_LAW] = 1.0;
    p[BASS_MAXX] = 1.0;
    p[BASS_FREQ] = bass_freq_value(hz);
    p[BASS_INPUT] = bass_level_value(v(0, 0.0));
    let orig = v(12, 0.0);
    p[BASS_ORIG] = if orig <= -143.0 { 0.0 } else { 10f64.powf(orig / 20.0).min(4.0) as f32 };
    p[BASS_HARM] = bass_level_value(v(13, -144.0));
    p[BASS_OUT] = bass_level_value(0.0);
    4
}

// Waves Renaissance Bass (RealWorld: 1 frequency Hz, 5 intensity dB, 6 original in (0) / out (1),
// 7 output gain dB) -> Low Lifter's hidden bass law in the Renaissance Bass role.
// (C++ translateWavesRBass, round 190mm (dyn))
pub fn translate_waves_rbass(state: &[u8], slot: &mut EffectSlot) -> i32 {
    let rw = foreign_state::waves_real_world_params(state);
    let (Some(hz), Some(intensity)) = (waves_value(&rw, 1), waves_value(&rw, 5)) else { return 0 };
    if slot.kind != EffectKind::FlLowLifter {
        return 0;
    }
    let v = |i: usize, fallback: f64| waves_value(&rw, i).unwrap_or(fallback);
    let p = &mut slot.params;
    p[4] = 0.0;
    p[BASS_LAW] = 1.0;
    p[BASS_MAXX] = 0.0;
    p[BASS_FREQ] = bass_freq_value(hz);
    p[BASS_INPUT] = bass_level_value(0.0);
    p[BASS_ORIG] = if v(6, 0.0) >= 0.5 { 0.0 } else { 1.0 };
    p[BASS_HARM] = bass_level_value(intensity.clamp(-24.0, 24.0));
    p[BASS_OUT] = bass_level_value(v(7, 0.0).clamp(-30.0, 0.0));
    4
}

// Aether's hidden Vitamin-law indices (MixSuite.h aether::, after the ten named parameters):
// the law, the five band gains, the direct gain, then the four crossovers; and their value laws
// (MixSuite.cpp): the direct as (dB + 72) / 96 (0 dB and Off both special), a crossover log over
// 16..21357 Hz.
const VIT_LAW: usize = 10;
const VIT_GAIN0: usize = 11;
const VIT_DIRECT: usize = 16;
const VIT_CROSS0: usize = 17;

fn vit_direct_value(db: f64) -> f32 {
    if db <= -71.9 {
        1.0
    } else if db == 0.0 {
        0.0
    } else {
        ((db + 72.0) / 96.0).clamp(1e-4, 0.998) as f32
    }
}
fn vit_cross_value(hz: f64) -> f32 {
    (((hz.max(16.0) / 16.0).ln() / (21357.0f64 / 16.0).ln()).clamp(1e-4, 1.0)) as f32
}

// Waves Vitamin (145 RealWorld values: 0..3 crossovers Hz, 91..95 the bands' gains A..E
// (0 = off), 100 direct gain dB; punch and the bands' widths are not translated) -> Aether's
// hidden five-band harmonic-enhancer law.
// (C++ translateWavesVitamin, round 190mm (dyn))
pub fn translate_waves_vitamin(state: &[u8], slot: &mut EffectSlot) -> i32 {
    let rw = foreign_state::waves_real_world_params(state);
    if slot.kind != EffectKind::Aether || rw.len() < 101 || waves_value(&rw, 0).is_none() {
        return 0;
    }
    let p = &mut slot.params;
    p[VIT_LAW] = 1.0;
    const DEFAULTS: [f64; 4] = [90.0, 500.0, 2594.0, 9310.0];
    for k in 0..4 {
        let hz = waves_value(&rw, k).unwrap_or(DEFAULTS[k]);
        p[VIT_CROSS0 + k] = if (hz - DEFAULTS[k]).abs() < 0.5 { 0.0 } else { vit_cross_value(hz) };
    }
    for b in 0..5 {
        p[VIT_GAIN0 + b] = (waves_value(&rw, 91 + b).unwrap_or(0.0) / 48.0).clamp(0.0, 1.0) as f32;
    }
    p[VIT_DIRECT] = vit_direct_value(waves_value(&rw, 100).unwrap_or(0.0));
    10
}

// Quell Denoiser's indices (VoiceTools.h voicetools::quell::): amount, listen, output, matched,
// law, then the hidden zeroLaw and ns1Law the NS1 translator sets.
const QUELL_AMOUNT: usize = 0;
const QUELL_MATCHED: usize = 3;
const QUELL_ZERO_LAW: usize = 5;
const QUELL_NS1_LAW: usize = 6;

// Waves NS1 (its RealWorld value 229 is the one knob, 0..100 %): Quell's Amount follows the same
// scale, with the fitted-to-the-trial engine, its zero law and the NS1-structure law.
// (C++ translateWavesNs1, rounds 119 / 124 / 190lf / 190mg)
pub fn translate_waves_ns1(state: &[u8], slot: &mut EffectSlot) -> i32 {
    let rw = foreign_state::waves_real_world_params(state);
    let Some(amount) = waves_value(&rw, 229) else { return 0 };
    if slot.kind != EffectKind::QuellDenoiser {
        return 0;
    }
    slot.params[QUELL_AMOUNT] = (amount / 100.0).clamp(0.0, 1.0) as f32;
    slot.params[QUELL_MATCHED] = 1.0; // round 124: the engine fitted to the trial
    slot.params[QUELL_ZERO_LAW] = 1.0; // round 190lf: 0 % is the bare all-pass pair
    slot.params[QUELL_NS1_LAW] = 1.0; // round 190mg: NS1's own structure above 0 %
    4
}

// Waves S1 Imager (RealWorld: 0 gain dB, 1 width 0..3, 4 rotation deg, 5 asymmetry, 13 swap,
// 14 / 15 invert L / R, 16 M/S input): a frequency-flat 2x2 matrix (gain . rotation . width), which
// Fruity Stereo Shaper holds exactly. A state using asymmetry / swap / invert / M/S input is not
// translated (not measured beyond their neutral settings, which all her states use).
// (C++ translateWavesS1Imager, round 124)
pub fn translate_waves_s1_imager(state: &[u8], slot: &mut EffectSlot) -> i32 {
    let rw = foreign_state::waves_real_world_params(state);
    let Some(width) = waves_value(&rw, 1) else { return 0 };
    if slot.kind != EffectKind::StereoShaper {
        return 0;
    }
    let at = |i: usize| waves_value(&rw, i).unwrap_or(0.0);
    if at(5).abs() > 1e-6 || at(13) >= 0.5 || at(14) >= 0.5 || at(15) >= 0.5 || at(16) >= 0.5 {
        return 0;
    }
    let w = ((width * 100.0).round() / 100.0).clamp(0.0, 3.0);
    let mid = if w <= 1.0 { 1.0 } else { (0.625 + 0.375 / (w * w)).sqrt() };
    let side = w * mid;
    let a = 0.5 * (mid + side);
    let b = 0.5 * (mid - side);
    let phi = at(4).clamp(-45.0, 45.0) * std::f64::consts::PI / 180.0;
    let (c, s) = (phi.cos(), phi.sin());
    let g = 10f64.powf(at(0).clamp(-24.0, 0.0) / 20.0);
    // rotation . width: [c -s; s c] . [a b; b a]
    let (m00, m01, m10, m11) = (g * (c * a - s * b), g * (c * b - s * a), g * (s * a + c * b), g * (s * b + c * a));
    // the Shaper's knob law: |gain| = (3^|x| - 1) / 2 with x = raw / 12800
    let raw = |gain: f64| -> i64 {
        let x = (2.0 * gain.abs() + 1.0).ln() / 3f64.ln();
        ((if gain < 0.0 { -x } else { x }) * 12800.0).round().clamp(-25600.0, 25600.0) as i64
    };
    let unit = |r: i64| ((r + 25600) as f32) / 51200.0;
    let p = &mut slot.params;
    p[0] = unit(raw(m01)); // R -> L
    p[1] = unit(raw(m00)); // L
    p[2] = unit(raw(m11)); // R
    p[3] = unit(raw(m10)); // L -> R
    p[4] = 0.5; // no delay
    p[5] = 0.5; // no phase
    p[6] = 0.0;
    p[7] = 0.0;
    4
}

// Crest's console mix (C++ consoleMix, used by the SSLComp-bus, CLA-76 and RChannel
// translators): the make-up acts on the compressed path only, blended with the dry path at
// `mix`, then a trim on both: mix parameter 35, input 36, output 37.
fn crest_console_mix(p: &mut [f32], mix: f64, makeup_db: f64, trim_db: f64) {
    let mix = mix.clamp(0.0, 1.0);
    let mk = 10f64.powf(makeup_db / 20.0);
    let sum = (1.0 - mix) + mk * mix;
    p[35] = (mk * mix / sum) as f32;
    p[36] = 0.5;
    p[37] = ((trim_db + 20.0 * sum.log10() + 36.0) / 72.0).clamp(0.0, 1.0) as f32;
}

// Crest's hidden FET law index (DynamicsSuite.h dyn::crest::, after busLaw 52): the value is
// (voice + 1) / 16.
const CREST_FET_LAW: usize = 53;

// CLA-76's fitted voicings and knob laws (C++ cla76Fits / cla76Times / cla76In* / cla76Out*,
// round 190ky): per voice (Blacky 20 / 12 / 8 / 4 / all, then Bluey same) the threshold term,
// knee width, ratio slope and small-signal plateau; the attack / release times at knobs 1 and 7
// (20 / 12 / 8, 4, all-buttons, Bluey 20 / 12 / 8); and the Input / Output knobs' measured gains
// against their dB labels.
const CLA76_FITS: [[f64; 4]; 10] = [
    [-20.0555, 0.1526, 11.9590, -4.94],
    [-21.6982, 0.1045, 8.5697, -4.94],
    [-22.7854, 0.1099, 5.5674, -4.94],
    [-24.7504, 0.1128, 3.6843, -4.94],
    [-23.2310, 0.1762, 10.9191, -3.53],
    [-24.9258, 0.2195, 18.2726, -1.71],
    [-26.5097, 0.2127, 11.3739, -1.71],
    [-28.3762, 0.1074, 6.5792, -1.71],
    [-31.3386, 0.1073, 3.5943, -1.71],
    [-27.7634, 0.1384, 11.2319, -1.06],
];
const CLA76_TIMES: [[f64; 4]; 4] = [
    [11.8931, 5.4866, 247.8996, 30.3698],
    [29.6727, 0.6607, 1039.0365, 132.2632],
    [5.2967, 0.1560, 1847.6547, 33.0881],
    [11.8931, 5.4866, 795.0, 12.6423],
];
const CLA76_IN_LABEL: [f64; 14] = [-48.0, -42.0, -36.0, -33.0, -30.0, -27.0, -24.0, -21.0, -18.0, -15.0, -12.0, -9.0, -6.0, 0.0];
const CLA76_IN_GAIN: [f64; 14] = [-22.10, -17.44, -13.53, -10.06, -5.95, -2.62, 0.0, 4.29, 6.85, 9.21, 12.21, 15.81, 18.81, 24.81];
const CLA76_OUT_LABEL: [f64; 12] = [-48.0, -36.0, -33.0, -30.0, -27.0, -24.0, -21.0, -18.0, -15.0, -12.0, -6.0, 0.0];
const CLA76_OUT_GAIN: [f64; 12] = [-29.68, -14.69, -6.62, 0.0, 5.56, 9.66, 13.27, 17.07, 20.96, 24.17, 28.57, 29.47];

fn cla76_interp(x: f64, xs: &[f64], ys: &[f64]) -> f64 {
    if x <= xs[0] {
        return ys[0] + (x - xs[0]) * (ys[1] - ys[0]) / (xs[1] - xs[0]);
    }
    for i in 1..xs.len() {
        if x <= xs[i] {
            return ys[i - 1] + (ys[i] - ys[i - 1]) * (x - xs[i - 1]) / (xs[i] - xs[i - 1]);
        }
    }
    ys[ys.len() - 1]
}

// Waves CLA-76 (106 RealWorld values: 0 / 1 Input / Output as positive dB magnitudes,
// 2 / 3 attack / release knobs 1..7, 4 comp off, 56 revision (0 Bluey, 1 Blacky), 59 ratio
// (0 = 20, 1 = 12, 2 = 8, 3 = 4, 4 = all buttons), 103 mix %, 104 trim dB) -> Crest Compressor's
// FET law: the Input knob's measured gain moves the detector's threshold, Input + Output + the
// voicing's plateau are the compressed path's make-up through the console mix, and the knobs'
// times are geometric between knob 1 and knob 7.
// (C++ translateWavesCla76, rounds 127 / 148 / 190jh / 190ky / 190lf)
pub fn translate_waves_cla76(state: &[u8], slot: &mut EffectSlot) -> i32 {
    let rw = foreign_state::waves_real_world_params(state);
    let (Some(input), Some(output)) = (waves_value(&rw, 0), waves_value(&rw, 1)) else { return 0 };
    if slot.kind != EffectKind::CrestCompressor {
        return 0;
    }
    let v = |i: usize, fallback: f64| waves_value(&rw, i).unwrap_or(fallback);
    let in_db = -input.clamp(0.0, 60.0);
    let out_db = -output.clamp(0.0, 60.0);
    let attack_knob = v(2, 3.0).clamp(1.0, 7.0);
    let release_knob = v(3, 4.0).clamp(1.0, 7.0);
    let ratio_index = v(59, 3.0).round().clamp(0.0, 4.0) as usize;
    let bluey = v(56, 1.0) < 0.5;
    let off = v(4, 0.0) >= 0.5;
    let voice = (if bluey { 5 } else { 0 }) + ratio_index;
    let f = &CLA76_FITS[voice];
    let ratio_value = |r: f64| ((r.max(1.0).ln() / 100.0f64.ln()).powf(1.0 / 2.2)).clamp(0.0, 1.0) as f32;
    let p = &mut slot.params;
    p[0] = 9.0 / 10.0; // style: bus
    p[50] = 0.0; // voicing
    p[52] = 0.0; // busLaw: off (the FET law instead)
    p[CREST_FET_LAW] = ((voice + 1) as f32) / 16.0;
    p[2] = ratio_value(1.0 + f[2]);
    p[3] = lin_norm(f[1], 0.0, 72.0); // knee
    p[4] = if off { 0.0 } else { lin_norm(40.0, 0.0, 60.0) }; // range: cla76RangeDb
    // Bluey 20 / 12 / 8 have their own times (row 3); 4:1 row 1; all-buttons row 2
    let t = &CLA76_TIMES[if ratio_index == 4 { 2 } else if ratio_index == 3 { 1 } else if bluey { 3 } else { 0 }];
    p[5] = log_norm(t[1] * (t[0] / t[1]).powf((7.0 - attack_knob) / 6.0), 0.005, 250.0); // crest::attackValue
    p[6] = log_norm(t[3] * (t[2] / t[3]).powf((7.0 - release_knob) / 6.0), 10.0, 2500.0); // crest::releaseValue
    p[7] = 0.0; // autoRelease
    p[8] = 0.0; // hold
    p[9] = 0.0; // lookahead
    p[10] = 0.0; // maxLookahead
    p[11] = 0.0; // character
    p[33] = 0.0; // oversampling
    p[34] = 0.0; // autoGain
    p[39] = 0.0; // autoThreshold
    p[16] = 1.0; // stereoLink (measured: linked)
    p[40] = 0.0; // linkMode: stereo
    for b in 0..3 {
        p[18 + b * 5] = 0.0; // scShape: off
    }
    let in_gain = cla76_interp(in_db, &CLA76_IN_LABEL, &CLA76_IN_GAIN);
    let out_gain = cla76_interp(out_db, &CLA76_OUT_LABEL, &CLA76_OUT_GAIN);
    p[1] = lin_norm(f[0] - in_gain, -60.0, 0.0); // threshold
    crest_console_mix(p, v(103, 100.0) / 100.0, in_gain + out_gain + f[3], v(104, 0.0));
    slot.mix = 1.0;
    13
}

// Gemini Doubler's layout (VoiceTools.h voicetools::gemini::): thirteen globals, then four
// voices of ten fields (on, gain, pan, delay, feedback, detune, depth, rate, octave, source);
// eqLaw (53) and the hidden spliceLaw (55) follow, and shelfValue / freqValue are VoiceTools.cpp's
// measured laws (shelf (dB + 88) / 100, frequency log over 16..21357 Hz).
const GEM_VOICE0: usize = 13;
const GEM_EQ_LAW: usize = 53;
const GEM_SPLICE_LAW: usize = 55;
const GEM_V_ON: usize = 0;
const GEM_V_GAIN: usize = 1;
const GEM_V_PAN: usize = 2;
const GEM_V_DELAY: usize = 3;
const GEM_V_FEEDBACK: usize = 4;
const GEM_V_DETUNE: usize = 5;
const GEM_V_DEPTH: usize = 6;
const GEM_V_RATE: usize = 7;
const GEM_V_OCTAVE: usize = 8;
const GEM_V_SOURCE: usize = 9;

fn gemini_voice_param(voice: usize, field: usize) -> usize {
    GEM_VOICE0 + 10 * voice + field
}
fn gemini_shelf_value(db: f64) -> f32 {
    ((db + 88.0) / 100.0).clamp(0.0, 1.0) as f32
}
fn gemini_freq_value(hz: f64) -> f32 {
    (((hz.max(1.0) / 16.0).ln() / (21357.0f64 / 16.0).ln()).clamp(0.0, 1.0)) as f32
}

// Waves Doubler (RealWorld: 0 output dB, 1 direct on, 2 direct gain dB, 3 direct pan deg,
// 4 align, 9 / 10 / 11 low shelf on / gain dB / Hz, 12 / 13 / 14 high shelf Hz / gain dB / on,
// 15 feedback high-pass Hz, 16 / 17 voice 1 / 2 source, 18 range; then a block of ten per voice
// from 26) -> Gemini Doubler, one to one: the measured laws are Gemini's own, so every control
// maps directly. Voices 3 and 4 are read only when the state names the four-voice plug-in.
// (C++ translateWavesDoubler, rounds 119 / 135w / 165w / 190mg)
pub fn translate_waves_doubler(state: &[u8], slot: &mut EffectSlot) -> i32 {
    let rw = foreign_state::waves_real_world_params(state);
    if slot.kind != EffectKind::GeminiDoubler || rw.len() < 45 || waves_value(&rw, 31).is_none() {
        return 0;
    }
    let v = |i: usize, fallback: f64| waves_value(&rw, i).unwrap_or(fallback);
    let flag = |i: usize, fallback: f64| if v(i, fallback) >= 0.5 { 1.0 } else { 0.0 };
    let p = &mut slot.params;
    p[0] = lin_norm(v(0, 0.0), -24.0, 0.0); // output
    p[1] = flag(1, 1.0); // directOn
    p[2] = lin_norm(v(2, 0.0), -48.0, 0.0); // directGain
    p[3] = lin_norm(v(3, 0.0), -45.0, 45.0); // directPan
    p[4] = flag(4, 1.0); // align
    p[5] = flag(9, 0.0); // lowOn
    p[GEM_EQ_LAW] = 1.0;
    p[6] = gemini_shelf_value(v(10, 0.0)); // lowGain
    p[7] = gemini_freq_value(v(11, 100.0)); // lowFreq
    p[10] = gemini_freq_value(v(12, 5000.0)); // highFreq
    p[9] = gemini_shelf_value(v(13, 0.0)); // highGain
    p[8] = flag(14, 0.0); // highOn
    p[11] = gemini_freq_value(v(15, 16.0)); // feedbackCut
    p[12] = flag(18, 0.0); // range
    p[GEM_SPLICE_LAW] = 1.0;
    let four = foreign_state::waves_plugin_name(state).contains("Doubler4");
    let voices = if four { 4 } else { 2 };
    for voice in 0..voices {
        let b = 26 + 10 * voice;
        let set = |p: &mut [f32], field: usize, x: f32| p[gemini_voice_param(voice, field)] = x;
        set(p, GEM_V_ON, flag(b, 1.0));
        set(p, GEM_V_GAIN, lin_norm(v(b + 1, 0.0), -48.0, 0.0));
        set(p, GEM_V_PAN, lin_norm(v(b + 2, if voice % 2 == 0 { -45.0 } else { 45.0 }), -45.0, 45.0));
        set(p, GEM_V_OCTAVE, flag(b + 3, 0.0));
        set(p, GEM_V_DETUNE, lin_norm(v(b + 4, 0.0), -100.0, 100.0));
        set(p, GEM_V_DELAY, lin_norm(v(b + 5, 10.0), 0.0, 100.0));
        set(p, GEM_V_FEEDBACK, lin_norm(v(b + 6, 0.0), 0.0, 100.0));
        set(p, GEM_V_DEPTH, lin_norm(v(b + 7, 0.0), -200.0, 200.0));
        set(p, GEM_V_RATE, log_norm(v(b + 8, 1.0).clamp(0.1, 400.0), 0.1, 400.0));
        set(p, GEM_V_SOURCE, if voice >= 2 { 1.0 / 6.0 } else { ((v(16 + voice, 0.0).round().clamp(0.0, 2.0) as i64) as f32 + 0.5) / 3.0 });
    }
    33
}

// Echoform's layout (EchoSuite.h echosuite::echoform::) and its value laws (EchoSuite.cpp):
// the time knob's measured law (timeLaw: knob <-> ms), a linear own-BPM law (30..300), the
// style value ((style + 0.5) / 5), the hybrid engine's value (off / clean / analog) and the
// hybrid loop filters' log law over 10..24000 Hz.
const ECHO_MIX: usize = 0;
const ECHO_STYLE: usize = 1;
const ECHO_SYNC_L: usize = 2;
const ECHO_NOTE_L: usize = 3;
const ECHO_TIME_L: usize = 4;
const ECHO_SYNC_R: usize = 5;
const ECHO_NOTE_R: usize = 6;
const ECHO_TIME_R: usize = 7;
const ECHO_FEEDBACK: usize = 11;
const ECHO_OUTPUT: usize = 29;
const ECHO_PAIRS: usize = 30;
const ECHO_PHASE_L: usize = 31;
const ECHO_PHASE_R: usize = 32;
const ECHO_HYBRID: usize = 33;
const ECHO_TEMPO_SOURCE: usize = 34;
const ECHO_OWN_BPM: usize = 35;
const ECHO_START_SIDE: usize = 36;
const ECHO_LOFI: usize = 73;
const ECHO_HYBRID_LAW: usize = 110;
const ECHO_HYBRID_HP: usize = 111;
const ECHO_HYBRID_LP: usize = 112;
const ECHO_HYBRID_DEPTH: usize = 113;
const ECHO_HYBRID_RATE: usize = 114;

const ECHO_TIME_LAW: [(f64, f64); 7] = [(0.0, 0.0), (0.5, 500.0), (0.76, 1000.0), (0.82, 1500.0), (0.88, 3000.0), (0.94, 6000.0), (1.0, 20000.0)];

fn echo_time_value(ms: f64) -> f32 {
    let ms = ms.clamp(0.0, 20000.0);
    for i in 1..ECHO_TIME_LAW.len() {
        let (x0, y0) = ECHO_TIME_LAW[i - 1];
        let (x1, y1) = ECHO_TIME_LAW[i];
        if ms <= y1 {
            return (x0 + (x1 - x0) * (ms - y0) / (y1 - y0)) as f32;
        }
    }
    1.0
}
fn echo_style_value(ping_pong: bool) -> f32 {
    // Style::single = 0, Style::pingPong = 4, of 5 styles
    (((if ping_pong { 4.0 } else { 0.0 }) + 0.5) / 5.0) as f32
}
fn echo_bpm_value(bpm: f64) -> f32 {
    ((bpm - 30.0) / 270.0).clamp(0.0, 1.0) as f32
}
fn echo_hybrid_value(analog: bool) -> f32 {
    if analog { 1.0 } else { 0.5 } // hybridValue(2) / hybridValue(1)
}
fn echo_hybrid_filter_value(hz: f64) -> f32 {
    (((hz.max(10.0) / 10.0).ln() / 2400.0f64.ln()).clamp(0.0, 1.0)) as f32
}

// Waves H-Delay (RealWorld: 1 sync (0 = its own BPM, 1 = host sync, 2 = ms), 2 BPM, 3 ms,
// 4 note, 6 mix %, 7 feedback %, 8 / 9 phase L / R, 10 mode (1 = ping-pong), 14 output dB,
// 15 / 17 lo-pass / hi-pass Hz, 19 / 20 modulation depth % / rate Hz, 21 LoFi, 23 analog
// (0 / 1 clean, >= 0.5 analog), 45 ping-pong start side) -> Echoform: a host-synced note keeps
// its note; its own BPM keeps the note at that tempo; the milliseconds are its computed time.
// The hybrid loop engine reproduces the trial's loop when no filter, modulation or LoFi is used
// (round 124), and its law 1 carries those when they are (round 190lf).
// (C++ translateWavesHDelay, rounds 119 / 124 / 129 / 135w / 190lf)
pub fn translate_waves_h_delay(state: &[u8], slot: &mut EffectSlot) -> i32 {
    let rw = foreign_state::waves_real_world_params(state);
    let (Some(sync), Some(fb)) = (waves_value(&rw, 1), waves_value(&rw, 7)) else { return 0 };
    if slot.kind != EffectKind::Echoform {
        return 0;
    }
    let v = |i: usize, fallback: f64| waves_value(&rw, i).unwrap_or(fallback);
    let flag = |i: usize, fallback: f64| if v(i, fallback) >= 0.5 { 1.0f32 } else { 0.0 };
    let p = &mut slot.params;
    // round 135w: 1 = PingPong, 2 = Stereo (2 used to read as ping-pong)
    let pp_value = v(10, 1.0);
    let ping_pong = (0.5..1.5).contains(&pp_value);
    let analog = v(23, 2.0) >= 0.5;
    p[ECHO_STYLE] = echo_style_value(ping_pong);
    p[ECHO_PAIRS] = if ping_pong { 1.0 } else { 0.0 };
    // round 129: phase L / R (1 = inverted)
    p[ECHO_PHASE_L] = flag(8, 0.0);
    p[ECHO_PHASE_R] = flag(9, 0.0);
    // round 135w: the ping-pong's start side (0 left, 1 right)
    p[ECHO_START_SIDE] = flag(45, 0.0);
    let note = v(4, 13.0).round() as i32;
    let own_tempo = waves_value(&rw, 2);
    // round 135w: H-Delay's own BPM (sync 0) keeps its note and tempo
    let own_bpm_sync = sync < 0.5 && own_tempo.is_some_and(|t| (30.0..=300.0).contains(&t));
    p[ECHO_TEMPO_SOURCE] = if own_bpm_sync { 1.0 } else { 0.0 };
    if own_bpm_sync {
        p[ECHO_OWN_BPM] = echo_bpm_value(own_tempo.unwrap());
    }
    if (own_bpm_sync || (0.5..1.5).contains(&sync)) && (0..=19).contains(&note) {
        // host tempo (or its own): the note follows that tempo
        let index = if note >= 18 { note - 12 } else { note / 3 }; // 1/64 .. 1/2, 1 bar, 2 bars
        let kind: i32 = if note >= 18 { 1 } else if note % 3 == 0 { 3 } else if note % 3 == 1 { 1 } else { 2 }; // triplet, straight, dotted
        for &side in &[ECHO_SYNC_L, ECHO_SYNC_R] {
            p[side] = ((kind as f32) + 1.5) / 4.0;
        }
        for &side in &[ECHO_NOTE_L, ECHO_NOTE_R] {
            p[side] = ((index as f32) + 0.5) / 10.0;
        }
    } else {
        // its own BPM or milliseconds: the time it computed is in the list
        let ms = v(3, 375.0).clamp(1.0, 3500.0);
        for &side in &[ECHO_SYNC_L, ECHO_SYNC_R] {
            p[side] = 0.0;
        }
        let time = echo_time_value(ms);
        for &side in &[ECHO_TIME_L, ECHO_TIME_R] {
            p[side] = time;
        }
    }
    let f = fb.max(0.0) / 100.0;
    // round 124: the hybrid engine reproduces the trial's loop exactly when the state uses no
    // filter, modulation or lo-fi; otherwise the round-190lf law-1 set below
    let hp0 = v(17, 19.0);
    let lp0 = v(15, 20100.0);
    let plain_loop = hp0 <= 19.5 && lp0 >= 20000.0 && v(19, 0.0) <= 0.0 && v(21, 0.0) < 0.5;
    p[ECHO_HYBRID] = echo_hybrid_value(analog);
    p[ECHO_FEEDBACK] = (f / 2.0).clamp(0.0, 1.0) as f32;
    p[ECHO_MIX] = (v(6, 100.0) / 100.0).clamp(0.0, 1.0) as f32;
    p[ECHO_OUTPUT] = lin_norm(v(14, 0.0), -18.0, 18.0);
    if plain_loop {
        return 9;
    }
    // round 190lf: the filters, LoFi and the modulation measured on the same loop (the LFO at
    // twice the Rate knob with the BPM / host sync and at the knob with ms)
    p[ECHO_HYBRID_LAW] = 1.0;
    p[ECHO_LOFI] = flag(21, 0.0);
    p[ECHO_HYBRID_HP] = if hp0 > 19.5 { echo_hybrid_filter_value(hp0) } else { 0.0 };
    p[ECHO_HYBRID_LP] = if lp0 < 20000.0 { echo_hybrid_filter_value(lp0) } else { 0.0 };
    let depth = v(19, 0.0).clamp(0.0, 100.0);
    p[ECHO_HYBRID_DEPTH] = (depth / 100.0) as f32;
    let rate = v(20, 0.1).clamp(0.0, 10.0) * if sync < 1.5 { 2.0 } else { 1.0 };
    p[ECHO_HYBRID_RATE] = if depth > 0.0 { (rate / 20.0) as f32 } else { 0.0 };
    10
}

// SuperTap's fitted constants (round 190jh, PluginSubstitutes.cpp): Echoform's clean line loses
// 0.3 dB, a hard pan adds 3 dB, and the feedback knob reads half its percent.
const SUPERTAP_LOSS_DB: f64 = 0.3;
const SUPERTAP_HARD_DB: f64 = 3.0;
const SUPERTAP_FEEDBACK: f64 = 1.0;
const SUPERTAP_HALF_PI: f64 = 1.5707963267948966;
const ECHO_WIDTH: usize = 12;
const ECHO_AGE: usize = 14;
const ECHO_HIGH_CUT: usize = 18;
const ECHO_MOD_DEPTH: usize = 20;
const ECHO_WOW: usize = 21;
const ECHO_FLUTTER: usize = 22;
const ECHO_MODE: usize = 27;
const ECHO_VOICING_STEREO: usize = 104;
const ECHO_LR_OFFSET: usize = 105;

fn echo_style_value_of(style: f64) -> f32 {
    ((style + 0.5) / 5.0) as f32
}
fn echo_mode_value_clean() -> f32 {
    // Mode::clean = 6 of 12 modes
    (6.5f32) / 12.0
}

// Waves SuperTap (RealWorld: 4 tempo BPM, 10 feedback on, 11 feedback %, and two taps at 33 and
// 43: +0 on, +1 gain dB, +2 pan deg, +3 delay in beats (240 / BPM seconds), +6 filter kHz,
// +8 filter on) -> Echoform's clean echo: every tap off is the dry signal; one tap is a single
// echo, two are the dual style at their times; the gain sits on the echoes' level over a dry
// path at unity (the mix knob's sine law), and the taps' filter is the loop's high cut.
// (C++ translateWavesSuperTap, round 190jh)
pub fn translate_waves_supertap(state: &[u8], slot: &mut EffectSlot) -> i32 {
    let rw = foreign_state::waves_real_world_params(state);
    if slot.kind != EffectKind::Echoform || rw.len() < 52 || waves_value(&rw, 33).is_none() || waves_value(&rw, 43).is_none() {
        return 0;
    }
    let v = |i: usize, fallback: f64| waves_value(&rw, i).unwrap_or(fallback);
    struct Tap {
        gain: f64,
        pan: f64,
        sec: f64,
        filter_khz: f64,
        filter: bool,
    }
    let bpm = v(4, 120.0).clamp(20.0, 400.0);
    let mut taps: Vec<Tap> = Vec::new();
    for base in [33usize, 43] {
        if v(base, 0.0) >= 0.5 {
            taps.push(Tap {
                gain: v(base + 1, 0.0),
                pan: v(base + 2, 0.0),
                sec: v(base + 3, 0.0) * 240.0 / bpm,
                filter_khz: v(base + 6, 20.0),
                filter: v(base + 8, 0.0) >= 0.5,
            });
        }
    }
    let p = &mut slot.params;
    p[ECHO_MODE] = echo_mode_value_clean();
    p[ECHO_SYNC_L] = 0.0;
    p[ECHO_SYNC_R] = 0.0;
    p[ECHO_AGE] = 0.0;
    p[ECHO_MOD_DEPTH] = 0.0;
    p[ECHO_WOW] = 0.0;
    p[ECHO_FLUTTER] = 0.0;
    p[ECHO_VOICING_STEREO] = 0.0;
    p[ECHO_LR_OFFSET] = 0.0;
    if taps.is_empty() {
        p[ECHO_MIX] = 0.0;
        return 1;
    }
    let mut gain = -120.0f64;
    let mut spread = 0.0f64;
    for t in &taps {
        gain = gain.max(t.gain);
        spread = spread.max((t.pan.abs() / 45.0).min(1.0));
    }
    // the echoes' level on a side: the tap's gain, +3 dB at a hard pan; the clean line loses 0.3 dB
    let echo_db = gain + SUPERTAP_LOSS_DB + SUPERTAP_HARD_DB * spread;
    let mut mix = 0.05f64;
    while 20.0 * (mix * SUPERTAP_HALF_PI).sin().log10() + 18.0 < echo_db && mix < 1.0 {
        mix += 0.01;
    }
    p[ECHO_MIX] = mix.min(1.0) as f32;
    p[ECHO_OUTPUT] = lin_norm(echo_db - 20.0 * (mix.min(1.0) * SUPERTAP_HALF_PI).sin().log10(), -18.0, 18.0);
    p[ECHO_TIME_L] = echo_time_value(taps[0].sec * 1000.0);
    if taps.len() == 1 {
        p[ECHO_STYLE] = echo_style_value_of(0.0); // single
        p[ECHO_TIME_R] = p[ECHO_TIME_L];
    } else {
        p[ECHO_STYLE] = echo_style_value_of(3.0); // dual
        p[ECHO_TIME_R] = echo_time_value(taps[1].sec * 1000.0);
        p[ECHO_WIDTH] = (0.5 + 0.5 * spread) as f32;
    }
    p[ECHO_FEEDBACK] = if v(10, 0.0) >= 0.5 {
        (SUPERTAP_FEEDBACK * v(11, 0.0) / 200.0).clamp(0.0, 1.0) as f32
    } else {
        0.0
    };
    let mut lp = 1e9f64;
    for t in &taps {
        if t.filter {
            lp = lp.min(t.filter_khz * 1000.0);
        }
    }
    if lp < 20000.0 {
        p[ECHO_HIGH_CUT] = lin_norm(lp, 200.0, 20000.0);
    }
    (taps.len() as i32) * 4 + 2
}

// Compressor's hidden Renaissance-channel indices (Effects.h): the RVox type (38), the gate
// (39..43), and the channel EQ (law 48, routing 49, four bands of code / Hz / gain / Q at 50).
const COMP_REN_LAW: usize = 20;
const COMP_RVOX_TYPE: usize = 38;
const COMP_RCH_GATE: usize = 39;
const COMP_RCH_GATE_THRESHOLD: usize = 40;
const COMP_RCH_GATE_FLOOR: usize = 41;
const COMP_RCH_GATE_RELEASE: usize = 42;
const COMP_RCH_GATE_MODE: usize = 43;
const COMP_CHANNEL_LAW: usize = 48;
const COMP_CHANNEL_ROUTING: usize = 49;
const COMP_CHANNEL_BAND0: usize = 50;

// Waves Renaissance Channel (137 RealWorld values: 20 EQ on, four EQ bands at 5 k (on, type,
// gain dB, Hz, Q), 26 EQ routing, 42 / 43 attack / release ms, 44 the RVox compressor type,
// 45 / 46 threshold / ratio, 47 make-up gain dB, 52 ARC, 57..62 the gate (on, mode, threshold
// dB, floor dB, release ms at 62)) -> Compressor on the Renaissance law: the compressor with
// its measured curve (parameters 13..17), the RVox type, the gate, and the EQ through Facet's
// Waves design law on the channel law.
// (C++ translateWavesRChannel, rounds 190mm / 190mt)
pub fn translate_waves_rchannel(state: &[u8], slot: &mut EffectSlot) -> i32 {
    let rw = foreign_state::waves_real_world_params(state);
    let (Some(threshold), Some(ratio)) = (waves_value(&rw, 45), waves_value(&rw, 46)) else { return 0 };
    if slot.kind != EffectKind::Compressor || rw.len() < 63 {
        return 0;
    }
    let v = |i: usize, fallback: f64| waves_value(&rw, i).unwrap_or(fallback);
    let attack = v(42, 16.0);
    let release = v(43, 160.0);
    let gain = v(47, 0.0);
    let p = &mut slot.params;
    p[0] = lin_norm(threshold, -60.0, 0.0);
    p[1] = lin_norm(ratio, 1.0, 20.0);
    p[2] = log_norm(attack, 0.1, 100.0);
    p[3] = log_norm(release, 10.0, 1000.0);
    p[4] = lin_norm(gain, 0.0, 24.0);
    p[5] = 0.0;
    p[6] = 1.0;
    p[7] = lin_norm(0.0, -18.0, 18.0);
    p[8] = 1.0;
    p[9] = if v(52, 0.0) >= 0.5 { 1.0 } else { 0.0 };
    p[10] = 0.0;
    p[11] = 0.0;
    p[12] = 1.0;
    // the Renaissance law's own curve / times (parameters 13..17)
    let r = ratio.clamp(0.5, 50.0);
    p[13] = 1.0;
    p[14] = (if r >= 1.0 { 0.625 * (1.0 - r.ln() / 50.0f64.ln()) } else { 0.625 + 0.375 * r.ln() / 0.5f64.ln() }) as f32;
    p[15] = lin_norm(gain, -30.0, 30.0);
    p[16] = log_norm(attack, 0.5, 500.0);
    p[17] = log_norm(release, 5.0, 5000.0);
    p[COMP_REN_LAW] = 1.0;
    // round 190mt: the "RVox" compressor type (44 = 1): the vocal compressor's curve on the same
    // law, the ratio ignored ([EXEC] ratios 0.5 / 1 / 2 / 50 and ARC give the same output)
    if v(44, 0.0) >= 0.5 {
        p[COMP_RVOX_TYPE] = 1.0;
    }
    // round 190mt: the gate (57 on, 58 1 = gate / 0 = expander, 59 threshold dB (-80 = -inf: off),
    // 60 floor dB, 62 release ms)
    if v(57, 0.0) >= 0.5 && v(59, -80.0) > -79.95 {
        p[COMP_RCH_GATE] = 1.0;
        p[COMP_RCH_GATE_THRESHOLD] = ((v(59, -80.0) + 90.0) / 108.0).clamp(0.0, 1.0) as f32;
        p[COMP_RCH_GATE_FLOOR] = ((v(60, -80.0) + 90.0) / 90.0).clamp(0.0, 1.0) as f32;
        p[COMP_RCH_GATE_RELEASE] = ((v(62, 250.0).clamp(10.0, 5000.0) / 10.0).ln() / 500.0f64.ln()).clamp(0.0, 1.0) as f32;
        p[COMP_RCH_GATE_MODE] = if v(58, 0.0) >= 0.5 { 1.0 } else { 0.0 };
    }
    // the EQ (20 on; band k at 5 k: on, type, gain, Hz, Q; 26 routing 1 = dynamics first) on
    // the Renaissance Channel law: the Renaissance EQ's own band structures through Facet's
    // Waves design law
    let mut bands = 0;
    if v(20, 1.0) >= 0.5 {
        for k in 0..4 {
            let i = 5 * k;
            if v(i, 0.0) < 0.5 {
                continue;
            }
            let ty = v(i + 1, 0.0).round() as i32;
            let code = if ty == 1 {
                if k <= 1 { FACET_WAVE_REQ_LOW_SHELF } else { FACET_WAVE_REQ_HIGH_SHELF }
            } else if ty == 2 {
                if k <= 1 { FACET_WAVE_RBJ_LOW_SHELF } else { FACET_WAVE_RBJ_HIGH_SHELF }
            } else if ty == 3 {
                if k == 0 { FACET_WAVE_REQ_HIGH_PASS } else { FACET_WAVE_REQ_LOW_PASS }
            } else {
                FACET_WAVE_REQ_BELL
            };
            let b = COMP_CHANNEL_BAND0 + 4 * k;
            p[b] = facet_wave_code_value(code);
            p[b + 1] = facet_hz_value(v(i + 3, 1000.0).clamp(10.0, 22000.0));
            p[b + 2] = facet_gain_value(v(i + 2, 0.0).clamp(-18.0, 18.0));
            p[b + 3] = facet_q_value(v(i + 4, 1.0).clamp(0.1, 10.0));
            bands += 1;
        }
        p[COMP_CHANNEL_LAW] = 1.0;
        p[COMP_CHANNEL_ROUTING] = if v(26, 0.0) >= 0.5 { 1.0 } else { 0.0 };
    }
    7 + 4 * bands
}

// The verbs' skew law and its inverse (LynxVerbs.cpp): value = lo + (hi - lo) * v^k.
fn verbs_skew_inverse(unit: f64, lo: f64, hi: f64, k: f64) -> f32 {
    (((unit - lo) / (hi - lo)).clamp(0.0, 1.0).powf(1.0 / k)) as f32
}
const ATRIUM_REVISION: usize = 23; // atrium::paramCount
const FOIL_REVISION: usize = 17; // foil::paramCount

// Foil Plate's decay law (LynxVerbs.cpp foilDecayKnots): the decay knob's measured knots
// (knob -> seconds), read by knotLaw.
const FOIL_DECAY_KNOTS: [(f64, f64); 13] = [
    (0.0, 0.5), (0.5, 3.0), (0.75, 5.9), (0.775, 6.7), (0.8, 8.0), (0.825, 9.4), (0.85, 11.3),
    (0.875, 13.1), (0.9, 15.7), (0.925, 18.4), (0.95, 21.7), (0.975, 25.8), (1.0, 30.0),
];
fn foil_decay_sec(v: f64) -> f64 {
    let v = v.clamp(FOIL_DECAY_KNOTS[0].0, FOIL_DECAY_KNOTS[FOIL_DECAY_KNOTS.len() - 1].0);
    for i in 1..FOIL_DECAY_KNOTS.len() {
        let (x1, _) = FOIL_DECAY_KNOTS[i];
        if v <= x1 || i == FOIL_DECAY_KNOTS.len() - 1 {
            let (x0, y0) = FOIL_DECAY_KNOTS[i - 1];
            let (x1, y1) = FOIL_DECAY_KNOTS[i];
            return if x1 > x0 { y0 + (y1 - y0) * (v - x0) / (x1 - x0) } else { y1 };
        }
    }
    FOIL_DECAY_KNOTS[0].1
}

// Waves Abbey Road Reverb Plates (383 RealWorld values: 324 pre-delay ms, 326 decay s,
// 336 bass cut (0..3), 378 treble dB) -> Foil Plate's measured plate voicing, 100 % wet: the
// decay knob is found by bisecting Foil's decay law onto the reference's decay time.
// (C++ translateWavesArPlates, round 190mg)
pub fn translate_waves_ar_plates(state: &[u8], slot: &mut EffectSlot) -> i32 {
    let rw = foreign_state::waves_real_world_params(state);
    if slot.kind != EffectKind::FoilPlate || rw.len() < 383 || waves_value(&rw, 326).is_none() {
        return 0;
    }
    let v = |i: usize, fallback: f64| waves_value(&rw, i).unwrap_or(fallback);
    let rt = v(326, 2.6).clamp(0.3, 20.0);
    let (mut lo, mut hi) = (0.0f64, 1.0f64);
    for _ in 0..40 {
        let mid = 0.5 * (lo + hi);
        if foil_decay_sec(mid) < rt {
            lo = mid;
        } else {
            hi = mid;
        }
    }
    let p = &mut slot.params;
    p[0] = 1.0; // mix
    p[1] = verbs_skew_inverse(v(324, 0.0).clamp(0.0, 500.0), 0.0, 500.0, 2.3219); // pre-delay
    p[2] = (0.5 * (lo + hi)) as f32; // decay
    // the reference plates are brighter than this tank above 5 kHz (impulse probes of
    // refcap182's five states: 8 / 16 kHz octaves -1 .. -5 / -2 .. -7 dB, -4 / -5 on average):
    // Foil's high shelf +5 dB at 5 kHz, then the Treble on top
    let treble = 5.0 + v(378, 0.0).clamp(-12.0, 12.0);
    p[10] = (if treble >= 0.0 { 0.5 + treble / 24.0 } else { 0.5 + treble / 9.0 }).clamp(0.0, 1.0) as f32;
    const BASS_CUT_HZ: [f64; 4] = [0.0, 80.0, 160.0, 320.0];
    let bc = v(336, 0.0).round().clamp(0.0, 3.0) as usize;
    p[13] = if bc == 0 { 0.0 } else { ((BASS_CUT_HZ[bc] / 20.0).ln() / 50.0f64.ln()) as f32 };
    p[14] = 1.0; // the measured plate voicing
    p[FOIL_REVISION] = 1.0;
    slot.mix = 1.0;
    4
}

// Waves Atlas Reverb (488 values; indices read from refcap182's states): 2 decay s,
// 17 pre-delay ms, 7 size. Atrium (the room / hall role) takes the decay and pre-delay as they
// are, 100 % wet like the reference.
// (C++ translateWavesAtlas, round 190mg)
pub fn translate_waves_atlas(state: &[u8], slot: &mut EffectSlot) -> i32 {
    let rw = foreign_state::waves_real_world_params(state);
    if slot.kind != EffectKind::Atrium || rw.len() < 18 || waves_value(&rw, 2).is_none() {
        return 0;
    }
    let v = |i: usize, fallback: f64| waves_value(&rw, i).unwrap_or(fallback);
    let p = &mut slot.params;
    p[0] = 1.0;
    p[1] = (v(17, 10.0) / 500.0).clamp(0.0, 1.0) as f32;
    p[2] = verbs_skew_inverse(v(2, 2.5).clamp(0.1, 100.0), 0.1, 100.0, 5.717);
    p[ATRIUM_REVISION] = 1.0;
    slot.mix = 1.0;
    3
}

// Reeverb 2's raw controls (Reeverb2.cpp ranges: 15 controls + the tempo-predelay and
// mid/side option bytes), packed as (raw - lo) / (hi - lo): fromParams reads them back with
// nearbyint, toParams writes them clamped.
const REEVERB2_RANGES: [(i32, i32); 17] = [
    (19, 3000), (5, 221), (0, 384), (1, 100), (0, 100), (1, 200), (5, 221), (20, 300), (25, 2000),
    (-64, 64), (0, 160), (0, 160), (0, 160), (0, 2048), (0, 2048), (0, 1), (0, 1),
];
const REEVERB2_DIRECT_LAW: usize = 17;

fn reeverb2_raw_from_params(params: &[f32]) -> [i32; 17] {
    let mut raw = [0i32; 17];
    for k in 0..17 {
        let (lo, hi) = REEVERB2_RANGES[k];
        raw[k] = lo + (params[k].clamp(0.0, 1.0) as f64 * (hi - lo) as f64).round_ties_even() as i32;
    }
    raw
}
fn reeverb2_params_from_raw(raw: &[i32; 17], params: &mut [f32]) {
    for k in 0..17 {
        let (lo, hi) = REEVERB2_RANGES[k];
        params[k] = ((raw[k].clamp(lo, hi) - lo) as f32) / ((hi - lo) as f32);
    }
}

// The Waves reverbs' fitted Reeverb 2 settings (PluginSubstitutes.cpp wavesVerbFits, round
// 190js): raw controls, the wet level at a 1.5 s decay, its decay slope in dB, and the decay
// control's scale onto the reference's decay time.
struct WavesVerbFit {
    name: &'static str,
    low_cut: i32,
    high_cut: i32,
    size: i32,
    diffusion: i32,
    high_damping: i32,
    bass_mult: i32,
    crossover: i32,
    early: i32,
    wet0: f64,
    tc_db: f64,
    decay_scale: f64,
}
const WAVES_VERB_FITS: [WavesVerbFit; 3] = [
    WavesVerbFit { name: "RVerb", low_cut: 19, high_cut: 96, size: 13, diffusion: 100, high_damping: 29, bass_mult: 233, crossover: 2000, early: 160, wet0: 0.54, tc_db: -8.25, decay_scale: 1.0 },
    WavesVerbFit { name: "H-Reverb", low_cut: 19, high_cut: 44, size: 1, diffusion: 44, high_damping: 61, bass_mult: 42, crossover: 104, early: 160, wet0: 0.60, tc_db: -7.5, decay_scale: 1.45 },
    WavesVerbFit { name: "TrueVerb", low_cut: 19, high_cut: 221, size: 9, diffusion: 100, high_damping: 126, bass_mult: 266, crossover: 2000, early: 160, wet0: 0.54, tc_db: -5.25, decay_scale: 1.0 },
];
const H_REVERB_DUCK_SHARE: f64 = 0.25;
const TRUE_VERB_EARLY: f64 = 0.36;

// Waves RVerb / H-Reverb / TrueVerb -> Reeverb 2 (round 190js, direct law round 190lf):
// RVerb: 2 decay s, 17 pre-delay ms. H-Reverb: 5 reverb time (x 1.45), 16 pre-delay ms,
// 59 ducking range dB, 249 ducking on. TrueVerb: 0 decay s, 5 distance m, 24 pre-delay ms,
// 29 direct off, 42 reverb level dB, 43 early level dB. The wet level follows the decay.
// (C++ translateWavesReverb)
pub fn translate_waves_reverb(state: &[u8], slot: &mut EffectSlot) -> i32 {
    if slot.kind != EffectKind::Reeverb2 {
        return 0;
    }
    let name = foreign_state::waves_plugin_name(state);
    let Some(fit) = WAVES_VERB_FITS.iter().find(|f| f.name == name) else { return 0 };
    let rw = foreign_state::waves_real_world_params(state);
    let rverb = name == "RVerb";
    let h_reverb = name == "H-Reverb";
    let decay_at = if rverb { 2 } else if h_reverb { 5 } else { 0 };
    let predelay_at = if rverb { 17 } else if h_reverb { 16 } else { 24 };
    let Some(decay) = waves_value(&rw, decay_at) else { return 0 };
    if decay <= 0.0 {
        return 0;
    }
    let v = |i: usize, fallback: f64| waves_value(&rw, i).unwrap_or(fallback);
    let mut s = reeverb2_raw_from_params(&slot.params);
    s[0] = fit.low_cut;
    s[1] = fit.high_cut;
    s[3] = fit.size;
    s[4] = fit.diffusion;
    s[6] = fit.high_damping;
    s[7] = fit.bass_mult;
    s[8] = fit.crossover;
    s[5] = (decay * fit.decay_scale * 10.0).round().clamp(1.0, 200.0) as i32;
    s[2] = (v(predelay_at, 0.0) * 0.384).round().clamp(0.0, 384.0) as i32;
    let mut level_db = 0.0f64;
    let mut early = 1.0f64;
    let dry = 0.0f64;
    let mut true_verb_tail = false; // round 190lf
    if h_reverb && v(249, 0.0) >= 0.5 {
        level_db += H_REVERB_DUCK_SHARE * v(59, 0.0);
    }
    if !rverb && !h_reverb {
        // TrueVerb
        level_db += v(42, 0.0);
        early = TRUE_VERB_EARLY * 10f64.powf(v(43, 0.0) / 20.0);
        if v(29, 0.0) < 0.5 {
            // round 190lf [EXEC]: the direct sound is a.x - b.Sum rho^(k-1).x[n-k] exactly (a
            // first-order low shelf), its depth growing with Distance d (m); Reeverb 2's own
            // (flat) dry stays at 0. And its tail's decay: decay control 0.54 x the knob,
            // bass x1.30, high damping 120, the wet 3 dB up to keep its energy.
            let d = v(5, 0.0).clamp(0.0, 40.0);
            slot.params[REEVERB2_DIRECT_LAW] = 1.0;
            slot.params[REEVERB2_DIRECT_LAW + 1] = (0.90024 - 0.003351 * d).max(0.0) as f32;
            slot.params[REEVERB2_DIRECT_LAW + 2] = (0.06297 + 0.002666 * d).max(0.0) as f32;
            slot.params[REEVERB2_DIRECT_LAW + 3] = (0.69484 + 0.002601 * d).clamp(0.0, 0.95) as f32;
            true_verb_tail = true;
            s[5] = (decay * 5.4).round().clamp(1.0, 200.0) as i32;
            s[6] = 120;
            s[7] = 130;
            s[8] = 2000;
        }
    } else {
        early = fit.early as f64 / 160.0;
    }
    let wet = (fit.wet0 * 10f64.powf((fit.tc_db * (decay / 1.5).log10() + level_db) / 20.0)).clamp(0.0, 1.0);
    s[12] = (wet * 160.0).round() as i32;
    if true_verb_tail {
        // +3 dB on Reeverb 2's wet level law, gain = (e^(2.3979 . raw / 256) - 1) / 10
        let g = (2.39789534 * s[12] as f64 / 256.0).exp() - 1.0;
        let g = g * 0.1 * 10f64.powf(3.0 / 20.0);
        s[12] = (256.0 * (g / 0.1 + 1.0).ln() / 2.39789534).round().clamp(0.0, 160.0) as i32;
    }
    s[11] = (early.min(1.0) * 160.0).round() as i32;
    s[10] = (dry * 160.0).round() as i32;
    reeverb2_params_from_raw(&s, &mut slot.params);
    slot.mix = 1.0; // the dry path is Reeverb's own (TrueVerb's direct sound); the slot plays the whole output
    10
}

// Facet EQ's layout (FacetEq.h facet::) and value laws, transcribed for the Waves EQ translations.
const FACET_BANDS: usize = 8;
const FACET_FIELDS_PER_BAND: usize = 5;
const FACET_OUTPUT: usize = 40;
const FACET_PUIG_LAW: usize = 129;
const FACET_WAVES_LAW: usize = 130;
const FACET_WAVES_BAND0: usize = 131;
const FACET_API560_LAW: usize = 139;
const FACET_API560_GAIN0: usize = 140;
// facet::Shape
const FACET_SHAPE_OFF: i32 = 0;
const FACET_SHAPE_BELL: i32 = 1;
const FACET_SHAPE_LOW_SHELF: i32 = 2;
const FACET_SHAPE_HIGH_SHELF: i32 = 3;
const FACET_SHAPE_LOW_CUT: i32 = 4;
const FACET_SHAPE_HIGH_CUT: i32 = 5;
// facet::WaveCode
const FACET_WAVE_LOW_SHELF1: i32 = 10;
const FACET_WAVE_HIGH_SHELF1: i32 = 11;
const FACET_WAVE_BUTTER_HIGH_PASS: i32 = 12;
const FACET_WAVE_BUTTER_LOW_PASS: i32 = 13;
const FACET_WAVE_Q10_BELL_TAN: i32 = 14;
const FACET_WAVE_Q10_PQ_BELL_X: i32 = 15;
const FACET_WAVE_REQ_BELL: i32 = 1;
const FACET_WAVE_REQ_LOW_SHELF: i32 = 4;
const FACET_WAVE_REQ_HIGH_SHELF: i32 = 5;
const FACET_WAVE_RBJ_LOW_SHELF: i32 = 6;
const FACET_WAVE_RBJ_HIGH_SHELF: i32 = 7;
const FACET_WAVE_REQ_HIGH_PASS: i32 = 8;
const FACET_WAVE_REQ_LOW_PASS: i32 = 9;

fn facet_param(band: usize, field: usize) -> usize {
    band * FACET_FIELDS_PER_BAND + field
}
fn facet_shape_value(shape: i32) -> f32 {
    shape as f32 / 8.0
}
fn facet_hz_value(hz: f64) -> f32 {
    ((hz / 10.0).ln() / 3000f64.ln()).clamp(0.0, 1.0) as f32
}
fn facet_gain_value(db: f64) -> f32 {
    (db / 60.0 + 0.5).clamp(0.0, 1.0) as f32
}
fn facet_q_value(q: f64) -> f32 {
    ((q / 0.025).ln() / 1600f64.ln()).clamp(0.0, 1.0) as f32
}
fn facet_slope_value(db_per_oct: i32) -> f32 {
    const SLOPES: [i32; 9] = [6, 12, 18, 24, 30, 36, 48, 72, 96];
    for (i, &s) in SLOPES.iter().enumerate() {
        if s >= db_per_oct {
            return i as f32 / 8.0;
        }
    }
    1.0
}
fn facet_wave_code_value(code: i32) -> f32 {
    code.clamp(0, 15) as f32 / 64.0
}
// facet::puigLawValue: 0 off, 1 the output stage, 2 + 60 Hz mains, 3 + 50 Hz mains
fn facet_puig_law_value(k: i32) -> f32 {
    k.clamp(0, 3) as f32 / 16.0
}
// facet::api560GainValue: the API-560 law's slider gains, -12 … +12 dB -> 0 … 1
fn facet_api560_gain_value(db: f64) -> f32 {
    ((db + 12.0) / 24.0).clamp(0.0, 1.0) as f32
}
fn facet_set_band(p: &mut [f32], b: usize, shape: i32, code: i32, hz: f64, db: f64, q: f64, slope: i32) {
    p[facet_param(b, 0)] = facet_shape_value(shape);
    p[facet_param(b, 1)] = facet_hz_value(hz);
    p[facet_param(b, 2)] = facet_gain_value(db);
    p[facet_param(b, 3)] = facet_q_value(q);
    p[facet_param(b, 4)] = facet_slope_value(slope);
    p[FACET_WAVES_BAND0 + b] = facet_wave_code_value(code);
}
fn facet_off_band(p: &mut [f32], b: usize) {
    p[facet_param(b, 0)] = facet_shape_value(FACET_SHAPE_OFF);
    p[FACET_WAVES_BAND0 + b] = 0.0;
}

// Waves PuigTec EQP1A: the fitted passive-EQ response tables (C++ puigtec, written by lab/gen_pt.py from the fit
// JSONs). Flat indices: 0 output dB, 1 / 2 / 3 high shelf ln Hz / dB / ln Q, 4 / 5 / 6 low shelf ln Hz / dB / ln Q.
// The Low Frequency switch's lift is [4][6]; the low shelves' value polynomials are [4][60] (10 coefficients per
// value, k * 10 + j); the high boost bell is [7 frequencies][9 boost steps][5 bandwidths][3] and the high atten
// shelf [3 selects][9 atten steps][3].
const PUIG_FLAT: [f64; 7] = [
    1.10397, 9.30656, -0.51596, -0.31540, 3.13946, -0.23818,
    -0.27100,
];
const PUIG_LIFT: [f64; 24] = [
    7.85053, 0.73400, -0.76778, 3.52671, 0.10431, 0.50302,
    8.28169, 0.61603, -0.44810, 10.20499, 0.02723, -13.32627,
    9.26000, 0.40095, -0.77403, 5.56076, 0.00027, -5.54782,
    8.51719, 0.00000, -0.35667, 3.21888, 0.00000, -0.35667,
];
// C++ puigtec::low [4, 60]
const PUIG_LOW: [f64; 240] = [
    8.00014, -6.79766, -1.68429, 3.22669, -1.17728, 1.93506,
    3.69993, -1.93228, -1.94843, 1.11373, 0.07587, -0.31187,
    0.04808, 0.90069, 3.40043, 0.84825, -2.61003, -0.00335,
    -0.80528, -0.46962, -2.25990, 9.25760, -1.86685, -0.89039,
    -15.97424, 5.08672, 8.20249, -3.52966, 0.46862, 0.89031,
    6.63507, -1.02770, 0.02860, 5.86445, -1.16706, -6.43491,
    1.12766, 3.72973, -3.15208, -0.13788, -0.11490, 1.01439,
    0.10458, -0.77594, -1.54098, 2.30340, 0.67453, -1.54184,
    0.91955, -0.48763, -2.15807, -1.58051, 6.53026, 2.58602,
    3.71307, -8.80646, -3.46532, 3.23086, 0.80332, -0.81963,
    7.50045, -3.74792, -2.52959, 6.55883, -2.60723, -0.46308,
    3.35033, 0.86082, -2.37890, -1.84215, -0.15601, 1.39068,
    -2.63432, 8.12599, 0.10679, -0.02426, -0.82502, 0.45279,
    -4.15615, -1.38468, -1.50776, 5.39858, -1.19706, -4.43841,
    -9.93930, 8.65393, 5.30401, -6.51492, 1.51081, 2.93285,
    7.65344, -6.65834, -0.36750, 6.88772, 1.74867, -8.20625,
    0.54550, 5.47329, -1.84909, -1.97455, -0.03043, -2.41729,
    -0.48343, -0.62187, 7.71715, 3.47287, -3.25981, -2.25741,
    -1.00963, 0.00690, -2.04788, -0.08078, 6.73657, 3.30623,
    -23.41788, -9.59765, 16.70714, 3.81673, -1.44752, 0.49166,
    9.17641, -6.73890, -1.75223, 5.16060, -0.42820, 0.56235,
    3.07458, -0.94781, -3.39643, 0.96371, -0.07720, 0.77401,
    -0.28254, 0.88993, 1.39332, 2.02069, -1.53365, -0.62357,
    -0.77718, -0.72097, -1.78194, 6.63896, -1.78358, 0.62736,
    -11.73817, 4.00053, 6.06802, -2.60672, -0.80517, 0.68247,
    7.69696, -0.56693, 0.72012, 4.30197, -1.07532, -6.80105,
    1.25639, 3.74140, -2.96514, 0.55951, -0.17023, 0.89294,
    0.31490, -0.44700, -1.19819, 2.12810, 0.49175, -1.54871,
    0.36789, -0.32257, -2.98668, 0.03450, 8.31758, -0.19396,
    1.72816, -9.72527, -1.50371, 3.11790, -0.41651, 1.64128,
    9.01700, -3.99792, -1.28852, 6.96979, -4.22994, -1.39493,
    4.75079, 0.37028, -4.08262, 0.01854, -0.09072, 0.81618,
    0.90335, -0.03691, 1.38312, 0.78798, -1.53800, -0.25202,
    -0.46223, -0.44441, -2.27627, 8.55301, -1.45041, -0.88424,
    -14.42499, 4.81284, 7.31602, -3.20624, -0.30844, 1.13190,
    7.52895, -2.86206, 4.61618, 7.64424, 0.66247, -12.60871,
    0.39597, 6.44227, -3.13439, -1.22996, -0.19227, 2.10877,
    0.43704, -1.73351, -2.14155, 1.92361, 0.87348, -1.45608,
    0.48420, 0.16835, -2.74427, 0.88416, 5.12566, -1.33730,
    0.36350, -3.32851, -0.40060, -0.30538, -0.83364, 2.51813,
];
// C++ puigtec::bell [7, 9, 5, 3]
const PUIG_BELL: [f64; 945] = [
    8.06284, 0.00000, 1.76712, 8.06375, 0.00000, 1.10582,
    8.06601, 0.00000, 0.66404, 8.06869, 0.00000, 0.37752,
    8.07195, 0.00000, 0.15848, 8.06284, 0.51018, 1.76712,
    8.06375, 0.26378, 1.10582, 8.06601, 0.17016, 0.66404,
    8.06869, 0.12819, 0.37752, 8.07195, 0.10329, 0.15848,
    8.06548, 1.74992, 0.69456, 8.06795, 1.32418, 0.41174,
    8.07148, 1.03683, 0.16285, 8.07524, 0.86384, -0.02418,
    8.07966, 0.74272, -0.17970, 8.06922, 3.14198, 0.26468,
    8.07255, 2.59377, 0.06753, 8.07695, 2.16457, -0.11907,
    8.08161, 1.87833, -0.26595, 8.08621, 1.66383, -0.39187,
    8.07231, 4.60344, 0.04230, 8.07612, 3.93200, -0.12236,
    8.08095, 3.37427, -0.28228, 8.08569, 2.98506, -0.41054,
    8.09061, 2.68389, -0.52208, 8.07463, 6.56358, -0.10022,
    8.07870, 5.70733, -0.24976, 8.08350, 4.97577, -0.39564,
    8.08835, 4.45380, -0.51346, 8.09322, 4.04155, -0.61659,
    8.07524, 9.19309, -0.15665, 8.07930, 8.03254, -0.30621,
    8.08421, 7.04022, -0.45062, 8.08895, 6.32932, -0.56630,
    8.09369, 5.76605, -0.66705, 8.07378, 12.94488, -0.10916,
    8.07770, 11.19422, -0.28064, 8.08255, 9.75011, -0.43925,
    8.08714, 8.73883, -0.56262, 8.09177, 7.94751, -0.66853,
    8.07024, 19.45147, 0.12762, 8.07408, 16.05663, -0.13013,
    8.07871, 13.60615, -0.33810, 8.08322, 12.01448, -0.48788,
    8.08768, 10.82218, -0.61057, 8.35793, 0.00000, 1.47755,
    8.36068, 0.00000, 0.81310, 8.36704, 0.00000, 0.36699,
    8.37471, 0.00000, 0.07548, 8.38343, 0.00000, -0.14806,
    8.35793, 0.50937, 1.47755, 8.36068, 0.26355, 0.81310,
    8.36704, 0.16987, 0.36699, 8.37471, 0.12795, 0.07548,
    8.38343, 0.10307, -0.14806, 8.36573, 1.74723, 0.39791,
    8.37266, 1.32137, 0.11038, 8.38196, 1.03451, -0.14310,
    8.39138, 0.86249, -0.33296, 8.40056, 0.74212, -0.49016,
    8.37605, 3.13511, -0.03822, 8.38443, 2.58850, -0.23875,
    8.39427, 2.16187, -0.42764, 8.40326, 1.87769, -0.57573,
    8.41144, 1.66474, -0.70208, 8.38321, 4.59509, -0.26285,
    8.39164, 3.92701, -0.42954, 8.40113, 3.37301, -0.59045,
    8.40935, 2.98711, -0.71887, 8.41664, 2.68826, -0.82997,
    8.38735, 6.55499, -0.40524, 8.39544, 5.70423, -0.55572,
    8.40431, 4.97799, -0.70217, 8.41190, 4.45956, -0.81978,
    8.41846, 4.05045, -0.92203, 8.38726, 9.18283, -0.46020,
    8.39506, 8.03051, -0.61029, 8.40352, 7.04481, -0.75498,
    8.41073, 6.33929, -0.87020, 8.41714, 5.77972, -0.97040,
    8.38276, 12.92891, -0.41057, 8.39047, 11.18951, -0.58262,
    8.39892, 9.75569, -0.74122, 8.40612, 8.75089, -0.86453,
    8.41270, 7.96448, -0.96995, 8.37396, 19.41900, -0.17147,
    8.38184, 16.04043, -0.42990, 8.39061, 13.60547, -0.63801,
    8.39818, 12.02421, -0.78776, 8.40515, 10.83911, -0.91030,
    8.56937, 0.00000, 1.87985, 8.57102, 0.00000, 1.22058,
    8.57541, 0.00000, 0.77765, 8.58074, 0.00000, 0.48917,
    8.58718, 0.00000, 0.26828, 8.56937, 0.50443, 1.87985,
    8.57102, 0.26143, 1.22058, 8.57541, 0.16890, 0.77765,
    8.58074, 0.12742, 0.48917, 8.58718, 0.10274, 0.26828,
    8.57452, 1.73728, 0.80835, 8.57937, 1.31592, 0.52445,
    8.58605, 1.03117, 0.27346, 8.59322, 0.85962, 0.08485,
    8.60063, 0.73984, -0.07083, 8.58177, 3.12369, 0.37653,
    8.58792, 2.58021, 0.17794, 8.59583, 2.15500, -0.00965,
    8.60328, 1.87189, -0.15663, 8.61067, 1.65954, -0.28240,
    8.58722, 4.58063, 0.15342, 8.59390, 3.91498, -0.01203,
    8.60193, 3.36256, -0.17232, 8.60935, 2.97778, -0.29993,
    8.61615, 2.67970, -0.41070, 8.59075, 6.53462, 0.01101,
    8.59738, 5.68675, -0.13858, 8.60518, 4.96271, -0.28424,
    8.61230, 4.44575, -0.40128, 8.61883, 4.03747, -0.50339,
    8.59096, 9.15404, -0.04462, 8.59750, 8.00632, -0.19387,
    8.60501, 7.02393, -0.33757, 8.61182, 6.32031, -0.45235,
    8.61808, 5.76266, -0.55197, 8.58778, 12.88730, 0.00374,
    8.59411, 11.15473, -0.16727, 8.60143, 9.72647, -0.32504,
    8.60804, 8.72519, -0.44761, 8.61431, 7.94175, -0.55236,
    8.58103, 19.34654, 0.24061, 8.58741, 15.98725, -0.01641,
    8.59461, 13.56290, -0.22335, 8.60124, 11.98827, -0.37224,
    8.60760, 10.80834, -0.49387, 9.01792, 0.00000, 1.63586,
    9.02441, 0.00000, 0.99390, 9.03829, 0.00000, 0.55144,
    9.05328, 0.00000, 0.26400, 9.06771, 0.00000, 0.04566,
    9.01792, 0.48873, 1.63586, 9.02441, 0.25885, 0.99390,
    9.03829, 0.16786, 0.55144, 9.05328, 0.12690, 0.26400,
    9.06771, 0.10251, 0.04566, 9.03515, 1.72718, 0.58348,
    9.04911, 1.31062, 0.29929, 9.06508, 1.02944, 0.05154,
    9.07858, 0.85952, -0.13285, 9.08990, 0.74026, -0.28522,
    9.05398, 3.11664, 0.15515, 9.06734, 2.57951, -0.03997,
    9.08096, 2.15760, -0.22369, 9.09174, 1.87476, -0.36770,
    9.10038, 1.66147, -0.49205, 9.06396, 4.58121, -0.06230,
    9.07587, 3.92132, -0.22420, 9.08771, 3.37016, -0.38124,
    9.09695, 2.98364, -0.50773, 9.10453, 2.68256, -0.61844,
    9.06795, 6.54615, -0.19922, 9.07885, 5.70224, -0.34596,
    9.08966, 4.97669, -0.48985, 9.09818, 4.45573, -0.60673,
    9.10532, 4.04233, -0.70985, 9.06547, 9.17556, -0.25119,
    9.07613, 8.03176, -0.39812, 9.08691, 7.04702, -0.54084,
    9.09548, 6.33741, -0.65594, 9.10273, 5.77232, -0.75701,
    9.05692, 12.90965, -0.20107, 9.06803, 11.18963, -0.36962,
    9.07942, 9.76117, -0.52619, 9.08873, 8.75414, -0.64904,
    9.09667, 7.96222, -0.75496, 9.04189, 19.33350, 0.03459,
    9.05393, 16.01324, -0.21872, 9.06662, 13.60681, -0.42326,
    9.07712, 12.03187, -0.57150, 9.08629, 10.84543, -0.69371,
    9.24312, 0.00000, 1.44305, 9.26039, 0.00000, 0.77578,
    9.28640, 0.00000, 0.33865, 9.30789, 0.00000, 0.05833,
    9.32526, 0.00000, -0.15883, 9.24312, 0.49871, 1.44305,
    9.26039, 0.25908, 0.77578, 9.28640, 0.16803, 0.33865,
    9.30789, 0.12695, 0.05833, 9.32526, 0.10227, -0.15883,
    9.28032, 1.72913, 0.37069, 9.30118, 1.31276, 0.09408,
    9.32084, 1.02862, -0.15151, 9.33506, 0.85619, -0.33897,
    9.34612, 0.73512, -0.49850, 9.30559, 3.12377, -0.04639,
    9.32140, 2.57909, -0.24159, 9.33613, 2.14925, -0.43048,
    9.34698, 1.86219, -0.58263, 9.35592, 1.64723, -0.71574,
    9.31572, 4.58790, -0.26161, 9.32926, 3.91437, -0.42803,
    9.34202, 3.35288, -0.59328, 9.35198, 2.96159, -0.72873,
    9.36011, 2.65962, -0.84820, 9.31842, 6.55304, -0.39857,
    9.33112, 5.69081, -0.55140, 9.34354, 4.95121, -0.70462,
    9.35318, 4.42427, -0.83067, 9.36147, 4.01014, -0.94252,
    9.31393, 9.19417, -0.44871, 9.32694, 8.02529, -0.60173,
    9.33981, 7.02009, -0.75359, 9.35025, 6.29996, -0.87816,
    9.35903, 5.73124, -0.98840, 9.30164, 12.96033, -0.39466,
    9.31603, 11.20800, -0.56785, 9.33035, 9.74836, -0.73254,
    9.34187, 8.72106, -0.86427, 9.35189, 7.91817, -0.97969,
    9.27956, 19.42857, -0.15606, 9.29679, 16.08149, -0.41096,
    9.31361, 13.63552, -0.62050, 9.32719, 12.02694, -0.77608,
    9.33900, 10.81497, -0.90712, 9.43517, 0.00000, 1.65153,
    9.45255, 0.00000, 0.98831, 9.47886, 0.00000, 0.56195,
    9.50147, 0.00000, 0.28821, 9.52022, 0.00000, 0.07443,
    9.43517, 0.49716, 1.65153, 9.45255, 0.25669, 0.98831,
    9.47886, 0.16677, 0.56195, 9.50147, 0.12579, 0.28821,
    9.52022, 0.10127, 0.07443, 9.47268, 1.71765, 0.59243,
    9.49400, 1.30393, 0.32444, 9.51499, 1.01981, 0.08311,
    9.53161, 0.84727, -0.10399, 9.54608, 0.72643, -0.26583,
    9.49811, 3.10721, 0.18781, 9.51559, 2.56046, -0.00533,
    9.53295, 2.12936, -0.19445, 9.54746, 1.84207, -0.34975,
    9.56032, 1.62784, -0.48803, 9.50882, 4.56456, -0.02339,
    9.52452, 3.88735, -0.18949, 9.54089, 3.32296, -0.35764,
    9.55480, 2.93144, -0.49794, 9.56704, 2.63078, -0.62373,
    9.51153, 6.52614, -0.15764, 9.52670, 5.65671, -0.31150,
    9.54293, 4.91236, -0.46848, 9.55677, 4.38428, -0.60015,
    9.56922, 3.97141, -0.71859, 9.50587, 9.17161, -0.20534,
    9.52118, 7.99142, -0.35922, 9.53764, 6.97669, -0.51456,
    9.55208, 6.25252, -0.64434, 9.56532, 5.68350, -0.76129,
    9.49211, 12.95565, -0.14997, 9.50776, 11.18692, -0.32235,
    9.52488, 9.71030, -0.48896, 9.54009, 8.67281, -0.62487,
    9.55436, 7.86452, -0.74614, 9.46954, 19.44994, 0.08682,
    9.48672, 16.09205, -0.16445, 9.50454, 13.62240, -0.37305,
    9.52036, 11.99456, -0.53013, 9.53546, 10.76801, -0.66485,
    9.69549, 0.00000, 2.13702, 9.70038, 0.00000, 1.65360,
    9.71217, 0.00000, 1.30341, 9.72591, 0.00000, 1.07466,
    9.73788, 0.00000, 0.89795, 9.69549, 0.35172, 2.13702,
    9.70038, 0.22663, 1.65360, 9.71217, 0.15674, 1.30341,
    9.72591, 0.12138, 1.07466, 9.73788, 0.09909, 0.89795,
    9.70883, 1.60929, 1.32712, 9.72086, 1.25449, 1.10269,
    9.73463, 0.99713, 0.90174, 9.74673, 0.83485, 0.74575,
    9.75803, 0.71708, 0.61065, 9.72376, 3.02082, 0.98590,
    9.73492, 2.51824, 0.82596, 9.74750, 2.10601, 0.66726,
    9.75910, 1.82358, 0.53701, 9.77111, 1.60854, 0.42025,
    9.73043, 4.49511, 0.80680, 9.74081, 3.85125, 0.66785,
    9.75292, 3.29979, 0.52709, 9.76453, 2.90773, 0.40894,
    9.77679, 2.60081, 0.30158, 9.73164, 6.46450, 0.68991,
    9.74138, 5.62940, 0.56163, 9.75315, 4.89294, 0.42983,
    9.76473, 4.35993, 0.31885, 9.77682, 3.93538, 0.21730,
    9.72748, 9.10039, 0.64507, 9.73666, 7.96686, 0.51604,
    9.74766, 6.96707, 0.38558, 9.75864, 6.23816, 0.27650,
    9.77038, 5.65404, 0.17712, 9.71915, 12.78996, 0.68537,
    9.72769, 11.13760, 0.54175, 9.73761, 9.70857, 0.40183,
    9.74759, 8.67775, 0.28734, 9.75830, 7.85813, 0.18500,
    9.70657, 18.73596, 0.87020, 9.71566, 15.84539, 0.66755,
    9.72509, 13.56982, 0.49439, 9.73376, 12.00094, 0.36170,
    9.74282, 10.78840, 0.24809,
];
// C++ puigtec::atten [3, 9, 3]
const PUIG_ATTEN: [f64; 81] = [
    8.16761, 0.00000, -0.73632, 8.16761, -0.40523, -0.73632,
    7.61471, -1.62499, -0.73330, 7.44466, -2.45418, -0.73647,
    7.26957, -4.13150, -0.74720, 7.19536, -6.23020, -0.76751,
    7.21352, -9.38653, -0.81143, 7.37035, -14.28376, -0.91119,
    7.70641, -21.45157, -1.12154, 8.86751, 0.00000, -0.76864,
    8.86751, -0.40198, -0.76864, 8.32292, -1.61790, -0.74155,
    8.15485, -2.44532, -0.74118, 7.98134, -4.11776, -0.74923,
    7.90758, -6.20713, -0.76838, 7.92500, -9.33972, -0.81175,
    8.07773, -14.15854, -0.91044, 8.39396, -20.97743, -1.11005,
    9.55020, 0.00000, -0.98818, 9.55020, -0.40983, -0.98818,
    8.99679, -1.59913, -0.77849, 8.83158, -2.41794, -0.76403,
    8.66112, -4.07439, -0.76218, 8.58775, -6.13658, -0.77697,
    8.60251, -9.20324, -0.81714, 8.74249, -13.80509, -0.90838,
    8.99632, -19.62936, -1.06475,
];

fn puig_knob_axis(v: f64, i: &mut usize) -> f64 {
    let x = v.clamp(0.0, 11.0) / 1.375;
    *i = (x as usize).min(7);
    x - *i as f64
}

// Waves PuigTec EQP1A (RealWorld 0 output gain dB, 6 high boost, 7 bandwidth, 8 high frequency (1 … 7 = 3, 4, 5, 8,
// 10, 12, 16 kHz), 9 low atten, 10 atten select (1 … 3 = 5, 10, 20 kHz), 11 low frequency (1 … 4 = 20, 30, 60, 100 Hz),
// 12 low boost, 14 high atten, 15 in (1) / out, 16 mains) -> Facet EQ's eight bands: the reference's flat response and
// the Low Frequency lift on bands 4 … 7, the low boost / atten shelves on 0 / 1 (cubic value polynomials of both
// knobs), the high boost bell on 2 and the high atten shelf on 3, interpolated over the fit grids. (C++ translateWavesPuigTec)
pub fn translate_waves_puigtec(state: &[u8], slot: &mut EffectSlot) -> i32 {
    let rw = foreign_state::waves_real_world_params(state);
    if slot.kind != EffectKind::FacetEq || rw.len() < 16 || waves_value(&rw, 12).is_none() || waves_value(&rw, 6).is_none() {
        return 0;
    }
    let v = |i: usize, fallback: f64| waves_value(&rw, i).unwrap_or(fallback);
    let set_band = |p: &mut [f32], b: usize, shape: i32, hz: f64, db: f64, q: f64, slope: i32| {
        p[facet_param(b, 0)] = facet_shape_value(shape);
        p[facet_param(b, 1)] = facet_hz_value(hz);
        p[facet_param(b, 2)] = facet_gain_value(db);
        p[facet_param(b, 3)] = facet_q_value(q);
        p[facet_param(b, 4)] = facet_slope_value(slope);
    };
    let lf = (v(11, 4.0).round() as i64).clamp(1, 4) as usize - 1;
    slot.params[FACET_OUTPUT] = ((PUIG_FLAT[0] + v(0, 0.0).clamp(-18.0, 18.0)) / 48.0 + 0.5).clamp(0.0, 1.0) as f32;
    set_band(&mut slot.params, 4, FACET_SHAPE_HIGH_SHELF, PUIG_FLAT[1].exp(), PUIG_FLAT[2], PUIG_FLAT[3].exp(), 12);
    set_band(&mut slot.params, 5, FACET_SHAPE_LOW_SHELF, PUIG_FLAT[4].exp(), PUIG_FLAT[5], PUIG_FLAT[6].exp(), 12);
    set_band(&mut slot.params, 6, FACET_SHAPE_HIGH_SHELF, PUIG_LIFT[lf * 6].exp(), PUIG_LIFT[lf * 6 + 1], PUIG_LIFT[lf * 6 + 2].exp(), 12);
    set_band(&mut slot.params, 7, FACET_SHAPE_LOW_SHELF, PUIG_LIFT[lf * 6 + 3].exp(), PUIG_LIFT[lf * 6 + 4], PUIG_LIFT[lf * 6 + 5].exp(), 12);
    let mains = (v(16, 0.0).round() as i64).clamp(0, 2);
    slot.params[FACET_PUIG_LAW] = facet_puig_law_value(if mains == 1 { 2 } else if mains == 2 { 3 } else { 1 });
    if v(15, 1.0) < 0.5 {
        return 8; // the In switch off: the curves out, the reference's flat response stays
    }

    // low section: two shelves, each value a cubic polynomial of u = boost / 11, w = atten / 11
    let boost = v(12, 0.0).clamp(0.0, 11.0);
    let atten = v(9, 0.0).clamp(0.0, 11.0);
    let u = boost / 11.0;
    let w = atten / 11.0;
    let t = [1.0, u, w, u * w, u * u, w * w, u * u * u, w * w * w, u * u * w, u * w * w];
    let poly = |k: usize| {
        let mut s = 0.0;
        for j in 0..10 {
            s += PUIG_LOW[lf * 60 + k * 10 + j] * t[j];
        }
        s
    };
    if boost > 0.0 {
        set_band(&mut slot.params, 0, FACET_SHAPE_LOW_SHELF, poly(0).exp(), 30.0 * u * poly(1), poly(2).exp(), 12);
    }
    if atten > 0.0 {
        set_band(&mut slot.params, 1, FACET_SHAPE_LOW_SHELF, poly(3).exp(), -30.0 * w * poly(4), poly(5).exp(), 12);
    }

    // high boost: a bell over the boost x bandwidth grid of its frequency (bilinear)
    let hb = v(6, 0.0).clamp(0.0, 11.0);
    if hb > 0.0 {
        let hf = (v(8, 1.0).round() as i64).clamp(1, 7) as usize - 1;
        let mut i = 0;
        let fi = puig_knob_axis(hb, &mut i);
        let bwx = v(7, 0.0).clamp(0.0, 11.0) / 2.75;
        let j = (bwx as usize).min(3);
        let fj = bwx - j as f64;
        let bi = |ii: usize, jj: usize, k: usize| PUIG_BELL[((hf * 9 + ii) * 5 + jj) * 3 + k];
        let mut z = [0.0; 3];
        for k in 0..3 {
            z[k] = (bi(i, j, k) * (1.0 - fj) + bi(i, j + 1, k) * fj) * (1.0 - fi)
                + (bi(i + 1, j, k) * (1.0 - fj) + bi(i + 1, j + 1, k) * fj) * fi;
        }
        set_band(&mut slot.params, 2, FACET_SHAPE_BELL, z[0].exp(), z[1], z[2].exp(), 12);
    }

    // high atten: a 12 dB/oct high shelf over the atten grid of its selected frequency
    let ha = v(14, 0.0).clamp(0.0, 11.0);
    if ha > 0.0 {
        let asel = (v(10, 3.0).round() as i64).clamp(1, 3) as usize - 1;
        let mut i = 0;
        let fi = puig_knob_axis(ha, &mut i);
        let mut z = [0.0; 3];
        for k in 0..3 {
            z[k] = PUIG_ATTEN[(asel * 9 + i) * 3 + k] * (1.0 - fi) + PUIG_ATTEN[(asel * 9 + i + 1) * 3 + k] * fi;
        }
        set_band(&mut slot.params, 3, FACET_SHAPE_HIGH_SHELF, z[0].exp(), z[1], z[2].exp(), 12);
    }
    8
}

// API-560: the ten graphic sliders' fitted Facet bells (C++ wavesApiEq::api560, from core/WavesApiEq.h).
// Gain positions: -12 -9 -6 -3 -1.5 +1.5 +3 +6 +9 +12 dB; [band 31 Hz … 16 kHz][gain position] =
// shape (0 none, 1 bell, 2 low shelf, 3 high shelf, 4 low shelf 6, 5 high shelf 6), Hz, dB, Q.
const GAINS_560: [f32; 10] = [-12.0, -9.0, -6.0, -3.0, -1.5, 1.5, 3.0, 6.0, 9.0, 12.0];
const API_560_RAW: [[[f32; 4]; 10]; 10] = [
  [ [ 1.0, 28.96075, -12.53467, 1.060176 ], [ 1.0, 25.35051, -4.551669, 0.4564107 ], [ 1.0, 10.0, -2.356883, 0.1402903 ], [ 1.0, 10.0, -1.002416, 0.1235724 ], [ 1.0, 10.0, -0.4830792, 0.1199844 ], [ 1.0, 10.0, 0.4830771, 0.1199864 ], [ 1.0, 10.0, 1.002434, 0.1235857 ], [ 1.0, 10.0, 2.356877, 0.1402903 ], [ 1.0, 25.35088, 4.551662, 0.45642 ], [ 1.0, 28.96073, 12.53467, 1.060179 ] ],
  [ [ 1.0, 55.61325, -12.27759, 1.017054 ], [ 1.0, 48.29304, -4.59121, 0.4760312 ], [ 1.0, 42.48866, -2.276946, 0.3256549 ], [ 1.0, 35.97331, -0.9913871, 0.2441257 ], [ 1.0, 33.6905, -0.4806357, 0.2223019 ], [ 1.0, 33.69829, 0.4805918, 0.2224022 ], [ 1.0, 35.97539, 0.9913488, 0.2441677 ], [ 1.0, 42.48868, 2.276928, 0.3256664 ], [ 1.0, 48.29273, 4.591193, 0.4760394 ], [ 1.0, 55.6129, 12.27758, 1.017066 ] ],
  [ [ 1.0, 128.9521, -12.13193, 0.8634641 ], [ 1.0, 119.7032, -4.186509, 0.3742776 ], [ 1.0, 115.6423, -2.039482, 0.2706759 ], [ 1.0, 113.2416, -0.8784447, 0.2306319 ], [ 1.0, 112.6391, -0.4245173, 0.2221615 ], [ 1.0, 112.632, 0.4244759, 0.222205 ], [ 1.0, 113.2365, 0.8784038, 0.2306599 ], [ 1.0, 115.636, 2.039442, 0.2706991 ], [ 1.0, 119.696, 4.186466, 0.3743067 ], [ 1.0, 128.946, 12.13189, 0.8635133 ] ],
  [ [ 1.0, 240.2518, -12.16512, 1.071113 ], [ 1.0, 221.789, -4.1915, 0.4599916 ], [ 1.0, 212.8875, -2.045782, 0.3347889 ], [ 1.0, 208.6082, -0.8827468, 0.2883351 ], [ 1.0, 207.768, -0.4268, 0.2788438 ], [ 1.0, 207.7578, 0.4267609, 0.2789068 ], [ 1.0, 208.5935, 0.882705, 0.2883793 ], [ 1.0, 212.8639, 2.045742, 0.3348398 ], [ 1.0, 221.7601, 4.191462, 0.4600622 ], [ 1.0, 240.2261, 12.16508, 1.071239 ] ],
  [ [ 1.0, 494.5971, -11.95809, 1.011683 ], [ 1.0, 488.0927, -4.076524, 0.4377888 ], [ 1.0, 484.6942, -1.974816, 0.3171129 ], [ 1.0, 483.075, -0.8485786, 0.2719348 ], [ 1.0, 482.6077, -0.4098839, 0.2624777 ], [ 1.0, 482.525, 0.409845, 0.262587 ], [ 1.0, 482.9104, 0.8485395, 0.2720569 ], [ 1.0, 484.4086, 1.974778, 0.3173151 ], [ 1.0, 487.766, 4.076484, 0.4380918 ], [ 1.0, 494.3525, 11.95806, 1.012193 ] ],
  [ [ 1.0, 964.8073, -12.48017, 0.9179904 ], [ 1.0, 939.6093, -4.212293, 0.3972641 ], [ 1.0, 927.0069, -2.031893, 0.2870024 ], [ 1.0, 920.1621, -0.8713261, 0.2454733 ], [ 1.0, 918.3705, -0.4206779, 0.2368394 ], [ 1.0, 917.7186, 0.4206342, 0.2370587 ], [ 1.0, 918.865, 0.8712692, 0.2458349 ], [ 1.0, 924.6714, 2.031787, 0.287717 ], [ 1.0, 936.7998, 4.212151, 0.3984347 ], [ 1.0, 962.4797, 12.48019, 0.9201904 ] ],
  [ [ 1.0, 2088.806, -12.41601, 0.9487497 ], [ 1.0, 2200.08, -4.236111, 0.4102241 ], [ 1.0, 2251.197, -2.058285, 0.2986859 ], [ 1.0, 2273.31, -0.8859492, 0.2571459 ], [ 1.0, 2276.921, -0.4280907, 0.2486007 ], [ 1.0, 2271.453, 0.4279811, 0.2491431 ], [ 1.0, 2262.357, 0.88563, 0.2581962 ], [ 1.0, 2229.98, 2.057147, 0.3010847 ], [ 1.0, 2172.749, 4.234101, 0.4147486 ], [ 1.0, 2068.045, 12.4174, 0.9578458 ] ],
  [ [ 1.0, 4213.247, -12.26459, 1.02942 ], [ 1.0, 4380.496, -4.210642, 0.4491436 ], [ 1.0, 4447.066, -2.049642, 0.3303605 ], [ 1.0, 4471.4, -0.8826066, 0.2860473 ], [ 1.0, 4473.492, -0.4265129, 0.2769392 ], [ 1.0, 4458.897, 0.4264595, 0.2777408 ], [ 1.0, 4441.113, 0.8824953, 0.2876613 ], [ 1.0, 4379.093, 2.048876, 0.3343765 ], [ 1.0, 4265.819, 4.207802, 0.4583815 ], [ 1.0, 4089.943, 12.29247, 1.05737 ] ],
  [ [ 1.0, 9603.731, -12.28373, 0.9815098 ], [ 1.0, 10569.3, -4.598735, 0.4691592 ], [ 1.0, 11658.64, -2.268105, 0.3242722 ], [ 1.0, 12982.99, -0.9839903, 0.2548806 ], [ 1.0, 13501.0, -0.4766497, 0.2377778 ], [ 1.0, 13441.25, 0.4767335, 0.2395855 ], [ 1.0, 12867.85, 0.9847845, 0.25882 ], [ 1.0, 11417.41, 2.279395, 0.3360043 ], [ 1.0, 10115.89, 4.673318, 0.4962644 ], [ 1.0, 8742.149, 12.92425, 1.086031 ] ],
  [ [ 1.0, 21111.28, -11.77906, 0.8340869 ], [ 1.0, 23217.25, -4.944459, 0.3609424 ], [ 1.0, 27072.48, -2.532193, 0.2448156 ], [ 1.0, 30000.0, -1.109065, 0.2063752 ], [ 1.0, 30000.0, -0.5337026, 0.2006705 ], [ 1.0, 30000.0, 0.5330812, 0.1987937 ], [ 1.0, 30000.0, 1.106196, 0.2021341 ], [ 1.0, 27339.3, 2.531425, 0.2350742 ], [ 1.0, 23017.1, 4.93407, 0.3858223 ], [ 1.0, 16031.72, 13.60641, 2.03617 ] ] ];
// API-560 (23 RealWorld values: 1 … 10 the ten bands' gains dB, in the order 31, 63, 125, 250, 500 Hz, 1, 2, 4, 8, 16 kHz
// interleaved by the C++ order table): each band's fitted bell is interpolated between the probed gains (frequency and Q
// in log), scaled below ±1.5 dB. Facet has eight bands: the eight largest gains are kept. Its hidden API-560 law
// (facet::api560LawParam) plays the ten sliders; the bands stay for the editor's curve. (C++ translateWavesApi560, round 190mm / 190mt)
pub fn translate_waves_api560(state: &[u8], slot: &mut EffectSlot) -> i32 {
    let rw = foreign_state::waves_real_world_params(state);
    if slot.kind != EffectKind::FacetEq || rw.len() < 11 || waves_value(&rw, 1).is_none() || waves_value(&rw, 10).is_none() {
        return 0;
    }
    // RealWorld 1 … 10 -> the band index (C++ order)
    const ORDER: [usize; 10] = [1, 3, 5, 7, 9, 0, 2, 4, 6, 8];
    let mut on: Vec<(f64, usize)> = Vec::new();
    let mut gain = [0.0f64; 10];
    for i in 0..10 {
        let g = waves_value(&rw, 1 + i).unwrap_or(0.0).clamp(-12.0, 12.0);
        gain[ORDER[i]] = g;
        if g.abs() > 0.05 {
            on.push((g.abs(), ORDER[i]));
        }
    }
    // stable, largest first (C++ std::stable_sort)
    on.sort_by(|a, b| b.0.partial_cmp(&a.0).unwrap_or(std::cmp::Ordering::Equal));
    on.truncate(FACET_BANDS);
    for b in 0..FACET_BANDS {
        slot.params[facet_param(b, 0)] = facet_shape_value(FACET_SHAPE_OFF);
    }
    for (b, &(_, k)) in on.iter().enumerate() {
        let g = gain[k];
        let (shape, hz, db, q);
        if g.abs() <= 1.5 {
            let row = API_560_RAW[k][if g < 0.0 { 4 } else { 5 }];
            shape = row[0] as i32;
            hz = row[1] as f64;
            db = row[2] as f64 * g.abs() / 1.5;
            q = row[3] as f64;
        } else {
            let mut i = 0;
            while i < 8 && (GAINS_560[i + 1] as f64) < g {
                i += 1;
            }
            let lo = API_560_RAW[k][i];
            let hi = API_560_RAW[k][i + 1];
            let t = ((g - GAINS_560[i] as f64) / (GAINS_560[i + 1] as f64 - GAINS_560[i] as f64)).clamp(0.0, 1.0);
            shape = 1;
            hz = ((lo[1] as f64).ln() * (1.0 - t) + (hi[1] as f64).ln() * t).exp();
            db = lo[2] as f64 * (1.0 - t) + hi[2] as f64 * t;
            q = ((lo[3] as f64).ln() * (1.0 - t) + (hi[3] as f64).ln() * t).exp();
        }
        // wavesApi::put: the C++ shapes { off, bell, lowShelf, highShelf, lowShelf, highShelf }
        const SHAPES: [i32; 6] = [0, 1, 2, 3, 2, 3];
        let kk = shape.clamp(0, 5) as usize;
        slot.params[facet_param(b, 0)] = facet_shape_value(SHAPES[kk]);
        slot.params[facet_param(b, 1)] = facet_hz_value(hz);
        slot.params[facet_param(b, 2)] = facet_gain_value(db);
        slot.params[facet_param(b, 3)] = facet_q_value(q);
        slot.params[facet_param(b, 4)] = facet_slope_value(if kk >= 4 { 6 } else { 12 });
    }
    slot.params[FACET_API560_LAW] = 1.0;
    for k in 0..10 {
        slot.params[FACET_API560_GAIN0 + k] = facet_api560_gain_value(gain[k]);
    }
    1 + on.len() as i32
}

// Waves Q10 (122 RealWorld values: band k at 5 k: in, type (0 bell, 1 low shelf, 2 high shelf, 3 low pass,
// 4 high pass, 5 PQ bell), gain dB, frequency Hz, Q; 100 / 102 input / output gain) -> Facet EQ's eight
// bands, the eight with the largest effect kept (cuts first, then by |gain|), on the Waves design law.
// (C++ translateWavesQ10, round 190mm / 190mt)
pub fn translate_waves_q10(state: &[u8], slot: &mut EffectSlot) -> i32 {
    let rw = foreign_state::waves_real_world_params(state);
    if slot.kind != EffectKind::FacetEq || rw.len() < 103 || waves_value(&rw, 3).is_none() || waves_value(&rw, 48).is_none() {
        return 0;
    }
    let v = |i: usize, fallback: f64| waves_value(&rw, i).unwrap_or(fallback);
    struct Band {
        kind: i64,
        db: f64,
        hz: f64,
        q: f64,
        weight: f64,
    }
    let mut bands_in: Vec<Band> = Vec::new();
    for k in 0..10 {
        let i = 5 * k;
        if v(i, 0.0) < 0.5 {
            continue;
        }
        let kind = v(i + 1, 0.0).round() as i64;
        let db = v(i + 2, 0.0).clamp(-18.0, 18.0);
        let hz = v(i + 3, 1000.0).clamp(10.0, 22000.0);
        let q = v(i + 4, 7.0).clamp(0.5, 100.0);
        let weight = if kind == 3 || kind == 4 { 1e9 } else { db.abs() };
        bands_in.push(Band { kind, db, hz, q, weight });
    }
    bands_in.sort_by(|a, b| b.weight.partial_cmp(&a.weight).unwrap_or(std::cmp::Ordering::Equal));
    bands_in.truncate(FACET_BANDS);
    for k in 0..FACET_BANDS {
        let Some(b) = bands_in.get(k) else {
            slot.params[facet_param(k, 0)] = facet_shape_value(FACET_SHAPE_OFF);
            slot.params[FACET_WAVES_BAND0 + k] = 0.0;
            continue;
        };
        // shape, design code, Q, slope (the C++ switch: type 1/2 shelves, 3/4 cuts, 5 PQ bell, else bell)
        let (shape, code, q, slope) = match b.kind {
            1 => (FACET_SHAPE_LOW_SHELF, FACET_WAVE_LOW_SHELF1, 0.7071, 6),
            2 => (FACET_SHAPE_HIGH_SHELF, FACET_WAVE_HIGH_SHELF1, 0.7071, 6),
            3 => (FACET_SHAPE_HIGH_CUT, FACET_WAVE_BUTTER_LOW_PASS, 1.0, 12),
            4 => (FACET_SHAPE_LOW_CUT, FACET_WAVE_BUTTER_HIGH_PASS, 1.0, 12),
            5 => (FACET_SHAPE_BELL, FACET_WAVE_Q10_PQ_BELL_X, b.q / 4.0, 12),
            _ => (FACET_SHAPE_BELL, FACET_WAVE_Q10_BELL_TAN, b.q / 4.0, 12),
        };
        slot.params[facet_param(k, 0)] = facet_shape_value(shape);
        slot.params[facet_param(k, 1)] = facet_hz_value(b.hz);
        slot.params[facet_param(k, 2)] = facet_gain_value(b.db);
        slot.params[facet_param(k, 3)] = facet_q_value(q);
        slot.params[facet_param(k, 4)] = facet_slope_value(slope);
        slot.params[FACET_WAVES_BAND0 + k] = facet_wave_code_value(code);
    }
    slot.params[FACET_OUTPUT] = ((v(100, 0.0) + v(102, 0.0)) / 48.0 + 0.5).clamp(0.0, 1.0) as f32;
    slot.params[FACET_WAVES_LAW] = 1.0;
    3 + 5 * bands_in.len() as i32
}

// Waves Renaissance EQ (REQ 2 / 4 / 6, one layout, 140 RealWorld values: band k at 5 k: on, type, gain dB,
// frequency Hz, Q; 60 / 61 output gain left / right) -> Facet EQ's bands 0 … 5 on the Waves design law,
// bands 6 / 7 off. Types: 0 bell; 2 high pass (band 0) / low pass (band 5); 3 resonant shelf (band 0 low,
// band 5 high); 1 low shelf on bands 0 … 2, high shelf on 3 … 5. (C++ translateWavesReq, round 190mm)
pub fn translate_waves_req(state: &[u8], slot: &mut EffectSlot) -> i32 {
    let rw = foreign_state::waves_real_world_params(state);
    if slot.kind != EffectKind::FacetEq || rw.len() < 62 || waves_value(&rw, 3).is_none() || waves_value(&rw, 28).is_none() {
        return 0;
    }
    let v = |i: usize, fallback: f64| waves_value(&rw, i).unwrap_or(fallback);
    let mut n = 0;
    for k in 0..6 {
        let i = 5 * k;
        if v(i, 0.0) < 0.5 {
            facet_off_band(&mut slot.params, k);
            continue;
        }
        n += 1;
        let kind = v(i + 1, 0.0).round() as i64;
        let db = v(i + 2, 0.0).clamp(-18.0, 18.0);
        let hz = v(i + 3, 1000.0).clamp(10.0, 22000.0);
        let q = v(i + 4, 1.0).clamp(0.1, 10.0);
        let (shape, code, gain, q, slope) = if kind == 0 {
            (FACET_SHAPE_BELL, FACET_WAVE_REQ_BELL, db, q, 12)
        } else if k == 0 && kind == 2 {
            (FACET_SHAPE_LOW_CUT, FACET_WAVE_REQ_HIGH_PASS, 0.0, q, 18)
        } else if k == 5 && kind == 2 {
            (FACET_SHAPE_HIGH_CUT, FACET_WAVE_REQ_LOW_PASS, 0.0, q, 18)
        } else if k == 0 && kind == 3 {
            (FACET_SHAPE_LOW_SHELF, FACET_WAVE_RBJ_LOW_SHELF, db, q, 12)
        } else if k == 5 && kind == 3 {
            (FACET_SHAPE_HIGH_SHELF, FACET_WAVE_RBJ_HIGH_SHELF, db, q, 12)
        } else if k <= 2 {
            (FACET_SHAPE_LOW_SHELF, FACET_WAVE_REQ_LOW_SHELF, db, q, 12)
        } else {
            (FACET_SHAPE_HIGH_SHELF, FACET_WAVE_REQ_HIGH_SHELF, db, q, 12)
        };
        facet_set_band(&mut slot.params, k, shape, code, hz, gain, q, slope);
    }
    facet_off_band(&mut slot.params, 6);
    facet_off_band(&mut slot.params, 7);
    slot.params[FACET_OUTPUT] = (v(60, 0.0) / 48.0 + 0.5).clamp(0.0, 1.0) as f32;
    slot.params[FACET_WAVES_LAW] = 1.0;
    2 + 5 * n
}

// Waves Tune Real-Time: key/scale and note switches from its state, Note Transition (RealWorld
// 21) as the retune time, Speed (20) as saved, Correction (22 %). (C++ translateWavesTune)
pub fn translate_waves_tune(state: &[u8], slot: &mut EffectSlot) -> i32 {
    if slot.kind != EffectKind::LynxTune {
        return 0;
    }
    let mut n = 0;
    if let Some(sc) = waves_tune_scale(state) {
        slot.params[TUNE_KEY] = sc.key as f32 / 11.0;
        slot.params[TUNE_SCALE] = sc.scale as f32 / (VOCAL_SCALE_COUNT - 1) as f32;
        for k in 0..12 {
            slot.params[TUNE_NOTE_C + k] = if sc.scale != VocalScale::Custom as i32 || (sc.mask >> k) & 1 != 0 { 1.0 } else { 0.0 };
        }
        n += 2;
    }
    let rw = foreign_state::waves_real_world_params(state);
    if let Some(transition) = waves_value(&rw, 21).filter(|v| *v >= 0.0) {
        slot.params[TUNE_RETUNE] = (transition.clamp(0.0, 400.0) / 400.0).sqrt() as f32;
        slot.params[TUNE_HUMANIZE] = 0.0;
        n += 2;
    }
    if let Some(speed) = waves_value(&rw, 20).filter(|v| *v > 0.0) {
        slot.params[TUNE_SPEED] = tune_speed_value(speed);
        slot.params[TUNE_SPEED_LINK] = if speed < 5.0 { 0.0 } else { 1.0 };
        n += 1;
    }
    slot.params[TUNE_WAVES_LAW] = 1.0; // round 190mg: uncorrected audio passes as the input itself
    if let Some(amount) = waves_value(&rw, 22).filter(|v| (1.0..=100.0).contains(v)) {
        slot.params[TUNE_CORRECTION] = (amount / 100.0) as f32;
    }
    n
}

// Auto-Tune EFX+: the `<PARAM id="p…" value="…"/>` entries in real units. (C++ translateAutoTuneEfx)
fn translate_auto_tune_efx(state: &[u8], slot: &mut EffectSlot) -> i32 {
    let Some(root) = find_bytes_str(state, "<AUTOTUNEEFXPLUS", 0) else { return 0 };
    if slot.kind != EffectKind::LynxTune {
        return 0;
    }
    let text = String::from_utf8_lossy(&state[root..]);
    let mut vals = std::collections::HashMap::<String, f64>::new();
    let mut search = 0usize;
    while let Some(p) = text[search..].find("<PARAM ").map(|x| search + x) {
        let id = attribute_in(&text, p, "id");
        if !id.is_empty() {
            if let Some(v) = parse_float(&attribute_in(&text, p, "value")) {
                if v.is_finite() {
                    vals.insert(id, v as f64);
                }
            }
        }
        search = p + 7;
    }
    if !vals.contains_key("pKey") || !vals.contains_key("pScale") {
        return 0;
    }
    let at = |id: &str, fallback: f64| vals.get(id).copied().unwrap_or(fallback);
    let key = (at("pKey", 0.0).round() as i32).clamp(0, 11);
    const NOTES: [&str; 12] = [
        "pNoteC", "pNoteC#", "pNoteD", "pNoteD#", "pNoteE", "pNoteF",
        "pNoteF#", "pNoteG", "pNoteG#", "pNoteA", "pNoteA#", "pNoteB",
    ];
    let mut mask: u16 = 0;
    for (k, name) in NOTES.iter().enumerate() {
        if at(name, 1.0) >= 0.5 {
            mask |= 1u16 << k;
        }
    }
    let theirs = at("pScale", 2.0).round() as i32;
    let mut scale = match theirs {
        0 => VocalScale::Major,
        1 => VocalScale::Minor,
        _ => VocalScale::Chromatic,
    };
    if mask == 0 {
        mask = 0xfff;
    }
    if vocal_scale_mask(scale, key, 0xfff) != mask {
        scale = VocalScale::Custom;
    }
    const RANGE_OF: [i32; 5] = [0, 1, 2, 3, 3];
    let p = &mut slot.params;
    p[TUNE_KEY] = key as f32 / 11.0;
    p[TUNE_SCALE] = scale as i32 as f32 / (VOCAL_SCALE_COUNT - 1) as f32;
    for k in 0..12 {
        p[TUNE_NOTE_C + k] = if (mask >> k) & 1 != 0 { 1.0 } else { 0.0 };
    }
    let retune = at("pRetuneSpeed", 20.0).clamp(0.0, 400.0);
    p[TUNE_RETUNE] = ((1.36 * retune - 3.0).clamp(0.0, 400.0) / 400.0).sqrt() as f32;
    p[TUNE_HUMANIZE] = (at("pHumanize", 0.0) / 100.0).clamp(0.0, 1.0) as f32;
    p[TUNE_FLEX_TUNE] = 0.0;
    p[TUNE_TRANSPOSE] = ((at("pPitchShift", 0.0).round().clamp(-12.0, 12.0) + 12.0) / 24.0) as f32;
    p[TUNE_FORMANT_PRESERVE] = if at("pFormant", 1.0) >= 0.5 { 1.0 } else { 0.0 };
    p[TUNE_FORMANT_SHIFT] = 0.5;
    p[TUNE_THROAT_LENGTH] = tune_throat_value(at("pThroatLength", 100.0));
    p[TUNE_RANGE] = RANGE_OF[(at("pInputType", 1.0).round() as i32).clamp(0, 4) as usize] as f32 / 3.0;
    p[TUNE_MIX] = (at("pDryWetMix", 100.0) / 100.0).clamp(0.0, 1.0) as f32;
    24
}

// Auto-Tune Pro: key/scale and the Auto-mode controls of its ParamsData (X<n> in real units);
// without a readable key the slot keeps the entry's preset. (C++ translateAutoTunePro)
pub fn translate_auto_tune_pro(state: &[u8], slot: &mut EffectSlot) -> i32 {
    if slot.kind != EffectKind::LynxTune {
        return 0;
    }
    let efx = translate_auto_tune_efx(state, slot);
    if efx > 0 {
        return efx;
    }
    let Some((key, scale)) = auto_tune_pro_key(state) else { return 0 };
    slot.params[TUNE_KEY] = key as f32 / 11.0;
    if scale >= VOCAL_SCALE_COUNT {
        slot.params[TUNE_SCALE] = 0.0;
        slot.params[TUNE_MORE_SCALES] = if scale == VocalScale::WholeTone as i32 { 0.5 } else { 1.0 };
    } else {
        slot.params[TUNE_SCALE] = scale as f32 / (VOCAL_SCALE_COUNT - 1) as f32;
    }
    let x = auto_tune_pro_params(state);
    let has = |n: i32| x.get(&n).is_some_and(|v| v.is_finite());
    let at = |n: i32, fallback: f64| if has(n) { x[&n] } else { fallback };
    let mut n: i32 = 2;
    let mut set = |slot: &mut EffectSlot, param: usize, v: f64| {
        slot.params[param] = v.clamp(0.0, 1.0) as f32;
        n += 1;
    };
    let retune = at(4, 20.0).clamp(0.0, 400.0);
    set(slot, TUNE_RETUNE, ((1.36 * retune - 3.0).clamp(0.0, 400.0) / 400.0).sqrt());
    set(slot, TUNE_HUMANIZE, at(61, 0.0) / 100.0);
    let classic = at(11, 0.0) >= 0.5;
    set(slot, TUNE_FLEX_TUNE, if classic { 0.0 } else { at(90, 0.0) / 100.0 });
    if has(3) {
        set(slot, TUNE_REFERENCE, (440.0 * (at(3, 0.0).clamp(-100.0, 100.0) / 1200.0).exp2() - 430.0) / 20.0);
    }
    if has(74) && !classic {
        set(slot, TUNE_TRANSPOSE, (at(74, 0.0).round().clamp(-12.0, 12.0) + 12.0) / 24.0);
    }
    if has(92) {
        set(slot, TUNE_MIX, at(92, 100.0) / 100.0);
    }
    if has(10) {
        const RANGE_OF: [i32; 5] = [0, 1, 2, 3, 3];
        set(slot, TUNE_RANGE, RANGE_OF[(at(10, 1.0).round() as i32).clamp(0, 4) as usize] as f64 / 3.0);
    }
    if has(70) || classic {
        set(slot, TUNE_FORMANT_PRESERVE, if !classic && at(70, 1.0) >= 0.5 { 1.0 } else { 0.0 });
    }
    if has(71) && !classic {
        set(slot, TUNE_THROAT_LENGTH, tune_throat_value(at(71, 100.0)) as f64);
    }
    if has(9) {
        set(slot, TUNE_TRACKING, at(9, 50.0).clamp(1.0, 100.0) * 0.4 / 50.0);
    }
    if has(62) {
        set(slot, TUNE_NATURAL_VIBRATO, at(62, 0.0) / 24.0 + 0.5);
    }
    if has(44) {
        set(slot, TUNE_IGNORE_VIBRATO, if at(44, 0.0) >= 0.5 { 1.0 } else { 0.0 });
    }
    if has(5) {
        set(slot, TUNE_VIBRATO_SHAPE, at(5, 0.0).round().clamp(0.0, 3.0) / 3.0);
    }
    if has(7) {
        set(slot, TUNE_VIBRATO_RATE, (at(7, 5.5) - 0.1) / 9.9);
    }
    if has(6) {
        set(slot, TUNE_VIBRATO_DEPTH, at(6, 18.0) / 100.0);
    }
    if has(46) {
        set(slot, TUNE_VIBRATO_DELAY, at(46, 500.0) / 1500.0);
    }
    if has(50) {
        set(slot, TUNE_VIBRATO_ONSET, at(50, 500.0) / 1500.0);
    }
    if has(47) {
        set(slot, TUNE_VIBRATO_AMPLITUDE, at(47, 10.0) / 30.0);
    }
    if has(48) {
        set(slot, TUNE_VIBRATO_FORMANT, at(48, 70.0) / 100.0);
    }
    if has(49) {
        set(slot, TUNE_VIBRATO_VARIATION, at(49, 20.0) / 100.0);
    }
    if has(179) && !classic {
        set(slot, TUNE_TRANSPOSE_IN_SCALE, if at(179, 0.0) >= 0.5 { 1.0 } else { 0.0 });
    }
    if has(181) {
        set(slot, TUNE_SCALE_TRANSPOSE, tune_scale_transpose_value(at(181, 0.0).clamp(-7.0, 7.0).round() as i32) as f64);
    }
    if let Some((bypass, remove)) = auto_tune_pro_note_edits(state, key, scale) {
        for k in 0..12 {
            set(slot, TUNE_NOTE_C + k, if (remove >> k) & 1 != 0 { 0.0 } else { 1.0 });
            set(slot, TUNE_BYPASS_C + k, if (bypass >> k) & 1 != 0 { 1.0 } else { 0.0 });
        }
    }
    n
}

// A fresh slot of `kind` with the registry's default parameter values (C++ `makeEffectSlot` minus
// its per-kind hidden-parameter initialisations, which live with the DSP engines).
pub fn make_effect_slot(kind: EffectKind) -> EffectSlot {
    let mut slot = EffectSlot::default();
    slot.kind = kind;
    for i in 0..lynx_effect_registry::param_count(kind).min(MAX_EFFECT_PARAMS) {
        if let Some(d) = lynx_effect_registry::param_default(kind, i) {
            slot.params[i] = d;
        }
    }
    slot
}

fn find_bytes(data: &[u8], what: &[u8], from: usize) -> Option<usize> {
    if what.is_empty() || data.len() < what.len() || from > data.len() - what.len() {
        return None;
    }
    (from..=data.len() - what.len()).find(|&i| &data[i..i + what.len()] == what)
}

// The name of the preset the original plugin was saved with: a Waves chunk's `<Preset Name="...">`,
// else a Valhalla state's `presetName` attribute; "" when none is stored.
pub fn original_preset_name(state: &[u8]) -> String {
    if let Some(chunk) = find_bytes(state, b"<PresetChunkXMLTree", 0) {
        let Some(a) = find_bytes(state, b"<Preset Name=\"", chunk) else { return String::new() };
        let start = a + 14;
        let Some(b) = find_bytes(state, b"\"", start) else { return String::new() };
        if b - start > 200 {
            return String::new();
        }
        return foreign_state::xml_unescape(trim(&String::from_utf8_lossy(&state[start..b])));
    }
    for (name, value) in foreign_state::juce_xml_state_attributes(state) {
        if name == "presetName" {
            return trim(&value).to_string();
        }
    }
    String::new()
}

// The built-in effect slot standing in for the original plugin: the entry's preset, then the
// parameters the saved state lets us translate. Returns the slot and how many parameters came
// from the state. (`original` = None: a hand-added substitute, no `replaced` items.)
pub fn make_substitute_slot(entry: &SubstituteEntry, original: Option<&PluginIdentity>) -> (EffectSlot, i32) {
    let mut slot = make_effect_slot(entry.effect);
    for &(index, value) in &entry.preset {
        if index >= 0 && (index as usize) < MAX_EFFECT_PARAMS {
            slot.params[index as usize] = value;
        }
    }
    slot.mix = entry.mix;
    if let Some(orig) = original {
        for &(index, value) in &entry.replaced_preset {
            if index >= 0 && (index as usize) < MAX_EFFECT_PARAMS {
                slot.params[index as usize] = value;
            }
        }
        // the replaced device's own default preset, when the entry carries one
        let mut keys = vec![match_key(&orig.name)];
        let mut file = orig.path.replace('\\', "/");
        if let Some(slash) = file.rfind('/') {
            file = file[slash + 1..].to_string();
        }
        if let Some(dot) = file.rfind('.') {
            file.truncate(dot);
        }
        keys.push(match_key(&file));
        'keys: for key in &keys {
            if key.is_empty() {
                continue;
            }
            for d in &entry.defaults {
                if d.name_key != *key {
                    continue;
                }
                for &(index, value) in &d.preset {
                    if index >= 0 && (index as usize) < MAX_EFFECT_PARAMS {
                        slot.params[index as usize] = value;
                    }
                }
                slot.mix = d.slot_mix;
                break 'keys;
            }
        }
    }

    let mut count = 0i32;
    if original.is_some_and(|o| !o.state.is_empty()) && !entry.params.is_empty() {
        let orig = original.unwrap();
        let mut vst2: Option<lynx_core_d::flwrapper::FlVst2State> = None;
        let mut attributes: Vec<(String, String)> = Vec::new();
        let mut waves: Vec<f64> = Vec::new();
        let mut attributes_read = false;
        let mut waves_read = false;
        for m in &entry.params {
            let value: Option<f64> = match m.source {
                Source::Vst2 => {
                    let st = vst2.get_or_insert_with(|| {
                        let mut s = lynx_core_d::flwrapper::FlVst2State::default();
                        if !lynx_core_d::flwrapper::parse_fl_vst2_state(&orig.state, &mut s) {
                            return lynx_core_d::flwrapper::FlVst2State::default();
                        }
                        s
                    });
                    if st.params.is_empty() {
                        None
                    } else {
                        // all programs saved: the current one's block (needs the parameter count)
                        let n = entry.vst2_params;
                        let block = if st.all_programs() {
                            if n > 0 && st.params.len() % n as usize == 0 && st.current_program >= 0 && (st.current_program as usize) < st.params.len() / n as usize {
                                Some((st.current_program.max(0) as usize * n as usize, n as usize))
                            } else if n > 0 && st.params.len() >= n as usize && st.current_program == 0 {
                                Some((0, n as usize))
                            } else {
                                None // which block is current is not known
                            }
                        } else {
                            Some((0, st.params.len()))
                        };
                        block.and_then(|(base, per)| (m.index >= 0 && (m.index as usize) < per).then(|| st.params[base + m.index as usize] as f64))
                    }
                }
                Source::Xml => {
                    if !attributes_read {
                        attributes = foreign_state::juce_xml_state_attributes(&orig.state);
                        attributes_read = true;
                    }
                    attributes.iter().find(|(name, _)| name == &m.attribute).and_then(|(_, text)| parse_float(text).map(f64::from))
                }
                Source::Waves => {
                    if !waves_read {
                        waves = foreign_state::waves_real_world_params(&orig.state);
                        waves_read = true;
                    }
                    (m.index >= 0 && (m.index as usize) < waves.len() && waves[m.index as usize].is_finite()).then_some(waves[m.index as usize])
                }
            };
            let Some(value) = value else { continue };
            let v = map_value(m, value);
            if m.to_slot_mix {
                slot.mix = v;
            } else if m.target >= 0 && (m.target as usize) < MAX_EFFECT_PARAMS {
                slot.params[m.target as usize] = v;
            }
            count += 1;
        }
    }
    // Named state translators (C++ makeSubstituteSlot): the raw registry's implemented entries
    // run on the original state; the FabFilter entries are known but not applied yet (their
    // parameter layouts live with the DSP engines).
    if original.is_some_and(|o| !o.state.is_empty()) && !entry.translator.is_empty() {
        let orig = original.unwrap();
        if let Some(translate) = raw_translator_named(&entry.translator) {
            count += translate(&orig.state, &mut slot);
        }
    }
    if original.is_some_and(|o| !o.state.is_empty()) && lynx_core_d::fl_effects::fl_plugins_for_effect(slot.kind).is_empty() {
        slot.preset_name = original_preset_name(&original.unwrap().state);
    }
    (slot, count)
}

// Replaces a plugin effect slot (kind == Plugin) by its substitute from `entries`, keeping the
// original reference in `substitute_for` and the slot's on/off, dry/wet (multiplied by the
// substitute's) and side-chain routing. False (slot unchanged) when no entry matches.
pub fn substitute_effect_slot(slot: &mut EffectSlot, identity: &PluginIdentity, entries: &[SubstituteEntry]) -> bool {
    substitute_effect_slot_with_context(slot, identity, entries, &SubstituteContext::default())
}

/// Replaces a plugin effect slot (kind == Plugin) by its substitute from `entries`, using
/// `context` for what the original's own state doesn't tell (project key/scale for pitch
/// correctors whose own key is unknown). (C++ `substituteEffectSlot` with `SubstituteContext`)
pub fn substitute_effect_slot_with_context(
    slot: &mut EffectSlot,
    identity: &PluginIdentity,
    entries: &[SubstituteEntry],
    context: &SubstituteContext,
) -> bool {
    if slot.kind != EffectKind::Plugin {
        return false;
    }
    let Some(entry) = find_plugin_substitute_in(entries, identity, false) else { return false };
    let (mut replacement, _translated) = make_substitute_slot(entry, Some(identity));
    if replacement.kind == EffectKind::LynxTune && context.knows_key() && pitch_corrector_scale(&identity.state).is_none() {
        replacement.params[0] = context.key as f32 / 11.0; // lynxtune::key
        replacement.params[1] = context.scale as f32 / (VOCAL_SCALE_COUNT - 1) as f32; // lynxtune::scale
    }
    replacement.enabled = slot.enabled;
    replacement.mix = (slot.mix * replacement.mix).clamp(0.0, 1.0);
    replacement.sidechain = slot.sidechain;
    replacement.sidechain2 = slot.sidechain2;
    replacement.substitute_for = slot.plugin.clone();
    if replacement.substitute_for.name.is_empty() {
        replacement.substitute_for.name = identity.name.clone();
    }
    *slot = replacement;
    true
}

// A substitute slot back to its original plugin (kind = Plugin, plugin = substituteFor).
pub fn restore_original_plugin(slot: &mut EffectSlot) -> bool {
    if !slot.is_substitute() {
        return false;
    }
    let mut original = EffectSlot::default();
    original.kind = EffectKind::Plugin;
    original.enabled = slot.enabled;
    original.mix = 1.0;
    original.sidechain = slot.sidechain;
    original.sidechain2 = slot.sidechain2;
    original.plugin = std::mem::take(&mut slot.substitute_for);
    *slot = original;
    true
}

// Display name of the original plugin of a substitute slot ("" when not a substitute).
pub fn substitute_original_name(slot: &EffectSlot) -> String {
    if !slot.is_substitute() {
        return String::new();
    }
    if !slot.substitute_for.name.is_empty() {
        return slot.substitute_for.name.clone();
    }
    if !slot.substitute_for.foreign.name.is_empty() {
        return slot.substitute_for.foreign.name.clone();
    }
    slot.substitute_for.id.clone()
}

// --- lossless text form of an .flp plugin reference (.lynx keeps it for substitutes) ------------------------------

pub fn base64_encode(data: &[u8]) -> String {
    const TABLE: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::with_capacity((data.len() + 2) / 3 * 4);
    for i in (0..data.len()).step_by(3) {
        let (b0, b1, b2) = (data[i], *data.get(i + 1).unwrap_or(&0), *data.get(i + 2).unwrap_or(&0));
        let v = ((b0 as u32) << 16) | ((b1 as u32) << 8) | b2 as u32;
        out.push(TABLE[(v >> 18) as usize & 63] as char);
        out.push(TABLE[(v >> 12) as usize & 63] as char);
        out.push(if i + 1 < data.len() { TABLE[(v >> 6) as usize & 63] as char } else { '=' });
        out.push(if i + 2 < data.len() { TABLE[v as usize & 63] as char } else { '=' });
    }
    out
}

pub fn base64_decode(text: &str) -> Option<Vec<u8>> {
    let mut out = Vec::new();
    let (mut buffer, mut bits, mut padding) = (0u32, 0i32, 0i32);
    for c in text.chars() {
        let v = match c {
            'A'..='Z' => c as u32 - 'A' as u32,
            'a'..='z' => c as u32 - 'a' as u32 + 26,
            '0'..='9' => c as u32 - '0' as u32 + 52,
            '+' => 62,
            '/' => 63,
            '=' => {
                padding += 1;
                continue;
            }
            c if c.is_whitespace() => continue,
            _ => return None,
        };
        if padding > 0 {
            return None; // data after padding
        }
        buffer = (buffer << 6) | v;
        bits += 6;
        if bits >= 8 {
            bits -= 8;
            out.push((buffer >> bits) as u8);
        }
    }
    (padding <= 2).then_some(out)
}

fn format_to_u32(f: ForeignPluginFormat) -> u32 {
    match f {
        ForeignPluginFormat::None => 0,
        ForeignPluginFormat::Vst2 => 1,
        ForeignPluginFormat::Vst3 => 2,
        ForeignPluginFormat::Clap => 3,
        ForeignPluginFormat::Other => 4,
    }
}

fn format_from_u32(v: u32) -> Option<ForeignPluginFormat> {
    Some(match v {
        0 => ForeignPluginFormat::None,
        1 => ForeignPluginFormat::Vst2,
        2 => ForeignPluginFormat::Vst3,
        3 => ForeignPluginFormat::Clap,
        4 => ForeignPluginFormat::Other,
        _ => return None,
    })
}

const FOREIGN_TEXT_MAGIC: u32 = 0x3146_4c4c; // "LLF1"

fn put_u32(out: &mut Vec<u8>, v: u32) {
    out.extend_from_slice(&v.to_le_bytes());
}

fn put_bytes(out: &mut Vec<u8>, data: &[u8]) {
    put_u32(out, data.len() as u32);
    out.extend_from_slice(data);
}

// Base64 of a versioned binary record of the format-relevant ForeignPlugin fields;
// foreign_from_text(foreign_to_text(p)) == p on those fields, state byte for byte.
pub fn foreign_to_text(plugin: &ForeignPlugin) -> String {
    let mut out = Vec::new();
    put_u32(&mut out, FOREIGN_TEXT_MAGIC);
    put_u32(&mut out, format_to_u32(plugin.format));
    put_u32(&mut out, plugin.vst2_id);
    out.extend_from_slice(&plugin.class_id);
    put_u32(&mut out, u32::from(plugin.has_class_id));
    put_bytes(&mut out, plugin.clap_id.as_bytes());
    put_bytes(&mut out, plugin.name.as_bytes());
    put_bytes(&mut out, plugin.path.as_bytes());
    put_bytes(&mut out, &plugin.state);
    put_u32(&mut out, plugin.midi_in_port as u32);
    put_u32(&mut out, plugin.midi_out_port as u32);
    base64_encode(&out)
}

struct BinReader<'a> {
    d: &'a [u8],
    pos: usize,
    ok: bool,
}

impl BinReader<'_> {
    fn u32(&mut self) -> u32 {
        if self.pos + 4 > self.d.len() {
            self.ok = false;
            return 0;
        }
        let v = u32::from_le_bytes(self.d[self.pos..self.pos + 4].try_into().unwrap());
        self.pos += 4;
        v
    }
    fn bytes(&mut self) -> Vec<u8> {
        let n = self.u32() as usize;
        if !self.ok || n > self.d.len() - self.pos.min(self.d.len()) {
            self.ok = false;
            return Vec::new();
        }
        let v = self.d[self.pos..self.pos + n].to_vec();
        self.pos += n;
        v
    }
    fn string(&mut self) -> String {
        String::from_utf8_lossy(&self.bytes()).into_owned()
    }
}

pub fn foreign_from_text(text: &str) -> Option<ForeignPlugin> {
    let data = base64_decode(text)?;
    let mut r = BinReader { d: &data, pos: 0, ok: true };
    if r.u32() != FOREIGN_TEXT_MAGIC {
        return None;
    }
    let mut p = ForeignPlugin::default();
    p.format = format_from_u32(r.u32())?;
    p.vst2_id = r.u32();
    if r.pos + 16 > data.len() {
        return None;
    }
    p.class_id.copy_from_slice(&data[r.pos..r.pos + 16]);
    r.pos += 16;
    p.has_class_id = r.u32() != 0;
    p.clap_id = r.string();
    p.name = r.string();
    p.path = r.string();
    p.state = r.bytes();
    p.midi_in_port = r.u32() as i32;
    p.midi_out_port = r.u32() as i32;
    r.ok.then_some(p)
}

// The identity of a plugin from an FL project (the wrapper record); for VST3 the state is the
// component part of FL's state.
pub fn plugin_identity(plugin: &ForeignPlugin) -> PluginIdentity {
    let mut id = PluginIdentity {
        format: plugin.format,
        name: plugin.name.clone(),
        path: plugin.path.clone(),
        vst2_id: plugin.vst2_id,
        class_id: plugin.class_id,
        has_class_id: plugin.has_class_id,
        clap_id: plugin.clap_id.clone(),
        state: Vec::new(),
    };
    match plugin.format {
        ForeignPluginFormat::Vst3 => {
            let (mut component, mut controller) = (Vec::new(), Vec::new());
            if lynx_core_d::flwrapper::split_fl_vst3_state(&plugin.state, &mut component, &mut controller) {
                id.state = component;
            }
        }
        ForeignPluginFormat::Clap => {
            if plugin.state.len() > 4 {
                // u32 0 + the plugin's own state
                id.state = plugin.state[4..].to_vec();
            }
        }
        _ => id.state = plugin.state.clone(),
    }
    id
}

// The entry standing in for `plugin` in `entries`, matched by VST2 id, VST3 class id, CLAP id,
// Waves sub-plugin name (read from the state), then by plugin / file name (a WaveShell file name
// never matches by name: the shell holds many plugins).
pub fn find_plugin_substitute_in<'a>(
    entries: &'a [SubstituteEntry],
    plugin: &PluginIdentity,
    instrument: bool,
) -> Option<&'a SubstituteEntry> {
    let candidates = |matches: &dyn Fn(&SubstituteEntry) -> bool| {
        entries.iter().find(|e| e.instrument == instrument && matches(e))
    };
    // 1) format identifiers
    if plugin.vst2_id != 0
        && (plugin.format == ForeignPluginFormat::Vst2 || plugin.format == ForeignPluginFormat::None)
    {
        if let Some(e) = candidates(&|x: &SubstituteEntry| x.vst2_ids.contains(&plugin.vst2_id)) {
            return Some(e);
        }
    }
    if plugin.has_class_id {
        if let Some(e) = candidates(&|x: &SubstituteEntry| x.vst3_class_ids.contains(&plugin.class_id)) {
            return Some(e);
        }
    }
    if !plugin.clap_id.is_empty() {
        if let Some(e) = candidates(&|x: &SubstituteEntry| x.clap_ids.contains(&plugin.clap_id)) {
            return Some(e);
        }
    }
    // 2) a WaveShell sub-plugin, by the name its own state carries
    let waves_key = match_key(&foreign_state::waves_plugin_name(&plugin.state));
    if !waves_key.is_empty() {
        if let Some(e) = candidates(&|x: &SubstituteEntry| x.waves_names.contains(&waves_key)) {
            return Some(e);
        }
    }
    // 3) names (never the shell's file name: it holds many plugins)
    let name_key = lynx_core_d::flplugindb::plugin_name_key(&plugin.name);
    if name_key.starts_with("waveshell") {
        return None;
    }
    let mut keys = Vec::new();
    if !name_key.is_empty() {
        keys.push(name_key);
    }
    {
        let mut file = plugin.path.replace('\\', "/");
        if let Some(slash) = file.rfind('/') {
            file = file[slash + 1..].to_string();
        }
        if let Some(dot) = file.rfind('.') {
            file.truncate(dot);
        }
        let k = lynx_core_d::flplugindb::plugin_name_key(&file);
        if !k.is_empty() && !k.starts_with("waveshell") {
            keys.push(k);
        }
    }
    for key in keys {
        if let Some(e) = candidates(&|x: &SubstituteEntry| {
            x.names.contains(&key) || (!waves_key.is_empty() && x.waves_names.contains(&key))
        }) {
            return Some(e);
        }
    }
    None
}

// The built-in substitute table (docs/PLUGIN_FALLBACK.md). Seeded into the global registry.
const BUILT_IN_TABLE: &str = r###"
# ---------------------------------------------------------------- reverbs -> LYNX's reverbs (round 100)
# Valhalla DSP: the saved state is a JUCE XML block whose attributes are the plugin's normalised (0..1) VST3 values
# [DATA, round 98]. Round 100 measured each parameter's value -> unit law and enumeration breakpoints on the official
# demos (black-box, REA_rodada100 §0-§6) [EXEC]; LYNX's own reverbs use the same laws, so most maps are identities;
# enumerations use "steps", and Atrium's decay (LYNX's own law) a "curve". The Mix controls are equal-power
# dry / wet inside the effect (measured), so the slot mix stays at 100 %.
[valhalla-vintageverb]
product = ValhallaVintageVerb
vendor = Valhalla DSP
lynx = Epoch Verb
# [DATA] class ID from FL wrapper records of real projects
vst3 = 7654535665657633616c68616c6c6176
names = ValhallaVintageVerb
# round 190mb: the reference's own level change away from 48 kHz (Epoch's hidden rateLaw, #21). Only a translated
# VintageVerb runs it
replaced = #21=1
map = xml:Mix -> Mix
map = xml:PreDelay -> Predelay
map = xml:Decay -> Decay
map = xml:Size -> Size
map = xml:Attack -> Attack
map = xml:BassMult -> Bass mult
map = xml:BassXover -> Bass xover
map = xml:HighShelf -> High shelf
map = xml:HighFreq -> High freq
map = xml:EarlyDiffusion -> Early diffusion
map = xml:LateDiffusion -> Late diffusion
map = xml:ModRate -> Mod rate
map = xml:ModDepth -> Mod depth
map = xml:HighCut -> High cut
map = xml:LowCut -> Low cut
map = xml:ColorMode -> Color | steps 0:0 0.6662:0.5 0.9995:1
map = xml:ReverbMode -> Mode | steps 0:0 0.0828:0.0476 0.1245:0.0952 0.1662:0.1429 0.2078:0.1905 0.2495:0.2381 0.2912:0.2857 0.3328:0.3333 0.3745:0.381 0.4162:0.4286 0.4578:0.4762 0.4995:0.5238 0.5412:0.5714 0.5828:0.619 0.6245:0.6667 0.6662:0.7143 0.7078:0.7619 0.7495:0.8095 0.7912:0.8571 0.8328:0.9048 0.8745:0.9524 0.9162:1 0.9578:0

[valhalla-room]
product = ValhallaRoom
vendor = Valhalla DSP
lynx = Atrium
names = ValhallaRoom
# round 190ly: a translated ValhallaRoom runs Atrium's dense 32-line late tank (hidden reaLaw, #24; round 190ls). The owner's
# perf rule: new Atriums keep the light 8-line tank (+48 % CPU for +0.18 of score is only worth it in the ValhallaRoom role)
replaced = #24=1
map = xml:mix -> Mix
map = xml:predelay -> Predelay
map = xml:HiCut -> High cut
map = xml:earlyLateMix -> Early/late
map = xml:lateSize -> Late size
map = xml:lateCross -> Late cross
map = xml:lateModRate -> Late mod rate
map = xml:lateModDepth -> Late mod depth
map = xml:RTBassMultiply -> Bass mult
map = xml:RTXover -> Bass xover
map = xml:RTHighMultiply -> High mult
map = xml:RTHighXover -> High xover
map = xml:earlySize -> Early size
map = xml:earlyCross -> Early cross
map = xml:earlyModRate -> Early mod rate
map = xml:earlyModDepth -> Early mod depth
map = xml:earlySend -> Early send
map = xml:diffusion -> Diffusion
map = xml:space -> Space
map = xml:LoCut -> Low cut
map = xml:decay -> Decay | curve 0:0 0.0002:0.2254 0.0005:0.2646 0.001:0.2987 0.002:0.3372 0.004:0.3807 0.008:0.4297 0.012:0.4613 0.019:0.4999 0.03:0.5415 0.05:0.5921 0.08:0.6429 0.13:0.6999 0.2:0.7546 0.3:0.8101 0.45:0.8696 0.65:0.9274 1:1
map = xml:type -> Type | steps 0:0 0.1662:0.0909 0.2495:0.1818 0.3328:0.2727 0.4162:0.3636 0.4995:0.4545 0.5828:0.5455 0.6662:0.6364 0.7495:0.7273 0.8328:0.8182 0.9162:0.9091 0.9995:1

[valhalla-plate]
product = ValhallaPlate
vendor = Valhalla DSP
lynx = Foil Plate
names = ValhallaPlate
map = xml:Mix -> Mix
map = xml:PreDelay -> Predelay
map = xml:Decay -> Decay
map = xml:Size -> Size
map = xml:Width -> Width
map = xml:ModRate -> Mod rate
map = xml:ModDepth -> Mod depth
map = xml:LowEQFreq -> Low EQ freq
map = xml:LowEQGain -> Low EQ gain
map = xml:HighEQFreq -> High EQ freq
map = xml:HighEQGain -> High EQ gain
map = xml:Type -> Type | steps 0:0 0.0828:0.0909 0.1245:0.1818 0.1662:0.2727 0.2078:0.3636 0.2495:0.4545 0.2912:0.5455 0.3328:0.6364 0.3745:0.7273 0.4162:0.8182 0.4578:0.9091 0.4995:1 0.5412:0

[valhalla-supermassive]
product = Valhalla Supermassive
vendor = Valhalla DSP
lynx = Nebula
names = ValhallaSupermassive
# round 190mb: the classic networks' per-mode tone and level (Nebula's hidden toneLaw, #15). Only a translated
# Supermassive runs it
replaced = #15=1
map = xml:Mix -> Mix
map = xml:Delay_Ms -> Delay
map = xml:DelayWarp -> Warp
map = xml:Feedback -> Feedback
map = xml:Density -> Density
map = xml:Width -> Width
map = xml:LowCut -> Low cut
map = xml:HighCut -> High cut
map = xml:ModRate -> Mod rate
map = xml:ModDepth -> Mod depth
map = xml:DelaySync -> Sync | steps 0:0 0.4995:0.3333 0.7495:0.6667 0.9995:1
map = xml:DelayNote -> Note | steps 0:0 0.1453:0.1667 0.287:0.3333 0.4287:0.5 0.5745:0.6667 0.7162:0.8333 0.8578:1
map = xml:Mode -> Mode | steps 0:0 0.0828:0.0476 0.1245:0.0952 0.1662:0.1429 0.2078:0.1905 0.2495:0.2381 0.2912:0.2857 0.3328:0.3333 0.3745:0.381 0.4162:0.4286 0.4578:0.4762 0.4995:0.5238 0.5412:0.5714 0.5828:0.619 0.6245:0.6667 0.6662:0.7143 0.7078:0.7619 0.7495:0.8095 0.7912:0.8571 0.8328:0.9048 0.8745:0.9524 0.9162:1 0.9578:0

[valhalla-shimmer]
product = ValhallaShimmer
vendor = Valhalla DSP
lynx = Halo
names = ValhallaShimmer
# the reference saves bare parameterN attributes (0..1); the order is its VST3 parameter list [EXEC]
map = xml:parameter0 -> Mix
map = xml:parameter1 -> Shift
map = xml:parameter2 -> Feedback
map = xml:parameter3 -> Diffusion
map = xml:parameter4 -> Size
map = xml:parameter5 -> Low cut
map = xml:parameter6 -> High cut
map = xml:parameter7 -> Mod rate
map = xml:parameter8 -> Mod depth
# round 135: its four reverb modes (Mono / three stereo sizes, steps at 0.25 / 0.5 / 0.75 [EXEC]) -> Halo's same four
map = xml:parameter9 -> Reverb mode | steps 0:0.125 0.25:0.25 0.5:0.375 0.75:0.625
map = xml:parameter10 -> Shift mode | steps 0:0 0.25:0.25 0.45:0.5 0.65:0.75 0.85:1
# round 190it: its colour turns Dark between 0.479 and 0.521 (refcap030's colour sweep), so at 0.5
map = xml:parameter11 -> Color | steps 0:0 0.5:1

[valhalla-futureverb]
product = ValhallaFutureVerb
vendor = Valhalla DSP
lynx = Horizon
names = ValhallaFutureVerb
map = xml:Mix -> Mix
map = xml:Width -> Width
map = xml:Echo_Ms -> Echo time
map = xml:EchoFeedback -> Echo feedback
map = xml:EchoSpread -> Echo spread
map = xml:EchoDrive -> Echo drive
map = xml:EchoDetune -> Echo detune
map = xml:EchoLevel -> Echo level
map = xml:ReverbDecay -> Decay
map = xml:ReverbSize -> Size
map = xml:ReverbAttack -> Attack
map = xml:ReverbEarlyLate -> Early/late
map = xml:ReverbDensity -> Density
map = xml:ReverbLevel -> Reverb level
map = xml:ModRate -> Mod rate
map = xml:ModDepth -> Mod depth
map = xml:LowEQFreq -> Low EQ freq
map = xml:HighEQFreq -> High EQ freq
map = xml:EchoSync -> Echo sync | steps 0:0 0.4995:0.3333 0.7495:0.6667 0.9995:1
map = xml:EchoNote -> Echo note | steps 0:0 0.1662:0.2 0.3328:0.4 0.4995:0.6 0.6662:0.8 0.8328:1
map = xml:Routing -> Routing | steps 0:0 0.4995:1
# round 183b: its modes sit at (k + 1) / 24 (its factory presets) and switch at those exact points (measured: 0.0833
# plays Room, 0.08333 Chamber; 0.3333 Frozen, 0.33333 Nonlin)
map = xml:EchoMode -> Echo mode | steps 0:0 0.083333:0.0909 0.125:0.1818 0.166667:0.2727 0.208333:0.3636 0.25:0.4545 0.291667:0.5455 0.333333:0.6364 0.375:0.7273 0.416667:0.8182 0.458333:0.9091 0.5:1 0.541667:0
map = xml:ReverbMode -> Reverb mode | steps 0:0 0.083333:0.1429 0.125:0.2857 0.166667:0.4286 0.208333:0.5714 0.25:0.7143 0.291667:0.8571 0.333333:1 0.375:0
map = xml:Color -> Color | steps 0:0 0.1662:0.3333 0.2495:0.6667 0.3328:1

# ---------------------------------------------------------------- other reverbs -> Reeverb 2 / LuxeVerb
[fabfilter-pro-r]
product = FabFilter Pro-R
vendor = FabFilter
lynx = LuxeVerb
names = FabFilter Pro-R; FabFilter Pro-R 2; Pro-R; Pro-R 2
mix = 1
# round tp172b: a Pro-R 2 state opens LuxeVerb's Space engine at its settings (core/SpaceVerb.h)
translate = pro-r2

[soundtoys-littleplate]
product = Little Plate
vendor = Soundtoys
lynx = Foil Plate
names = LittlePlate; Little Plate
# round 129 (docs/PARITY.md): LYNX's plate reverb plays a plate's role (was Reeverb 2); its state is encoded: a
# 2 s plate, 100 % wet, at the slot's dry / wet 25 % as before. Round 150: in the measured plate voicing (the
# trial's onset and decay per band, REA_rodada150a §7). Round 152: the editor opens in the one-knob Plate view
preset = Decay=0.3; Mix=1; Voicing=1; View=1
mix = 0.25

[waves-reverbs]
product = Waves reverb (RVerb / H-Reverb / TrueVerb)
vendor = Waves
lynx = Reeverb 2
waves = RVerb; H-Reverb; TrueVerb
# round 190js: their states are translated (decay, pre-delay, the wet level by the decay, each reverb's measured tone,
# H-Reverb's ducking, TrueVerb's direct path and levels; docs/PARITY.md "Round 190js"), the slot at 100 %. Without a
# readable state: Reeverb 2 wet at the slot's dry / wet 25 % as before
translate = waves-reverb
preset = Dry=0; Wet=0.8
mix = 0.25

# ---------------------------------------------------------------- delays -> Fruity Delay 3 (FL's "Default" preset)
[waves-h-delay]
product = H-Delay
vendor = Waves
lynx = Echoform
# [DATA] class ID (stereo component) and <PluginName> from real projects. Round 119: LYNX's echo (was Fruity Delay 3
# at FL's default); the RealWorld list is translated (sync host / BPM / ms, note, time, feedback, ping-pong or
# stereo, mix, output, filters), measured on the official trial (docs/analise/REA_rodada119.md §2). Without a
# readable state: a clean quarter-note ping-pong at 30 % feedback
vst3 = 48545356444268532d64656c61792073
waves = H-Delay
translate = waves-h-delay
preset = Mix=1; Style=0.9; Sync L=0.625; Note L=0.45; Sync R=0.625; Note R=0.45; Feedback=0.0465; Mode=0.5417; Age=0; Mod depth=0; Width=1; Pairs=1; Output=0.4611

[waves-supertap]
product = SuperTap
vendor = Waves
# round 190jh: LYNX's multi-mode echo (was Fruity Delay 3 at FL's default, which added echoes to a SuperTap whose taps are
# off): the state's taps, feedback, tap filter and direct level are translated onto Echoform's clean two-line echo,
# measured on refcap182's SuperTap programme captures (docs/PARITY.md "Round 190jh"). Without a readable state: the
# dry signal (SuperTap's default: the direct path on, every tap off)
lynx = Echoform
waves = SuperTap
translate = waves-supertap
preset = Mix=0

[soundtoys-echoboy]
product = EchoBoy
vendor = Soundtoys
# round 129 (docs/PARITY.md): LYNX's multi-mode echo plays EchoBoy's role. Round 136: her states play Echoform's Tape
# voicing (the loop structures measured on the official trial, REA_rodada136 §4), recognised by the hash of the encoded
# preset (not decoded here); any other state: round 129's tape echo, 1/4 note at the project tempo, 25 % feedback, 25 % mix
# (round 147: in the Studio reel voicing — EchoBoy's default style, measured black-box, REA_rodada147a)
lynx = Echoform
preset = Mode=0.0415; Sync L=0.6248; Note L=0.4498; Feedback=0.125; Mix=0.25; Echo voicing=0.064516
# [DATA] VST2 unique ID from real projects
vst2 = StEB
names = EchoBoy
translate = soundtoys-echoboy

[soundtoys-echoboy-jr]
product = EchoBoy Jr
vendor = Soundtoys
# round 190is: its own entry (it shared EchoBoy's): EchoBoy's fallback in the voicings' revision 0 (#108). Revision 1's echo
# lag is EchoBoy's (8 samples at 48 kHz), EchoBoy Jr's ~3, and on its steady tones the lag moved the echo's phase against
# the dry (refcap030: 5 mode / sr96 files a step lower). Its own measured default (Studio Tape, Wide, 100 ms, feedback
# 0.30, mix 40 %) was tried as the fallback and kept out: its blocks (mostly mix 25 … 30 %) scored lower
lynx = Echoform
preset = Mode=0.0415; Sync L=0.6248; Note L=0.4498; Feedback=0.125; Mix=0.25; Echo voicing=0.064516; #108=0
names = EchoBoyJr; EchoBoy Jr
translate = soundtoys-echoboy

[soundtoys-primaltap]
product = PrimalTap
vendor = Soundtoys
# round 129: Echoform (as EchoBoy), a darker lo-fi tape echo. Round 190is: Little PrimalTap has its own entry now; the state
# stays encoded (not decoded: a change of one control rewrites the payload from that point to its end). PrimalTap's own
# measured default (two taps at 0.5 beat, no feedback, mix 50 %, band-limited) was tried as the fallback and kept out:
# refcap030's mode / pairs blocks (95 / 120 ms, mix 30 %) scored lower with it (3.67 -> 3.04, 3.37 -> 3.00)
lynx = Echoform
preset = Mode=0.125; Sync L=0.6248; Note L=0.4498; Feedback=0.125; Mix=0.25
names = PrimalTap
# round 190kv: its factory presets (recognised by the payload's fingerprint) play their own settings on Echoform
translate = soundtoys-factory

[soundtoys-little-primaltap]
product = Little PrimalTap
vendor = Soundtoys
# round 190is: its own entry (it shared PrimalTap's). Any state plays Little PrimalTap's default as measured on refcap030:
# 113 ms (the echo 6 samples later), no feedback, mix 50 % on a linear law (dry and echo −6 dB: Echoform's equal-power Mix
# at 2/3 with the Output at −4.8 dB), a steep low-pass at 12.3 kHz (Age) and its droop (High cut), no LFO
lynx = Echoform
preset = Mix=0.666667; Output=0.367466; Time L=0.113125; Mode=0.541667; Mod depth=0; Age=0.221; High cut=0.45; Feedback=0
names = Little PrimalTap; LittlePrimalTap
# round 190kv: its factory presets (recognised by the payload's fingerprint) play their own settings
translate = soundtoys-factory

# Valhalla delay / modulation plugins -> LYNX's delay / modulation suite (round 101). Their saved state is a JUCE
# XML block holding every parameter as its normalised value [DATA, EXEC]; the LYNX effects use the same value laws,
# measured black-box on the official demos (docs/analise/REA_rodada101.md §2-§6), so most settings map one to one.
# [derived] VST3 class IDs: Steinberg's VST2-compatible UID ("VST" + the VST2 ID found in the state's FBCh header +
# the first 9 letters of the lower-case name), in FL's byte order; the same rule reproduces ValhallaVintageVerb's ID
# read from real projects.
[valhalla-delay]
product = ValhallaDelay
vendor = Valhalla DSP
lynx = Echoform
vst3 = 64545356614c7679616c68616c6c6164
names = ValhallaDelay
mix = 1
# round 190ly: the ValhallaDelay role's loop laws (Echoform's hidden valhallaLaw, #115 since the 0.1.30 rollup step 10): diffusion inside the echo time,
# the measured loop gain over Feedback. Only a translated ValhallaDelay runs them
replaced = #115=1
map = xml:Mix -> Mix
# styles: Single, Dual, Ratio, PingPong, Quad onto Echoform's order (Single, Ratio, Quad, Dual, Ping-pong)
map = xml:DelayStyle -> Style | steps 0:0.1 0.19:0.7 0.39:0.3 0.59:0.9 0.79:0.5
map = xml:DelayLSync -> Sync L
map = xml:DelayLNote -> Note L
map = xml:DelayL_Ms -> Time L
map = xml:DelayRSync -> Sync R
map = xml:DelayRNote -> Note R
map = xml:DelayR_Ms -> Time R
map = xml:DelaySpread -> Spread
map = xml:DelaySpacing -> Spacing
map = xml:DelayRatio -> Ratio
# round 137: the quad taps and Repeat / Swell (Echoform has them since round 135w; the same on / off values)
map = xml:TapA -> Tap A
map = xml:TapB -> Tap B
map = xml:TapC -> Tap C
map = xml:TapD -> Tap D
map = xml:RepeatSwell -> Swell
map = xml:Feedback -> Feedback
map = xml:Width -> Width
map = xml:DriveIn -> Drive
map = xml:Age -> Age
map = xml:Diffusion -> Diffusion
map = xml:DiffSize -> Diffusion size
map = xml:LowCut -> Low cut
map = xml:HighCut -> High cut
map = xml:ModRate -> Mod rate
map = xml:ModDepth -> Mod depth
map = xml:Wow -> Wow
map = xml:Flutter -> Flutter
map = xml:FreqShift -> Shift
map = xml:FreqDetune -> Shift detune
map = xml:PitchShift -> Pitch
map = xml:PitchDetune -> Pitch detune
map = xml:Ducking -> Ducking
# round 137: Era (Past below 2/3, Present, Future at the top; measured on the demo's own value texts)
map = xml:Era -> Era | steps 0:0 0.6662:0.5 0.9995:1
# the 17 modes (index floor (24 v)) onto Echoform's 12 characters: Tape, HiFi, BBD, Digital, Ghost (shifter), Pitch,
# RevPitch (reverse), BBDuck (bucket), Clarity (clean), DuckTape (tape), PitchDuck (pitch), LoFi, Quartz (clean),
# PhaserDDL (phaser), RichPitch (detune), ChromeTape (tape), Analog; the "duck" variants' built-in ducking is not kept
map = xml:Mode -> Mode | steps 0:0.041667 0.0828:0.208333 0.1245:0.291667 0.1662:0.458333 0.2078:0.708333 0.2495:0.791667 0.2912:0.875 0.3328:0.291667 0.3745:0.541667 0.4162:0.041667 0.4578:0.791667 0.4995:0.125 0.5412:0.541667 0.5828:0.625 0.6245:0.958333 0.6662:0.041667 0.7078:0.375 0.7495:0.041667
# round 190ca measured the Tape mode's echoes of drums, music and a vocal 2.1 / 1.2 / 1.8 dB louder than the reference's
# while a single impulse came out 0.9 dB quieter (the level laws differ with the signal) and set Output -1.67 dB. Round
# 190dl: Echoform's measured tape stage (Law = Measured, every new instance) has that level law itself (a record gain
# with memory, fitted on the same renders), so the translation leaves Output at 0 dB again

[valhalla-freqecho]
product = ValhallaFreqEcho
vendor = Valhalla DSP
lynx = Spiral Echo
vst3 = 4654535645717668616c68616c6c6166
names = ValhallaFreqEcho
mix = 1
map = xml:wetDryMix -> Mix
map = xml:shift -> Shift
map = xml:delay -> Delay
map = xml:sync -> Sync
map = xml:feedback -> Feedback
map = xml:lowCut -> Low cut
map = xml:highCut -> High cut
map = xml:stereo -> Stereo

[valhalla-spacemodulator]
product = ValhallaSpaceModulator
vendor = Valhalla DSP
lynx = Orbit
vst3 = 535453564d707664616c68616c6c6173
names = ValhallaSpaceModulator
mix = 1
# round 190mb: the reference's wet level per mode on Orbit's voices (Orbit's hidden smLaw, #7). Only a translated
# SpaceModulator runs it. (Its mode order, read back from the plug-in, is Orbit's: the Mode map stays direct)
# round 190mj: and the reference's own voices per mode (Orbit's hidden voiceLaw, #8), measured on click-train probes
replaced = #7=1; #8=1
map = xml:wetDry -> Mix
map = xml:rate -> Rate
map = xml:depth -> Depth
map = xml:feedback -> Feedback
map = xml:manual -> Manual
map = xml:Mode -> Mode

[valhalla-ubermod]
product = ValhallaUberMod
vendor = Valhalla DSP
lynx = Lattice Mod
vst3 = 7554535665627672616c68616c6c6175
names = ValhallaUberMod
mix = 1
map = xml:Mix -> Mix
map = xml:Depth -> Depth
map = xml:StereoWidth -> Width
map = xml:Delay -> Delay
map = xml:Feedback -> Feedback
map = xml:Spread -> Spread
map = xml:Slope -> Slope
map = xml:Skew -> Skew
map = xml:Random -> Random
map = xml:TapGain -> Tap gain
map = xml:Diffusion -> Diffusion
map = xml:DiffSize -> Diffusion size
map = xml:DiffModRate -> Diffusion rate
map = xml:DiffModDepth -> Diffusion depth
map = xml:LowCut -> Low cut
map = xml:HighCut -> High cut
map = xml:SpatialXover -> Crossover
map = xml:DetuneRate -> Detune rate
map = xml:DetuneDepth -> Detune depth
map = xml:VibratoRate -> Vibrato rate
map = xml:VibratoDepth -> Vibrato depth
map = xml:OverMod -> Over-mod
map = xml:DriveInGain -> Drive in
map = xml:DriveOutGain -> Drive out
map = xml:DriveNoiseGain -> Noise
map = xml:FeedbackRotate -> Rotate
map = xml:SmoothingTime -> Smoothing
map = xml:ColorMode -> Colour
map = xml:type -> Taps
map = xml:DiffEnable -> Diffusion on
map = xml:Drive -> Drive on
map = xml:DrivePrePost -> Drive post
map = xml:Speed -> Half speed
# round 137: InputPan (0-8, the same value law; its routes measured black-box, REA_rodada137 §4)
map = xml:InputPan -> Input pan
# round 144: DelaySync (floor (17 v): free, straight, dotted, triplet groups — measured, REA_rodada144a §1), the same value law
map = xml:DelaySync -> Delay sync

[fabfilter-timeless]
product = FabFilter Timeless
vendor = FabFilter
# round 190kw: LYNX's multi-mode echo (was Fruity Delay 3 at FL's default, 2.37 / 10 on refcap030's Timeless 3 bank): a
# Timeless 3 state (component state "FFBS", 1007 values) is translated onto Echoform's Clean mode with the line law
# measured on the reference (hidden #109: its dry / wet law, read filter and wide limit): delay time / sync / time pan,
# feedback (ping pong, pan, cross mix), mix, stereo width, wet level / pan, the filters in use, drive, diffuse, freeze
# (docs/PARITY.md "Round 190kw"). Without a readable state (Timeless 2): the reference's default, a single 350 ms echo
# without feedback at Mix 50 % (the dry at unity)
lynx = Echoform
names = FabFilter Timeless 2; FabFilter Timeless 3; Timeless 2; Timeless 3
translate = timeless3
preset = Mode=0.541667; Style=0.1; Sync L=0; Sync R=0; Time L=0.35; Time R=0.35; Feedback=0; Mix=0.5; Width=1; Low cut=0.002764; High cut=1; Age=0; Mod depth=0; Wow=0; Flutter=0; Drive=0; #109=1

# ---------------------------------------------------------------- limiters -> Limiter (ceiling -0.3 dB)
[waves-l-series]
product = Waves L1 / L2 / L3
vendor = Waves
lynx = Limiter
waves = L1; L2; L3; L3-16; L3-LL Multi; L4
# round 190jh: an L2 state's RealWorld list is translated (threshold = the input gain, out ceiling, release; ARC = the
# Limiter's shortest release), measured on refcap182's L2 programme captures (docs/PARITY.md "Round 190jh")
translate = waves-l2

[fabfilter-pro-l]
product = FabFilter Pro-L
vendor = FabFilter
lynx = Apex Limiter
names = FabFilter Pro-L; FabFilter Pro-L 2; Pro-L; Pro-L 2
# round tp172b: a Pro-L 2 state (component "FabF", 32 values, measured black-box) is translated: gain, style, look-ahead,
# attack, release, channel links, oversampling, true peak, dither, noise shaping, DC filter, side chain, output level
translate = pro-l2

# ---------------------------------------------------------------- compressors -> Compressor
[waves-rcomp]
product = Renaissance Compressor
vendor = Waves
lynx = Compressor
# [DATA] class ID (stereo component) and <PluginName> from real projects
vst3 = 5554535643527253636f6d7072657373
waves = RComp
# round 113: its RealWorld list is translated (threshold, ratio, attack, release, gain; measured on the official
# trial, docs/analise/REA_rodada113.md §3c). Without a readable state: a gentle default (2:1 above -15 dBFS, auto gain)
translate = waves-rcomp
preset = Threshold=0.75; Ratio=0.0526; Auto gain=1

[waves-cla-2a]
product = CLA-2A
vendor = Waves
lynx = Glow Leveler
# [DATA] class ID (stereo component) and <PluginName> from real projects
vst3 = 4c545356324163536c612d3261207374
waves = CLA-2A
# LYNX's optical leveler (round 96). Round 113: gain, peak reduction and comp / limit are translated from the
# RealWorld list (measured on the official trial, REA_rodada113 §3c); without a readable state light leveling
preset = Peak reduction=0.30; Gain=0.067
translate = waves-cla-2a

[waves-cla-76]
product = CLA-76
vendor = Waves
lynx = Crest Compressor
waves = CLA-76
# round 190ky: Crest's FET law (a feedback limiter, LYNX's own model of the structure REA showed in the reference's DSP,
# fitted on our demo-mode probes: docs/PARITY.md "Round 190ky", docs/analise/REA_rodada190ky.md); the RealWorld list is
# translated (Input / Output by their measured gains, attack, release, ratio, revision, comp off, mix, trim). Was the Bus
# style fitted around one factory state (rounds 127 / 148 / 190jh). Without a readable state: a light 4:1 at Waves' defaults
translate = waves-cla-76
preset = Style=0.9; Threshold=0.6; Ratio=0.546; Knee=0.13; Range=0.53; Auto gain=1

# round 190kt: the console bus compressor on Crest's Bus style with its console law (a feedback compressor, LYNX's own
# model of the structure REA showed in the reference's DSP, fitted on our demo-mode probes: docs/PARITY.md "Round 190kt",
# docs/analise/REA_rodada190kt.md). Was Compressor's classic voicing (round 190jh). Without a readable state: Crest's
# Bus style at its top threshold (the reference's default, +15, reduces nothing on programme)
[waves-sslcomp]
product = SSLComp
vendor = Waves
lynx = Crest Compressor
waves = SSLComp
translate = waves-sslcomp-bus
preset = Style=0.9; Threshold=1

[waves-compressors]
product = Waves compressor (CLA-3A / C1)
vendor = Waves
lynx = Compressor
waves = CLA-3A; C1 comp; C1comp
preset = Threshold=0.75; Ratio=0.0526; Auto gain=1
# round 190jh: an SSLComp state's RealWorld list is translated (threshold, ratio, attack, release, make-up, mix),
# measured on refcap182's SSLComp programme captures; the others keep the preset
translate = waves-sslcomp

[fabfilter-pro-c]
product = FabFilter Pro-C
vendor = FabFilter
lynx = Crest Compressor
names = FabFilter Pro-C 2; FabFilter Pro-C 3; Pro-C 2; Pro-C 3
# LYNX's style compressor (round 108), fitted to our black-box measurements (MEASURE_fabfilter §2); a Pro-C 3 state
# (component state "FFBS", 100 values) is translated: style, threshold, ratio, knee, range, attack, release, hold,
# look-ahead, character, side-chain EQ (3 bands), levels, mix, oversampling. Pro-C 2 states keep the defaults.
translate = pro-c3
# auto gain on by default (round 107): keeps the level when the state is not readable
preset = Auto gain=1

[fabfilter-pro-mb]
product = FabFilter Pro-MB
vendor = FabFilter
lynx = Prism Multiband
names = FabFilter Pro-MB; Pro-MB
# LYNX's 4-band dynamics (round 108, MEASURE_fabfilter §6 / §12.4): the enabled bands are laid out low → high on
# Prism's four bands (gaps become bypassed bands), with threshold, ratio, range, mode, knee, attack / release %,
# level, solo, look-ahead, mix and levels. Without a readable state the bands start at a gentle -12 dB range.
translate = pro-mb

[fabfilter-pro-g]
product = FabFilter Pro-G
vendor = FabFilter
lynx = Sentry Gate
names = FabFilter Pro-G; Pro-G
# LYNX's gate / expander (round 108, MEASURE_fabfilter §7): every setting of the state is translated (style,
# thresholds, ratios, range, attack, release, hold, knee, look-ahead, side-chain filters, wet / dry, output)
translate = pro-g

# ---------------------------------------------------------------- EQs and channel strips -> Parametric EQ (flat)
[waves-ssl-channel]
product = SSL E-Channel
vendor = Waves
lynx = Ridge Strip
# [DATA] class ID (stereo component) and <PluginName> from real projects. Round 123: Ridge Strip's "E" voicing is the
# console measured black-box on the official trial (every EQ band / filter from impulse responses, the feedback
# compressor from stairs, bursts and her takes), so the RealWorld list maps one to one (REA_rodada123.md)
vst3 = 5354535648437353736c6368616e6e65
waves = SSLChannel
translate = waves-ssl-channel

# round 190mm: the G-series channel (no entry before: such projects lost the plug-in). Its RealWorld list has the E
# channel's layout (55 = LMF ÷3, 56 = HMF ×3; LF / HF are shelves only), translated onto Ridge Strip's measured E
# console like the SSL E-Channel; scored on our demo-mode captures (docs/analise/REA_rodada190mm.md §4)
[waves-ssl-g-channel]
product = SSL G-Channel
vendor = Waves
lynx = Ridge Strip
waves = SSLGChannel
translate = waves-ssl-g-channel

[ssl-native-channel]
product = SSL Native Channel Strip / 4K E
vendor = Solid State Logic
lynx = Ridge Strip
names = SSL Native Channel Strip 2; SSL Native Channel Strip; SSL 4K E; SSL 4K B; SSL 4K G; Vocalstrip 2; SSL Native Vocalstrip 2
# round tp172c: a Channel Strip 2 state (the same XML form) to Ridge's Modern voicing, measured black-box on its trial
# (E / G EQ, filters, compressor, gate); 4K G (Black) and 4K B (Brown; its stepped compressor, slice 4) to the 4K voicing
# round 145: a Vocalstrip 2 state (XML, the original's own units) is translated to Ridge's Vocal strip voicing, measured
# black-box on the official trial (de-esser, de-ploser, EQ, compander, order; REA_rodada145 §2); round 148: a 4K E state
# (the same XML form) to Ridge's 4K voicing, measured on the 4K E trial (REA_rodada148 §2); the other strips' states are
# not read (Ridge at its defaults)
translate = ssl-vocalstrip-2

# round 145: the rest of Complete Access (Slate Digital, Solid State Logic, LiquidSonics, sonible, Harrison; official
# trials on this PC) by role only — their states are not read (not in her corpus, not measured): LYNX's effect for
# the same job at its defaults, so a project that used them still plays a sensible chain
[complete-access-strips]
product = channel strips (Slate Virtual Mix Rack)
vendor = Complete Access (role)
lynx = Ridge Strip
names = Virtual Mix Rack; VBC Rack

# round tp172c6: SSL Native Drumstrip -> Ridge's gate and trims; tp172c8: onto Shell Channel, LYNX's drum channel strip
# (gate, transient shaper, low / high enhancers, listen-mic compressor, process order, dry / wet)
[ssl-drumstrip]
product = Drumstrip (drum channel strip)
vendor = Solid State Logic (Complete Access)
lynx = Shell Channel
names = SSL Native Drumstrip v6; SSL Native Drumstrip; Drumstrip
translate = ssl-drumstrip

# round tp172c6: SSL Guitarstrip -> Ridge's own engine (EQ, filters, compressor) with the DRIVE section on the Guitar amp /
# Bass amp models, measured black-box on its trial; tp172c8: onto Fret Channel, LYNX's guitar / bass channel strip (phase
# correction, EQ, compressor, amp with its voicings, output mix)
[ssl-guitarstrip]
product = Guitarstrip (guitar / bass channel strip)
vendor = Solid State Logic (Complete Access)
lynx = Fret Channel
names = SSL Guitarstrip; Guitarstrip
translate = ssl-guitarstrip

# round tp172c6: Slate VCC Channel -> the console's measured model (the drive and the trims read from its state);
# tp172c7: onto Kiln Channel, LYNX's console channel (console, drive, trims, noise, group, group bypass, main gains)
[vcc-channel]
product = VCC Channel (console emulation)
vendor = Slate Digital (Complete Access)
lynx = Kiln Channel
names = VM VCC Channel; VCC Channel
translate = vcc-channel

# round tp172c5: Harrison 32Classic and MPC channel strips -> Ridge's own engine (brown curve), their states read and
# translated in the originals' units by laws fitted black-box on the official trials (EQ bands and filters, compressor
# with the 32C's auto make-up, gate / expander, trims); tp172c6: the 32C's saturator on Ridge's DRIVE section (Saturate);
# the MPC's de-esser / denoiser are not reproduced yet
[harrison-strips]
product = Harrison 32Classic / MPC channel strips
vendor = Harrison
lynx = Ridge Strip
names = Harrison 32C; Harrison_32ClassicChannelStrip; Harrison 32Classic; Harrison 32Classic Channel Strip; Harrison_MPCChannelStrip; Harrison MPC Channel Strip
translate = harrison-strip

[complete-access-bus-comps]
product = bus / smart compressors (SSL Bus Compressor 2, G3, VBC, sonible smart:comp, pure:comp)
vendor = Complete Access (role)
lynx = Crest Compressor
# round 190ar: the references with a fitted setting map load at the mapped settings (core/FittedMaps.inc)
translate = fitted-map
names = SSL Native Bus Compressor 2; SSL 360 Link Bus Compressor; SSL Native X-Comp v6; SSL Fusion HF Compressor; VBC FG-Grey; VBC FG-MU; VBC FG-Red; smartcomp3; smartcomp2; purecomp; learncomp; Harrison_LookaheadCompressor; Harrison_MPCCompressor; VM FG-Stress; VM FG-Bomber

[complete-access-vintage-comps]
product = vintage compressor models (Slate FG-116 / FG-76 / FG-401 / FG-A / FG-Dynamics, SSL X-ValveComp)
vendor = Complete Access (role)
lynx = Compressor
translate = fitted-map
names = VM FG-116; VM FG-116 Modern; VM FG-116 Vintage; VM FG-76; VM FG-401; VM FG-A; VM FG-Dynamics; VM The Monster; SSL Native X-ValveComp v6; MO-TT

[complete-access-optos]
product = optical levelers (Slate FG-2A, SD-3A, Custom Opto)
vendor = Complete Access (role)
lynx = Glow Leveler
names = VM FG-2A; VM SD-3A; VM Custom Opto

[complete-access-limiters]
product = limiters (Slate FG-X 2, SSL X-Limit, sonible smart:limit, pure:limit)
vendor = Complete Access (role)
lynx = Apex Limiter
translate = fitted-map
names = FG-X 2; FG-X; SSL X-Limit; smartlimit; purelimit; learnlimit; Bus Clipper

[eiosis-aireq]
product = AirEQ (Eiosis AirEQ, Slate VM AirEQ Air / Earth)
vendor = Eiosis (Slate Digital)
lynx = Facet EQ
# round 190ln: the state is translated in physical units (cuts, Earth / Air shelves, five bells / shelves, strength, mid /
# side placement, trims); laws and shapes measured on the references' renders, structure read statically
# (docs/analise/REA_rodada190ln.md §3). Without a readable state: Facet flat, as before
translate = eiosis-aireq
names = Eiosis AirEQ; Eiosis AirEQ 5.1; AirEQ; VM AirEQ Air; VM AirEQ Earth

[slate-infinity-eq]
product = Infinity EQ
vendor = Slate Digital
lynx = Facet EQ
# round 190ln: the state is translated in physical units (the first eight enabled bands of 24: cuts, shelves, bells by
# width, notch, tilt, dynamics, channel placement, output); laws and shapes measured on the reference's renders
# (docs/analise/REA_rodada190ln.md §4). Without a readable state: Facet flat, as before
translate = slate-infinity-eq
names = Inf EQ; Infinity EQ

[complete-access-eqs]
product = EQs (Slate FG-73 / FG-N / FG-S / SD-PE1 / CS-EQ, SSL X-EQ 2, sonible smart:EQ)
vendor = Complete Access (role)
lynx = Facet EQ
names = VM FG-73; VM FG-N; VM FG-S; VM SD-PE1; VM CS-EQ; VM CS-Lift; SSL Native X-EQ 2; SSL Fusion Violet EQ; smartEQ4; smartEQ3; pureeq; learneq; Harrison_LegacyEQ; Harrison_MasteringEQ

[complete-access-deessers]
product = de-essers (SSL DeEss, Slate FG-DS 902, Eiosis E2Deesser, sonible smart:deess)
vendor = Complete Access (role)
lynx = Hush De-esser
names = SSL DeEss; VM FG-DS 902; Eiosis E2Deesser; smartdeess; puredeess; Harrison_De-Esser

[complete-access-gates]
product = gates (SSL X-Gate, Slate Gate Classic / Drums, Harrison Spectral Gate)
vendor = Complete Access (role)
lynx = Sentry Gate
translate = fitted-map
names = SSL X-Gate; VM Gate Classic; Harrison_SpectralGate

# round 190dm: the three-band bus compressor stands in on Prism Multiband (three bands on its crossovers, set alike), at its
# setting map's default (fitted black-box on its probes, /mnt/e/lynx-work/dyn190dm/fit): every bank setting played
# through this preset scores 4.25 / 2.76 (tp172c / programme) against Crest's defaults 2.50 / 2.36. (MO-TT stays on the
# Compressor: on Prism its map wins at matched settings, but its default as a stand-in scores 2.92 / 2.48 against 3.08 / 2.56.)
[three-band-bus-compressor]
product = three-band bus compressor (SSL G3 MultiBusComp)
vendor = Complete Access (role)
lynx = Prism Multiband
names = SSL G3 MultiBusComp
preset = Bands=0.4; Band layout=0; Crossover 1=0.216712; Crossover 2=0.828259; Slope=0.5; Mix=1; Processing=1; B1 threshold=0.97449; B1 ratio=0.47828; B1 range=0.0; B1 knee=0.5; B1 attack=0.33953; B1 release=0.53006; B1 level=0.48994; B2 threshold=0.97449; B2 ratio=0.47828; B2 range=0.0; B2 knee=0.5; B2 attack=0.33953; B2 release=0.53006; B2 level=0.48994; B3 threshold=0.97449; B3 ratio=0.47828; B3 range=0.0; B3 knee=0.5; B3 attack=0.33953; B3 release=0.53006; B3 level=0.48994

# round 190dm: the drum gate stands in on Sentry Gate's transient trigger, at the reference's default settings (its laws
# measured on its probes: threshold -60 dB, range 100 dB, release 500 ms, hold 46.75 ms, Mid shape, sensitivity 5): every
# bank setting played through this preset scores 4.12 / 3.41 (tp172c / programme) against the level gate's 2.25 / 1.73
[drum-gate]
product = drum gate (Slate Gate Drums)
vendor = Complete Access (role)
lynx = Sentry Gate
names = VM Gate Drums
preset = Trigger=1; Threshold=0; Range=1; Attack=0.1316; Release=0.46416; Hold=0.43243; Knee=0; Release shape=0.5; Sensitivity=0.44444

[complete-access-reverbs]
product = reverbs (LiquidSonics Lustrous Plates / Seventh Heaven / Cinematic Rooms, Slate VerbSuite Classics, SSL FlexVerb / PlateVerb / SpringVerb, sonible smart:reverb)
vendor = Complete Access (role)
lynx = Foil Plate
names = Lustrous Plates; Seventh Heaven; Seventh Heaven Professional; Cinematic Rooms; Cinematic Rooms Professional; Illusion; VerbSuite Classics; SSL Native FlexVerb; SSL PlateVerb; SSL SpringVerb; SSL GateVerb; smartreverb2; smartreverb; pureverb; learnreverb; Vocal Reverb
preset = Decay=0.3; Mix=1; Law=0
mix = 0.25
# round 190le: a Lustrous Plates state (its plain ValueTree) gets round 190ca's fitted Foil setting (translateLustrousPlates);
# the other devices keep the role preset or their default line below
translate = lustrous-plates
# round 190ca: four of these devices at their own default setting, from Foil setting maps fitted on physical measurements of
# each device's probe renders (decay per band, onset, dry gain, wet energy and band balance, echo density, L/R correlation,
# band limit; the lab folder nebula190ca/maps, fitverb.py). FlexVerb and VerbSuite default to 100 % wet, the two SSL plates
# to an even mix. Both shelves sit at 700 Hz: equal gains there are a flat wet gain (Foil has no wet level control).
# round 190cm: FlexVerb and VerbSuite keep the role's 25 % wet (mix=0.25 = the slot's dry/wet, the effect itself all wet as
# in `preset`): no state of theirs is translated, so the mix a project used is unknown, and before round 190ca their
# stand-in opened at 25 % — an import must not suddenly get wetter. The fitted character (decay, size, EQ, type) stays.
default = SSL PlateVerb | Mix=0.2687; Predelay=0.4168; Decay=0.3028; Size=1.0000; Width=0.5000; Mod rate=0.0000; Mod depth=1.0000; Low EQ freq=0.7420; Low EQ gain=0.7917; High EQ freq=0.0606; High EQ gain=1.0000; Type=0.2900; Low cut=0.3268; Voicing=1.0000
default = SSL SpringVerb | Mix=0.1933; Predelay=0.0000; Decay=0.4877; Size=1.0000; Width=0.5000; Mod rate=0.0000; Mod depth=0.2309; Low EQ freq=0.7420; Low EQ gain=1.0000; High EQ freq=0.0606; High EQ gain=0.9915; Type=0.3750; Low cut=0.3764; Voicing=0.0000
default = SSL Native FlexVerb | Mix=1.0000; Predelay=0.0000; Decay=0.0541; Size=0.2500; Width=0.4694; Mod rate=0.0000; Mod depth=0.0768; Low EQ freq=0.7420; Low EQ gain=0.8524; High EQ freq=0.0606; High EQ gain=0.9149; Type=0.8750; Low cut=0.5996; Voicing=0.0000; mix=0.25
default = VerbSuite Classics | Mix=1.0000; Predelay=0.1351; Decay=0.2780; Size=1.0000; Width=0.5000; Mod rate=0.0000; Mod depth=0.0000; Low EQ freq=0.7420; Low EQ gain=0.2242; High EQ freq=0.0606; High EQ gain=0.5054; Type=0.2900; Low cut=0.0000; Voicing=1.0000; mix=0.25

[complete-access-delays]
product = delays (SSL X-Echo / X-Delay, Slate Stellar Echo SD-201, Harrison 3D Delay)
vendor = Complete Access (role)
lynx = Echoform
# round 190dl: these devices keep the Classic law (the measured tape stage is ValhallaDelay's; on the bank it lowered
# the multi-head tape row's tail score 2.72 -> 2.28)
preset = Mode=0.0415; Sync L=0.6248; Note L=0.4498; Feedback=0.125; Mix=0.25; Law=0
names = SSL Native X-Echo; SSL X-Delay; Stellar Echo SD-201; Harrison_3DDelay

# round 190lb: D16 Group Repeater (a tape / analog delay modeller, 0.1 .. 1000 ms per channel, feedback with its own
# loop filters; the public manual, BLACKBOX_rodada190lb §7). Its code is PACE-encrypted and its trial expired before
# any capture, and no saved state of it was available: spec-based, unscored. It plays the delay role's quarter-note
# preset (as the other tape-style delays above do); its own settings are not translated
[d16-repeater]
product = Repeater
vendor = D16 Group
lynx = Echoform
preset = Mode=0.0415; Sync L=0.6248; Note L=0.4498; Feedback=0.125; Mix=0.25; Law=0
names = Repeater

[complete-access-saturators]
product = saturators (Slate Heatwave / Revival, SSL Fusion Vintage Drive / X-Saturator, Harrison Tape Saturator)
vendor = Complete Access (role)
lynx = Ember Saturator
translate = fitted-map
names = Heatwave; VM Revival; SSL Fusion Vintage Drive; SSL Native X-Saturator v6; SSL Fusion Transformer; Harrison Tape Saturator

[complete-access-tuners]
product = pitch correction (Slate MetaTune)
vendor = Complete Access (role)
lynx = LYNX Tune
names = MetaTune

[waves-s1-imager]
product = S1 Imager
vendor = Waves
lynx = Stereo Shaper
# round 124: the width / rotation / gain matrix measured on the official trial is set exactly on the Stereo Shaper's
# matrix (docs/analise/REA_rodada124_extras.md §4); without a readable state the slot stays neutral
waves = S1 Imager; S1 Imager Stereo
translate = waves-s1-imager

[waves-c4]
product = C4 Multiband Parametric Processor
vendor = Waves
lynx = Prism Multiband
waves = C4
# round 190mg: the four-band dynamics role (no entry before: such projects lost the plug-in). Its RealWorld list is
# translated onto Prism's four bands, and Prism's hidden C4 law runs the C4's own structure (in-phase crossovers with its
# Q, the rational gain law with its knee, look-ahead and two-stage release), fitted on our Waves-demo probes
# (docs/analise/REA_rodada190mg.md §2)
translate = waves-c4

# round 190mm (scheps): the multi-module channel strip role (no entry before: such projects lost the plug-in). Its five
# modules (Pre, Gate, DS2, EQ, Comp), their on / off and the module order are read from the state and run by Ridge
# Strip's hidden omni law: LYNX's own model of each module, fitted on our Waves-demo probes (EQ shapes, filters, thump,
# saturation, the compressor types with their automatic make-up; docs/analise/REA_rodada190mm_scheps.md)
[waves-scheps-omni]
product = Scheps Omni Channel
vendor = Waves
lynx = Ridge Strip
waves = Scheps Omni Channel; Scheps Omni Channel 2
translate = waves-scheps-omni

# ---------------------------------------------------------------- round 190mm (sub-round dyn): Waves without a stand-in
# before (such projects lost the plug-in). Each law is LYNX's own model of the structure REA read in the reference's DSP,
# every constant fitted on our demo-mode probes (docs/analise/REA_rodada190mm_dyn.md)
[waves-rvox]
product = Renaissance Vox
vendor = Waves
lynx = Compressor
waves = Renaissance Vox; RVox
# the one-knob vocal compressor on Compressor's hidden Vox law: the threshold with its automatic make-up, the gate and
# the output gain. Without a readable state: Compressor at a 0 dBFS threshold (the reference's default compresses nothing)
translate = waves-rvox
preset = Threshold=1

[waves-rdeesser]
product = Renaissance DeEsser
vendor = Waves
lynx = Hush De-esser
waves = RDeEsser; Renaissance DeEsser
# the split / wide-band de-esser on Hush's hidden Renaissance de-esser law (its crossover, the threshold that rises with
# the level below the band, the Renaissance smoother): threshold, range, frequency, high-pass / band-pass, split /
# wide-band. Without a readable state: Hush's own engine at its defaults
translate = waves-rdeesser

[waves-c6]
product = C6 Multiband Compressor
vendor = Waves
lynx = Prism Multiband
waves = C6; C6-SideChain
# the C4's four crossover bands on Prism's C4 law (round 190mg) and the C6's two floating dynamic bands on the law's hidden
# floating bands (a band-pass of the crossovers' sum through the same gain law and smoother)
translate = waves-c6

[waves-api-2500]
product = API-2500
vendor = Waves
lynx = Compressor
waves = API-2500
# the VCA bus compressor on Compressor's hidden bus law: threshold, ratio, attack, release (incl. variable), knee,
# thrust, type (feed-forward / feedback), make-up (auto / manual), mix, trim. Was the generic Waves compressor entry
# (Compressor preset). Without a readable state: that preset
translate = waves-api-2500
preset = Threshold=0.75; Ratio=0.0526; Auto gain=1

[waves-rbass]
product = Renaissance Bass
vendor = Waves
lynx = Low Lifter
waves = Renaissance Bass; RBass
# the psycho-acoustic bass enhancer on Low Lifter's hidden bass law: its crossover at Frequency, the harmonics of the band
# below it at Intensity, the original bass in / out, the output gain. Without a readable state: Low Lifter's default
translate = waves-rbass

[waves-maxxbass]
product = MaxxBass
vendor = Waves
lynx = Low Lifter
waves = MaxxBass
# the same bass law in the MaxxBass role: input gain, frequency, original bass gain, harmonics gain
translate = waves-maxxbass

[waves-vitamin]
product = Vitamin
vendor = Waves
lynx = Aether
waves = Vitamin
# the five-band harmonic enhancer on Aether's hidden Vitamin law: the four crossovers, each band's gain, the direct gain
translate = waves-vitamin

[waves-ar-plates]
product = Abbey Road Reverb Plates
vendor = Waves
lynx = Foil Plate
waves = Abbey Road Reverb Plates; Abbey Road Plates
# round 190mg: the plate role (no entry before: such projects lost the plug-in); its decay (the plate and Damper as the
# reference combines them), pre-delay, treble and bass cut on Foil Plate's measured plate voicing, 100 % wet
translate = waves-ar-plates
preset = Mix=1; Voicing=1

[waves-atlas]
product = Atlas Reverb
vendor = Waves
lynx = Atrium
waves = Atlas Reverb
# round 190mg: the room / hall role (no entry before); its decay and pre-delay on Atrium, 100 % wet
translate = waves-atlas
preset = Mix=1

[waves-puigtec]
product = PuigTec EQP1A
vendor = Waves
lynx = Facet EQ
waves = PuigTec EQP1A; PuigTec EQP-1A; EQP1A
# round 190lf: the Pultec-style program EQ role (no entry before: such projects lost the plug-in). Its RealWorld list
# is translated onto eight Facet bands (low boost / atten shelves, the high boost bell, the high atten shelf and the
# reference's own flat response), every value fitted on our Waves-demo probes (docs/analise/REA_rodada190lf.md §3)
translate = waves-puigtec

[waves-eqs]
product = Waves EQ (SSL EQ)
vendor = Waves
lynx = Parametric EQ
# round 190mm: Renaissance EQ and Q10 have their own entries below
waves = SSLEQ

# round 190mm: Renaissance EQ (REQ 2 / 4 / 6) and Q10 on Facet EQ's Waves design law — every band shape identified on our
# demo-mode impulse responses (docs/analise/REA_rodada190mm.md §2: the bell's prescribed-Nyquist-gain design, the shelves'
# shared-s-term law, the resonant shelves, the 18 dB/oct cuts; Q10's bandwidth-prewarped bells, first-order shelves,
# Butterworth cuts), the RealWorld list translated band by band (no entry before: a flat Parametric EQ)
[waves-req]
product = Renaissance Equalizer (REQ)
vendor = Waves
lynx = Facet EQ
waves = REQ; REQ 2; REQ 4; REQ 6
translate = waves-req

# round 190mm: the API-550A / 550B / 560 EQs on Facet EQ (no entry before): every control position probed on our demo-mode
# impulse responses and fitted with one Facet band each (core/WavesApiEq.h; docs/analise/REA_rodada190mm.md §3), plus the
# 550s' own flat response; the RealWorld list is translated band by band
[waves-api-550]
product = API 550A / 550B
vendor = Waves
lynx = Facet EQ
waves = API-550; API-550A; API-550B
translate = waves-api-550

# round 190mm: Renaissance Channel (no entry before) — its compressor is the Renaissance Compressor's, so it plays on
# Compressor's Renaissance law (round 190mg) with the law's hidden channel EQ (the Renaissance EQ's bands, Facet's Waves
# design law) before / after it as routed; the gate is not carried (docs/analise/REA_rodada190mm.md §4)
[waves-rchannel]
product = Renaissance Channel (RChannel)
vendor = Waves
lynx = Compressor
waves = RChannel
translate = waves-rchannel

[waves-api-560]
product = API 560
vendor = Waves
lynx = Facet EQ
waves = API-560
translate = waves-api-560

[waves-q10]
product = Q10 Equalizer
vendor = Waves
lynx = Facet EQ
waves = Q10
translate = waves-q10

[fabfilter-pro-q]
product = FabFilter Pro-Q
vendor = FabFilter
lynx = Facet EQ
names = FabFilter Pro-Q 2; FabFilter Pro-Q 3; FabFilter Pro-Q 4; Pro-Q 2; Pro-Q 3; Pro-Q 4
# round 124: a Pro-Q 4 state (component state "FFBS", 600 values) is translated band by band (shape, frequency, gain,
# Q, slope; processing mode, gain scale, output) — Facet's shapes are fitted to the official trial, so her curves
# null against the reference (docs/analise/REA_rodada124_extras.md §2). Other versions keep a flat curve.
translate = pro-q4

# ---------------------------------------------------------------- vocal tools -> LYNX's mixing suite (round 96)
[waves-deesser]
product = DeEsser
vendor = Waves
lynx = Hush De-esser
waves = DeEsser; DeEsser Stereo
# round 113: frequency, threshold, split / wideband, side-chain filter and monitor are translated from the RealWorld
# list (measured on the official trial, REA_rodada113 §3c); without a readable state a gentle default (5.5 kHz,
# -20 dBFS, at most 4 dB)
translate = waves-deesser
# round 165x: 5.5 kHz on the extended law's 2 … 20 kHz scale (0.487 on the old one)
preset = Frequency=0.4393; Threshold=0.667; Range=0.167

[fabfilter-pro-ds]
product = FabFilter Pro-DS
vendor = FabFilter
lynx = Hush De-esser
names = FabFilter Pro-DS; Pro-DS
# round 148: her two states (Single Vocal, wide band) -> Hush's measured vocal voicing (REA_rodada148 §3)
translate = pro-ds

[harrison-deesser]
product = Harrison De-Esser
vendor = Harrison
lynx = Hush De-esser
names = Harrison De-Esser; Harrison DeEsser

# round trans189d (issue #94): the two-knob transient designer role -> Strike Shaper (level-independent attack / sustain,
# output, parallel mix, limiter, side-chain filter); its states are not read (no trial on this PC): Strike at its defaults
[spl-transient-designer]
product = Transient Designer
vendor = SPL
lynx = Strike Shaper
names = SPL Transient Designer; SPL Transient Designer Plus; Transient Designer Plus; SPL TD Plus; UAD SPL Transient Designer; SPL Transient Designer (UAD)

[slate-fresh-air]
product = Fresh Air
vendor = Slate Digital
lynx = Aether
names = Fresh Air; FreshAir
# round 113: its two air amounts are read from the state (freshAirAmounts); round 124: they drive Aether's dynamic
# air model, measured black-box on the official trial to match it sample for sample (REA_rodada124 §3)
translate = fresh-air

# ---------------------------------------------------------------- Kilohearts (round 190ln)
# The kHs snapins (kHs Essentials) and Faturator. Their state is a ZIP with state.json whose model holds every setting in
# the plug-in's own units (core/KiloheartsStates.inc); one translator ("kilohearts") sets the stand-in to those units.
# Round 190ln mapped them from the plug-ins' parameter texts and manuals (Slate's unlicensed builds rendered only their
# input); round 190nb measured the licensed kHs Essentials (Kilohearts' own build) and refitted the maps (REA_rodada190nb).
# Disperser plays on Facet EQ's hidden all-pass cascade (its structure read statically). Round 190nb: Ring Mod, Reverser,
# Resonator, Phase Distortion and Shaper play Kilohearts laws hidden in Effector (below). Round 190nh: Comb Filter, Chorus,
# Trance Gate, Phaser, Distortion, Bitcrush, Frequency Shifter and Ensemble too (their DSP read in HeartCore 2.4,
# REA_rodada190nh); a slot saved with the earlier stand-in keeps it. Round 190py: Flanger and Dual Delay too (FlangerDsp,
# DualdelayDsp; REA_rodada190py-khs).
[kilohearts-disperser]
product = Disperser
vendor = Kilohearts
lynx = Facet EQ
names = Disperser
translate = kilohearts

[khs-gain]
product = kHs Gain
vendor = Kilohearts
lynx = Utility
names = kHs Gain
translate = kilohearts

[khs-channel-mixer]
product = kHs Channel Mixer
vendor = Kilohearts
lynx = Utility
names = kHs Channel Mixer
translate = kilohearts

[khs-stereo]
product = kHs Stereo
vendor = Kilohearts
lynx = Utility
names = kHs Stereo
translate = kilohearts

[khs-haas]
product = kHs Haas
vendor = Kilohearts
lynx = Stereo Shaper
names = kHs Haas
translate = kilohearts

[khs-filter]
product = kHs Filter
vendor = Kilohearts
lynx = Facet EQ
names = kHs Filter
translate = kilohearts

[khs-3-band-eq]
product = kHs 3-Band EQ
vendor = Kilohearts
lynx = Facet EQ
names = kHs 3-Band EQ
translate = kilohearts

# round 190qz: Effector law 54 (VocalFilterDsp read in HeartCore); a slot saved on Facet EQ keeps it
[khs-formant-filter]
product = kHs Formant Filter
vendor = Kilohearts
lynx = Effector
names = kHs Formant Filter
translate = kilohearts

[khs-ladder-filter]
product = kHs Ladder Filter
vendor = Kilohearts
lynx = Filter
names = kHs Ladder Filter
translate = kilohearts

[khs-nonlinear-filter]
product = kHs Nonlinear Filter
vendor = Kilohearts
lynx = Effector
names = kHs Nonlinear Filter
translate = kilohearts

[khs-compressor]
product = kHs Compressor
vendor = Kilohearts
lynx = Compressor
names = kHs Compressor
translate = kilohearts

[khs-compactor]
product = kHs Compactor
vendor = Kilohearts
lynx = Compressor
names = kHs Compactor
translate = kilohearts

[khs-dynamics]
product = kHs Dynamics
vendor = Kilohearts
lynx = Compressor
names = kHs Dynamics
translate = kilohearts

[khs-limiter]
product = kHs Limiter
vendor = Kilohearts
lynx = Limiter
names = kHs Limiter
translate = kilohearts

# round 190qz: Effector law 56 (ClipperDsp read in HeartCore); a slot saved on Fruity Soft Clipper keeps it
[khs-clipper]
product = kHs Clipper
vendor = Kilohearts
lynx = Effector
names = kHs Clipper
translate = kilohearts

[khs-gate]
product = kHs Gate
vendor = Kilohearts
lynx = Sentry Gate
names = kHs Gate
translate = kilohearts

[khs-transient-shaper]
product = kHs Transient Shaper
vendor = Kilohearts
lynx = Strike Shaper
names = kHs Transient Shaper
translate = kilohearts

[khs-distortion]
product = kHs Distortion
vendor = Kilohearts
lynx = Effector
names = kHs Distortion
translate = kilohearts

[kilohearts-faturator]
product = Faturator
vendor = Kilohearts
lynx = Distortion
names = Faturator
translate = kilohearts

[khs-bitcrush]
product = kHs Bitcrush
vendor = Kilohearts
lynx = Effector
names = kHs Bitcrush
translate = kilohearts

[khs-frequency-shifter]
product = kHs Frequency Shifter
vendor = Kilohearts
lynx = Effector
names = kHs Frequency Shifter
translate = kilohearts

[khs-pitch-shifter]
product = kHs Pitch Shifter
vendor = Kilohearts
lynx = Pitch shift
names = kHs Pitch Shifter
translate = kilohearts

[khs-chorus]
product = kHs Chorus
vendor = Kilohearts
lynx = Effector
names = kHs Chorus
translate = kilohearts

[khs-ensemble]
product = kHs Ensemble
vendor = Kilohearts
lynx = Effector
names = kHs Ensemble
translate = kilohearts

[khs-phaser]
product = kHs Phaser
vendor = Kilohearts
lynx = Effector
names = kHs Phaser
translate = kilohearts

[khs-flanger]
product = kHs Flanger
vendor = Kilohearts
lynx = Effector
names = kHs Flanger
translate = kilohearts

[khs-reverb]
product = kHs Reverb
vendor = Kilohearts
lynx = Reeverb 2
names = kHs Reverb
translate = kilohearts

# round 190qz: Effector law 55 (DelayDsp read in HeartCore); a slot saved on Echoform keeps it
[khs-delay]
product = kHs Delay
vendor = Kilohearts
lynx = Effector
names = kHs Delay
translate = kilohearts

[khs-dual-delay]
product = kHs Dual Delay
vendor = Kilohearts
lynx = Effector
names = kHs Dual Delay
translate = kilohearts

[khs-tape-stop]
product = kHs Tape Stop
vendor = Kilohearts
lynx = Pocket Tape Stop
names = kHs Tape Stop
translate = kilohearts

[khs-comb-filter]
product = kHs Comb Filter
vendor = Kilohearts
lynx = Effector
names = kHs Comb Filter
translate = kilohearts

[khs-trance-gate]
product = kHs Trance Gate
vendor = Kilohearts
lynx = Effector
names = kHs Trance Gate
translate = kilohearts

# round 190nb: the five snapins without a LYNX effect of their own play Kilohearts laws hidden in FL's Effector
# (core/KiloheartsDsp.h), read statically in HeartCore 2.4 and measured on the licensed kHs Essentials.
[khs-ring-mod]
product = kHs Ring Mod
vendor = Kilohearts
lynx = Effector
names = kHs Ring Mod
translate = kilohearts

[khs-reverser]
product = kHs Reverser
vendor = Kilohearts
lynx = Effector
names = kHs Reverser
translate = kilohearts

[khs-resonator]
product = kHs Resonator
vendor = Kilohearts
lynx = Effector
names = kHs Resonator
translate = kilohearts

[khs-phase-distortion]
product = kHs Phase Distortion
vendor = Kilohearts
lynx = Effector
names = kHs Phase Distortion
translate = kilohearts

[khs-shaper]
product = kHs Shaper
vendor = Kilohearts
lynx = Effector
names = kHs Shaper
translate = kilohearts

[soundtoys-decapitator]
product = Decapitator
vendor = Soundtoys
lynx = Ember Saturator
# [DATA] VST2 unique ID from real projects
vst2 = StDc
names = Decapitator
# round 136: Ember's Classic voicing, measured black-box on the official trial (REA_rodada136 §1). Its state is
# encoded (not decoded here); her 63 saved states are known by the hash of the encoded preset and translated to the
# settings the trial reports for them; any other state: style A, drive 2, output -3.2 dB (her usual light drive)
preset = Voicing=1; Classic style=0; Classic drive=0.2; Classic tone=0.5; Classic high cut=1; Classic mix=1; Classic output=0.866667
translate = soundtoys-decapitator

[fabfilter-saturn]
product = FabFilter Saturn
vendor = FabFilter
lynx = Ember Saturator
names = FabFilter Saturn; FabFilter Saturn 2; Saturn 2
preset = Drive=0.15
# a Saturn 2 state ("FFBS", 951 values) sets Ember's multiband mode (round 108): up to four bands with their
# crossovers, style family, drive, mix and level, the global mix and output
translate = saturn2

# ---------------------------------------------------------------- modulation
[soundtoys-panman]
product = PanMan
vendor = Soundtoys
lynx = Auto-pan
# [DATA] VST2 unique ID from real projects
vst2 = StPn
names = PanMan
# round 136: Auto-pan's Rhythm voicing (core/RhythmPan.h), measured black-box on the official trial (REA_rodada136
# §2). Its state is encoded (not decoded here); her 50 saved states are known by the hash of the encoded preset and
# translated to the pattern, rate / beats, width, smoothing, start phase and analog stage measured for them; any other
# state: her most used one (a 3.56 Hz left / right triangle over 151 degrees, analog). (Round 135's rhythmic-panner
# sources — free LFO, rhythm steps — stay available on the same effect; vox138 kept round 136's measured voicing for
# the substitute.)
preset = Depth=0.918; Source=0.5; Rate=0.8505; Smoothing=1; Analog=1; Voicing=1; Rhythm rate=0.8505; Sync=0; Width=0.7171; Offset=0.5; Rhythm smoothing=0.9925; Pattern=0; Amount=0.9981; Start phase=0.9917; Rhythm analog=0.5; Rhythm output=0.5
translate = soundtoys-panman

[soundtoys-littlealterboy]
product = Little AlterBoy
vendor = Soundtoys
lynx = LYNX Tune
# [DATA] VST2 unique ID from real projects
vst2 = StLa
names = Little AlterBoy; LittleAlterBoy; AlterBoy
# round 136 (REA_rodada136 §3): LYNX Tune as the voice shifter — Quantize = chromatic snapping at the fastest retune,
# Transpose = every note bypassed (pitch shift only), the formant shift, the measured Drive stage and the mix. Its
# state is encoded (not decoded here); her 52 saved states are known by the hash of the encoded preset; any other
# state: her most used one (Quantize, formant +1.2 st, drive 4.6). (Round 135's Voice Shift engine — the same role as
# its own effect — stays in LYNX's effect list; the substitute keeps round 136's measured model.)
preset = Scale=0; Retune=0; Humanize=0; Formant preserve=1; Formant shift=0.585714; Transpose=0.5; Mix=1; Drive stage=1; Drive=0.46; Output=0.5
translate = soundtoys-littlealterboy

# ---------------------------------------------------------------- vocal pitch correction -> LYNX Tune (round 95)
[antares-auto-tune]
product = Auto-Tune Pro
vendor = Antares
lynx = LYNX Tune
# [DATA] VST3 class ID from FL wrapper records of real projects (round 98). Round 113: the state's key and scale are
# read (autoTuneProKey); round 120: its retune speed, humanize and flex-tune too (measured on the official trial);
# without a key the project's key (another readable pitch corrector) or, failing that, a gentle chromatic correction
# (50 ms, humanize 50 %) instead of forcing C major
vst3 = 415453563854413175746f2d54756e65
names = Auto-Tune Pro; Auto-Tune Pro X; Auto-Tune Artist; Auto-Tune Access; Auto-Tune EFX+; Auto-Tune Hybrid; Auto-Tune
translate = auto-tune-pro
preset = Scale=0; Retune=0.3536; Humanize=0.5
mix = 1

# ---------------------------------------------------------------- noise suppressor / doubler (round 119)
[waves-ns1]
product = NS1
vendor = Waves
lynx = Quell Denoiser
# LYNX's one-knob noise suppressor, fitted to the official trial (docs/analise/REA_rodada119.md §3); the amount is
# read from the RealWorld list (value 229, %)
waves = NS1
translate = waves-ns1
preset = Amount=0.25

[waves-doubler]
product = Doubler
vendor = Waves
lynx = Gemini Doubler
# LYNX's two-voice doubler, laws measured on the official trial (REA_rodada119 §4); every control of the two-voice
# Doubler is translated from the RealWorld list (voices 3 and 4 of the four-voice one are left out)
waves = Doubler; Doubler2; Doubler4
translate = waves-doubler

[waves-tune]
product = Waves Tune Real-Time
vendor = Waves
lynx = LYNX Tune
waves = WavesTune Real-Time; Waves Tune Real-Time; WavesTune
names = WavesTune Real-Time; Waves Tune Real-Time
# round 120: its saved scale (root + note statuses) and its Note Transition time (= LYNX Tune's retune, measured)
translate = waves-tune
preset = Scale=0; Retune=0.3536; Humanize=0.5
mix = 1
"###;

fn registry() -> &'static std::sync::Mutex<Vec<SubstituteEntry>> {
    static REG: std::sync::OnceLock<std::sync::Mutex<Vec<SubstituteEntry>>> = std::sync::OnceLock::new();
    REG.get_or_init(|| {
        let (entries, _errors) = parse_substitute_table(BUILT_IN_TABLE);
        std::sync::Mutex::new(entries)
    })
}

// The table in use: the built-in entries plus the registered ones.
pub fn plugin_substitutes() -> Vec<SubstituteEntry> {
    registry().lock().unwrap_or_else(|e| e.into_inner()).clone()
}

// Adds entries (table text). Later registrations win on the same key (they are searched first).
// Returns how many entries were added.
pub fn register_plugin_substitutes(table_text: &str) -> i32 {
    let (added, _errors) = parse_substitute_table(table_text);
    let mut entries = registry().lock().unwrap_or_else(|e| e.into_inner());
    let n = added.len() as i32;
    for entry in added {
        entries.retain(|e| e.key != entry.key);
        entries.insert(0, entry);
    }
    n
}

// The entry standing in for `plugin` (effect or instrument), or None.
pub fn find_plugin_substitute(plugin: &PluginIdentity, instrument: bool) -> Option<SubstituteEntry> {
    let entries = registry().lock().unwrap_or_else(|e| e.into_inner());
    find_plugin_substitute_in(&entries, plugin, instrument).cloned()
}

fn find_bytes_str(data: &[u8], what: &str, from: usize) -> Option<usize> {
    find_bytes(data, what.as_bytes(), from)
}

fn attribute_in(text: &str, from: usize, name: &str) -> String {
    let bytes = text.as_bytes();
    let end = bytes[from..].iter().position(|&b| b == b'>').map(|p| from + p);
    let key = format!(" {}=\"", name);
    let Some(at) = text[from..].find(&key).map(|p| from + p) else { return String::new() };
    if end.is_some_and(|e| at > e) {
        return String::new();
    }
    let start = at + key.len();
    let Some(close) = text[start..].find('"').map(|p| start + p) else { return String::new() };
    text[start..close].to_string()
}

/// Fresh Air's two "air" amounts (mid, high), 0..1, read from its saved component state.
/// Returns None when the state doesn't have that layout. (C++ `freshAirAmounts`)
pub fn fresh_air_amounts(state: &[u8]) -> Option<(f32, f32)> {
    // [DATA] 2530 bytes, u32 1, u32 size-8, then two f32 0..1 at 1290/1294
    if state.len() != 2530 {
        return None;
    }
    let u32_at = |at: usize| u32::from_le_bytes(state[at..at + 4].try_into().unwrap());
    let f32_at = |at: usize| f32::from_le_bytes(state[at..at + 4].try_into().unwrap());
    if u32_at(0) != 1 || u32_at(4) != (state.len() as u32 - 8) {
        return None;
    }
    let (mid, high) = (f32_at(1290), f32_at(1294));
    if !mid.is_finite() || !high.is_finite() || !(0.0..=1.0).contains(&mid) || !(0.0..=1.0).contains(&high) {
        return None;
    }
    Some((mid, high))
}

/// The parameters an Auto-Tune Pro state holds (ParamsData: X<n> = parameter n in real units).
/// Empty when not readable. (C++ `autoTuneProParams`)
pub fn auto_tune_pro_params(state: &[u8]) -> std::collections::BTreeMap<i32, f64> {
    let mut out = std::collections::BTreeMap::new();
    let Some(at) = find_bytes_str(state, "ParamsData=\"", 0) else { return out };
    if find_bytes_str(state, "<SessionChunkData", 0).is_none() {
        return out;
    }
    let start = at + 12;
    let Some(end) = find_bytes_str(state, "\"", start) else { return out };
    let text = String::from_utf8_lossy(&state[start..end]);
    // JUCE MemoryBlock::toBase64Encoding: "<size>.<chars>", 6 bits per char, LSB first
    let Some(dot) = text.find('.') else { return out };
    if dot == 0 || dot > 9 {
        return out;
    }
    let mut size: usize = 0;
    for &b in &text.as_bytes()[..dot] {
        if !b.is_ascii_digit() {
            return out;
        }
        size = size * 10 + (b - b'0') as usize;
    }
    if size > (1usize << 20) {
        return out;
    }
    const ALPHABET: &[u8] = b".ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+";
    let mut raw = vec![0u8; size];
    let mut bit: usize = 0;
    for &ch in &text.as_bytes()[dot + 1..] {
        let Some(vpos) = ALPHABET.iter().position(|&c| c == ch) else { return std::collections::BTreeMap::new() };
        let v = vpos as u32;
        for k in 0..6 {
            if bit >= size * 8 {
                break;
            }
            if ((v >> k) & 1) != 0 {
                raw[bit >> 3] |= 1 << (bit & 7);
            }
            bit += 1;
        }
    }
    // <Parameter X<n>="<value>"/> entries
    let raw_s = String::from_utf8_lossy(&raw);
    let mut search = 0usize;
    while let Some(p) = raw_s[search..].find(" X") {
        let p = search + p;
        let mut q = p + 2;
        let mut n: i32 = 0;
        let mut digits = 0;
        let rb = raw_s.as_bytes();
        while q < rb.len() && rb[q].is_ascii_digit() && digits < 4 {
            n = n * 10 + (rb[q] - b'0') as i32;
            q += 1;
            digits += 1;
        }
        if digits == 0 || q + 1 >= rb.len() || rb[q] != b'=' || rb[q + 1] != b'"' {
            search = p + 2;
            continue;
        }
        let Some(close) = raw_s[q + 2..].find('"').map(|x| q + 2 + x) else { break };
        if let Some(v) = parse_float(&raw_s[q + 2..close]) {
            out.insert(n, v as f64);
        }
        search = p + 2;
    }
    out
}

/// FNV-1a 64 hash of a Soundtoys state's encoded preset (bytes after "PRESET =", without the final ';').
/// LYNX does not decode those presets; saved states are recognised by this hash. (C++ `soundtoysPresetHash`)
pub fn soundtoys_preset_hash(state: &[u8]) -> u64 {
    let Some(at) = find_bytes_str(state, "PRESET =", 0) else { return 0 };
    let begin = at + 8;
    let mut end = begin;
    while end < state.len() && state[end] != b'\r' {
        end += 1;
    }
    if end > begin && state[end - 1] == b';' {
        end -= 1;
    }
    let mut h: u64 = 0xcbf29ce484222325;
    for &b in &state[begin..end] {
        h = (h ^ b as u64).wrapping_mul(0x100000001b3);
    }
    h
}

/// FNV-1a 64 hash of a Soundtoys state's `PRESET = ...;` payload (trimmed).
/// Returns `None` when not a Soundtoys state. (C++ `soundtoysStateHash`)
pub fn soundtoys_state_hash(state: &[u8]) -> Option<u64> {
    const KEY: &[u8] = b"PRESET =";
    let n = state.len();
    if n < KEY.len() {
        return None;
    }
    for i in 0..=n - KEY.len() {
        if &state[i..i + KEY.len()] == KEY {
            let mut start = i + KEY.len();
            let mut end = start;
            while end < n && state[end] != b';' {
                end += 1;
            }
            if end >= n {
                return None;
            }
            while start < end && state[start].is_ascii_whitespace() {
                start += 1;
            }
            while end > start && state[end - 1].is_ascii_whitespace() {
                end -= 1;
            }
            let mut h: u64 = 0xcbf29ce484222325;
            for &b in &state[start..end] {
                h = (h ^ b as u64).wrapping_mul(0x100000001b3);
            }
            return Some(h);
        }
    }
    None
}

/// FNV-1a 64 of a Soundtoys state's encoded payload, skipping what changes on every save: its
/// length counts, then every character but the last 24 and characters 300..370. 0 = no payload
/// (or too short to tell). (C++ `soundtoysFingerprint`)
pub fn soundtoys_fingerprint(state: &[u8]) -> u64 {
    let Some(at) = find_bytes_str(state, "PRESET =", 0) else { return 0 };
    let begin = at + 8;
    let mut end = begin;
    while end < state.len() && state[end] != b'\r' {
        end += 1;
    }
    if end > begin && state[end - 1] == b';' {
        end -= 1;
    }
    const VOLATILE_FROM: usize = 300;
    const VOLATILE_TO: usize = 370;
    const VOLATILE_TAIL: usize = 24;
    let n = end - begin;
    if n <= VOLATILE_TAIL {
        return 0;
    }
    let mut h: u64 = 0xcbf29ce484222325;
    for k in 0..8 {
        h = (h ^ ((n >> (8 * k)) & 0xff) as u64).wrapping_mul(0x100000001b3);
    }
    for i in 0..n - VOLATILE_TAIL {
        if i < VOLATILE_FROM || i >= VOLATILE_TO {
            h = (h ^ state[begin + i] as u64).wrapping_mul(0x100000001b3);
        }
    }
    h
}

/// The Soundtoys plug-in a state belongs to: `WIDGET = <name>;` (at most 64 characters, trimmed);
/// "" when none. (C++ `soundtoysWidget`)
pub fn soundtoys_widget(state: &[u8]) -> String {
    let Some(w) = find_bytes_str(state, "WIDGET =", 0) else { return String::new() };
    let a = w + 8;
    let mut b = a;
    while b < state.len() && b - a < 64 && state[b] != b';' && state[b] != b'\r' {
        b += 1;
    }
    trim(&String::from_utf8_lossy(&state[a..b])).to_string()
}

// --- Pitch corrector key / scale readers & project SubstituteContext ------------------------------

/// LYNX Tune's scale indices (matching C++ `vocal::Scale`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(i32)]
pub enum VocalScale {
    Chromatic = 0,
    Major = 1,
    Minor = 2,
    HarmonicMinor = 3,
    MelodicMinor = 4,
    MajorPentatonic = 5,
    MinorPentatonic = 6,
    Blues = 7,
    Dorian = 8,
    Mixolydian = 9,
    Phrygian = 10,
    Lydian = 11,
    Locrian = 12,
    Custom = 13,
    WholeTone = 14,
    Diminished = 15,
}

pub const VOCAL_SCALE_COUNT: i32 = 14;

impl VocalScale {
    fn from_i32(v: i32) -> Option<Self> {
        match v {
            0 => Some(Self::Chromatic),
            1 => Some(Self::Major),
            2 => Some(Self::Minor),
            3 => Some(Self::HarmonicMinor),
            4 => Some(Self::MelodicMinor),
            5 => Some(Self::MajorPentatonic),
            6 => Some(Self::MinorPentatonic),
            7 => Some(Self::Blues),
            8 => Some(Self::Dorian),
            9 => Some(Self::Mixolydian),
            10 => Some(Self::Phrygian),
            11 => Some(Self::Lydian),
            12 => Some(Self::Locrian),
            13 => Some(Self::Custom),
            14 => Some(Self::WholeTone),
            15 => Some(Self::Diminished),
            _ => None,
        }
    }
}

/// 12-bit pitch-class mask (bit `k` = pitch class `k`, 0 = C .. 11 = B) for `scale` on `key`.
/// (C++ `vocal::scaleMask`)
pub fn vocal_scale_mask(scale: VocalScale, key: i32, custom_mask: u16) -> u16 {
    let bits = |steps: &[u8]| -> u16 { steps.iter().fold(0u16, |m, &k| m | (1u16 << k)) };
    let rel = match scale {
        VocalScale::Chromatic => return 0xfff,
        VocalScale::Custom => return custom_mask & 0xfff,
        VocalScale::Major => bits(&[0, 2, 4, 5, 7, 9, 11]),
        VocalScale::Minor => bits(&[0, 2, 3, 5, 7, 8, 10]),
        VocalScale::HarmonicMinor => bits(&[0, 2, 3, 5, 7, 8, 11]),
        VocalScale::MelodicMinor => bits(&[0, 2, 3, 5, 7, 9, 11]),
        VocalScale::MajorPentatonic => bits(&[0, 2, 4, 7, 9]),
        VocalScale::MinorPentatonic => bits(&[0, 3, 5, 7, 10]),
        VocalScale::Blues => bits(&[0, 3, 5, 6, 7, 10]),
        VocalScale::Dorian => bits(&[0, 2, 3, 5, 7, 9, 10]),
        VocalScale::Mixolydian => bits(&[0, 2, 4, 5, 7, 9, 10]),
        VocalScale::Phrygian => bits(&[0, 1, 3, 5, 7, 8, 10]),
        VocalScale::Lydian => bits(&[0, 2, 4, 6, 7, 9, 11]),
        VocalScale::Locrian => bits(&[0, 1, 3, 5, 6, 8, 10]),
        VocalScale::WholeTone => bits(&[0, 2, 4, 6, 8, 10]),
        VocalScale::Diminished => bits(&[0, 2, 3, 5, 6, 8, 9, 11]),
    };
    let key = key.rem_euclid(12);
    let mut m = 0u16;
    for k in 0..12 {
        if (rel & (1u16 << k)) != 0 {
            m |= 1u16 << ((k + key) % 12);
        }
    }
    m
}

fn vocal_scale_mask_i32(scale: i32, key: i32) -> u16 {
    VocalScale::from_i32(scale).map_or(0xfff, |s| vocal_scale_mask(s, key, 0xfff))
}

const MODERN_AUTO_TUNE_SCALES: [VocalScale; 15] = [
    VocalScale::Chromatic,
    VocalScale::Major,
    VocalScale::Minor,
    VocalScale::HarmonicMinor,
    VocalScale::MelodicMinor,
    VocalScale::Dorian,
    VocalScale::Phrygian,
    VocalScale::Lydian,
    VocalScale::Mixolydian,
    VocalScale::Locrian,
    VocalScale::MajorPentatonic,
    VocalScale::MinorPentatonic,
    VocalScale::Blues,
    VocalScale::WholeTone,
    VocalScale::Diminished,
];

/// The key and scale an Auto-Tune Pro component state was saved with
/// (`<Custom ScaleGivenKey="..." ScaleGivenScale="...">`), as `(key 0..11, VocalScale as i32)`.
/// (C++ `autoTuneProKey`)
pub fn auto_tune_pro_key(state: &[u8]) -> Option<(i32, i32)> {
    let at = find_bytes_str(state, "<Custom ", 0)?;
    find_bytes_str(state, "<SessionChunkData", 0)?;
    let text = String::from_utf8_lossy(&state[at..state.len().min(at + 4096)]);
    let key = parse_float(&attribute_in(&text, 0, "ScaleGivenKey"))?;
    let scale = parse_float(&attribute_in(&text, 0, "ScaleGivenScale"))?;
    if key < 0.0 || key > 11.0 || key != key.floor() {
        return None;
    }
    let lynx_scale = if find_bytes_str(state, "<ModernScales", 0).is_some() {
        if scale < 0.0 || scale > 14.0 || scale != scale.floor() {
            return None;
        }
        MODERN_AUTO_TUNE_SCALES[scale as usize]
    } else if scale == 0.0 {
        VocalScale::Major
    } else if scale == 1.0 {
        VocalScale::Minor
    } else if scale == 2.0 {
        VocalScale::Chromatic
    } else {
        return None;
    };
    Some((key as i32, lynx_scale as i32))
}

/// The active scale's per-note edits of an Auto-Tune Pro state (`(bypass_mask, remove_mask)`),
/// bit `k` = absolute pitch class `k`. (C++ `autoTuneProNoteEdits`)
pub fn auto_tune_pro_note_edits(state: &[u8], key: i32, lynx_scale: i32) -> Option<(u16, u16)> {
    if let Some(ms) = find_bytes_str(state, "<ModernScales", 0) {
        let mi = MODERN_AUTO_TUNE_SCALES.iter().position(|&s| s as i32 == lynx_scale)?;
        let pat = format!("<Scale ScaleIndex=\"{}\"", mi);
        let at = find_bytes_str(state, &pat, ms)?;
        let text = String::from_utf8_lossy(&state[at..state.len().min(at + 600)]);
        let mask = |element: &str| -> Option<u16> {
            let e = text.find(element)?;
            let v = attribute_in(&text, e, "Values");
            if v.len() != 12 {
                return None;
            }
            let mut m = 0u16;
            for (d, &b) in v.as_bytes().iter().enumerate() {
                if b == b'1' {
                    m |= 1u16 << ((key + d as i32).rem_euclid(12));
                }
            }
            Some(m)
        };
        return Some((mask("<Bypass ")?, mask("<Remove ")?));
    }
    let index = match VocalScale::from_i32(lynx_scale) {
        Some(VocalScale::Major) => 0,
        Some(VocalScale::Minor) => 1,
        Some(VocalScale::Chromatic) => 2,
        _ => return None,
    };
    let pat = format!("<Scale ScaleIndex=\"{}\"", index);
    let at = find_bytes_str(state, &pat, 0)?;
    let text = String::from_utf8_lossy(&state[at..state.len().min(at + 600)]);
    const MAJOR: [i32; 7] = [0, 2, 4, 5, 7, 9, 11];
    const MINOR: [i32; 7] = [0, 2, 3, 5, 7, 8, 10];
    let n = if index == 2 { 12 } else { 7 };
    let mask = |element: &str| -> Option<u16> {
        let e = text.find(element)?;
        let v = attribute_in(&text, e, "Values");
        if v.len() != n {
            return None;
        }
        let mut m = 0u16;
        for (d, &b) in v.as_bytes().iter().enumerate() {
            if b == b'1' {
                let deg = if index == 2 {
                    d as i32
                } else if index == 0 {
                    MAJOR[d]
                } else {
                    MINOR[d]
                };
                m |= 1u16 << ((key + deg).rem_euclid(12));
            }
        }
        Some(m)
    };
    Some((mask("<Bypass ")?, mask("<Remove ")?))
}

/// Key and scale read from a third-party pitch corrector state. (C++ `PitchCorrectorScale`)
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PitchCorrectorScale {
    pub key: i32,
    pub scale: i32,
    pub mask: u16,
}

impl Default for PitchCorrectorScale {
    fn default() -> Self {
        Self { key: 0, scale: 0, mask: 0xfff }
    }
}

/// The scale a Waves Tune Real-Time state was saved with (active setup's `<Scale>` element).
/// (C++ `wavesTuneScale`)
pub fn waves_tune_scale(state: &[u8]) -> Option<PitchCorrectorScale> {
    let start = find_bytes_str(state, "<PresetChunkXMLTree", 0)?;
    let xml = String::from_utf8_lossy(&state[start..]);
    let mut setup = "SETUP_A".to_string();
    if let Some(a) = xml.find("<ActiveSetup>") {
        if let Some(b) = xml[a..].find("</ActiveSetup>").map(|p| a + p) {
            setup = xml[a + 13..b].trim().to_string();
        }
    }
    let data = xml.find(&format!("<PresetData Setup=\"{}\"", setup))?;
    let end = xml[data..].find("</PresetData>").map(|p| data + p).unwrap_or(xml.len());
    let scale_at = xml[data..].find("<Scale ").map(|p| data + p)?;
    let seg_at = xml[data..].find("<NoteSegmentation>").map(|p| data + p)?;
    let seg_end = xml[data..].find("</NoteSegmentation>").map(|p| data + p)?;
    let root_at = xml[data..].find("<Root>").map(|p| data + p)?;
    if scale_at >= end || seg_at >= end || seg_end >= end || root_at >= end {
        return None;
    }
    let root_slice = &xml[root_at + 6..xml.len().min(root_at + 10)];
    let root_trimmed = root_slice.trim_start();
    let digits_len = root_trimmed
        .bytes()
        .enumerate()
        .take_while(|&(i, b)| b.is_ascii_digit() || (i == 0 && (b == b'+' || b == b'-')))
        .count();
    let root: i32 = root_trimmed[..digits_len].parse().ok()?;
    if !(0..=11).contains(&root) {
        return None;
    }
    let mut rel = 0u16;
    let mut count = 0usize;
    let mut p_opt = xml[seg_at..].find("<NoteStatus>").map(|x| seg_at + x);
    while let Some(p) = p_opt {
        if p >= seg_end || count >= 12 {
            break;
        }
        let q = xml[p..].find("</NoteStatus>").map(|x| p + x)?;
        if q > seg_end {
            return None;
        }
        if xml[p + 12..q].trim() != "x" {
            rel |= 1u16 << count;
        }
        count += 1;
        p_opt = xml[p + 1..].find("<NoteStatus>").map(|x| p + 1 + x);
    }
    if count != 12 || rel == 0 {
        return None;
    }
    let mask = ((((rel as u32) << root) | ((rel as u32) >> (12 - root))) & 0xfff) as u16;
    let mut scale = VocalScale::Custom as i32;
    for s in 0..VOCAL_SCALE_COUNT {
        if s != VocalScale::Custom as i32 && vocal_scale_mask_i32(s, root) == mask {
            scale = s;
            break;
        }
    }
    Some(PitchCorrectorScale { key: root, scale, mask })
}

/// The key / scale of any readable pitch-corrector state (Auto-Tune Pro, Auto-Tune EFX+,
/// Waves Tune Real-Time). (C++ `pitchCorrectorScale`)
pub fn pitch_corrector_scale(state: &[u8]) -> Option<PitchCorrectorScale> {
    if let Some((key, scale)) = auto_tune_pro_key(state) {
        return Some(PitchCorrectorScale { key, scale, mask: vocal_scale_mask_i32(scale, key) });
    }
    if let Some(root) = find_bytes_str(state, "<AUTOTUNEEFXPLUS", 0) {
        let text = String::from_utf8_lossy(&state[root..]);
        let mut vals = std::collections::HashMap::<String, f64>::new();
        let mut search = 0usize;
        while let Some(p) = text[search..].find("<PARAM ").map(|x| search + x) {
            let id = attribute_in(&text, p, "id");
            if !id.is_empty() {
                if let Some(v) = parse_float(&attribute_in(&text, p, "value")) {
                    if v.is_finite() {
                        vals.insert(id, v as f64);
                    }
                }
            }
            search = p + 7;
        }
        let p_key = *vals.get("pKey")?;
        let p_scale = *vals.get("pScale")?;
        let key = (p_key.round() as i32).clamp(0, 11);
        const NOTES: [&str; 12] = [
            "pNoteC", "pNoteC#", "pNoteD", "pNoteD#", "pNoteE", "pNoteF",
            "pNoteF#", "pNoteG", "pNoteG#", "pNoteA", "pNoteA#", "pNoteB",
        ];
        let mut mask = 0u16;
        for (k, name) in NOTES.iter().enumerate() {
            if vals.get(*name).copied().unwrap_or(1.0) >= 0.5 {
                mask |= 1u16 << k;
            }
        }
        if mask == 0 {
            mask = 0xfff;
        }
        let theirs = p_scale.round() as i32;
        let mut scale = match theirs {
            0 => VocalScale::Major,
            1 => VocalScale::Minor,
            _ => VocalScale::Chromatic,
        };
        if vocal_scale_mask(scale, key, 0xfff) != mask {
            scale = VocalScale::Custom;
        }
        return Some(PitchCorrectorScale { key, scale: scale as i32, mask });
    }
    waves_tune_scale(state)
}

/// Project-wide key/scale context inferred from pitch correctors whose saved state is readable.
/// (C++ `SubstituteContext`)
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SubstituteContext {
    pub key: i32,   // 0 = C .. 11 = B; -1 = unknown
    pub scale: i32, // VocalScale as i32; -1 = unknown
}

impl Default for SubstituteContext {
    fn default() -> Self {
        Self { key: -1, scale: -1 }
    }
}

impl SubstituteContext {
    pub fn knows_key(&self) -> bool {
        self.key >= 0 && self.scale >= 0
    }
}

/// The project key/scale context of a song: every plugin slot (hosted or already substituted)
/// whose original state names a key; the most common key/scale wins (ties: first slot's).
/// (C++ `substituteContextOf`)
pub fn substitute_context_of(song: &lynx_core::song::Song) -> SubstituteContext {
    let mut votes: Vec<((i32, i32), usize)> = Vec::new();
    let mut look = |plugin: &ForeignPlugin| {
        if plugin.format == ForeignPluginFormat::None {
            return;
        }
        let id = plugin_identity(plugin);
        if let Some(sc) = pitch_corrector_scale(&id.state) {
            if sc.scale != VocalScale::Custom as i32 {
                let k = (sc.key, sc.scale);
                if let Some(entry) = votes.iter_mut().find(|v| v.0 == k) {
                    entry.1 += 1;
                } else {
                    votes.push((k, 1));
                }
            }
        }
    };
    for track in song.mixer.iter() {
        for fx in track.effects.iter() {
            look(&fx.plugin.foreign);
            look(&fx.substitute_for.foreign);
        }
    }
    let mut best = 0usize;
    let mut context = SubstituteContext::default();
    for ((key, scale), n) in votes {
        if n > best {
            best = n;
            context.key = key;
            context.scale = scale;
        }
    }
    context
}

#[cfg(test)]
mod tests {
    use super::*;

    // The mapping law of PluginSubstitutes.cpp's mapValue.
    #[test]
    fn parameter_map_shapes() {
        let mut m = SubstituteParamMap { in_lo: 0.0, in_hi: 1.0, out_lo: 10.0, out_hi: 20.0, ..Default::default() };
        assert_eq!(map_value(&m, 0.5), 15.0);
        assert_eq!(map_value(&m, -1.0), 10.0); // clamped
        assert_eq!(map_value(&m, 2.0), 20.0);

        m.shape = Shape::Curve;
        m.points = vec![(0.0, 0.0), (0.5, 1.0), (1.0, 0.0)];
        assert_eq!(map_value(&m, -1.0), 0.0);
        assert_eq!(map_value(&m, 0.25), 0.5);
        assert_eq!(map_value(&m, 0.75), 0.5);
        assert_eq!(map_value(&m, 2.0), 0.0);

        m.shape = Shape::Steps;
        m.points = vec![(0.0, 0.1), (0.5, 0.6), (0.9, 1.5)];
        assert_eq!(map_value(&m, 0.2), 0.1);
        assert_eq!(map_value(&m, 0.5), 0.6);
        assert_eq!(map_value(&m, 0.95), 1.0); // clamped
    }

    #[test]
    fn registry_name_lookups() {
        assert_eq!(effect_kind_named(" eq "), Some(EffectKind::Eq));
        assert_eq!(effect_kind_named("EQ"), Some(EffectKind::Eq));
        assert_eq!(effect_kind_named("no such effect"), None);
        assert_eq!(param_named(EffectKind::Eq, "low"), 0);
        assert_eq!(param_named(EffectKind::Eq, "LOW"), 0);
        assert_eq!(param_named(EffectKind::Eq, "no such param"), -1);
    }

    #[test]
    fn identity_and_matching() {
        // a CLAP state is a u32 0 then the plugin's own state
        let clap = ForeignPlugin { format: ForeignPluginFormat::Clap, name: "Vital".into(), state: vec![0, 0, 0, 0, 9, 8], ..Default::default() };
        let id = plugin_identity(&clap);
        assert_eq!(id.state, vec![9, 8]);
        assert_eq!(id.clap_id, "");

        let entries = vec![
            SubstituteEntry { key: "a".into(), vst2_ids: vec![42], ..Default::default() },
            SubstituteEntry { key: "b".into(), clap_ids: vec!["com.vital".into()], ..Default::default() },
            SubstituteEntry { key: "c".into(), names: vec!["proq3".into()], ..Default::default() },
        ];
        let mut p = PluginIdentity { vst2_id: 42, format: ForeignPluginFormat::Vst2, ..Default::default() };
        assert_eq!(find_plugin_substitute_in(&entries, &p, false).map(|e| e.key.clone()), Some("a".into()));
        p = PluginIdentity { clap_id: "com.vital".into(), format: ForeignPluginFormat::Clap, ..Default::default() };
        assert_eq!(find_plugin_substitute_in(&entries, &p, false).map(|e| e.key.clone()), Some("b".into()));
        p = PluginIdentity { name: "Pro-Q 3".into(), ..Default::default() };
        assert_eq!(find_plugin_substitute_in(&entries, &p, false).map(|e| e.key.clone()), Some("c".into()));
        // an instrument entry is not an effect's
        let instruments = vec![SubstituteEntry { key: "i".into(), instrument: true, names: vec!["proq3".into()], ..Default::default() }];
        assert!(find_plugin_substitute_in(&instruments, &p, false).is_none());
        // a WaveShell file name never matches by name
        p.name = "WaveShell1-VST 14.0".into();
        assert!(find_plugin_substitute_in(&entries, &p, false).is_none());
        // a WaveShell sub-plugin matches by the name its own state carries
        let mut shell = PluginIdentity { name: "WaveShell1-VST3 15.5_x64".into(), ..Default::default() };
        shell.state = b"<PresetChunkXMLTree><PluginName>RComp</PluginName></PresetChunkXMLTree>".to_vec();
        let waves_entries = vec![SubstituteEntry { key: "waves-rcomp".into(), waves_names: vec!["rcomp".into()], ..Default::default() }];
        assert_eq!(find_plugin_substitute_in(&waves_entries, &shell, false).map(|e| e.key.clone()), Some("waves-rcomp".into()));
    }

    // tests/SubstituteTests.inc: substitute_builtin_table_parses (the parser half)
    #[test]
    fn table_parser_counts_errors() {
        let (parsed, errors) = parse_substitute_table(
            "[a]\nlynx = Reeverb 2\npreset = Dry=0; Nope=1; Wet=x\nmap = xml:Mix -> mix\nmap = vst2:x -> Wet\nbogus line\nfoo = bar\n[b]\nlynx = No such effect\n[c]\nlynx = Compressor\nvst2 = StEB; 0x10; 12345678901\nvst3 = 00112233445566778899aabbccddeeff; 0011\nnames = FabFilter Pro-C 2 (Stereo)\n",
        );
        assert_eq!(errors, 8); // Nope, Wet=x, vst2:x, bogus line, foo, entry b, 12345678901, 0011
        assert_eq!(parsed.len(), 2);
        let (a, c) = (&parsed[0], &parsed[1]);
        assert_eq!(a.key, "a");
        assert_eq!(a.effect, EffectKind::Reeverb2);
        assert_eq!(a.preset, vec![(10, 0.0)]);
        assert_eq!(a.params.len(), 1);
        assert!(a.params[0].to_slot_mix);
        assert_eq!(c.key, "c");
        assert_eq!(c.vst2_ids, vec![0x53744542, 0x10]);
        assert_eq!(c.vst3_class_ids.len(), 1);
        assert_eq!(c.vst3_class_ids[0][15], 0xff);
        assert_eq!(c.names, vec!["fabfilterproc2".to_string()]); // "(Stereo)" dropped

        // a hidden "#<index>" preset item past the named parameters (round 190is)
        let (t, errors) = parse_substitute_table("[k]\nnames = X\nlynx = EQ\npreset = #9=0.5; #5=0.25\n");
        assert_eq!(errors, 0);
        assert_eq!(t[0].preset, vec![(9, 0.5), (5, 0.25)]); // EQ names 5 params; #5 is the first hidden one
        // every registry kind is nameable (substitute_table_reaches_the_newest_effects)
        for kind in [EffectKind::FacetEq, EffectKind::ApexLimiter] {
            let text = format!("[k]\nnames = X\nlynx = {}\n", lynx_effect_registry::effect_name(kind));
            let (t, errors) = parse_substitute_table(&text);
            assert_eq!(errors, 0);
            assert_eq!(t.len(), 1);
            assert_eq!(t[0].effect, kind);
        }
    }

    // tests/SubstituteTests.inc: substitute_vst2_ids_names_and_float_params (translation half,
    // with the entry from a parsed table instead of the global registry)
    #[test]
    fn vst2_translation_round_trip() {
        let (entries, errors) = parse_substitute_table(
            "[test-vst2-floats]\nproduct = Test Verb\nlynx = Reeverb 2\nvst2 = TsT1\nvst2params = 3\nmap = vst2:2 -> Wet | 0 1 0 0.5\nmap = vst2:0 -> mix\nmap = vst2:9 -> Decay\n",
        );
        assert_eq!(errors, 0);
        let mut s = lynx_core_d::flwrapper::FlVst2State::default();
        s.version = -9;
        s.flags = 1; // all programs: 2 programs x 3 parameters, the second is current
        s.current_program = 1;
        s.params = vec![0.1, 0.2, 0.3, 0.6, 0.7, 0.8];
        s.program_names = vec!["A".into(), "B".into()];
        let state = lynx_core_d::flwrapper::write_fl_vst2_state(&s);
        // the written state parses back to the same parameters (round trip)
        let mut back = lynx_core_d::flwrapper::FlVst2State::default();
        assert!(lynx_core_d::flwrapper::parse_fl_vst2_state(&state, &mut back));
        assert_eq!(back.params, s.params);
        assert_eq!(back.current_program, 1);
        assert!(back.all_programs());

        let identity = PluginIdentity { format: ForeignPluginFormat::Vst2, vst2_id: 0x54735431, state, ..Default::default() };
        let entry = find_plugin_substitute_in(&entries, &identity, false).expect("TsT1 entry");
        assert_eq!(entry.key, "test-vst2-floats");
        let (slot, translated) = make_substitute_slot(entry, Some(&identity));
        assert_eq!(translated, 2); // parameter 9 doesn't exist
        assert!((slot.params[12] - 0.4).abs() < 1e-6); // Wet: 0.8 mapped 0..1 -> 0..0.5
        assert!((slot.mix - 0.6).abs() < 1e-6); // slot mix from parameter 0 of the current program
    }

    // tests/SubstituteTests.inc: substitute_valhalla_vst3_translates_mix_and_keeps_original
    // (with a parsed entry; the XML half) + the device-default and restore round trip.
    #[test]
    fn xml_translation_and_restore_round_trip() {
        let (entries, errors) = parse_substitute_table(
            "[test-comp]\nproduct = Test Comp\nlynx = Compressor\nnames = TestComp\npreset = Threshold=0.75\ndefault = TestComp | Ratio=0.25; mix=0.5\nmap = xml:Threshold -> Threshold\nmap = xml:Mix -> mix | 0 1 0 0.5\n",
        );
        assert_eq!(errors, 0);
        let entry = &entries[0];
        let identity = PluginIdentity {
            format: ForeignPluginFormat::Vst3,
            name: "TestComp".into(),
            state: b"VC2!\x08\x00\x00\x00<?xml version=\"1.0\"?><C presetName=\" Big \" Threshold=\"0.25\" Mix=\"0.8\"/>".to_vec(),
            ..Default::default()
        };
        assert!(find_plugin_substitute_in(&entries, &identity, false).is_some());
        let (slot, translated) = make_substitute_slot(entry, Some(&identity));
        assert_eq!(translated, 2);
        assert!((slot.params[0] - 0.25).abs() < 1e-6); // Threshold from the XML (over preset 0.75)
        assert!((slot.params[1] - 0.25).abs() < 1e-6); // Ratio from the device default
        assert!((slot.mix - 0.4).abs() < 1e-6); // device default mix 0.5, then the Mix map: 0.8 -> 0.4
        // Compressor is an FL effect, so its preset box lists FL's presets: the original's name is not shown.
        assert_eq!(slot.preset_name, "");
        assert_eq!(original_preset_name(&identity.state), "Big");

        // substitute a plugin slot, then restore it unchanged
        let mut host = EffectSlot::default();
        host.kind = EffectKind::Plugin;
        host.plugin.name = "TestComp".into();
        host.plugin.id = "TestComp".into();
        host.mix = 0.5;
        host.enabled = false;
        host.sidechain = 4;
        let before = host.plugin.clone();
        assert!(substitute_effect_slot(&mut host, &identity, &entries));
        assert_eq!(host.kind, EffectKind::Compressor);
        assert!(host.is_substitute());
        assert!((host.mix - 0.2).abs() < 1e-6); // 0.5 (slot) x 0.4 (substitute)
        assert!(!host.enabled && host.sidechain == 4);
        assert_eq!(host.substitute_for, before);
        assert_eq!(substitute_original_name(&host), "TestComp");
        assert!(!substitute_effect_slot(&mut host, &identity, &entries)); // no longer a plugin slot
        assert!(restore_original_plugin(&mut host));
        assert_eq!(host.kind, EffectKind::Plugin);
        assert_eq!(host.plugin, before);
        assert!(!host.is_substitute() && !host.enabled && host.sidechain == 4);
        assert!(!restore_original_plugin(&mut host));
    }

    // tests/SubstituteTests.inc: substitute_foreign_text_round_trip_is_byte_identical

    fn put_record(out: &mut Vec<u8>, id: u32, data: &[u8]) {
        out.extend_from_slice(&id.to_le_bytes());
        out.extend_from_slice(&(data.len() as u64).to_le_bytes());
        out.extend_from_slice(data);
    }
    // FL's VST3 state (record 0x35): u32 0 + records (3 = component, 4 = parameter slots)
    fn fl_vst3_state(component: &[u8]) -> Vec<u8> {
        let mut state = vec![0u8, 0, 0, 0];
        put_record(&mut state, 4, &[1, 0, 0, 0, 0x12, 0, 0, 0]);
        put_record(&mut state, 3, component);
        state
    }
    fn class_id_of(hex: &str) -> [u8; 16] {
        let mut id = [0u8; 16];
        for i in 0..16 {
            id[i] = u8::from_str_radix(&hex[2 * i..2 * i + 2], 16).unwrap();
        }
        id
    }
    fn waves_component(plugin_name: &str, parameters_a: &str, active: &str) -> Vec<u8> {
        let mut c = b"\0\0\x03\xe2\0\0\0\x03\0\0\0\x01URCSsetA\0\0\x03\xc6XPst\0".to_vec();
        let xml = format!(
            "<PresetChunkXMLTree version=\"3\">\n <Preset Name=\"\" GenericType=\"ARCS\">\n  <PresetHeader>\n   <PluginName>{}</PluginName>\n   <ActiveSetup>{}</ActiveSetup>\n  </PresetHeader>\n  <PresetData Setup=\"SETUP_A\">\n   <Parameters Type=\"RealWorld\">\n{}\n</Parameters>\n  </PresetData>\n  <PresetData Setup=\"SETUP_B\">\n   <Parameters Type=\"RealWorld\">\n7 8 9\n</Parameters>\n  </PresetData>\n </Preset>\n</PresetChunkXMLTree>\n",
            plugin_name, active, parameters_a
        );
        c.extend_from_slice(xml.as_bytes());
        c
    }


    // C++ freshAirAmounts: 2530 bytes, u32 1, u32 size-8, two f32 0..1 at 1290/1294
    #[test]
    fn fresh_air_amounts_layout() {
        assert_eq!(fresh_air_amounts(&[]), None);
        let mut s = vec![0u8; 2530];
        s[0..4].copy_from_slice(&1u32.to_le_bytes());
        s[4..8].copy_from_slice(&((2530u32) - 8).to_le_bytes());
        s[1290..1294].copy_from_slice(&0.25f32.to_le_bytes());
        s[1294..1298].copy_from_slice(&0.75f32.to_le_bytes());
        assert_eq!(fresh_air_amounts(&s), Some((0.25, 0.75)));
        // wrong header / size / range
        let mut bad = s.clone(); bad[0] = 2; assert_eq!(fresh_air_amounts(&bad), None);
        let mut bad = s.clone(); bad[1290..1294].copy_from_slice(&1.5f32.to_le_bytes()); assert_eq!(fresh_air_amounts(&bad), None);
        let mut bad = s.clone(); bad[1294..1298].copy_from_slice(&f32::NAN.to_le_bytes()); assert_eq!(fresh_air_amounts(&bad), None);
        assert_eq!(fresh_air_amounts(&vec![0u8; 2529]), None);
    }

    fn juce_encode(raw: &[u8]) -> String {
        const ALPHABET: &[u8] = b".ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+";
        let mut out = format!("{}.", raw.len());
        let mut bit: usize = 0;
        let total = raw.len() * 8;
        while bit < total {
            let mut v: u32 = 0;
            for k in 0..6 {
                if bit < total && ((raw[bit >> 3] >> (bit & 7)) & 1) != 0 {
                    v |= 1 << k;
                }
                bit += 1;
            }
            out.push(ALPHABET[v as usize] as char);
        }
        out
    }

    // C++ autoTuneProParams: JUCE base64 (size.chars, 6-bit LSB-first) then <Parameter X<n>="v"/> entries
    #[test]
    fn auto_tune_pro_params_decode() {
        assert!(auto_tune_pro_params(b"").is_empty());
        // raw payload containing X entries (as the plugin stores them)
        let raw = b"foo X4=\"12.5\" bar X61=\"0\" X90=\"55.25\"";
        let enc = juce_encode(raw);
        let mut state = Vec::new();
        state.extend_from_slice(b"<SessionChunkData/>ParamsData=\"");
        state.extend_from_slice(enc.as_bytes());
        state.push(b'"');
        let m = auto_tune_pro_params(&state);
        assert_eq!(m.len(), 3);
        assert!((m[&4] - 12.5).abs() < 1e-6);
        assert!((m[&61] - 0.0).abs() < 1e-6);
        assert!((m[&90] - 55.25).abs() < 1e-6);
        // missing SessionChunkData => empty
        let mut no_session = Vec::new();
        no_session.extend_from_slice(b"ParamsData=\"");
        no_session.extend_from_slice(enc.as_bytes());
        no_session.push(b'"');
        assert!(auto_tune_pro_params(&no_session).is_empty());
    }

    // C++ soundtoysPresetHash / presetHash: FNV-1a 64 over bytes after "PRESET =" minus trailing ';'
    #[test]
    fn soundtoys_preset_hash_fnv1a() {
        assert_eq!(soundtoys_preset_hash(b"nothing"), 0);
        let state = b"hdr PRESET =abc;\rmore";
        // manual FNV-1a 64 of "abc"
        let mut h: u64 = 0xcbf29ce484222325;
        for &b in b"abc" { h = (h ^ b as u64).wrapping_mul(0x100000001b3); }
        assert_eq!(soundtoys_preset_hash(state), h);
        // without trailing semicolon
        let state2 = b"PRESET =abc\r";
        assert_eq!(soundtoys_preset_hash(state2), h);
    }
    // tests/SubstituteTests.inc: substitute_builtin_table_parses (registry + parser error cases)
    #[test]
    fn builtin_table_and_parser_errors() {
        let entries = plugin_substitutes();
        assert!(entries.len() >= 20);
        for e in &entries {
            assert!(!e.key.is_empty() && !e.product.is_empty());
            assert!(e.effect != EffectKind::Plugin && e.effect != EffectKind::Parallel);
            assert!(!e.instrument);
            assert!(!e.vst2_ids.is_empty() || !e.vst3_class_ids.is_empty() || !e.names.is_empty() || !e.waves_names.is_empty());
        }
        let (parsed, errors) = parse_substitute_table(
            "[a]\nlynx = Reeverb 2\npreset = Dry=0; Nope=1; Wet=x\nmap = xml:Mix -> mix\nmap = vst2:x -> Wet\nbogus line\nfoo = bar\n[b]\nlynx = No such effect\n[c]\nlynx = Compressor\nvst2 = StEB; 0x10; 12345678901\nvst3 = 00112233445566778899aabbccddeeff; 0011\nnames = FabFilter Pro-C 2 (Stereo)\n",
        );
        assert_eq!(parsed.len(), 2);
        assert_eq!(parsed[0].key, "a");
        assert_eq!(parsed[1].key, "c");
        assert_eq!(errors, 8); // Nope, Wet=x, vst2:x, bogus line, foo, entry b, 12345678901, 0011
        assert_eq!(parsed[0].effect, EffectKind::Reeverb2);
        assert_eq!(parsed[0].preset.len(), 1);
        assert_eq!(parsed[0].preset[0], (10, 0.0));
        assert_eq!(parsed[0].params.len(), 1);
        assert!(parsed[0].params[0].to_slot_mix);
        assert_eq!(parsed[1].vst2_ids, vec![0x53744542, 0x10]);
        assert_eq!(parsed[1].vst3_class_ids.len(), 1);
        assert_eq!(parsed[1].vst3_class_ids[0][15], 0xff);
        assert_eq!(parsed[1].names, vec!["fabfilterproc2".to_string()]); // "(Stereo)" dropped
    }

    // tests/SubstituteTests.inc: substitute_waves_shell_by_plugin_name
    #[test]
    fn waves_shell_by_plugin_name() {
        let mut shell = ForeignPlugin {
            format: ForeignPluginFormat::Vst3,
            name: "WaveShell1-VST3 15.5_x64".into(),
            path: "C:\\Program Files\\Common Files\\VST3\\WaveShell1-VST3 15.5_x64.vst3".into(),
            state: fl_vst3_state(&waves_component("RComp", "160.31 -15 0 * * 0.5", "SETUP_A")),
            ..Default::default()
        };
        let id = plugin_identity(&shell);
        assert_eq!(foreign_state::waves_plugin_name(&id.state), "RComp");
        let values = foreign_state::waves_real_world_params(&id.state);
        assert_eq!(values.len(), 6);
        assert!((values[0] - 160.31).abs() < 1e-9);
        assert_eq!(values[1], -15.0);
        assert!(values[3].is_nan());
        assert_eq!(values[5], 0.5);
        let entry = find_plugin_substitute(&id, false).expect("RComp entry");
        assert_eq!(entry.key, "waves-rcomp");
        assert_eq!(entry.effect, EffectKind::Compressor);

        // the active setup is the one read
        let b = plugin_identity(&ForeignPlugin {
            format: ForeignPluginFormat::Vst3,
            name: shell.name.clone(),
            state: fl_vst3_state(&waves_component("RComp", "1 2", "SETUP_B")),
            ..Default::default()
        });
        assert_eq!(foreign_state::waves_real_world_params(&b.state), vec![7.0, 8.0, 9.0]);

        // CLA-2A by class ID alone (no state), H-Delay by name in the state
        let mut cla = PluginIdentity { format: ForeignPluginFormat::Vst3, name: shell.name.clone(), ..Default::default() };
        cla.class_id = class_id_of("4c545356324163536c612d3261207374");
        cla.has_class_id = true;
        let cla_entry = find_plugin_substitute(&cla, false).expect("cla-2a");
        assert_eq!(cla_entry.key, "waves-cla-2a");
        shell.state = fl_vst3_state(&waves_component("H-Delay", "1", "SETUP_A"));
        let hdelay = find_plugin_substitute(&plugin_identity(&shell), false).expect("H-Delay");
        assert_eq!(hdelay.effect, EffectKind::Echoform); // round 119

        // round 119: NS1 and Doubler have LYNX roles now
        shell.state = fl_vst3_state(&waves_component("NS1", "1", "SETUP_A"));
        assert_eq!(find_plugin_substitute(&plugin_identity(&shell), false).unwrap().effect, EffectKind::QuellDenoiser);
        shell.state = fl_vst3_state(&waves_component("Doubler", "1", "SETUP_A"));
        assert_eq!(find_plugin_substitute(&plugin_identity(&shell), false).unwrap().effect, EffectKind::GeminiDoubler);

        // a shell sub-plugin LYNX has no substitute for: nothing (the shell's file name must not match anything; round 124:
        // S1 Imager has one now, Vocal Rider serves as the example)
        shell.state = fl_vst3_state(&waves_component("Vocal Rider", "1", "SETUP_A"));
        assert!(find_plugin_substitute(&plugin_identity(&shell), false).is_none());
        // a .lynx reference of an installed-elsewhere Waves plugin: its display name
        let mut named = PluginIdentity { format: ForeignPluginFormat::Vst3, name: "SSLChannel Stereo".into(), ..Default::default() };
        named.state = b"<PresetChunkXMLTree><PluginName>SSLChannel</PluginName></PresetChunkXMLTree>".to_vec();
        let named_entry = find_plugin_substitute(&named, false).expect("SSLChannel");
        assert_eq!(named_entry.effect, EffectKind::RidgeStrip);
    }
    #[test]
    fn foreign_text_round_trip() {
        assert_eq!(base64_encode(b"hello"), "aGVsbG8=");
        assert_eq!(base64_decode("aGVsbG8="), Some(b"hello".to_vec()));
        let mut p = ForeignPlugin {
            format: ForeignPluginFormat::Vst3,
            vst2_id: 0xDEADBEEF,
            has_class_id: true,
            clap_id: "com.example.x".into(),
            name: "Não \"quoted\"".into(),
            path: "C:\\x\\y.vst3".into(),
            midi_in_port: -1,
            midi_out_port: 7,
            ..Default::default()
        };
        for i in 0..16 {
            p.class_id[i] = (i * 17) as u8;
        }
        for n in [0usize, 1, 2, 3, 4, 1000, 65537] {
            p.state = (0..n).map(|i| (i * 31 + 7) as u8).collect();
            assert_eq!(foreign_from_text(&foreign_to_text(&p)), Some(p.clone()));
        }
        assert_eq!(foreign_from_text(""), None);
        assert_eq!(foreign_from_text("not base64!"), None);
        assert_eq!(foreign_from_text("AAAA"), None);
        let mut text = foreign_to_text(&p);
        text.truncate(text.len() / 2); // truncated
        assert_eq!(foreign_from_text(&text), None);
    }

    fn auto_tune_state_xml(key: i32, scale: i32) -> Vec<u8> {
        let xml = format!(
            "<?xml version=\"1.0\" encoding=\"UTF-8\"?> <SessionChunkData IsDefaultAAXChunk=\"0\"><ChunkForVersion ChunkVersion=\"10.0.0\">\
            <Parameters ParamsData=\"4.....\" IsUnencrypted=\"1\"/><Custom RAND_ID=\"6334\" ARAProcessorID=\"0\" ScaleGivenKey=\"{}\" ScaleGivenScale=\"{}\" ScaleGivenDetune=\"0\"><GraphModeData/></Custom></ChunkForVersion></SessionChunkData>",
            key, scale
        );
        let mut c = b"VC2!".to_vec();
        c.extend_from_slice(&(xml.len() as u32).to_le_bytes());
        c.extend_from_slice(xml.as_bytes());
        c
    }

    fn auto_tune_plugin(component: &[u8]) -> ForeignPlugin {
        ForeignPlugin {
            format: ForeignPluginFormat::Vst3,
            class_id: class_id_of("415453563854413175746f2d54756e65"),
            has_class_id: true,
            name: "Auto-Tune Pro".into(),
            state: fl_vst3_state(component),
            ..Default::default()
        }
    }

    fn plugin_slot_for(p: &ForeignPlugin) -> EffectSlot {
        let mut slot = EffectSlot::default();
        slot.kind = EffectKind::Plugin;
        slot.plugin.name = p.name.clone();
        slot.plugin.foreign = p.clone();
        slot
    }

    #[test]
    fn auto_tune_pro_key_and_scale_are_read_round113() {
        assert_eq!(auto_tune_pro_key(&auto_tune_state_xml(9, 1)), Some((9, VocalScale::Minor as i32)));
        assert_eq!(auto_tune_pro_key(&auto_tune_state_xml(4, 0)), Some((4, VocalScale::Major as i32)));
        assert_eq!(auto_tune_pro_key(&auto_tune_state_xml(0, 2)), Some((0, VocalScale::Chromatic as i32)));
        assert_eq!(auto_tune_pro_key(&auto_tune_state_xml(0, 5)), None);
        assert_eq!(auto_tune_pro_key(&auto_tune_state_xml(12, 1)), None);
        let mut vc2 = b"VC2!".to_vec();
        vc2.extend_from_slice(&(11u32).to_le_bytes());
        vc2.extend_from_slice(b"<AutoTune/>");
        assert_eq!(auto_tune_pro_key(&vc2), None);
    }

    #[test]
    fn pitch_correctors_take_the_project_key_round113() {
        let entries = plugin_substitutes();
        let mut song = lynx_core::song::Song::default();
        song.mixer = lynx_core::song::Song::default_mixer(3).into();
        let at = auto_tune_plugin(&auto_tune_state_xml(4, 1));
        song.mixer[1].effects.push(plugin_slot_for(&at));
        song.mixer[2].effects.push(plugin_slot_for(&at));
        let wt = ForeignPlugin {
            format: ForeignPluginFormat::Vst3,
            name: "WaveShell1-VST3 16.0_x64".into(),
            state: fl_vst3_state(&waves_component("Waves Tune Real-Time", "80 900 6 0 * 3 * 4", "SETUP_A")),
            ..Default::default()
        };
        song.mixer[3].effects.push(plugin_slot_for(&wt));
        // one more corrector in another key does not outvote the two
        song.mixer[3].effects.push(plugin_slot_for(&auto_tune_plugin(&auto_tune_state_xml(7, 0))));

        let context = substitute_context_of(&song);
        assert!(context.knows_key() && context.key == 4 && context.scale == VocalScale::Minor as i32);

        let mut slot = song.mixer[3].effects[0].clone();
        assert!(substitute_effect_slot_with_context(&mut slot, &plugin_identity(&wt), &entries, &context));
        assert_eq!(slot.kind, EffectKind::LynxTune);
        assert_eq!((slot.params[0] * 11.0).round() as i32, 4);
        assert_eq!((slot.params[1] * (VOCAL_SCALE_COUNT - 1) as f32).round() as i32, VocalScale::Minor as i32);

        // no key anywhere: !knows_key()
        let mut plain = lynx_core::song::Song::default();
        plain.mixer = lynx_core::song::Song::default_mixer(1).into();
        assert!(!substitute_context_of(&plain).knows_key());
    }

    fn waves_tune_component(root_a: i32, notes_a: &str, root_b: i32, notes_b: &str, active: &str) -> Vec<u8> {
        let scale_xml = |root: i32, notes: &str| {
            let mut s = String::from("<PluginSpecific TagName=\"Scale\" MenuItemString=\"Scale\" TagID=\"0\" DataType=\"XMLObject\">\n<Data><![CDATA[<Scale Name=\"Natural Minor\">\n <NoteSegmentation>\n");
            for k in 0..12 {
                s.push_str(&format!(
                    "  <Note NoteCents=\"{}\" StatusIsForAllOctaves=\"true\">\n   <NoteStatus>{}</NoteStatus>\n  </Note>\n",
                    100 * k,
                    notes.as_bytes()[k] as char
                ));
            }
            s.push_str(&format!(" </NoteSegmentation>\n <Root>{}</Root>\n <ScaleHasChanged>false</ScaleHasChanged>\n</Scale>\n]]></Data>\n</PluginSpecific>\n", root));
            s
        };
        let xml = format!(
            "<PresetChunkXMLTree version=\"3\">\n <Preset Name=\"\" GenericType=\"TNLV\">\n  <PresetHeader>\n   <PluginName>Waves Tune Real-Time</PluginName>\n   <ActiveSetup>{}</ActiveSetup>\n  </PresetHeader>\n  <PresetData Setup=\"SETUP_A\">\n   <Parameters Type=\"RealWorld\">\n80 900 6 0 * 3 * 4 0 0\n</Parameters>\n{}  </PresetData>\n  <PresetData Setup=\"SETUP_B\">\n   <Parameters Type=\"RealWorld\">\n80 900 6 0 * 1 * 7 0 0\n</Parameters>\n{}  </PresetData>\n </Preset>\n</PresetChunkXMLTree>\n",
            active,
            scale_xml(root_a, notes_a),
            scale_xml(root_b, notes_b)
        );
        let mut c = b"LVLMsetAXPst".to_vec();
        c.extend_from_slice(xml.as_bytes());
        c
    }

    #[test]
    fn waves_tune_scale_is_read_round120() {
        const NATURAL_MINOR: &str = "0x00x0x00x0x";
        const MAJOR: &str = "0x0x00x0x0x0";
        let e_minor = waves_tune_scale(&waves_tune_component(4, NATURAL_MINOR, 4, NATURAL_MINOR, "SETUP_A")).unwrap();
        assert_eq!(e_minor.key, 4);
        assert_eq!(e_minor.scale, VocalScale::Minor as i32);
        assert_eq!(e_minor.mask, vocal_scale_mask(VocalScale::Minor, 4, 0xfff));

        let f_major = waves_tune_scale(&waves_tune_component(5, MAJOR, 4, NATURAL_MINOR, "SETUP_A")).unwrap();
        assert_eq!(f_major.key, 5);
        assert_eq!(f_major.scale, VocalScale::Major as i32);

        let b = waves_tune_scale(&waves_tune_component(5, MAJOR, 8, NATURAL_MINOR, "SETUP_B")).unwrap();
        assert_eq!(b.key, 8);
        assert_eq!(b.scale, VocalScale::Minor as i32);

        let odd = waves_tune_scale(&waves_tune_component(2, "00xxxxx0xxxx", 2, MAJOR, "SETUP_A")).unwrap();
        assert_eq!(odd.scale, VocalScale::Custom as i32);
        assert_eq!(odd.mask, (1 << 2) | (1 << 3) | (1 << 9));

        let all = waves_tune_scale(&waves_tune_component(0, "000000000000", 0, MAJOR, "SETUP_A")).unwrap();
        assert_eq!(all.scale, VocalScale::Chromatic as i32);

        assert_eq!(waves_tune_scale(&waves_component("Waves Tune Real-Time", "80 900 6 0 * 3 * 4", "SETUP_A")), None);
        assert_eq!(waves_tune_scale(&waves_tune_component(12, MAJOR, 0, MAJOR, "SETUP_A")), None);
        assert_eq!(waves_tune_scale(&waves_tune_component(0, "xxxxxxxxxxxx", 0, MAJOR, "SETUP_A")), None);

        let pc = pitch_corrector_scale(&auto_tune_state_xml(9, 1)).unwrap();
        assert_eq!(pc.key, 9);
    }

    #[test]
    fn auto_tune_efx_pitch_corrector_scale_round127() {
        let note_names = ["pNoteC", "pNoteC#", "pNoteD", "pNoteD#", "pNoteE", "pNoteF", "pNoteF#", "pNoteG", "pNoteG#", "pNoteA", "pNoteA#", "pNoteB"];
        let mut xml = String::from("<AUTOTUNEEFXPLUS><PARAM id=\"pKey\" value=\"11\"/><PARAM id=\"pScale\" value=\"1\"/>");
        for (k, ch) in "011010110101".bytes().enumerate() {
            xml.push_str(&format!("<PARAM id=\"{}\" value=\"{}\"/>", note_names[k], if ch == b'1' { "1" } else { "0" }));
        }
        xml.push_str("</AUTOTUNEEFXPLUS>");
        let sc = pitch_corrector_scale(xml.as_bytes()).unwrap();
        assert_eq!(sc.key, 11);
        assert_eq!(sc.scale, VocalScale::Minor as i32);
    }

    #[test]
    fn auto_tune_pro_note_edits_round128() {
        let xml = "<?xml version=\"1.0\" encoding=\"UTF-8\"?><SessionChunkData><ChunkForVersion><Custom ScaleGivenKey=\"9\" ScaleGivenScale=\"1\"/><Scales><Scale ScaleIndex=\"0\" Length=\"7\"><Bypass Values=\"0000000\"/><Remove Values=\"0000000\"/></Scale><Scale ScaleIndex=\"1\" Length=\"7\"><Bypass Values=\"1000000\"/><Remove Values=\"0001000\"/></Scale></Scales></ChunkForVersion></SessionChunkData>";
        let edits = auto_tune_pro_note_edits(xml.as_bytes(), 9, VocalScale::Minor as i32).unwrap();
        assert_eq!(edits, (1 << 9, 1 << 2));
    }

    #[test]
    fn soundtoys_state_hash_round135s() {
        let text = b"WIDGET = Little AlterBoy;\rVERSION = 4;\rPRESET = 0101TEST ;\r";
        assert_eq!(soundtoys_state_hash(text), Some(0xb3c6c15d69b2af7d));
        assert_eq!(soundtoys_state_hash(&[1, 2, 3]), None);
    }

    // tests/Stoys190kvTests.inc: stoys190kv_fingerprint_ignores_only_the_volatile_fields
    #[test]
    fn soundtoys_fingerprint_ignores_only_the_volatile_fields() {
        fn state(widget: &str, payload: &[u8]) -> Vec<u8> {
            let mut s = format!("WIDGET = {widget};\rVERSION = 4;\rSAVED_BY_VERSION = 5.5.5;\rBUILDNUM = 19885;\rPRESET =").into_bytes();
            s.extend_from_slice(payload);
            s.extend_from_slice(b";\r");
            s
        }
        fn payload(n: usize, mut seed: u32) -> Vec<u8> {
            (0..n)
                .map(|_| {
                    seed = seed.wrapping_mul(1664525).wrapping_add(1013904223);
                    (0x30 + ((seed >> 20) & 63)) as u8
                })
                .collect()
        }
        fn flip(v: u8) -> u8 {
            if v == b'1' { b'2' } else { b'1' }
        }
        let p = payload(900, 7);
        let fp = soundtoys_fingerprint(&state("EchoBoy", &p));
        assert_ne!(fp, 0);
        // the volatile fields: characters 300..370 and the last 24
        let mut q = p.clone();
        for at in [300, 369, 900 - 24, 899] {
            q[at] = flip(q[at]);
        }
        assert_eq!(soundtoys_fingerprint(&state("EchoBoy", &q)), fp);
        for at in [0, 10, 299, 370, 900 - 25] {
            let mut r = p.clone();
            r[at] = flip(r[at]);
            assert_ne!(soundtoys_fingerprint(&state("EchoBoy", &r)), fp);
        }
        let mut longer = p.clone();
        longer.push(b'0');
        assert_ne!(soundtoys_fingerprint(&state("EchoBoy", &longer)), fp); // the length counts
        assert_eq!(soundtoys_fingerprint(&state("EchoBoy", &p[..20])), 0); // no character outside the tail
        assert_eq!(soundtoys_fingerprint(b"<?xml version=\"1.0\"?><state/>"), 0);
    }

    // C++ PluginSubstitutes.cpp rawTranslatorNamed / FabFilterStates.cpp translatorNamed:
    // every name is known to the parser; only the pure entries are applied.
    #[test]
    fn translator_registry_names_and_parser_validation() {
        assert_eq!(RAW_TRANSLATOR_NAMES.len(), 50);
        assert_eq!(FABFILTER_TRANSLATOR_NAMES.len(), 9);
        assert!(translator_known("waves-rcomp") && translator_known("pro-c3") && translator_known("fresh-air"));
        assert!(!translator_known("bogus-translator"));
        assert!(raw_translator_named("fresh-air").is_some());
        assert!(raw_translator_named("auto-tune-pro").is_some());
        assert!(raw_translator_named("waves-tune").is_some());
        assert!(raw_translator_named("soundtoys-echoboy").is_some());
        assert!(raw_translator_named("waves-rcomp").is_some());
        assert!(raw_translator_named("waves-deesser").is_some());
        assert!(raw_translator_named("waves-cla-2a").is_some());
        assert!(raw_translator_named("waves-l2").is_some());
        assert!(raw_translator_named("waves-sslcomp").is_some());
        assert!(raw_translator_named("waves-sslcomp-bus").is_some());
        assert!(raw_translator_named("waves-ssl-channel").is_some());
        assert!(raw_translator_named("waves-ssl-g-channel").is_some());
        assert!(raw_translator_named("waves-c4").is_some());
        assert!(raw_translator_named("waves-q10").is_some());
        assert!(raw_translator_named("waves-req").is_some());
        assert!(raw_translator_named("waves-rvox").is_some());
        assert!(raw_translator_named("waves-rdeesser").is_some());
        assert!(raw_translator_named("waves-c6").is_some());
        assert!(raw_translator_named("waves-api-2500").is_some());
        assert!(raw_translator_named("waves-maxxbass").is_some());
        assert!(raw_translator_named("waves-rbass").is_some());
        assert!(raw_translator_named("waves-vitamin").is_some());
        assert!(raw_translator_named("waves-ns1").is_some());
        assert!(raw_translator_named("waves-s1-imager").is_some());
        assert!(raw_translator_named("waves-cla-76").is_some());
        assert!(raw_translator_named("waves-doubler").is_some());
        assert!(raw_translator_named("waves-h-delay").is_some());
        assert!(raw_translator_named("waves-supertap").is_some());
        assert!(raw_translator_named("waves-rchannel").is_some());
        assert!(raw_translator_named("waves-atlas").is_some());
        assert!(raw_translator_named("waves-ar-plates").is_some());
        assert!(raw_translator_named("waves-reverb").is_some());
        let (entries, errors) = parse_substitute_table(
            "[a]\nlynx = Aether\ntranslate = fresh-air\n[b]\nlynx = Aether\ntranslate = bogus-translator\n[c]\nlynx = Aether\ntranslate = pro-q4\n",
        );
        assert_eq!(entries.len(), 3);
        assert_eq!(entries[0].translator, "fresh-air");
        assert_eq!(entries[1].translator, ""); // unknown name: rejected, counted
        assert_eq!(entries[2].translator, "pro-q4"); // FabFilter name: kept, not applied
        assert_eq!(errors, 1);
    }

    // tests/Substitutes113Tests.inc: fresh_air_amounts_become_a_gentle_air_band_round113
    #[test]
    fn fresh_air_translator_round113() {
        let mut state = vec![0u8; 2530];
        state[0..4].copy_from_slice(&1u32.to_le_bytes());
        state[4..8].copy_from_slice(&2522u32.to_le_bytes());
        state[1290..1294].copy_from_slice(&0.488f32.to_le_bytes());
        state[1294..1298].copy_from_slice(&0.374f32.to_le_bytes());
        let mut entry = SubstituteEntry::default();
        entry.effect = EffectKind::Aether;
        entry.translator = "fresh-air".to_string();
        let identity = PluginIdentity { state, ..Default::default() };
        let (slot, count) = make_substitute_slot(&entry, Some(&identity));
        assert_eq!(count, 3);
        assert_eq!(slot.params[7], 1.0); // dynamic
        assert!((slot.params[8] - 0.488).abs() < 1e-6 && (slot.params[9] - 0.374).abs() < 1e-6);
        assert_eq!(slot.params[0], 0.0); // air
        assert_eq!(slot.params[2], 0.0); // harmonics
        assert!((slot.params[6] - 0.5).abs() < 1e-6); // output: Trim 0 dB
        // wrong slot kind: unchanged
        let mut other = make_effect_slot(EffectKind::Compressor);
        assert_eq!(translate_fresh_air(&identity.state, &mut other), 0);
    }

    // C++ translateAutoTunePro (round 127 controls) + translateWavesTune (round 120):
    // key/scale from the state, retune law 400*v^2 back to ms.
    #[test]
    fn pitch_corrector_translators_round120_127() {
        // Auto-Tune Pro: key 4 (E), scale Minor, X4 retune 400 ms -> retune 1.0, X61 humanize 50
        let enc = juce_encode(b"<Parameter X4=\"400\"/><Parameter X61=\"50\"/>");
        let mut state = auto_tune_state_xml(4, 1);
        let at = state.windows(b"ParamsData=\"".len()).position(|w| w == b"ParamsData=\"").unwrap();
        let close = state[at + 12..].iter().position(|&b| b == b'"').unwrap();
        state.splice(at + 12..at + 12 + close, enc.bytes());
        let identity = PluginIdentity { state: state.clone(), ..Default::default() };
        let mut entry = SubstituteEntry::default();
        entry.effect = EffectKind::LynxTune;
        entry.translator = "auto-tune-pro".to_string();
        let (slot, count) = make_substitute_slot(&entry, Some(&identity));
        assert_eq!((slot.params[TUNE_KEY] * 11.0).round() as i32, 4);
        assert_eq!((slot.params[TUNE_SCALE] * 13.0).round() as i32, VocalScale::Minor as i32);
        assert!((slot.params[TUNE_RETUNE] - (((1.36f64 * 400.0 - 3.0).min(400.0)) / 400.0).sqrt() as f32).abs() < 1e-6);
        assert!((slot.params[TUNE_HUMANIZE] - 0.5).abs() < 1e-6);
        assert!(count >= 4);

        // Waves Tune: E natural minor from its own state; the waves-law hidden param is set
        const NATURAL_MINOR: &str = "0x00x0x00x0x";
        let wt = waves_tune_component(4, NATURAL_MINOR, 4, NATURAL_MINOR, "SETUP_A");
        entry.translator = "waves-tune".to_string();
        let identity = PluginIdentity { state: wt, ..Default::default() };
        let (slot, count) = make_substitute_slot(&entry, Some(&identity));
        assert_eq!((slot.params[TUNE_KEY] * 11.0).round() as i32, 4);
        assert_eq!((slot.params[TUNE_SCALE] * 13.0).round() as i32, VocalScale::Minor as i32);
        assert_eq!(slot.params[TUNE_WAVES_LAW], 1.0);
        assert!(count >= 2);
        // a state with no readable key: nothing translated
        let mut plain = make_effect_slot(EffectKind::LynxTune);
        let before = plain.params;
        assert_eq!(translate_auto_tune_pro(b"nothing", &mut plain), 0);
        assert_eq!(plain.params, before);
    }

    // tests/Substitutes113Tests.inc: waves_vocal_states_translated_round113 (RComp) +
    // gentle_defaults_of_unreadable_vocal_substitutes_round113 (RComp part)
    #[test]
    fn waves_rcomp_translator_round113() {
        let mut id = PluginIdentity { format: ForeignPluginFormat::Vst3, name: "WaveShell1-VST3 16.0_x64".into(), ..Default::default() };
        id.state = fl_vst3_state(&waves_component(
            "RComp",
            "160.31 -15 0 * * * * * 0.5 2.96 56.23 10 0 0 149.62 120 0 0 1 0.4 0 1.5 0 * * * 100 0",
            "SETUP_A",
        ));
        let entry = find_plugin_substitute(&id, false).expect("waves-rcomp entry");
        assert_eq!(entry.key, "waves-rcomp");
        let (slot, n) = make_substitute_slot(&entry, Some(&id));
        assert_eq!(n, 6);
        assert_eq!(slot.kind, EffectKind::Compressor);
        assert_eq!(slot.params[8], 1.0); // vintage voicing
        assert!((slot.params[0] - 0.75).abs() < 1e-4); // threshold -15 dB of -60..0
        assert!((slot.params[1] - (2.96 - 1.0) / 19.0).abs() < 1e-6); // ratio 2.96 of 1..20
        assert_eq!(slot.params[6], 1.0); // mix 100 %
        assert_eq!(slot.params[9], 0.0); // ARC off (value 17 = 0)
        assert_eq!(slot.params[20], 1.0); // compressorRenLaw
        let r = 2.96f64;
        assert!((slot.params[14] as f64 - 0.625 * (1.0 - r.ln() / 50.0f64.ln())).abs() < 1e-6);

        // unreadable state: the entry's gentle default preset (2:1 above -15 dBFS, auto gain)
        let (plain, _n) = make_substitute_slot(&entry, None);
        assert!((plain.params[0] - 0.75).abs() < 1e-6 && (plain.params[1] - 0.0526).abs() < 1e-6 && plain.params[5] >= 0.5);

        // missing ratio (value 9 = "*"): nothing translated; wrong kind: unchanged
        let mut blind = PluginIdentity { state: fl_vst3_state(&waves_component("RComp", "160 -15 0", "SETUP_A")), ..Default::default() };
        let mut comp = make_effect_slot(EffectKind::Compressor);
        let before = comp.params;
        assert_eq!(translate_waves_rcomp(&blind.state, &mut comp), 0);
        assert_eq!(comp.params, before);
        blind.state = fl_vst3_state(&waves_component(
            "RComp",
            "160.31 -15 0 * * * * * 0.5 2.96",
            "SETUP_A",
        ));
        let mut other = make_effect_slot(EffectKind::Aether);
        let before = other.params;
        assert_eq!(translate_waves_rcomp(&blind.state, &mut other), 0);
        assert_eq!(other.params, before);
    }

    // tests/Substitutes113Tests.inc: waves_vocal_states_translated_round113 (DeEsser part) +
    // gentle_defaults_of_unreadable_vocal_substitutes_round113 (DeEsser part)
    #[test]
    fn waves_deesser_translator_round113() {
        // her DeEsser: 5506 Hz, -24.2 dB, high-pass side chain, split, output -> 5 translated
        let mut id = PluginIdentity { format: ForeignPluginFormat::Vst3, name: "WaveShell1-VST3 16.0_x64".into(), ..Default::default() };
        id.state = fl_vst3_state(&waves_component("DeEsser", "5506 2 -24.2 7 0.5 10 * * * * 0 3.98 32 1 0", "SETUP_A"));
        let entry = find_plugin_substitute(&id, false).expect("waves-deesser entry");
        assert_eq!(entry.key, "waves-deesser");
        assert_eq!(entry.effect, EffectKind::HushDeEsser);
        let (slot, n) = make_substitute_slot(&entry, Some(&id));
        assert_eq!(n, 5);
        assert_eq!(slot.kind, EffectKind::HushDeEsser);
        assert_eq!(slot.params[9], 1.0); // voicing: classic split
        // hush::hz: logMap(v, 2000, 16000); classicThresholdDb: lin(v, -80, 0)
        let hz = 2000.0 * 8f64.powf(slot.params[0] as f64);
        assert!((hz - 5506.0).abs() < 1.0, "hz={hz}");
        assert!((slot.params[1] as f64 * 80.0 - 80.0 + 24.2).abs() < 0.01);
        assert_eq!(slot.params[3], 0.0); // mode (value 14 = 0)
        assert_eq!(slot.params[4], 0.0); // detector (value 13 = 1: high-pass)
        assert_eq!(slot.params[5], 0.0); // listen (value 10 = 0)
        assert_eq!(slot.params[8], 0.5); // output

        // short state "8000 2 -24.2 7": frequency + threshold only -> 2 translated
        let mut short = PluginIdentity { format: ForeignPluginFormat::Vst3, ..Default::default() };
        short.state = fl_vst3_state(&waves_component("DeEsser", "8000 2 -24.2 7", "SETUP_A"));
        let (slot, n) = make_substitute_slot(&entry, Some(&short));
        assert_eq!(n, 2);
        let hz = 2000.0 * 8f64.powf(slot.params[0] as f64);
        assert!((hz - 8000.0).abs() < 1.0, "hz={hz}");
        assert!((slot.params[1] as f64 * 80.0 - 80.0 + 24.2).abs() < 0.01);
        assert_eq!(slot.params[9], 1.0);

        // unreadable state: the entry's gentle preset (5.5 kHz extended, -20 dBFS, at most 4 dB)
        let (plain, _n) = make_substitute_slot(&entry, None);
        assert!((plain.params[0] - 0.4393).abs() < 1e-6 && (plain.params[1] - 0.667).abs() < 1e-6 && (plain.params[2] - 0.167).abs() < 1e-6);
        assert!((2000.0 * 10f64.powf(plain.params[0] as f64) - 5500.0).abs() < 60.0); // extended hpHz law
        assert!((plain.params[1] as f64 * 60.0 - 60.0 + 20.0).abs() < 0.1); // thresholdDb lin(-60,0)
        assert!((plain.params[2] as f64 * 24.0 - 4.0).abs() < 0.1); // rangeDb lin(0,24)

        // no frequency value (value 0 = "*"): nothing; wrong kind: unchanged
        let mut comp = make_effect_slot(EffectKind::HushDeEsser);
        let before = comp.params;
        let blind = fl_vst3_state(&waves_component("DeEsser", "* 2 -24.2", "SETUP_A"));
        assert_eq!(translate_waves_deesser(&blind, &mut comp), 0);
        assert_eq!(comp.params, before);
        let mut other = make_effect_slot(EffectKind::Compressor);
        let before = other.params;
        assert_eq!(translate_waves_deesser(&id.state, &mut other), 0);
        assert_eq!(other.params, before);
    }

    // tests/Substitutes113Tests.inc: waves_vocal_states_translated_round113 (CLA-2A part)
    #[test]
    fn waves_cla_2a_translator_round113() {
        let mut values = String::new();
        for i in 0..208 {
            values.push_str(match i {
                38 => "48.96 ",
                74 => "62.6 ",
                204 => "100 ",
                140 => "2 ",
                _ => "0 ",
            });
        }
        let mut id = PluginIdentity { format: ForeignPluginFormat::Vst3, name: "WaveShell1-VST3 16.0_x64".into(), ..Default::default() };
        id.state = fl_vst3_state(&waves_component("CLA-2A", &values, "SETUP_A"));
        let entry = find_plugin_substitute(&id, false).expect("waves-cla-2a entry");
        assert_eq!(entry.key, "waves-cla-2a");
        assert_eq!(entry.effect, EffectKind::GlowLeveler);
        let (slot, n) = make_substitute_slot(&entry, Some(&id));
        assert_eq!(n, 8);
        assert_eq!(slot.kind, EffectKind::GlowLeveler);
        assert_eq!(slot.params[7], 1.0); // voicing: opto classic
        assert_eq!(slot.params[2], 0.0); // mode: compress (value 112 = 0)
        assert!((slot.params[1] - 0.4896).abs() < 1e-6); // gain 48.96 / 100
        assert!((slot.params[0] - 0.626).abs() < 1e-6); // peak reduction 62.6 / 100
        assert_eq!(slot.params[4], 1.0); // mix 100 %
        assert_eq!(slot.params[9], 0.0); // analog off (value 140 = 2)
        assert_eq!(slot.params[3], 0.0); // emphasis (value 153 = 0)
        assert!((slot.params[5] - 0.5).abs() < 1e-6); // trim 0 dB of -18..18
        assert_eq!(slot.params[8], 1.0); // optoLaw
        assert_eq!(slot.params[10], 1.0); // releaseLaw
        assert!((slot.params[11] - 0.626).abs() < 1e-6); // makeupRef = peakReduction
        assert!((slot.params[12] - 0.5).abs() < 1e-6); // vuDisplay GR (value 17 = 0)
        assert_eq!(slot.params[15], 1.0); // cellLaw

        // unreadable state: the entry preset (light leveling)
        let (plain, _n) = make_substitute_slot(&entry, None);
        assert!((plain.params[0] - 0.30).abs() < 1e-6 && (plain.params[1] - 0.067).abs() < 1e-6);

        // missing reduction (value 74 = "*"): nothing; wrong kind: unchanged
        let blind = fl_vst3_state(&waves_component("CLA-2A", &values.replacen("62.6", "*", 1), "SETUP_A"));
        let mut glow = make_effect_slot(EffectKind::GlowLeveler);
        let before = glow.params;
        assert_eq!(translate_waves_cla_2a(&blind, &mut glow), 0);
        assert_eq!(glow.params, before);
        let mut other = make_effect_slot(EffectKind::Compressor);
        let before = other.params;
        assert_eq!(translate_waves_cla_2a(&id.state, &mut other), 0);
        assert_eq!(other.params, before);
    }

    // tests/Parity190jhTests.inc: parity190jh_waves_l2_sslcomp_supertap_are_translated (L2 part)
    #[test]
    fn waves_l2_translator_round190jh() {
        let mut id = PluginIdentity { format: ForeignPluginFormat::Vst3, name: "WaveShell1-VST3 16.0_x64".into(), ..Default::default() };
        id.state = fl_vst3_state(&waves_component("L2", "100 -6 -1 * * * * * 0 0 0 1 2 0 0 0.1", "SETUP_A"));
        let entry = find_plugin_substitute(&id, false).expect("waves-l2 entry");
        assert_eq!(entry.key, "waves-l-series");
        assert_eq!(entry.effect, EffectKind::Limiter);
        let (slot, n) = make_substitute_slot(&entry, Some(&id));
        assert_eq!(n, 6);
        assert_eq!(slot.kind, EffectKind::Limiter);
        assert!((slot.params[0] - 11.0 / 12.0).abs() < 1e-5); // ceiling -1 dB of -12..0
        assert!((slot.params[1] - 5.0 / 24.0).abs() < 1e-5); // gain = ceiling - threshold = 5 dB
        assert!((slot.params[2] - 0.5).abs() < 1e-6); // release 100 ms of 10..1000 log
        assert!((slot.params[3] - 1.0 / 16.0).abs() < 1e-6); // l2LawValue
        assert_eq!(slot.params[4], 0.0); // ARC off (value 13 = 0)
        assert_eq!(slot.params[5], 0.0); // trim (--gainDb < 0)
        assert!((slot.params[6] - 24.0 / 32.0).abs() < 1e-6); // IDR bits: quantize 0 = 24 bits
        assert!((slot.params[7] - 0.5).abs() < 1e-6); // dither Type 1 (value 11 = 1)
        assert!((slot.params[8] - 3.0 / 8.0).abs() < 1e-6); // shaping normal (value 12 = 2)

        // ARC on, 1 ms dial (clamped to the 10 ms floor -> release 0)
        let mut arc_id = PluginIdentity { format: ForeignPluginFormat::Vst3, name: id.name.clone(), ..Default::default() };
        arc_id.state = fl_vst3_state(&waves_component("L2", "1 -3 -0.3 * * * * * 0 0 0 1 2 1 0 0.1", "SETUP_A"));
        let (arc, n) = make_substitute_slot(&entry, Some(&arc_id));
        assert_eq!(n, 6);
        assert_eq!(arc.params[2], 0.0);
        assert_eq!(arc.params[4], 1.0); // ARC on

        // threshold above ceiling: gain clamps to 0, trim takes the negative gain
        let mut above_id = PluginIdentity { format: ForeignPluginFormat::Vst3, name: id.name.clone(), ..Default::default() };
        above_id.state = fl_vst3_state(&waves_component("L2", "10 -1 -6 * * * * * 0 0 0 1 2 0 0 0.1", "SETUP_A"));
        let (above, _n) = make_substitute_slot(&entry, Some(&above_id));
        assert_eq!(above.params[1], 0.0); // gainDb = -5 -> clamped
        assert!((above.params[5] - 5.0 / 24.0).abs() < 1e-6); // trim = 5/24

        // L3: not translated (its own list), slot unchanged
        let l3 = fl_vst3_state(&waves_component("L3", "1 -3 -0.3 * * * * * 0 0 0 1 2 1 0 0.1", "SETUP_A"));
        let mut lim = make_effect_slot(EffectKind::Limiter);
        let before = lim.params;
        assert_eq!(translate_waves_l2(&l3, &mut lim), 0);
        assert_eq!(lim.params, before);
        // wrong kind: unchanged
        let mut other = make_effect_slot(EffectKind::Compressor);
        let before = other.params;
        assert_eq!(translate_waves_l2(&id.state, &mut other), 0);
        assert_eq!(other.params, before);
    }

    // tests/Parity190jhTests.inc: parity190jh_waves_l2_sslcomp_supertap_are_translated (SSLComp part,
    // Crest bus entry) + tests/Parity190ktTests.inc: parity190kt_waves_sslcomp_translates_onto_crest_console_law;
    // classic Compressor translator (waves-sslcomp) values derived from translateWavesSslComp.
    #[test]
    fn waves_sslcomp_translators_round190jh_190kt() {
        fn list22(set: &[(usize, &str)]) -> String {
            let mut v = vec!["0"; 22];
            for &(i, s) in set {
                v[i] = s;
            }
            v.join(" ")
        }
        let ratio_of = |v: f32| (100.0f64.ln() * (v as f64).powf(2.2)).exp(); // crest::ratioLaw

        // --- waves-sslcomp-bus via the [waves-sslcomp] Crest entry (Parity190jh/190kt case) ---
        let mut id = PluginIdentity { format: ForeignPluginFormat::Vst3, name: "WaveShell1-VST3 16.0_x64".into(), ..Default::default() };
        id.state = fl_vst3_state(&waves_component("SSLComp", &list22(&[(0, "4"), (1, "0"), (3, "5"), (4, "4"), (5, "2"), (8, "1"), (19, "100"), (21, "100")]), "SETUP_A"));
        let entry = find_plugin_substitute(&id, false).expect("waves-sslcomp entry");
        assert_eq!(entry.key, "waves-sslcomp");
        assert_eq!(entry.effect, EffectKind::CrestCompressor);
        assert_eq!(entry.translator, "waves-sslcomp-bus");
        let (slot, n) = make_substitute_slot(&entry, Some(&id));
        assert_eq!(n, 22);
        assert_eq!(slot.kind, EffectKind::CrestCompressor);
        assert_eq!(slot.params[52], 1.0); // busLaw: console law
        assert!((slot.params[0] - 0.9).abs() < 1e-6); // style: bus (9 of 11)
        assert_eq!(slot.params[7], 1.0); // autoRelease (release step 4 = Auto)
        assert_eq!(slot.params[34], 0.0); // autoGain
        let attack_ms = 0.005 * 50000f64.powf(slot.params[5] as f64); // crest::attackMs logMap(0.005, 250)
        assert!((attack_ms - 111.0).abs() < 0.5, "attack={attack_ms}");
        assert!((slot.params[37] as f64 * 72.0 - 36.0 - 2.0).abs() < 0.01); // trimDb(output) = make-up 2 dB
        let r = ratio_of(slot.params[2]);
        assert!(r > 2.0 && r < 5.0, "ratio={r}");
        assert!((slot.params[18] - 0.5).abs() < 1e-6); // sc1Shape: lowCut (facet enum 4/8)

        // IN off: slope 1:1 (nothing reduced)
        let mut off_id = PluginIdentity { format: ForeignPluginFormat::Vst3, name: id.name.clone(), ..Default::default() };
        off_id.state = fl_vst3_state(&waves_component("SSLComp", &list22(&[(0, "-15"), (1, "2"), (8, "0"), (19, "100")]), "SETUP_A"));
        let (off, _n) = make_substitute_slot(&entry, Some(&off_id));
        assert_eq!(off.params[2], 0.0);
        assert!(ratio_of(off.params[2]) < 1.001);

        // ratios order 2:1 < 4:1 < 10:1 at the same knob
        let mut last = 1.0;
        for step in ["0", "1", "2"] {
            let mut t_id = PluginIdentity { format: ForeignPluginFormat::Vst3, name: id.name.clone(), ..Default::default() };
            t_id.state = fl_vst3_state(&waves_component("SSLComp", &list22(&[(0, "-5"), (1, step), (8, "1"), (19, "100")]), "SETUP_A"));
            let (t, _n) = make_substitute_slot(&entry, Some(&t_id));
            let ratio = ratio_of(t.params[2]);
            assert!(ratio > last, "step {step} ratio {ratio} <= {last}");
            last = ratio;
        }

        // --- waves-sslcomp classic (Compressor): threshold +4-23, 2:1, attack 30 ms, Auto 600 ms, make-up 2, mix 100% ---
        let classic_state = fl_vst3_state(&waves_component("SSLComp", &list22(&[(0, "4"), (1, "0"), (3, "5"), (4, "4"), (5, "2"), (19, "100")]), "SETUP_A"));
        let mut comp = make_effect_slot(EffectKind::Compressor);
        assert_eq!(translate_waves_sslcomp(&classic_state, &mut comp), 7);
        assert!((comp.params[0] - 41.0 / 60.0).abs() < 1e-6); // linNorm(4-23, -60, 0)
        assert!((comp.params[1] - 1.0 / 19.0).abs() < 1e-6); // linNorm(2, 1, 20)
        assert!((comp.params[2] - (300.0f64.ln() / 1000.0f64.ln()) as f32).abs() < 1e-6); // logNorm(30, 0.1, 100)
        assert!((comp.params[3] - (60.0f64.ln() / 100.0f64.ln()) as f32).abs() < 1e-6); // logNorm(600 Auto, 10, 1000)
        assert!((comp.params[4] - 2.0 / 24.0).abs() < 1e-6);
        assert_eq!(comp.params[5], 0.0);
        assert_eq!(comp.params[6], 1.0);
        // wrong kind / wrong plug-in name: unchanged
        let mut crest = make_effect_slot(EffectKind::CrestCompressor);
        let before = crest.params;
        assert_eq!(translate_waves_sslcomp(&classic_state, &mut crest), 0);
        assert_eq!(crest.params, before);
        let l2_state = fl_vst3_state(&waves_component("L2", &list22(&[(0, "4"), (1, "0")]), "SETUP_A"));
        let mut comp2 = make_effect_slot(EffectKind::Compressor);
        let before = comp2.params;
        assert_eq!(translate_waves_sslcomp(&l2_state, &mut comp2), 0);
        assert_eq!(translate_waves_sslcomp_bus(&classic_state, &mut comp2), 0); // bus needs Crest kind
        assert_eq!(comp2.params, before);
    }

    // tests/Substitutes113Tests.inc: waves_vocal_states_translated_round113 (SSLChannel part)
    #[test]
    fn waves_ssl_channel_translator_round113() {
        let mut id = PluginIdentity { format: ForeignPluginFormat::Vst3, name: "WaveShell1-VST3 16.0_x64".into(), ..Default::default() };
        id.state = fl_vst3_state(&waves_component(
            "SSLChannel",
            "-1.3 1.8 1 0.35 * -30 0 0 0 0.2 * 0 0 0 -6 60 0 0.5 2.5 3 3.5 1.5 0 4.8 10.16 0 0 116 30 1 0 0 * * 1 * * 7 -18 0 0 * * * * * * -18 -18 -18 -18 -18 -18 -18 -18 0 0",
            "SETUP_A",
        ));
        let entry = find_plugin_substitute(&id, false).expect("waves-ssl-channel entry");
        assert_eq!(entry.key, "waves-ssl-channel");
        assert_eq!(entry.effect, EffectKind::RidgeStrip);
        let (slot, n) = make_substitute_slot(&entry, Some(&id));
        assert_eq!(n, 32);
        assert_eq!(slot.kind, EffectKind::RidgeStrip);
        assert_eq!(slot.params[32], 1.0); // voicing: E
        // ridge::hfHz logMap(1500, 16000); bandGainDb(v,false) = (2v-1)*15
        let hf_hz = 1500.0 * (16000.0f64 / 1500.0).powf(slot.params[13] as f64);
        assert!((hf_hz - 10160.0).abs() < 1.0, "hf={hf_hz}");
        assert!(((2.0 * slot.params[12] as f64 - 1.0) * 15.0 - 4.8).abs() < 0.01);
        assert_eq!(slot.params[27], 1.0); // order (value 12 = 0)
        assert_eq!(slot.params[20], 1.0); // compFastAttack (value 2 = 1)
        assert_eq!(slot.params[16], 1.0); // eqOn (value 25 = 0)
        assert_eq!(slot.params[26], 1.0); // dynOn (value 11 = 0)
        // derived: LF -6 dB at 60 Hz bell off; comp threshold -1.3 of -20..10, ratio 1.8
        assert!(((2.0 * slot.params[3] as f64 - 1.0) * 15.0 + 6.0).abs() < 0.01);
        let lf_hz = 30.0 * 15f64.powf(slot.params[4] as f64);
        assert!((lf_hz - 60.0).abs() < 1.0, "lf={lf_hz}");
        assert!((slot.params[18] as f64 * 30.0 - 20.0 + 1.3).abs() < 0.01);
        assert!((slot.params[17] - (0.8 / 19.0f32).sqrt()).abs() < 1e-6); // sqrt((1.8-1)/19)
        assert_eq!(slot.params[5], 0.0); // lfBell (value 13 = 0)
        assert_eq!(slot.params[14], 0.0); // hfBell (value 22 = 0)
        assert_eq!(slot.params[33], 1.0); // filterSplit (value 29 = 1)
        assert_eq!(slot.params[31], 1.0); // compMix
        // HPF 116 Hz of 16..350 log; LPF off at value 28 = 30 kHz (>= 25)
        let hp_hz = 16.0 * (350.0f64 / 16.0).powf(slot.params[1] as f64);
        assert!((hp_hz - 116.0).abs() < 1.0, "hp={hp_hz}");
        assert_eq!(slot.params[2], 0.0);
        // LMF Q: dialFromQ(2.5) = 4/20 = 0.2 -> param 1-0.2 = 0.8; HMF Q: dialFromQ(1.5)=0.5 -> 0.5
        assert!((slot.params[8] - 0.8).abs() < 1e-6);
        assert!((slot.params[11] - 0.5).abs() < 1e-6);

        // short list (< 31 values): nothing; wrong kind: unchanged
        let short = fl_vst3_state(&waves_component("SSLChannel", "1 2 3", "SETUP_A"));
        let mut ridge = make_effect_slot(EffectKind::RidgeStrip);
        let before = ridge.params;
        assert_eq!(translate_waves_ssl_channel(&short, &mut ridge), 0);
        assert_eq!(ridge.params, before);
        let mut other = make_effect_slot(EffectKind::Compressor);
        let before = other.params;
        assert_eq!(translate_waves_ssl_channel(&id.state, &mut other), 0);
        assert_eq!(other.params, before);
    }

    // tests/Parity190mmTests.inc: parity190mm_req_q10_api_and_ssl_g_translate (SSL G part) +
    // tests/Parity190mtTests.inc: parity190mt_ssl_g_translates_onto_the_g_law and the gch:: scale
    // round trips of parity190mt_ssl_g_law_is_hidden_and_inert_while_off.
    #[test]
    fn waves_ssl_g_channel_translator_round190mm_190mt() {
        fn list(n: usize, set: &[(usize, &str)]) -> String {
            let mut v = vec!["0"; n];
            for &(i, s) in set {
                v[i] = s;
            }
            v.join(" ")
        }
        // gch:: scales: gain −20 … +20 dB, Q 0.1 … 3.5 linear
        assert!((gch_gain_value(-17.0) - 0.075).abs() < 1e-6);
        assert!((gch_q_value(2.5) - 2.4 / 3.4).abs() < 1e-6);
        assert!((30.0 * 15f64.powf(log_norm(80.0, 30.0, 450.0) as f64) - 80.0).abs() < 1e-3);

        let mut id = PluginIdentity { format: ForeignPluginFormat::Vst3, name: "WaveShell1-VST3 16.0_x64".into(), ..Default::default() };
        id.state = fl_vst3_state(&waves_component(
            "SSLGChannel",
            &list(57, &[(1, "1"), (3, "0.4"), (5, "-30"), (9, "0.2"), (14, "5"), (15, "80"), (17, "0.9"), (18, "2.5"), (19, "3"), (20, "5"), (21, "1.5"), (23, "17"), (24, "10"), (28, "30"), (55, "1"), (56, "1")]),
            "SETUP_A",
        ));
        let entry = find_plugin_substitute(&id, false).expect("waves-ssl-g-channel entry");
        assert_eq!(entry.key, "waves-ssl-g-channel");
        assert_eq!(entry.effect, EffectKind::RidgeStrip);
        assert_eq!(entry.translator, "waves-ssl-g-channel");
        let (slot, n) = make_substitute_slot(&entry, Some(&id));
        assert_eq!(n, 34); // the E channel's 32 + 2
        assert_eq!(slot.kind, EffectKind::RidgeStrip);
        assert_eq!(slot.params[32], 1.0); // voicing: E
        assert_eq!(slot.params[G_EQ_LAW], 1.0);
        assert_eq!(slot.params[5], 0.0); // lfBell off
        assert_eq!(slot.params[14], 0.0); // hfBell off
        // LF +5 dB at 80 Hz; HF +17 dB at 10 kHz
        assert!((slot.params[G_LF_GAIN] * 40.0 - 20.0 - 5.0).abs() < 1e-4);
        assert!((30.0 * 15f64.powf(slot.params[G_LF_HZ] as f64) - 80.0).abs() < 1e-3);
        assert!((slot.params[G_HF_GAIN] * 40.0 - 20.0 - 17.0).abs() < 1e-4);
        assert!((1.5 * (16.0f64 / 1.5).powf(slot.params[G_HF_KHZ] as f64) - 10.0).abs() < 1e-4);
        // HMF +3 dB at 5 kHz, Q 1.5; ×3 switch on, ÷3 off
        assert!((slot.params[G_HMF_GAIN] * 40.0 - 20.0 - 3.0).abs() < 1e-4);
        assert!((0.6 * (7.0f64 / 0.6).powf(slot.params[G_HMF_KHZ] as f64) - 5.0).abs() < 1e-4);
        assert!((slot.params[G_HMF_Q] - 1.4 / 3.4).abs() < 1e-6);
        assert_eq!(slot.params[G_HMF_X3], 1.0);
        assert_eq!(slot.params[G_LMF_DIV3], 1.0);
        // the E fields follow the ÷3 / ×3 switches too (Parity190mm: LMF 0.9 kHz ÷3)
        let e_lmf = 200.0 * 12.5f64.powf(slot.params[7] as f64);
        assert!((e_lmf - 300.0).abs() < 1e-3, "lmf={e_lmf}");
        let e_hmf = 600.0 * (7000.0f64 / 600.0).powf(slot.params[10] as f64);
        assert!((e_hmf - 7000.0).abs() < 1e-3, "hmf={e_hmf}"); // 15 kHz clamps to the band's top

        // short list (< 31 values): nothing; wrong kind: unchanged
        let short = fl_vst3_state(&waves_component("SSLGChannel", "1 2 3", "SETUP_A"));
        let mut ridge = make_effect_slot(EffectKind::RidgeStrip);
        let before = ridge.params;
        assert_eq!(translate_waves_ssl_g(&short, &mut ridge), 0);
        assert_eq!(ridge.params, before);
        let mut other = make_effect_slot(EffectKind::Compressor);
        let before = other.params;
        assert_eq!(translate_waves_ssl_g(&id.state, &mut other), 0);
        assert_eq!(other.params, before);
    }

    // tests/Parity190mgC4Tests.inc: parity190mg_c4_is_translated_onto_prism_with_the_c4_law and the
    // Prism value laws of parity190mg_c4_law_is_hidden_and_off_for_new_and_old_instances.
    #[test]
    fn waves_c4_translator_round190mg() {
        fn list(n: usize, set: &[(usize, &str)]) -> String {
            let mut v = vec!["0"; n];
            for &(i, s) in set {
                v[i] = s;
            }
            v.join(" ")
        }
        // the value laws round-trip (DynamicsSuite.cpp prism::)
        assert!((-90.0 * (1.0 - (prism_threshold_value(-36.0) as f64).sqrt()) + 36.0).abs() < 1e-5);
        assert!((30.0 * 600f64.powf(prism_crossover_value(250.0) as f64) - 250.0).abs() < 0.01);
        assert_eq!(prism_band_count_value(4), 0.6);
        assert!(prism_c4_attack_value(0.5) < 1e-6 && (prism_c4_release_value(5000.0) - 1.0).abs() < 1e-6);
        assert_eq!(prism_c4_law_value(false), 0.125);
        assert_eq!(prism_c4_law_value(true), 0.25);

        let mut id = PluginIdentity { format: ForeignPluginFormat::Vst3, name: "WaveShell1-VST3 16.0_x64".into(), ..Default::default() };
        id.state = fl_vst3_state(&waves_component(
            "C4",
            &list(70, &[(0, "250"), (1, "2500"), (2, "8000"), (3, "0.6"), (19, "-36"), (20, "-6"), (21, "0.5"), (22, "34.99"), (23, "40.27"), (33, "-28"), (34, "-4"), (35, "0.5"), (47, "-34"), (48, "-4"), (61, "-42"), (62, "-3"), (67, "1")]),
            "SETUP_A",
        ));
        let entry = find_plugin_substitute(&id, false).expect("waves-c4 entry");
        assert_eq!(entry.key, "waves-c4");
        assert_eq!(entry.effect, EffectKind::PrismMultiband);
        assert_eq!(entry.translator, "waves-c4");
        let (slot, n) = make_substitute_slot(&entry, Some(&id));
        assert_eq!(n, 40);
        assert_eq!(slot.kind, EffectKind::PrismMultiband);
        assert_eq!(slot.params[PRISM_C4_LAW], 0.25); // opto: a band's behaviour switch is on
        assert!((slot.params[PRISM_C4_Q] - (0.5 / 0.65)).abs() < 1e-6); // crossover Q 0.6
        assert_eq!(slot.params[PRISM_BAND_LAYOUT], 0.0);
        assert_eq!(slot.params[PRISM_BAND_COUNT], 0.6);
        assert_eq!(slot.params[PRISM_MIX], 1.0);
        assert_eq!(slot.params[PRISM_INPUT], 0.5);
        assert_eq!(slot.params[PRISM_OUTPUT], 0.5); // output 0 dB
        // crossovers 250 / 2500 / 8000 Hz read back
        for (k, hz) in [250.0, 2500.0, 8000.0].into_iter().enumerate() {
            let back = 30.0 * 600f64.powf(slot.params[PRISM_XOVER0 + k] as f64);
            assert!((back - hz).abs() < hz * 1e-5, "xover {k} = {back}");
        }
        // band 0: threshold −36 dB, attack 34.99 ms, release 40.27 ms
        let thr = -90.0 * (1.0 - (slot.params[prism_param(0, PRISM_F_THRESHOLD)] as f64).sqrt());
        assert!((thr + 36.0).abs() < 1e-4);
        assert!((0.5 * 1000f64.powf(slot.params[prism_param(0, PRISM_F_ATTACK)] as f64) - 34.99).abs() < 1e-4);
        assert!((5.0 * 1000f64.powf(slot.params[prism_param(0, PRISM_F_RELEASE)] as f64) - 40.27).abs() < 1e-4);
        // band 1: knee 0.5 (stored ×64/48); band 3: range −3 dB
        assert!((slot.params[prism_param(1, PRISM_F_KNEE)] as f64 * 48.0 / 64.0 - 0.5).abs() < 1e-6);
        assert!((-30.0 + 60.0 * slot.params[prism_param(3, PRISM_F_RANGE)] as f64 + 3.0).abs() < 1e-6);
        assert_eq!(slot.params[prism_param(0, PRISM_F_ENABLED)], 1.0);
        assert_eq!(slot.params[prism_param(0, PRISM_F_SOLO)], 0.0);

        // the two required values: without RealWorld 0 or 19 nothing happens
        for missing in [0usize, 19] {
            let mut tokens = vec!["0"; 70];
            tokens[0] = "250";
            tokens[19] = "-30";
            tokens[missing] = "*";
            let state = fl_vst3_state(&waves_component("C4", &tokens.join(" "), "SETUP_A"));
            let mut prism = make_effect_slot(EffectKind::PrismMultiband);
            let before = prism.params;
            assert_eq!(translate_waves_c4(&state, &mut prism), 0);
            assert_eq!(prism.params, before);
        }
        // short list / wrong kind: unchanged
        let short = fl_vst3_state(&waves_component("C4", "1 2 3", "SETUP_A"));
        let mut prism = make_effect_slot(EffectKind::PrismMultiband);
        let before = prism.params;
        assert_eq!(translate_waves_c4(&short, &mut prism), 0);
        assert_eq!(prism.params, before);
        let mut other = make_effect_slot(EffectKind::Compressor);
        let before = other.params;
        assert_eq!(translate_waves_c4(&id.state, &mut other), 0);
        assert_eq!(other.params, before);
    }

    // tests/Parity190mmTests.inc: parity190mm_req_q10_api_and_ssl_g_translate (Q10 part) + tests/Parity190mtTests.inc:
    // parity190mt_q10_bell_tan_law_is_exact (the Q10 band codes and fields).
    #[test]
    fn waves_q10_translator_round190mm_190mt() {
        fn list(n: usize, set: &[(usize, &str)]) -> String {
            let mut v = vec!["0"; n];
            for &(i, s) in set {
                v[i] = s;
            }
            v.join(" ")
        }
        // facet:: value laws (FacetEq.cpp)
        assert_eq!(facet_slope_value(6), 0.0);
        assert_eq!(facet_slope_value(12), 0.125);
        assert_eq!(facet_wave_code_value(FACET_WAVE_Q10_PQ_BELL_X), 15.0 / 64.0);

        let mut id = PluginIdentity { format: ForeignPluginFormat::Vst3, name: "WaveShell1-VST3 16.0_x64".into(), ..Default::default() };
        id.state = fl_vst3_state(&waves_component(
            "Q10",
            &list(122, &[(20, "1"), (21, "5"), (22, "5"), (23, "500"), (24, "1"), (48, "16000")]),
            "SETUP_A",
        ));
        let entry = find_plugin_substitute(&id, false).expect("waves-q10 entry");
        assert_eq!(entry.key, "waves-q10");
        assert_eq!(entry.effect, EffectKind::FacetEq);
        assert_eq!(entry.translator, "waves-q10");
        let (slot, n) = make_substitute_slot(&entry, Some(&id));
        assert_eq!(n, 8, "n={n}"); // 3 + 5 bands
        assert_eq!(slot.kind, EffectKind::FacetEq);
        assert_eq!(slot.params[FACET_WAVES_LAW], 1.0);
        assert_eq!(slot.params[FACET_OUTPUT], 0.5);
        // band 5 of the Q10 (PQ bell +5 dB at 500 Hz, Q 1) becomes Facet's first band
        assert_eq!(slot.params[facet_param(0, 0)], facet_shape_value(FACET_SHAPE_BELL));
        assert_eq!(slot.params[FACET_WAVES_BAND0], facet_wave_code_value(FACET_WAVE_Q10_PQ_BELL_X));
        assert!((slot.params[facet_param(0, 2)] - facet_gain_value(5.0)).abs() < 1e-6);
        assert!((slot.params[facet_param(0, 3)] - facet_q_value(0.25)).abs() < 1e-6); // Q / 4
        assert!((slot.params[facet_param(0, 1)] - facet_hz_value(500.0)).abs() < 1e-6);
        for k in 1..FACET_BANDS {
            assert_eq!(slot.params[facet_param(k, 0)], facet_shape_value(FACET_SHAPE_OFF));
            assert_eq!(slot.params[FACET_WAVES_BAND0 + k], 0.0);
        }

        // nine bands on: a cut first, then the largest |gain|; eight kept
        let mut set: Vec<(usize, String)> = vec![(5, "1".into()), (6, "3".into()), (7, "0".into()), (8, "200".into()), (9, "1".into()), (10, "1".into()), (11, "0".into()), (12, "12".into()), (13, "2000".into()), (14, "1".into())];
        for k in 3..10 {
            set.push((5 * k, "1".into()));
            set.push((5 * k + 2, "10".into()));
        }
        let set: Vec<(usize, &str)> = set.iter().map(|(i, s)| (*i, s.as_str())).collect();
        let state = fl_vst3_state(&waves_component("Q10", &list(122, &set), "SETUP_A"));
        let mut facet = make_effect_slot(EffectKind::FacetEq);
        assert_eq!(translate_waves_q10(&state, &mut facet), 3 + 5 * 8);
        // the low pass (gain 0) wins over every bell; the +12 dB bell is next
        assert_eq!(facet.params[facet_param(0, 0)], facet_shape_value(FACET_SHAPE_HIGH_CUT));
        assert_eq!(facet.params[FACET_WAVES_BAND0], facet_wave_code_value(FACET_WAVE_BUTTER_LOW_PASS));
        assert!((facet.params[facet_param(1, 2)] - facet_gain_value(12.0)).abs() < 1e-6);

        // the two required values: without RealWorld 3 or 48 nothing happens
        for missing in [3usize, 48] {
            let mut tokens = vec!["0"; 122];
            tokens[3] = "1000";
            tokens[48] = "16000";
            tokens[missing] = "*";
            let state = fl_vst3_state(&waves_component("Q10", &tokens.join(" "), "SETUP_A"));
            let mut facet = make_effect_slot(EffectKind::FacetEq);
            let before = facet.params;
            assert_eq!(translate_waves_q10(&state, &mut facet), 0);
            assert_eq!(facet.params, before);
        }
        // short list / wrong kind: unchanged
        let short = fl_vst3_state(&waves_component("Q10", "1 2 3", "SETUP_A"));
        let mut facet = make_effect_slot(EffectKind::FacetEq);
        let before = facet.params;
        assert_eq!(translate_waves_q10(&short, &mut facet), 0);
        assert_eq!(facet.params, before);
        let mut other = make_effect_slot(EffectKind::Compressor);
        let before = other.params;
        assert_eq!(translate_waves_q10(&id.state, &mut other), 0);
        assert_eq!(other.params, before);
    }

    // tests/Parity190lfTests.inc: parity190lf_waves_l2_and_puigtec_are_translated (PuigTec part) +
    // tests/Parity190mgDynTests.inc: parity190mg_dyn_puigtec_and_l2_translate_their_new_laws. The C++ checks the
    // rendered response; here the translated parameters are checked (expected values from the C++ tables and laws).
    #[test]
    fn waves_puigtec_translator_round190lf_190mg() {
        fn close(a: f32, b: f32) {
            assert!((a - b).abs() < 1e-6, "{a} vs {b}");
        }
        const BASE: [(usize, &str); 7] = [(1, "20"), (5, "1"), (8, "1"), (10, "3"), (11, "4"), (13, "1"), (15, "1")];
        let identity = |set: &[(usize, &str)]| {
            let mut v = vec!["0".to_string(); 20];
            for &(i, s) in BASE.iter().chain(set.iter()) {
                v[i] = s.to_string();
            }
            PluginIdentity {
                format: ForeignPluginFormat::Vst3,
                name: "WaveShell1-VST3 16.0_x64".into(),
                state: fl_vst3_state(&waves_component("PuigTec EQP1A", &v.join(" "), "SETUP_A")),
                ..Default::default()
            }
        };
        let translate = |set: &[(usize, &str)]| {
            let id = identity(set);
            let mut slot = make_effect_slot(EffectKind::FacetEq);
            let n = translate_waves_puigtec(&id.state, &mut slot);
            (slot, n)
        };

        // the substitute entry and the flat state (Mains off): the reference's flat response on bands 4 … 7
        let id = identity(&[]);
        let entry = find_plugin_substitute(&id, false).expect("waves-puigtec entry");
        assert_eq!(entry.key, "waves-puigtec");
        assert_eq!(entry.effect, EffectKind::FacetEq);
        assert_eq!(entry.translator, "waves-puigtec");
        let (flat, n) = make_substitute_slot(&entry, Some(&id));
        assert_eq!(n, 8);
        assert_eq!(flat.kind, EffectKind::FacetEq);
        close(flat.params[FACET_OUTPUT], 0.522999375); // (1.10397 + 0) / 48 + 0.5
        close(flat.params[FACET_PUIG_LAW], 1.0 / 16.0); // Mains off: the output stage
        // band 4: high shelf ln Hz 9.30656, -0.51596 dB, ln Q -0.31540
        close(flat.params[facet_param(4, 0)], 0.375);
        close(flat.params[facet_param(4, 1)], 0.8748005693999782);
        close(flat.params[facet_param(4, 2)], 0.49140066666666665);
        close(flat.params[facet_param(4, 3)], 0.45724989066147753);
        close(flat.params[facet_param(4, 4)], 0.125);
        // band 5: low shelf ln Hz 3.13946, -0.23818 dB, ln Q -0.27100
        close(flat.params[facet_param(5, 0)], 0.25);
        close(flat.params[facet_param(5, 1)], 0.10452616619643475);
        close(flat.params[facet_param(5, 2)], 0.49603033333333335);
        close(flat.params[facet_param(5, 3)], 0.46326797834261385);
        // bands 6 / 7: the 100 Hz position's lift
        close(flat.params[facet_param(6, 1)], 0.7762077939209392);
        close(flat.params[facet_param(6, 3)], 0.4516560510533582);
        close(flat.params[facet_param(7, 1)], 0.11444577072732044);

        // low boost 5.5 at 100 Hz: band 0 is a low shelf from the cubic polynomials (boost and atten interact)
        let (lb, n) = translate(&[(12, "5.5")]);
        assert_eq!(n, 8);
        close(lb.params[facet_param(0, 0)], 0.25);
        close(lb.params[facet_param(0, 1)], 0.5310546413314123);
        close(lb.params[facet_param(0, 2)], 0.617725);
        close(lb.params[facet_param(0, 3)], 0.4062709952166085);
        let fresh = make_effect_slot(EffectKind::FacetEq);
        assert_eq!(lb.params[facet_param(1, 0)], fresh.params[facet_param(1, 0)]); // atten 0: band 1 untouched

        // boost and atten both at 11: two shelves, the Pultec trick's dip (the polynomial cross terms)
        let (both, _) = translate(&[(12, "11"), (9, "11")]);
        close(both.params[facet_param(0, 1)], 0.47835486875229355);
        close(both.params[facet_param(0, 2)], 1.0);
        close(both.params[facet_param(1, 1)], 0.6435346445776661);
        close(both.params[facet_param(1, 2)], 0.26398000000000016);

        // high boost 11 at 10 kHz, bandwidth 5.5: a bell (bilinear over the fit grid)
        let (hb, _) = translate(&[(6, "11"), (7, "5.5"), (8, "5")]);
        close(hb.params[facet_param(2, 0)], 0.125);
        close(hb.params[facet_param(2, 1)], 0.8756811185304586);
        close(hb.params[facet_param(2, 2)], 0.7272586666666667);
        close(hb.params[facet_param(2, 3)], 0.4158958692309664);

        // high atten 11 with the 5 kHz select: a 12 dB/oct high shelf
        let (ha, _) = translate(&[(14, "11"), (10, "1")]);
        close(ha.params[facet_param(3, 1)], 0.6749408968981297);
        close(ha.params[facet_param(3, 2)], 0.14247383333333336);
        close(ha.params[facet_param(3, 3)], 0.3479836473445576);

        // the Low Frequency switch selects the lift (1 = 20 Hz here)
        let (lf1, _) = translate(&[(11, "1"), (12, "5.5")]);
        close(lf1.params[facet_param(6, 1)], 0.6929415693356927);
        close(lf1.params[facet_param(7, 1)], 0.15289391807990868);

        // the In switch off: the curves out (bands 0 … 3 untouched), the flat response and the law stay
        let (off, n) = translate(&[(12, "11"), (9, "11"), (6, "11"), (14, "11"), (15, "0")]);
        assert_eq!(n, 8);
        for b in 0..4 {
            for f in 0..5 {
                assert_eq!(off.params[facet_param(b, f)], fresh.params[facet_param(b, f)]);
            }
        }
        assert_eq!(off.params[facet_param(4, 0)], 0.375);

        // Mains: 1 = 60 Hz, 2 = 50 Hz, clamped
        assert_eq!(translate(&[(16, "1")]).0.params[FACET_PUIG_LAW], 2.0 / 16.0);
        assert_eq!(translate(&[(16, "2")]).0.params[FACET_PUIG_LAW], 3.0 / 16.0);
        assert_eq!(translate(&[(16, "7")]).0.params[FACET_PUIG_LAW], 3.0 / 16.0);
        assert_eq!(translate(&[(16, "*")]).0.params[FACET_PUIG_LAW], 1.0 / 16.0);

        // the two required values (12 low boost, 6 high boost): without them nothing happens
        for missing in [6usize, 12] {
            let id = identity(&[(missing, "*")]);
            let mut slot = make_effect_slot(EffectKind::FacetEq);
            let before = slot.params;
            assert_eq!(translate_waves_puigtec(&id.state, &mut slot), 0);
            assert_eq!(slot.params, before);
        }
        // wrong slot kind: unchanged
        let mut other = make_effect_slot(EffectKind::Compressor);
        assert_eq!(translate_waves_puigtec(&identity(&[]).state, &mut other), 0);
    }

    // tests/Parity190mmTests.inc: parity190mm_req_q10_api_and_ssl_g_translate (API-560 part) +
    // tests/Parity190mtTests.inc: parity190mt_api560_law_latency_and_network (the translator half).
    #[test]
    fn waves_api560_translator_round190mm_190mt() {
        fn close(a: f32, b: f32) {
            assert!((a - b).abs() < 1e-6, "{a} vs {b}");
        }
        fn list(n: usize, set: &[(usize, &str)]) -> String {
            let mut v = vec!["0".to_string(); n];
            for &(i, s) in set {
                v[i] = s.to_string();
            }
            v.join(" ")
        }
        let identity = |set: &[(usize, &str)]| PluginIdentity {
            format: ForeignPluginFormat::Vst3,
            name: "WaveShell1-VST3 16.0_x64".into(),
            state: fl_vst3_state(&waves_component("API-560", &list(23, set), "SETUP_A")),
            ..Default::default()
        };
        let translate = |set: &[(usize, &str)]| {
            let id = identity(set);
            let mut slot = make_effect_slot(EffectKind::FacetEq);
            let n = translate_waves_api560(&id.state, &mut slot);
            (slot, n)
        };

        // the entry and the C++ case: 1 kHz (band 5) +12 dB -> one band + the ten slider gains
        let id = identity(&[(3, "12"), (13, "1")]);
        let entry = find_plugin_substitute(&id, false).expect("waves-api-560 entry");
        assert_eq!(entry.key, "waves-api-560");
        assert_eq!(entry.effect, EffectKind::FacetEq);
        assert_eq!(entry.translator, "waves-api-560");
        let (b, n) = make_substitute_slot(&entry, Some(&id));
        assert_eq!(n, 2);
        assert_eq!(b.kind, EffectKind::FacetEq);
        assert_eq!(b.params[FACET_API560_LAW], 1.0);
        // API_560_RAW[5][9]: bell 962.4797 Hz, +12.48019 dB, Q 0.9201904 (the fitted 12 dB row)
        close(b.params[facet_param(0, 0)], 0.125);
        close(b.params[facet_param(0, 1)], 0.5704119681550811);
        close(b.params[facet_param(0, 2)], 0.7080031666666666);
        close(b.params[facet_param(0, 3)], 0.4887262954964413);
        close(b.params[facet_param(0, 4)], 0.125);
        for k in 0..10 {
            close(b.params[FACET_API560_GAIN0 + k], if k == 5 { 1.0 } else { 0.5 });
        }
        for k in 1..FACET_BANDS {
            assert_eq!(b.params[facet_param(k, 0)], facet_shape_value(FACET_SHAPE_OFF));
        }

        // interpolation between the probed gains: +4.5 dB is halfway from +3 to +6 (log Hz / Q, linear dB)
        let (mid, _) = translate(&[(3, "4.5")]);
        close(mid.params[facet_param(0, 1)], 0.565013246112088);
        close(mid.params[facet_param(0, 2)], 0.524192135);
        close(mid.params[facet_param(0, 3)], 0.320482543522647);
        close(mid.params[FACET_API560_GAIN0 + 5], 0.6875);

        // a cut: -6 dB is exactly the -6 dB row
        let (cut, _) = translate(&[(3, "-6")]);
        close(cut.params[facet_param(0, 1)], 0.565721705584785);
        close(cut.params[facet_param(0, 2)], 0.4661351166666667);
        close(cut.params[facet_param(0, 3)], 0.33080706263035453);
        close(cut.params[FACET_API560_GAIN0 + 5], 0.25);

        // below ±1.5 dB the 1.5 dB row is scaled by |gain| / 1.5
        let (small, _) = translate(&[(3, "1")]);
        close(small.params[facet_param(0, 2)], 0.5046737133333333);
        close(small.params[facet_param(0, 3)], 0.30489366661409045);
        close(small.params[FACET_API560_GAIN0 + 5], 0.5416666666666666);

        // the gain is clamped to ±12 dB
        let (clamped, _) = translate(&[(3, "100")]);
        close(clamped.params[facet_param(0, 2)], 0.7080031666666666);
        close(clamped.params[FACET_API560_GAIN0 + 5], 1.0);

        // the C++ order table: RealWorld 1 is slider 1 (not 0)
        let (one, _) = translate(&[(1, "12")]);
        close(one.params[FACET_API560_GAIN0 + 1], 1.0);
        close(one.params[FACET_API560_GAIN0], 0.5);
        close(one.params[facet_param(0, 1)], 0.21430818423483597);

        // nine bands on: the eight largest |gain| are kept (the 6 dB band 0 is dropped; the eight 12 dB bands fill
        // bands 0 … 7 in their stable order), but all ten sliders still take their gains
        const ORDER: [usize; 10] = [1, 3, 5, 7, 9, 0, 2, 4, 6, 8];
        let mut set: Vec<(usize, String)> = Vec::new();
        for k in 0..9 {
            let rw = 1 + ORDER.iter().position(|&x| x == k).unwrap();
            set.push((rw, if k == 0 { "6".into() } else { "12".into() }));
        }
        let set: Vec<(usize, &str)> = set.iter().map(|(i, s)| (*i, s.as_str())).collect();
        let (nine, n) = translate(&set);
        assert_eq!(n, 9);
        close(nine.params[facet_param(0, 1)], 0.21430818423483594);
        close(nine.params[FACET_API560_GAIN0], 0.75);
        close(nine.params[FACET_API560_GAIN0 + 9], 0.5);

        // the two required values: without RealWorld 1 or 10 nothing happens
        for missing in [1usize, 10] {
            let id = identity(&[(missing, "*")]);
            let mut slot = make_effect_slot(EffectKind::FacetEq);
            let before = slot.params;
            assert_eq!(translate_waves_api560(&id.state, &mut slot), 0);
            assert_eq!(slot.params, before);
        }
        // wrong slot kind: unchanged
        let mut other = make_effect_slot(EffectKind::Compressor);
        assert_eq!(translate_waves_api560(&identity(&[]).state, &mut other), 0);
    }

    // tests/Parity190mmTests.inc: parity190mm_req_q10_api_and_ssl_g_translate (REQ part).
    #[test]
    fn waves_req_translator_round190mm() {
        fn list(n: usize, set: &[(usize, &str)]) -> String {
            let mut v = vec!["0"; n];
            for &(i, s) in set {
                v[i] = s;
            }
            v.join(" ")
        }
        let mut id = PluginIdentity { format: ForeignPluginFormat::Vst3, name: "WaveShell1-VST3 16.0_x64".into(), ..Default::default() };
        id.state = fl_vst3_state(&waves_component(
            "REQ 6 Stereo",
            &list(140, &[(0, "1"), (1, "2"), (3, "80"), (4, "0.92"), (10, "1"), (12, "-3"), (13, "300"), (14, "1"), (28, "8000"), (60, "-1")]),
            "SETUP_A",
        ));
        let entry = find_plugin_substitute(&id, false).expect("waves-req entry");
        assert_eq!(entry.key, "waves-req");
        assert_eq!(entry.effect, EffectKind::FacetEq);
        assert_eq!(entry.translator, "waves-req");
        let (slot, n) = make_substitute_slot(&entry, Some(&id));
        assert_eq!(n, 12); // 2 + 5 bands
        assert_eq!(slot.params[FACET_WAVES_LAW], 1.0);
        // band 0: high pass 80 Hz, Q 0.92, 18 dB/oct
        assert_eq!(slot.params[facet_param(0, 0)], facet_shape_value(FACET_SHAPE_LOW_CUT));
        assert_eq!(slot.params[FACET_WAVES_BAND0], facet_wave_code_value(FACET_WAVE_REQ_HIGH_PASS));
        assert!((slot.params[facet_param(0, 1)] - facet_hz_value(80.0)).abs() < 1e-6);
        assert!((slot.params[facet_param(0, 3)] - facet_q_value(0.92)).abs() < 1e-6);
        assert_eq!(slot.params[facet_param(0, 4)], facet_slope_value(18));
        // band 2: bell −3 dB at 300 Hz, Q 1
        assert_eq!(slot.params[facet_param(2, 0)], facet_shape_value(FACET_SHAPE_BELL));
        assert_eq!(slot.params[FACET_WAVES_BAND0 + 2], facet_wave_code_value(FACET_WAVE_REQ_BELL));
        assert!((slot.params[facet_param(2, 2)] - facet_gain_value(-3.0)).abs() < 1e-6);
        assert!((slot.params[facet_param(2, 1)] - facet_hz_value(300.0)).abs() < 1e-6);
        // the unused bands are off
        for k in [1usize, 3, 4, 5, 6, 7] {
            assert_eq!(slot.params[facet_param(k, 0)], facet_shape_value(FACET_SHAPE_OFF));
            assert_eq!(slot.params[FACET_WAVES_BAND0 + k], 0.0);
        }
        assert!((slot.params[FACET_OUTPUT] - (-1.0 / 48.0 + 0.5)).abs() < 1e-6);

        // type map: band 0 type 3 = resonant low shelf; band 5 type 2 = low pass
        let state = fl_vst3_state(&waves_component(
            "REQ 6 Stereo",
            &list(140, &[(0, "1"), (1, "3"), (3, "100"), (4, "1"), (25, "1"), (26, "2"), (28, "8000"), (29, "2")]),
            "SETUP_A",
        ));
        let mut facet = make_effect_slot(EffectKind::FacetEq);
        assert_eq!(translate_waves_req(&state, &mut facet), 12);
        assert_eq!(facet.params[FACET_WAVES_BAND0], facet_wave_code_value(FACET_WAVE_RBJ_LOW_SHELF));
        assert_eq!(facet.params[FACET_WAVES_BAND0 + 5], facet_wave_code_value(FACET_WAVE_REQ_LOW_PASS));
        assert_eq!(facet.params[facet_param(5, 0)], facet_shape_value(FACET_SHAPE_HIGH_CUT));
        assert_eq!(facet.params[facet_param(5, 4)], facet_slope_value(18));

        // the two required values: without RealWorld 3 or 28 nothing happens
        for missing in [3usize, 28] {
            let mut tokens = vec!["0"; 140];
            tokens[3] = "1000";
            tokens[28] = "8000";
            tokens[missing] = "*";
            let state = fl_vst3_state(&waves_component("REQ 6 Stereo", &tokens.join(" "), "SETUP_A"));
            let mut facet = make_effect_slot(EffectKind::FacetEq);
            let before = facet.params;
            assert_eq!(translate_waves_req(&state, &mut facet), 0);
            assert_eq!(facet.params, before);
        }
        // short list / wrong kind: unchanged
        let short = fl_vst3_state(&waves_component("REQ 6 Stereo", "1 2 3", "SETUP_A"));
        let mut facet = make_effect_slot(EffectKind::FacetEq);
        let before = facet.params;
        assert_eq!(translate_waves_req(&short, &mut facet), 0);
        assert_eq!(facet.params, before);
        let mut other = make_effect_slot(EffectKind::Compressor);
        let before = other.params;
        assert_eq!(translate_waves_req(&id.state, &mut other), 0);
        assert_eq!(other.params, before);
    }

    // tests/Parity190mmDynTests.inc: parity190mm_dyn_rvox_static_law_matches_the_reference_stairs
    // (the translator half: the X1 / X2 / X3 / X4 states; rendering its law is the DSP's test).
    #[test]
    fn waves_rvox_translator_round190mm_dyn() {
        let slot_for = |params: &str| {
            let state = fl_vst3_state(&waves_component("Renaissance Vox", params, "SETUP_A"));
            let mut slot = make_effect_slot(EffectKind::Compressor);
            (translate_waves_rvox(&state, &mut slot), slot)
        };
        // X1: compression -10 dB, gate -80 (off), release 130 ms, gain 0 dB
        let (n, slot) = slot_for("-10 -80 130 * * * * 0 *");
        assert_eq!(n, 4);
        assert!((slot.params[0] - 50.0 / 60.0).abs() < 1e-6); // threshold: -10 of -60..0
        assert_eq!(slot.params[8], 1.0); // vintage voicing
        assert_eq!(slot.params[COMP_VOX_LAW], 1.0);
        assert_eq!(slot.params[COMP_VOX_GATE], 0.0); // gate off
        assert!((slot.params[COMP_VOX_GATE_RELEASE] - 0.5).abs() < 1e-6); // 130 of 10..250
        assert_eq!(slot.params[COMP_VOX_GAIN], 0.0);
        // X2: compression -20 dB; X4: -25 dB with gain -3 dB
        let (_, slot) = slot_for("-20 -80 130 * * * * 0 *");
        assert!((slot.params[0] - 40.0 / 60.0).abs() < 1e-6);
        let (_, slot) = slot_for("-25 -80 130 * * * * -3 *");
        assert!((slot.params[COMP_VOX_GAIN] - 3.0 / 36.0).abs() < 1e-6);
        // X3: gate -50 dB -> (30 / 80); a gate at -80 stays off, past -36 clamps
        let (_, slot) = slot_for("-15 -50 130 * * * * 0 *");
        assert!((slot.params[COMP_VOX_GATE] - 0.375).abs() < 1e-6);
        let (_, slot) = slot_for("-36 -10 250 * * * * -36 *");
        assert_eq!(slot.params[0], 0.4);
        assert_eq!(slot.params[COMP_VOX_GATE_RELEASE], 1.0);
        assert_eq!(slot.params[COMP_VOX_GAIN], 1.0);
        // missing compression value / wrong kind: unchanged; through the table entry too
        let state = fl_vst3_state(&waves_component("Renaissance Vox", "* -80 130", "SETUP_A"));
        let mut slot = make_effect_slot(EffectKind::Compressor);
        let before = slot.params;
        assert_eq!(translate_waves_rvox(&state, &mut slot), 0);
        assert_eq!(slot.params, before);
        let state = fl_vst3_state(&waves_component("Renaissance Vox", "-10 -80 130 * * * * 0 *", "SETUP_A"));
        let mut other = make_effect_slot(EffectKind::HushDeEsser);
        let before = other.params;
        assert_eq!(translate_waves_rvox(&state, &mut other), 0);
        assert_eq!(other.params, before);
        let mut id = PluginIdentity { format: ForeignPluginFormat::Vst3, name: "WaveShell1-VST3 16.0_x64".into(), ..Default::default() };
        id.state = state;
        let entry = find_plugin_substitute(&id, false).expect("waves-rvox entry");
        assert_eq!(entry.key, "waves-rvox");
        let (slot, n) = make_substitute_slot(&entry, Some(&id));
        assert_eq!(n, 4);
        assert_eq!(slot.params[COMP_VOX_LAW], 1.0);
    }

    // tests/Parity190mmDynTests.inc: parity190mm_dyn_rdeesser_splits_and_reduces_the_band_by_the_range
    // (the translator half: the default state and its wide-band variant).
    #[test]
    fn waves_rdeesser_translator_round190mm_dyn() {
        // the default state: -40 dB, range -16 dB, 5506 Hz, high-pass, split
        let state = fl_vst3_state(&waves_component("RDeEsser", "-40 -16 -12 0 24.9 248.7 0.5 1 * * * 5506 0.42 0 0 0 * * * *", "SETUP_A"));
        let mut hush = make_effect_slot(EffectKind::HushDeEsser);
        assert_eq!(translate_waves_rdeesser(&state, &mut hush), 5);
        assert_eq!(hush.params[HUSH_ESS_LAW], 1.0);
        assert!((hush.params[HUSH_ESS_THRESHOLD] - 0.5).abs() < 1e-6); // -40 / 80
        assert!((hush.params[HUSH_ESS_RANGE] - 16.0 / 48.0).abs() < 1e-6);
        assert!((hush.params[HUSH_ESS_FREQ] - 3506.0 / 14000.0).abs() < 1e-6); // 5506 of 2000..16000
        assert_eq!(hush.params[HUSH_ESS_BAND_PASS], 0.0); // high-pass
        assert_eq!(hush.params[HUSH_ESS_WIDE_BAND], 0.0); // split
        // wide-band (14 = 1) and band-pass (13 = 1)
        let wide = fl_vst3_state(&waves_component("RDeEsser", "-40 -16 -12 0 24.9 248.7 0.5 1 * * * 5506 0.42 1 1 0 * * * *", "SETUP_A"));
        let mut hush = make_effect_slot(EffectKind::HushDeEsser);
        assert_eq!(translate_waves_rdeesser(&wide, &mut hush), 5);
        assert_eq!(hush.params[HUSH_ESS_BAND_PASS], 1.0);
        assert_eq!(hush.params[HUSH_ESS_WIDE_BAND], 1.0);
        // missing frequency / wrong kind: unchanged; through the table entry too
        let no_freq = fl_vst3_state(&waves_component("RDeEsser", "-40 -16", "SETUP_A"));
        let mut hush = make_effect_slot(EffectKind::HushDeEsser);
        let before = hush.params;
        assert_eq!(translate_waves_rdeesser(&no_freq, &mut hush), 0);
        assert_eq!(hush.params, before);
        let mut other = make_effect_slot(EffectKind::Compressor);
        let before = other.params;
        assert_eq!(translate_waves_rdeesser(&state, &mut other), 0);
        assert_eq!(other.params, before);
        let mut id = PluginIdentity { format: ForeignPluginFormat::Vst3, name: "WaveShell1-VST3 16.0_x64".into(), ..Default::default() };
        id.state = state;
        let entry = find_plugin_substitute(&id, false).expect("waves-rdeesser entry");
        assert_eq!(entry.key, "waves-rdeesser");
        let (slot, n) = make_substitute_slot(&entry, Some(&id));
        assert_eq!(n, 5);
        assert_eq!(slot.params[HUSH_ESS_LAW], 1.0);
    }

    // tests/Parity190mmDynTests.inc: parity190mm_dyn_c6_floating_band_and_api2500_law (the
    // translator half of both: the C6 X2 floating bands and the API-2500 X1 state).
    #[test]
    fn waves_c6_and_api2500_translators_round190mm_dyn() {
        // C6 X2: floating band 1 at 300 Hz, -30 dB, range -6 dB; band 6 at 6 kHz, -40 dB, range -6 dB
        let mut rw = vec!["0"; 123];
        rw[0] = "92"; rw[1] = "4000"; rw[2] = "11071"; rw[3] = "0.6";
        for b in 0..6 {
            let o = 14 + 14 * b;
            rw[o + 6] = if b < 4 { "-8" } else { "-6" };
            rw[o + 7] = "0.5"; rw[o + 8] = "16.03"; rw[o + 9] = "160.31"; rw[o + 10] = "1"; rw[o + 11] = "1";
        }
        rw[75] = "-30"; rw[89] = "-40";
        rw[98] = "300"; rw[99] = "1.65"; rw[102] = "6000"; rw[103] = "1.65";
        let state = fl_vst3_state(&waves_component("C6", &rw.join(" "), "SETUP_A"));
        let mut prism = make_effect_slot(EffectKind::PrismMultiband);
        assert_eq!(translate_waves_c6(&state, &mut prism), 50);
        // the C4 half ran first (the crossover bands, the C4 law)
        assert_eq!(prism.params[PRISM_C4_LAW], 0.25); // opto: behaviour 1 on the bands
        for f in 0..2 {
            assert_eq!(prism.params[prism_c6_param(f, PRISM_C6_ON)], 1.0);
            // range -6 dB -> 0.4; gain 0 dB -> 0.5; attack 16.03 / release 160.31 ms
            assert!((prism.params[prism_c6_param(f, PRISM_C6_RANGE)] - 0.4).abs() < 1e-6);
            assert_eq!(prism.params[prism_c6_param(f, PRISM_C6_GAIN)], 0.5);
            assert!((prism.params[prism_c6_param(f, PRISM_C6_ATT)] - prism_c4_attack_value(16.03)).abs() < 1e-6);
            assert!((prism.params[prism_c6_param(f, PRISM_C6_REL)] - prism_c4_release_value(160.31)).abs() < 1e-6);
            assert!((prism.params[prism_c6_param(f, PRISM_C6_WIDTH)] - prism_c6_width_value(1.65)).abs() < 1e-6);
        }
        // floating band 1: 300 Hz, threshold -30 dB; band 6: 6 kHz, -40 dB
        assert!((prism.params[prism_c6_param(0, PRISM_C6_FREQ)] - prism_c6_freq_value(300.0)).abs() < 1e-6);
        assert!((prism.params[prism_c6_param(0, PRISM_C6_THR)] - prism_threshold_value(-30.0)).abs() < 1e-6);
        assert!((prism.params[prism_c6_param(1, PRISM_C6_FREQ)] - prism_c6_freq_value(6000.0)).abs() < 1e-6);
        assert!((prism.params[prism_c6_param(1, PRISM_C6_THR)] - prism_threshold_value(-40.0)).abs() < 1e-6);
        // a floating band with no range and no gain stays off (its other fields untouched)
        rw[76] = "0";
        let state = fl_vst3_state(&waves_component("C6", &rw.join(" "), "SETUP_A"));
        let mut prism = make_effect_slot(EffectKind::PrismMultiband);
        assert_eq!(translate_waves_c6(&state, &mut prism), 50);
        assert_eq!(prism.params[prism_c6_param(0, PRISM_C6_ON)], 0.0);
        assert_eq!(prism.params[prism_c6_param(0, PRISM_C6_FREQ)], 0.0);
        assert_eq!(prism.params[prism_c6_param(1, PRISM_C6_ON)], 1.0);
        // short list (< 104) / wrong kind: unchanged
        let short = fl_vst3_state(&waves_component("C6", "92 4000", "SETUP_A"));
        let mut prism = make_effect_slot(EffectKind::PrismMultiband);
        let before = prism.params;
        assert_eq!(translate_waves_c6(&short, &mut prism), 0);
        assert_eq!(prism.params, before);
        let mut other = make_effect_slot(EffectKind::Compressor);
        let before = other.params;
        assert_eq!(translate_waves_c6(&state, &mut other), 0);
        assert_eq!(other.params, before);
        // through the table entry
        let mut id = PluginIdentity { format: ForeignPluginFormat::Vst3, name: "WaveShell1-VST3 16.0_x64".into(), ..Default::default() };
        id.state = fl_vst3_state(&waves_component("C6", &vec!["0"; 123].join(" "), "SETUP_A"));
        // (an all-zero list is unreadable, so rebuild the X2 state for the entry path)
        let mut rw = vec!["0"; 123];
        rw[0] = "92"; rw[19] = "-30";
        id.state = fl_vst3_state(&waves_component("C6", &rw.join(" "), "SETUP_A"));
        let entry = find_plugin_substitute(&id, false).expect("waves-c6 entry");
        assert_eq!(entry.key, "waves-c6");
        assert_eq!(entry.translator, "waves-c6");
        let (_, n) = make_substitute_slot(&entry, Some(&id));
        assert_eq!(n, 50);

        // API-2500 X1 (-10, 4:1 step 3, attack step 5, release step 2, in, med thrust, med knee;
        // variable release 0.5 s, mix 100 % at 37, trim 0 at 39)
        let state = fl_vst3_state(&waves_component("API-2500", "-10 3 5 2 0 1 0 1 1 6 * 0.5 0 0 0 0 6 0 * * * * * * * * * * 0 0 0 1 2 1 0 10 0.1 100 10 0 1 1", "SETUP_A"));
        let mut comp = make_effect_slot(EffectKind::Compressor);
        assert_eq!(translate_waves_api2500(&state, &mut comp), 12);
        assert_eq!(comp.params[8], 0.0); // no vintage voicing
        assert_eq!(comp.params[COMP_API_LAW], 1.0);
        assert!((comp.params[COMP_API_THRESHOLD] - 20.0 / 30.0).abs() < 1e-6); // (10 - -10) / 30
        assert_eq!(comp.params[COMP_API_RATIO], 0.5); // step 3 / 6
        assert!((comp.params[COMP_API_ATTACK] - 5.0 / 6.0).abs() < 1e-6);
        assert!((comp.params[COMP_API_RELEASE] - 2.0 / 6.0).abs() < 1e-6);
        assert!((comp.params[COMP_API_VAR] - 0.45 / 2.95).abs() < 1e-6);
        assert_eq!(comp.params[COMP_API_KNEE], 0.5); // (2 - step 1) / 2
        assert_eq!(comp.params[COMP_API_THRUST], 0.5); // step 1 / 2
        assert_eq!(comp.params[COMP_API_FEEDBACK], 0.0);
        assert_eq!(comp.params[COMP_API_MANUAL], 0.0);
        assert_eq!(comp.params[COMP_API_MAKEUP], 0.0); // auto (14 = 0)
        assert_eq!(comp.params[COMP_API_TRIM], 0.0); // 39 = 0
        assert_eq!(comp.params[COMP_API_DRY], 0.0); // in at mix 100 % (37)
        // manual make-up / trim / out-of-circuit dry share, and the other plugin name
        let mut manual_tokens = vec!["0"; 42];
        manual_tokens[0] = "20"; manual_tokens[1] = "9"; manual_tokens[5] = "0";
        manual_tokens[7] = "2"; manual_tokens[11] = "3"; manual_tokens[12] = "1";
        manual_tokens[13] = "1"; manual_tokens[14] = "12"; manual_tokens[37] = "50";
        manual_tokens[39] = "-9";
        let manual = fl_vst3_state(&waves_component("API-2500", &manual_tokens.join(" "), "SETUP_A"));
        let mut comp = make_effect_slot(EffectKind::Compressor);
        assert_eq!(translate_waves_api2500(&manual, &mut comp), 12);
        assert_eq!(comp.params[COMP_API_THRESHOLD], 0.0); // 20 clamps to +10
        assert_eq!(comp.params[COMP_API_RATIO], 1.0); // step 9 clamps to 6
        assert_eq!(comp.params[COMP_API_FEEDBACK], 1.0); // type 1 (old)
        assert_eq!(comp.params[COMP_API_MANUAL], 1.0);
        assert_eq!(comp.params[COMP_API_MAKEUP], 0.75); // (12 + 24) / 48
        assert!((comp.params[COMP_API_TRIM] - 9.0 / 36.0).abs() < 1e-6); // (-9 + 18) / 36
        assert_eq!(comp.params[COMP_API_DRY], 1.0); // out (5 = 0)
        let renamed = fl_vst3_state(&waves_component("SSLComp", "-10 3", "SETUP_A"));
        let mut comp = make_effect_slot(EffectKind::Compressor);
        let before = comp.params;
        assert_eq!(translate_waves_api2500(&renamed, &mut comp), 0); // not the API-2500
        assert_eq!(comp.params, before);
    }

    // tests/Parity190mmDynTests.inc: parity190mm_dyn_maxxbass_and_rbass_share_the_crossover and
    // parity190mm_dyn_vitamin_default_is_an_all_pass_and_direct_gain_scales (translator halves).
    #[test]
    fn waves_bass_and_vitamin_translators_round190mm_dyn() {
        // the bass laws round-trip their ranges
        assert_eq!(bass_level_value(-144.0), 0.0);
        assert!((bass_level_value(0.0) - 0.75).abs() < 1e-6);
        assert!((bass_level_value(24.0) - 1.0).abs() < 1e-6);
        assert!((bass_freq_value(16.0) - 1e-4).abs() < 1e-7);
        assert!((bass_freq_value(1000.0) - 1.0).abs() < 1e-6);
        assert_eq!(vit_direct_value(0.0), 0.0);
        assert_eq!(vit_direct_value(-144.0), 1.0);
        assert!((vit_direct_value(-12.0) - 0.625).abs() < 1e-6);
        assert_eq!(vit_cross_value(16.0), 1e-4);

        // MaxxBass default (80 Hz, harmonics off at -144)
        let state = fl_vst3_state(&waves_component("MaxxBass", "0 80 -15 20 1 0 * * 16 16 1 0 0 -144", "SETUP_A"));
        let mut ll = make_effect_slot(EffectKind::FlLowLifter);
        assert_eq!(translate_waves_maxxbass(&state, &mut ll), 4);
        assert_eq!(ll.params[4], 0.0); // look-ahead off
        assert_eq!(ll.params[BASS_LAW], 1.0);
        assert_eq!(ll.params[BASS_MAXX], 1.0);
        assert!((ll.params[BASS_FREQ] - bass_freq_value(80.0)).abs() < 1e-6);
        assert!((ll.params[BASS_INPUT] - 0.75).abs() < 1e-6); // input gain 0 dB
        assert_eq!(ll.params[BASS_ORIG], 1.0); // original bass 0 dB -> linear 1
        assert_eq!(ll.params[BASS_HARM], 0.0); // harmonics off
        assert!((ll.params[BASS_OUT] - 0.75).abs() < 1e-6);
        // X2: 100 Hz, original bass -6 dB -> 10^(-6/20)
        let x2 = fl_vst3_state(&waves_component("MaxxBass", "0 100 -15 20 1 0 * * 16 16 1 0 -6 -144", "SETUP_A"));
        let mut ll = make_effect_slot(EffectKind::FlLowLifter);
        assert_eq!(translate_waves_maxxbass(&x2, &mut ll), 4);
        assert!((ll.params[BASS_FREQ] - bass_freq_value(100.0)).abs() < 1e-6);
        assert!((ll.params[BASS_ORIG] - 10f64.powf(-0.3) as f32).abs() < 1e-6);
        // the plugin name guards MaxxBass (Renaissance Bass has its own translator)
        let rb_state = fl_vst3_state(&waves_component("Renaissance Bass", "0 80 30 0.63 0 6 0 0 1 * * * * 20 20 10 1 *", "SETUP_A"));
        let mut ll = make_effect_slot(EffectKind::FlLowLifter);
        let before = ll.params;
        assert_eq!(translate_waves_maxxbass(&rb_state, &mut ll), 0);
        assert_eq!(ll.params, before);

        // Renaissance Bass: 80 Hz, intensity +6 dB, original in, output 0 dB
        let mut ll = make_effect_slot(EffectKind::FlLowLifter);
        assert_eq!(translate_waves_rbass(&rb_state, &mut ll), 4);
        assert_eq!(ll.params[BASS_LAW], 1.0);
        assert_eq!(ll.params[BASS_MAXX], 0.0); // the Renaissance role
        assert!((ll.params[BASS_FREQ] - bass_freq_value(80.0)).abs() < 1e-6);
        assert!((ll.params[BASS_ORIG] - 1.0).abs() < 1e-6); // 6 = 0: original in
        assert!((ll.params[BASS_HARM] - bass_level_value(6.0)).abs() < 1e-6);
        assert!((ll.params[BASS_OUT] - 0.75).abs() < 1e-6);
        // original out (6 = 1) and a -30 dB output gain clamp
        let out = fl_vst3_state(&waves_component("Renaissance Bass", "0 80 30 0.63 0 6 1 -45", "SETUP_A"));
        let mut ll = make_effect_slot(EffectKind::FlLowLifter);
        assert_eq!(translate_waves_rbass(&out, &mut ll), 4);
        assert_eq!(ll.params[BASS_ORIG], 0.0);
        assert!((ll.params[BASS_OUT] - bass_level_value(-30.0)).abs() < 1e-6);
        // missing intensity / wrong kind: unchanged
        let no_intensity = fl_vst3_state(&waves_component("Renaissance Bass", "0 80", "SETUP_A"));
        let mut ll = make_effect_slot(EffectKind::FlLowLifter);
        let before = ll.params;
        assert_eq!(translate_waves_rbass(&no_intensity, &mut ll), 0);
        assert_eq!(ll.params, before);
        let mut other = make_effect_slot(EffectKind::Compressor);
        let before = other.params;
        assert_eq!(translate_waves_rbass(&rb_state, &mut other), 0);
        assert_eq!(other.params, before);
        // through the table entries
        for (name, key) in [("MaxxBass", "waves-maxxbass"), ("Renaissance Bass", "waves-rbass")] {
            let mut id = PluginIdentity { format: ForeignPluginFormat::Vst3, name: "WaveShell1-VST3 16.0_x64".into(), ..Default::default() };
            id.state = if key == "waves-maxxbass" { state.clone() } else { rb_state.clone() };
            let entry = find_plugin_substitute(&id, false).unwrap_or_else(|| panic!("{name} entry"));
            assert_eq!(entry.key, key);
            let (slot, n) = make_substitute_slot(&entry, Some(&id));
            assert_eq!(n, 4);
            assert_eq!(slot.params[BASS_LAW], 1.0);
        }

        // Vitamin default: 145 values, crossovers 90 / 500 / 2594 / 9310, bands A..E off, direct 0 dB
        let mut vals = vec!["0"; 145];
        vals[0] = "90"; vals[1] = "500"; vals[2] = "2594"; vals[3] = "9310";
        let state = fl_vst3_state(&waves_component("Vitamin", &vals.join(" "), "SETUP_A"));
        let mut aether = make_effect_slot(EffectKind::Aether);
        assert_eq!(translate_waves_vitamin(&state, &mut aether), 10);
        assert_eq!(aether.params[VIT_LAW], 1.0);
        for k in 0..4 {
            assert_eq!(aether.params[VIT_CROSS0 + k], 0.0); // the defaults, by value
        }
        for b in 0..5 {
            assert_eq!(aether.params[VIT_GAIN0 + b], 0.0); // off
        }
        assert_eq!(aether.params[VIT_DIRECT], 0.0); // direct 0 dB
        // moved crossovers, band gains and a -12 dB direct
        vals[0] = "200"; vals[91] = "24"; vals[95] = "-24"; vals[100] = "-12";
        let state = fl_vst3_state(&waves_component("Vitamin", &vals.join(" "), "SETUP_A"));
        let mut aether = make_effect_slot(EffectKind::Aether);
        assert_eq!(translate_waves_vitamin(&state, &mut aether), 10);
        assert!((aether.params[VIT_CROSS0] - vit_cross_value(200.0)).abs() < 1e-6);
        assert_eq!(aether.params[VIT_CROSS0 + 1], 0.0); // still the default
        assert_eq!(aether.params[VIT_GAIN0], 0.5); // 24 / 48
        assert_eq!(aether.params[VIT_GAIN0 + 4], 0.0); // -24 / 48 clamps to 0
        assert!((aether.params[VIT_DIRECT] - 0.625).abs() < 1e-6);
        // short list (< 101) / wrong kind: unchanged
        let short = fl_vst3_state(&waves_component("Vitamin", "90 500", "SETUP_A"));
        let mut aether = make_effect_slot(EffectKind::Aether);
        let before = aether.params;
        assert_eq!(translate_waves_vitamin(&short, &mut aether), 0);
        assert_eq!(aether.params, before);
        let mut other = make_effect_slot(EffectKind::Compressor);
        let before = other.params;
        assert_eq!(translate_waves_vitamin(&state, &mut other), 0);
        assert_eq!(other.params, before);
        // through the table entry
        let mut id = PluginIdentity { format: ForeignPluginFormat::Vst3, name: "WaveShell1-VST3 16.0_x64".into(), ..Default::default() };
        id.state = state;
        let entry = find_plugin_substitute(&id, false).expect("waves-vitamin entry");
        assert_eq!(entry.key, "waves-vitamin");
        let (slot, n) = make_substitute_slot(&entry, Some(&id));
        assert_eq!(n, 10);
        assert_eq!(slot.params[VIT_LAW], 1.0);
    }

    // tests/VoiceToolsTests119.inc (NS1 part) + tests/Parity190mgNs1Tests.inc:
    // parity190mg_ns1_is_translated_with_the_ns1_law (the translator half).
    #[test]
    fn waves_ns1_translator_rounds119_190mg() {
        fn list(n: usize, set: &[(usize, &str)]) -> String {
            let mut v = vec!["0"; n];
            for &(i, s) in set {
                v[i] = s;
            }
            v.join(" ")
        }
        // value 229 is the knob: 23.1 % (VoiceTools119) and 35 % (Parity190mg)
        for (amount, expected) in [("23.1", 0.231f32), ("35", 0.35), ("0", 0.0), ("100", 1.0)] {
            let state = fl_vst3_state(&waves_component("NS1", &list(253, &[(229, amount)]), "SETUP_A"));
            let mut quell = make_effect_slot(EffectKind::QuellDenoiser);
            assert_eq!(translate_waves_ns1(&state, &mut quell), 4);
            assert!((quell.params[QUELL_AMOUNT] - expected).abs() < 1e-6, "amount {amount}");
            assert_eq!(quell.params[QUELL_MATCHED], 1.0);
            assert_eq!(quell.params[QUELL_ZERO_LAW], 1.0);
            assert_eq!(quell.params[QUELL_NS1_LAW], 1.0);
        }
        // no readable knob / wrong kind: unchanged
        let state = fl_vst3_state(&waves_component("NS1", &list(253, &[(229, "*")]), "SETUP_A"));
        let mut quell = make_effect_slot(EffectKind::QuellDenoiser);
        let before = quell.params;
        assert_eq!(translate_waves_ns1(&state, &mut quell), 0);
        assert_eq!(quell.params, before);
        let state = fl_vst3_state(&waves_component("NS1", &list(253, &[(229, "50")]), "SETUP_A"));
        let mut other = make_effect_slot(EffectKind::Compressor);
        let before = other.params;
        assert_eq!(translate_waves_ns1(&state, &mut other), 0);
        assert_eq!(other.params, before);
        // through the table entry
        let mut id = PluginIdentity { format: ForeignPluginFormat::Vst3, name: "WaveShell1-VST3 16.0_x64".into(), ..Default::default() };
        id.state = state;
        let entry = find_plugin_substitute(&id, false).expect("waves-ns1 entry");
        assert_eq!(entry.key, "waves-ns1");
        let (slot, n) = make_substitute_slot(&entry, Some(&id));
        assert_eq!(n, 4);
        assert_eq!(slot.params[QUELL_NS1_LAW], 1.0);
    }

    // tests/Match124xTests.inc: waves_s1_imager_translates_onto_the_stereo_shaper_matrix_round124
    // (the translator half: the measured matrix of each case read back through the Shaper's knob law).
    #[test]
    fn waves_s1_imager_translator_round124() {
        fn list(n: usize, set: &[(usize, &str)]) -> String {
            let mut v = vec!["0"; n];
            for &(i, s) in set {
                v[i] = s;
            }
            v.join(" ")
        }
        // the Shaper knob law inverted: x = raw / 12800, |gain| = (3^|x| - 1) / 2
        let knob_gain = |v: f32| {
            let x = ((v as f64) * 51200.0 - 25600.0) / 12800.0;
            if x >= 0.0 { (3f64.powf(x) - 1.0) / 2.0 } else { -((3f64.powf(-x) - 1.0) / 2.0) }
        };
        // (gain dB, width, rotation deg) -> L->L, R->L, L->R, R->R measured on the trial
        let cases: [(f64, f64, f64, [f64; 4]); 7] = [
            (0.0, 1.22, 0.0, [1.0395, -0.1030, -0.1030, 1.0395]),
            (0.0, 3.0, 0.0, [1.63299, -0.81650, -0.81650, 1.63299]),
            (0.0, 0.38, 0.0, [0.69, 0.31, 0.31, 0.69]),
            (0.0, 1.88, 0.0, [1.23126, -0.37622, -0.37622, 1.23126]),
            (0.0, 1.0, 22.5, [0.92388, -0.38268, 0.38268, 0.92388]),
            (0.0, 1.88, 22.5, [1.28151, -0.81877, 0.12360, 0.99357]),
            (-12.0, 1.0, 0.0, [0.25119, 0.0, 0.0, 0.25119]),
        ];
        for (gain_db, width, rotation, want) in cases {
            let state = fl_vst3_state(&waves_component(
                "S1 Imager",
                &list(18, &[(0, &gain_db.to_string()), (1, &width.to_string()), (4, &rotation.to_string())]),
                "SETUP_A",
            ));
            let mut shaper = make_effect_slot(EffectKind::StereoShaper);
            assert_eq!(translate_waves_s1_imager(&state, &mut shaper), 4, "w={width} rot={rotation}");
            // params: 1 = L->L, 0 = R->L, 3 = L->R, 2 = R->R; 4 / 5 neutral delay / phase, 6 / 7 off
            let got = [knob_gain(shaper.params[1]), knob_gain(shaper.params[0]), knob_gain(shaper.params[3]), knob_gain(shaper.params[2])];
            for (g, w) in got.iter().zip(&want) {
                assert!((g - w).abs() < 5e-4, "matrix {got:?} != {want:?}");
            }
            assert_eq!(shaper.params[4], 0.5);
            assert_eq!(shaper.params[5], 0.5);
            assert_eq!(shaper.params[6], 0.0);
            assert_eq!(shaper.params[7], 0.0);
        }
        // asymmetry / swap / invert / M-S input leave the slot untranslated (C++: not measured)
        for (index, value) in [(5usize, "45"), (13, "1"), (14, "1"), (15, "1"), (16, "1")] {
            let state = fl_vst3_state(&waves_component("S1 Imager", &list(18, &[(1, "1.22"), (index, value)]), "SETUP_A"));
            let mut shaper = make_effect_slot(EffectKind::StereoShaper);
            let before = shaper.params;
            assert_eq!(translate_waves_s1_imager(&state, &mut shaper), 0, "index {index}");
            assert_eq!(shaper.params, before);
        }
        // through the table entry (her state 0)
        let mut id = PluginIdentity { format: ForeignPluginFormat::Vst3, name: "WaveShell1-VST3 16.0_x64".into(), ..Default::default() };
        id.state = fl_vst3_state(&waves_component("S1 Imager", &list(18, &[(1, "1.22")]), "SETUP_A"));
        let entry = find_plugin_substitute(&id, false).expect("waves-s1-imager entry");
        assert_eq!(entry.key, "waves-s1-imager");
        let (_, n) = make_substitute_slot(&entry, Some(&id));
        assert_eq!(n, 4);
    }

    // tests/Parity190kyTests.inc: parity190ky_waves_cla76_translates_onto_crest_fet_law
    // (the translator half; rendering the FET law is the DSP's test).
    #[test]
    fn waves_cla76_translator_round190ky() {
        fn list(n: usize, set: &[(usize, &str)]) -> String {
            let mut v = vec!["0"; n];
            for &(i, s) in set {
                v[i] = s;
            }
            v.join(" ")
        }
        let crest_for = |set: &[(usize, &str)]| {
            let state = fl_vst3_state(&waves_component("CLA-76", &list(106, set), "SETUP_A"));
            let mut slot = make_effect_slot(EffectKind::CrestCompressor);
            (translate_waves_cla76(&state, &mut slot), slot)
        };
        // refcap182's X3: Input -12, Output -30, attack 7, release 7, Blacky, all buttons, mix 40 %
        let (n, x3) = crest_for(&[(0, "12"), (1, "30"), (2, "7"), (3, "7"), (56, "1"), (59, "4"), (103, "40")]);
        assert_eq!(n, 13);
        assert_eq!(x3.kind, EffectKind::CrestCompressor);
        assert_eq!(x3.params[CREST_FET_LAW], 5.0 / 16.0); // Blacky all-buttons is voice 4
        assert_eq!(x3.params[52], 0.0); // busLaw off
        assert_eq!(x3.params[0], 9.0 / 10.0); // style: bus
        assert!(x3.params[35] > 0.4 && x3.params[35] < 1.0, "mix {}", x3.params[35]);
        assert_eq!(x3.params[34], 0.0); // autoGain
        assert_eq!(x3.params[36], 0.5); // input: the plain input (trimDb = 0 dB)
        assert_eq!(x3.mix, 1.0);
        // Blacky all-buttons fit: ratio from its slope, knee its width, range the fitted 40 dB
        let ratio_of = |r: f64| ((r.max(1.0).ln() / 100.0f64.ln()).powf(1.0 / 2.2)) as f32;
        assert!((x3.params[2] - ratio_of(1.0 + 10.9191)).abs() < 1e-6);
        assert!((x3.params[3] - 0.1762 / 72.0).abs() < 1e-6);
        assert!((x3.params[4] - 40.0 / 60.0).abs() < 1e-6);
        // the Input knob's measured gain: -12 dB on its scale is +12.21 dB over the -24 mark
        let (_, at24) = crest_for(&[(0, "24"), (1, "30"), (2, "7"), (3, "7"), (56, "1"), (59, "4"), (103, "40")]);
        assert!((((at24.params[1] - x3.params[1]) as f64) * 60.0 - 12.21).abs() < 0.05);
        assert!((cla76_interp(-12.0, &CLA76_IN_LABEL, &CLA76_IN_GAIN) - 12.21).abs() < 1e-9);
        assert_eq!(cla76_interp(-24.0, &CLA76_IN_LABEL, &CLA76_IN_GAIN), 0.0);
        // below the first label the interpolation extrapolates (C++ cla76Interp)
        assert!(cla76_interp(-60.0, &CLA76_IN_LABEL, &CLA76_IN_GAIN) < -22.10);
        assert_eq!(cla76_interp(10.0, &CLA76_IN_LABEL, &CLA76_IN_GAIN), 24.81);
        // Bluey at 12:1 (voice 6), knobs 1 slowest: attack / release above the X3 (knob 7) ones
        let (n, x4) = crest_for(&[(0, "24"), (1, "24"), (2, "1"), (3, "1"), (56, "0"), (59, "1"), (103, "100")]);
        assert_eq!(n, 13);
        assert_eq!(x4.params[CREST_FET_LAW], 7.0 / 16.0);
        assert!(x4.params[5] > x3.params[5]); // attack knob 1 is slower (a larger value) than 7
        assert!(x4.params[6] > x3.params[6]);
        assert!((x4.params[5] - log_norm(11.8931, 0.005, 250.0)).abs() < 1e-6); // Bluey row, knob 1
        assert!((x4.params[6] - log_norm(795.0, 10.0, 2500.0)).abs() < 1e-6);
        assert!((x3.params[5] - log_norm(0.1560, 0.005, 250.0)).abs() < 1e-6); // all-buttons row, knob 7
        // the Output knob is not dB-linear: -24 is 9.66 dB over -30 on the reference (measured)
        let (_, o24) = crest_for(&[(0, "24"), (1, "24"), (56, "1"), (59, "3"), (103, "100")]);
        let (_, o30) = crest_for(&[(0, "24"), (1, "30"), (56, "1"), (59, "3"), (103, "100")]);
        assert!((((o24.params[37] - o30.params[37]) as f64) * 72.0 - 9.66).abs() < 0.05);
        assert!((cla76_interp(-24.0, &CLA76_OUT_LABEL, &CLA76_OUT_GAIN) - 9.66).abs() < 1e-9);
        // Comp off (4 = 1): no range, so no reduction
        let (_, off) = crest_for(&[(0, "24"), (1, "24"), (4, "1"), (56, "1"), (59, "3")]);
        assert_eq!(off.params[4], 0.0);
        // missing Input / Output values, wrong kind: unchanged
        for missing in [0usize, 1] {
            let mut tokens = vec!["0"; 106];
            tokens[0] = "24"; tokens[1] = "24"; tokens[missing] = "*";
            let state = fl_vst3_state(&waves_component("CLA-76", &tokens.join(" "), "SETUP_A"));
            let mut crest = make_effect_slot(EffectKind::CrestCompressor);
            let before = crest.params;
            assert_eq!(translate_waves_cla76(&state, &mut crest), 0);
            assert_eq!(crest.params, before);
        }
        let state = fl_vst3_state(&waves_component("CLA-76", &list(106, &[(0, "24"), (1, "24")]), "SETUP_A"));
        let mut other = make_effect_slot(EffectKind::Compressor);
        let before = other.params;
        assert_eq!(translate_waves_cla76(&state, &mut other), 0);
        assert_eq!(other.params, before);
        // through the table entry
        let mut id = PluginIdentity { format: ForeignPluginFormat::Vst3, name: "WaveShell1-VST3 16.0_x64".into(), ..Default::default() };
        id.state = state;
        let entry = find_plugin_substitute(&id, false).expect("waves-cla-76 entry");
        assert_eq!(entry.key, "waves-cla-76");
        let (_, n) = make_substitute_slot(&entry, Some(&id));
        assert_eq!(n, 13);
    }

    // tests/VoiceToolsTests119.inc (Doubler part) + tests/Parity165wTests.inc (the measured
    // shelf law) + tests/Parity135wTests.inc (voices 3 / 4 of Doubler4): the translator halves.
    #[test]
    fn waves_doubler_translator_rounds119_165w_135w() {
        fn list(n: usize, set: &[(usize, &str)]) -> String {
            let mut v = vec!["0"; n];
            for &(i, s) in set {
                v[i] = s;
            }
            v.join(" ")
        }
        // her Doubler: voices 78.2 / 100 ms, feedback 39 %, -1 / 0 cents, hard left / right,
        // direct aligned, EQ off (tokens 19..25 and the rate slots ride at the 0 / 1 defaults)
        let her = &[
            (0usize, "0"), (1, "1"), (2, "0"), (3, "0"), (4, "1"),
            (9, "0"), (10, "-28.7"), (11, "841"), (12, "3538"), (13, "-13.7"), (14, "0"), (15, "16"),
            (26, "1"), (27, "0"), (28, "-45"), (29, "0"), (30, "-1"), (31, "78.2"), (32, "39"), (33, "0"), (34, "1"),
            (36, "1"), (37, "0"), (38, "45"), (39, "0"), (40, "0"), (41, "100"), (42, "39"), (43, "0"), (44, "1"),
        ];
        let state = fl_vst3_state(&waves_component("Doubler", &list(56, her), "SETUP_A"));
        let mut gem = make_effect_slot(EffectKind::GeminiDoubler);
        assert_eq!(translate_waves_doubler(&state, &mut gem), 33);
        assert_eq!(gem.kind, EffectKind::GeminiDoubler);
        assert_eq!(gem.params[GEM_EQ_LAW], 1.0);
        assert_eq!(gem.params[GEM_SPLICE_LAW], 1.0);
        assert_eq!(gem.params[0], 1.0); // output 0 dB of -24..0
        assert_eq!(gem.params[4], 1.0); // align
        assert_eq!(gem.params[1], 1.0); // directOn
        assert_eq!(gem.params[5], 0.0); // lowOn
        assert_eq!(gem.params[8], 0.0); // highOn
        let voice = |k: usize, q: usize| gem.params[gemini_voice_param(k, q)];
        // delayMs(v) = 100 v, feedback(v) = v, detuneCents(v) = -100 + 200 v, panDegrees(v) = -45 + 90 v
        assert!((100.0 * voice(0, GEM_V_DELAY) - 78.2).abs() < 0.01);
        assert!((100.0 * voice(1, GEM_V_DELAY) - 100.0).abs() < 0.01);
        assert!((voice(0, GEM_V_FEEDBACK) - 0.39).abs() < 1e-4);
        assert!((-100.0 + 200.0 * voice(0, GEM_V_DETUNE) + 1.0).abs() < 0.01);
        assert_eq!(-45.0 + 90.0 * voice(0, GEM_V_PAN), -45.0);
        assert_eq!(-45.0 + 90.0 * voice(1, GEM_V_PAN), 45.0);
        // sourceOf(v) = floor(clamp01(v) * 3) = 0 for both; rateValue(v) = 0.1 * 4000^v = 1 Hz
        assert_eq!((voice(0, GEM_V_SOURCE) * 3.0).floor() as i32, 0);
        assert!((voice(0, GEM_V_SOURCE) - 0.5 / 3.0).abs() < 1e-6);
        assert!((0.1 * 4000f64.powf(voice(0, GEM_V_RATE) as f64) - 1.0).abs() < 1e-3);
        // the shelves under the measured law (round 165w): shelfDb(v) = -88 + 100 v
        assert!((-88.0 + 100.0 * gem.params[6] as f64 + 28.7).abs() < 1e-4);
        assert!((gem.params[7] - gemini_freq_value(841.0)).abs() < 1e-6);
        assert!((gem.params[10] - gemini_freq_value(3538.0)).abs() < 1e-6);
        assert_eq!(gemini_shelf_value(-88.0), 0.0);
        assert_eq!(gemini_shelf_value(12.0), 1.0);
        // Parity165w: shelves on, low -60 dB at 841 Hz, high -88 dB at 3538 Hz
        let deep = &[
            (9usize, "1"), (10, "-60"), (11, "841"), (12, "3538"), (13, "-88"), (14, "1"), (15, "16"), (31, "78.2"),
        ];
        let state = fl_vst3_state(&waves_component("Doubler", &list(56, deep), "SETUP_A"));
        let mut gem = make_effect_slot(EffectKind::GeminiDoubler);
        assert_eq!(translate_waves_doubler(&state, &mut gem), 33);
        assert_eq!(gem.params[5], 1.0); // lowOn
        assert_eq!(gem.params[8], 1.0); // highOn
        assert!((-88.0 + 100.0 * gem.params[6] as f64 + 60.0).abs() < 1e-4);
        assert!((-88.0 + 100.0 * gem.params[9] as f64 + 88.0).abs() < 1e-4);
        // Parity135w: Doubler4's third voice (block at 46) is read; a two-voice state leaves it
        let four = fl_vst3_state(&waves_component("Doubler4", &list(66, &[(31, "78.2"), (46, "1"), (51, "30")]), "SETUP_A"));
        let mut gem = make_effect_slot(EffectKind::GeminiDoubler);
        assert_eq!(translate_waves_doubler(&four, &mut gem), 33);
        assert_eq!(gem.params[gemini_voice_param(2, GEM_V_ON)], 1.0);
        assert!((100.0 * gem.params[gemini_voice_param(2, GEM_V_DELAY)] - 30.0).abs() < 0.01);
        assert!((gem.params[gemini_voice_param(2, GEM_V_SOURCE)] - 1.0 / 6.0).abs() < 1e-6);
        let two = fl_vst3_state(&waves_component("Doubler", &list(66, &[(31, "78.2"), (46, "1"), (51, "30")]), "SETUP_A"));
        let mut gem = make_effect_slot(EffectKind::GeminiDoubler);
        let default_on = gem.params[gemini_voice_param(2, GEM_V_ON)];
        assert_eq!(translate_waves_doubler(&two, &mut gem), 33);
        assert_eq!(gem.params[gemini_voice_param(2, GEM_V_ON)], default_on);
        // short list (< 45) / missing voice-1 delay (31) / wrong kind: unchanged
        let short = fl_vst3_state(&waves_component("Doubler", "0 1 0", "SETUP_A"));
        let mut gem = make_effect_slot(EffectKind::GeminiDoubler);
        let before = gem.params;
        assert_eq!(translate_waves_doubler(&short, &mut gem), 0);
        assert_eq!(gem.params, before);
        let no_delay = fl_vst3_state(&waves_component("Doubler", &list(56, &[(31, "*")]), "SETUP_A"));
        let mut gem = make_effect_slot(EffectKind::GeminiDoubler);
        let before = gem.params;
        assert_eq!(translate_waves_doubler(&no_delay, &mut gem), 0);
        assert_eq!(gem.params, before);
        let mut other = make_effect_slot(EffectKind::Compressor);
        let before = other.params;
        assert_eq!(translate_waves_doubler(&state, &mut other), 0);
        assert_eq!(other.params, before);
        // through the table entry
        let mut id = PluginIdentity { format: ForeignPluginFormat::Vst3, name: "WaveShell1-VST3 16.0_x64".into(), ..Default::default() };
        id.state = fl_vst3_state(&waves_component("Doubler", &list(56, her), "SETUP_A"));
        let entry = find_plugin_substitute(&id, false).expect("waves-doubler entry");
        assert_eq!(entry.key, "waves-doubler");
        let (slot, n) = make_substitute_slot(&entry, Some(&id));
        assert_eq!(n, 33);
        assert_eq!(slot.params[GEM_EQ_LAW], 1.0);
    }

    // tests/VoiceToolsTests119.inc (H-Delay part) + tests/Parity190lfVerbsTests.inc (the law-1
    // filters / modulation part): the translator halves (sideMs is Echoform's own law).
    #[test]
    fn waves_h_delay_translator_rounds119_190lf() {
        fn list(n: usize, set: &[(usize, &str)]) -> String {
            let mut v = vec!["0"; n];
            for &(i, s) in set {
                v[i] = s;
            }
            v.join(" ")
        }
        // the time law round-trips its knots
        for (ms, want) in [(0.0, 0.0f32), (500.0, 0.5), (1000.0, 0.76), (3000.0, 0.88), (20000.0, 1.0)] {
            assert!((echo_time_value(ms) - want).abs() < 1e-6, "ms {ms}");
        }
        assert!((echo_time_value(750.0) - 0.63).abs() < 1e-6);
        assert_eq!(echo_hybrid_filter_value(10.0), 0.0);
        assert!((echo_hybrid_filter_value(24000.0) - 1.0).abs() < 1e-6);
        // VoiceTools119's H-Delay: own BPM 125, note 11 (dotted 1/8 = 360 ms at 125 BPM), mix 41 %,
        // feedback 40 %, output +8.2 dB, clean (23 = 0), plain loop (hp 19 Hz, lp 20100 Hz)
        let state = fl_vst3_state(&waves_component("H-Delay", "* 0 125 360 11 * 41 40 0 0 0 * * * 8.2 20100 * 19 * 0 0.1 0 * 0", "SETUP_A"));
        let mut echo = make_effect_slot(EffectKind::Echoform);
        assert_eq!(translate_waves_h_delay(&state, &mut echo), 9);
        assert_eq!(echo.params[ECHO_STYLE], 0.1); // single (mode 0 is not ping-pong)
        assert_eq!(echo.params[ECHO_PAIRS], 0.0);
        assert_eq!(echo.params[ECHO_TEMPO_SOURCE], 1.0); // its own BPM
        assert!((echo.params[ECHO_OWN_BPM] - 95.0 / 270.0).abs() < 1e-6); // (125 - 30) / 270
        // note 11: index 11 / 3 = 3 (1/8), kind dotted (11 % 3 = 2) -> sync 0.875, note 0.35
        assert_eq!(echo.params[ECHO_SYNC_L], (2.0 + 1.5) / 4.0);
        assert_eq!(echo.params[ECHO_SYNC_R], (2.0 + 1.5) / 4.0);
        assert_eq!(echo.params[ECHO_NOTE_L], (3.0 + 0.5) / 10.0);
        assert_eq!(echo.params[ECHO_NOTE_R], (3.0 + 0.5) / 10.0);
        assert_eq!(echo.params[ECHO_HYBRID], 0.5); // clean (hybridValue(1))
        assert!((echo.params[ECHO_FEEDBACK] - 0.2).abs() < 1e-6); // loop gain 0.4 = 2 v
        assert!((echo.params[ECHO_MIX] - 0.41).abs() < 1e-6);
        assert!((echo.params[ECHO_OUTPUT] - (8.2 + 18.0) / 36.0).abs() < 1e-6);
        assert_eq!(echo.params[ECHO_HYBRID_LAW], 0.0); // the plain round-124 loop
        // ping-pong in milliseconds (sync 2): the computed time, the start side, the phases
        let state = fl_vst3_state(&waves_component("H-Delay", &list(46, &[(1, "2"), (3, "750"), (7, "40"), (8, "1"), (10, "1"), (15, "20100"), (17, "19"), (23, "1"), (45, "1")]), "SETUP_A"));
        let mut echo = make_effect_slot(EffectKind::Echoform);
        assert_eq!(translate_waves_h_delay(&state, &mut echo), 9);
        assert_eq!(echo.params[ECHO_STYLE], 0.9); // ping-pong: (4 + 0.5) / 5
        assert_eq!(echo.params[ECHO_PAIRS], 1.0);
        assert_eq!(echo.params[ECHO_PHASE_L], 1.0);
        assert_eq!(echo.params[ECHO_PHASE_R], 0.0);
        assert_eq!(echo.params[ECHO_START_SIDE], 1.0);
        assert_eq!(echo.params[ECHO_TEMPO_SOURCE], 0.0);
        assert_eq!(echo.params[ECHO_SYNC_L], 0.0); // milliseconds, not a note
        assert!((echo.params[ECHO_TIME_L] - 0.63).abs() < 1e-6); // 750 ms on the time law
        assert_eq!(echo.params[ECHO_TIME_L], echo.params[ECHO_TIME_R]);
        assert_eq!(echo.params[ECHO_HYBRID], 1.0); // analog (23 = 1)
        // host sync (sync 1) with a straight 1/4 note (13): index 4, kind straight
        let state = fl_vst3_state(&waves_component("H-Delay", &list(46, &[(1, "1"), (4, "13"), (7, "40"), (15, "20100"), (17, "19")]), "SETUP_A"));
        let mut echo = make_effect_slot(EffectKind::Echoform);
        assert_eq!(translate_waves_h_delay(&state, &mut echo), 9);
        assert_eq!(echo.params[ECHO_TEMPO_SOURCE], 0.0);
        assert_eq!(echo.params[ECHO_SYNC_L], (1.0 + 1.5) / 4.0);
        assert_eq!(echo.params[ECHO_NOTE_L], (4.0 + 0.5) / 10.0);
        // a note outside 0..19 falls back to the milliseconds branch even in host sync
        let state = fl_vst3_state(&waves_component("H-Delay", &list(46, &[(1, "1"), (3, "500"), (4, "25"), (7, "40"), (15, "20100"), (17, "19")]), "SETUP_A"));
        let mut echo = make_effect_slot(EffectKind::Echoform);
        assert_eq!(translate_waves_h_delay(&state, &mut echo), 9);
        assert_eq!(echo.params[ECHO_SYNC_L], 0.0);
        assert_eq!(echo.params[ECHO_TIME_L], 0.5); // 500 ms
        // round 190lf: filters, LoFi and modulation on the loop (law 1)
        let state = fl_vst3_state(&waves_component("H-Delay", &list(46, &[(1, "0"), (2, "125"), (7, "40"), (15, "8000"), (17, "100"), (19, "50"), (20, "2"), (21, "1")]), "SETUP_A"));
        let mut echo = make_effect_slot(EffectKind::Echoform);
        assert_eq!(translate_waves_h_delay(&state, &mut echo), 10);
        assert_eq!(echo.params[ECHO_HYBRID_LAW], 1.0);
        assert_eq!(echo.params[ECHO_LOFI], 1.0);
        assert!((echo.params[ECHO_HYBRID_HP] - echo_hybrid_filter_value(100.0)).abs() < 1e-6);
        assert!((echo.params[ECHO_HYBRID_LP] - echo_hybrid_filter_value(8000.0)).abs() < 1e-6);
        assert!((echo.params[ECHO_HYBRID_DEPTH] - 0.5).abs() < 1e-6); // depth 50 %
        assert!((echo.params[ECHO_HYBRID_RATE] - 0.2).abs() < 1e-6); // rate 2 Hz x2 (BPM sync) / 20
        // missing sync / feedback, wrong kind: unchanged
        for tokens in ["* 0 125", "0 * 125"] {
            let state = fl_vst3_state(&waves_component("H-Delay", tokens, "SETUP_A"));
            let mut echo = make_effect_slot(EffectKind::Echoform);
            let before = echo.params;
            assert_eq!(translate_waves_h_delay(&state, &mut echo), 0);
            assert_eq!(echo.params, before);
        }
        let state = fl_vst3_state(&waves_component("H-Delay", &list(46, &[(1, "1"), (7, "40")]), "SETUP_A"));
        let mut other = make_effect_slot(EffectKind::Compressor);
        let before = other.params;
        assert_eq!(translate_waves_h_delay(&state, &mut other), 0);
        assert_eq!(other.params, before);
        // through the table entry
        let mut id = PluginIdentity { format: ForeignPluginFormat::Vst3, name: "WaveShell1-VST3 16.0_x64".into(), ..Default::default() };
        id.state = fl_vst3_state(&waves_component("H-Delay", "* 0 125 360 11 * 41 40 0 0 0 * * * 8.2 20100 * 19 * 0 0.1 0 * 0", "SETUP_A"));
        let entry = find_plugin_substitute(&id, false).expect("waves-h-delay entry");
        assert_eq!(entry.key, "waves-h-delay");
        let (slot, n) = make_substitute_slot(&entry, Some(&id));
        assert_eq!(n, 9);
        assert_eq!(slot.params[ECHO_HYBRID], 0.5);
    }

    // tests/Parity190jhTests.inc: parity190jh_supertap_and_vitalizer_states (the SuperTap part,
    // translator half; rendering the echo is Echoform's own test).
    #[test]
    fn waves_supertap_translator_round190jh() {
        fn list(n: usize, set: &[(usize, &str)]) -> String {
            let mut v = vec!["0"; n];
            for &(i, s) in set {
                v[i] = s;
            }
            v.join(" ")
        }
        // timeMs: the time law read forwards (EchoSuite.cpp)
        let time_ms = |value: f32| {
            let x = value as f64;
            for i in 1..ECHO_TIME_LAW.len() {
                let (x0, y0) = ECHO_TIME_LAW[i - 1];
                let (x1, y1) = ECHO_TIME_LAW[i];
                if x <= x1 {
                    return y0 + (y1 - y0) * (x - x0) / (x1 - x0);
                }
            }
            20000.0
        };
        // every tap off (its default) = the dry signal
        let state = fl_vst3_state(&waves_component("SuperTap", &list(98, &[(4, "120")]), "SETUP_A"));
        let mut echo = make_effect_slot(EffectKind::Echoform);
        assert_eq!(translate_waves_supertap(&state, &mut echo), 1);
        assert_eq!(echo.params[ECHO_MIX], 0.0);
        assert_eq!(echo.params[ECHO_MODE], 6.5 / 12.0); // clean
        assert_eq!(echo.params[ECHO_SYNC_L], 0.0);
        assert_eq!(echo.params[ECHO_AGE], 0.0);
        // one tap at -6 dB, 0.064 beats at 136.364 BPM = 112.64 ms, its 5.3 kHz filter on
        let state = fl_vst3_state(&waves_component("SuperTap", &list(98, &[(4, "136.364"), (33, "1"), (34, "-6"), (36, "0.064"), (39, "5.3"), (41, "1")]), "SETUP_A"));
        let mut echo = make_effect_slot(EffectKind::Echoform);
        assert_eq!(translate_waves_supertap(&state, &mut echo), 6);
        assert!((time_ms(echo.params[ECHO_TIME_L]) - 112.64).abs() < 0.5);
        assert_eq!(echo.params[ECHO_STYLE], echo_style_value_of(0.0)); // single
        assert_eq!(echo.params[ECHO_TIME_R], echo.params[ECHO_TIME_L]);
        // highCutHz(v) = 200 * 100^v: 5300 Hz on the linear law
        assert!((echo.params[ECHO_HIGH_CUT] - (5300.0 - 200.0) / 19800.0).abs() < 1e-6);
        assert!(echo.params[ECHO_MIX] < 0.2 && echo.params[ECHO_MIX] >= 0.05);
        assert_eq!(echo.params[ECHO_FEEDBACK], 0.0); // feedback off (10 = 0)
        // two taps hard left / right with feedback: dual, full width, 376 / 750 ms at 120 BPM
        let state = fl_vst3_state(&waves_component("SuperTap", &list(98, &[(4, "120"), (10, "1"), (11, "40"), (33, "1"), (34, "-9"), (35, "-45"), (36, "0.188"), (43, "1"), (44, "-9"), (45, "45"), (46, "0.375")]), "SETUP_A"));
        let mut echo = make_effect_slot(EffectKind::Echoform);
        assert_eq!(translate_waves_supertap(&state, &mut echo), 10);
        assert_eq!(echo.params[ECHO_STYLE], echo_style_value_of(3.0)); // dual
        assert_eq!(echo.params[ECHO_WIDTH], 1.0); // hard pans: spread 1
        assert!((time_ms(echo.params[ECHO_TIME_L]) - 376.0).abs() < 0.5);
        assert!((time_ms(echo.params[ECHO_TIME_R]) - 750.0).abs() < 0.5);
        assert!((echo.params[ECHO_FEEDBACK] - 0.2).abs() < 1e-6); // 40 % of the /200 law
        // the level: echoDb = -9 + 0.3 + 3 = -5.7 dB over the dry path at unity
        let mix = echo.params[ECHO_MIX] as f64;
        let echo_out_db = -18.0 + 36.0 * echo.params[ECHO_OUTPUT] as f64;
        assert!(((20.0 * (mix * SUPERTAP_HALF_PI).sin().log10()) + echo_out_db + 5.7).abs() < 0.05);
        // a second tap without the first uses its own time in the left line
        let state = fl_vst3_state(&waves_component("SuperTap", &list(98, &[(4, "120"), (43, "1"), (44, "-6"), (46, "0.25")]), "SETUP_A"));
        let mut echo = make_effect_slot(EffectKind::Echoform);
        assert_eq!(translate_waves_supertap(&state, &mut echo), 6);
        assert!((time_ms(echo.params[ECHO_TIME_L]) - 500.0).abs() < 0.5);
        // short list (< 52) / missing second tap switch (43) / wrong kind: unchanged
        let short = fl_vst3_state(&waves_component("SuperTap", &list(40, &[(33, "1")]), "SETUP_A"));
        let mut echo = make_effect_slot(EffectKind::Echoform);
        let before = echo.params;
        assert_eq!(translate_waves_supertap(&short, &mut echo), 0);
        assert_eq!(echo.params, before);
        let missing = fl_vst3_state(&waves_component("SuperTap", &list(98, &[(33, "1"), (43, "*")]), "SETUP_A"));
        let mut echo = make_effect_slot(EffectKind::Echoform);
        let before = echo.params;
        assert_eq!(translate_waves_supertap(&missing, &mut echo), 0);
        assert_eq!(echo.params, before);
        let mut other = make_effect_slot(EffectKind::Compressor);
        let before = other.params;
        assert_eq!(translate_waves_supertap(&state, &mut other), 0);
        assert_eq!(other.params, before);
        // through the table entry
        let mut id = PluginIdentity { format: ForeignPluginFormat::Vst3, name: "WaveShell1-VST3 16.0_x64".into(), ..Default::default() };
        id.state = state;
        let entry = find_plugin_substitute(&id, false).expect("waves-supertap entry");
        assert_eq!(entry.key, "waves-supertap");
        let (slot, n) = make_substitute_slot(&entry, Some(&id));
        assert_eq!(n, 6);
        assert_eq!(slot.params[ECHO_MODE], 6.5 / 12.0);
    }

    // tests/Parity190mtTests.inc: parity190mt_rchannel_rvox_type +
    // parity190mt_rchannel_gate, and tests/Parity190mmTests.inc:
    // parity190mm_rchannel_eq_runs_on_the_renaissance_law (the translator halves).
    #[test]
    fn waves_rchannel_translator_rounds190mm_190mt() {
        fn list(n: usize, set: &[(usize, &str)]) -> String {
            let mut v = vec!["0"; n];
            for &(i, s) in set {
                v[i] = s;
            }
            v.join(" ")
        }
        let comp_for = |set: &[(usize, &str)]| {
            let state = fl_vst3_state(&waves_component("RChannel", &list(137, set), "SETUP_A"));
            let mut slot = make_effect_slot(EffectKind::Compressor);
            (translate_waves_rchannel(&state, &mut slot), slot)
        };
        // RVox type (44), threshold -24 dB, ratio 2, EQ off (20 = 0)
        let (n, s) = comp_for(&[(20, "0"), (41, "1"), (42, "16"), (43, "160"), (44, "1"), (45, "-24"), (46, "2")]);
        assert_eq!(n, 7);
        assert_eq!(s.kind, EffectKind::Compressor);
        assert_eq!(s.params[COMP_RVOX_TYPE], 1.0);
        assert_eq!(s.params[COMP_REN_LAW], 1.0);
        assert_eq!(s.params[COMP_CHANNEL_LAW], 0.0); // EQ off
        assert!((s.params[0] - 36.0 / 60.0).abs() < 1e-6); // threshold -24 of -60..0
        assert!((s.params[1] - 1.0 / 19.0).abs() < 1e-6); // ratio 2 of 1..20
        assert!((s.params[2] - log_norm(16.0, 0.1, 100.0)).abs() < 1e-6);
        assert!((s.params[16] - log_norm(16.0, 0.5, 500.0)).abs() < 1e-6);
        // the Renaissance curve at ratio 2: 0.625 * (1 - ln 2 / ln 50)
        assert!((s.params[13] - 1.0).abs() < 1e-6);
        assert!((s.params[14] - 0.625 * (1.0 - 2.0f64.ln() / 50.0f64.ln()) as f32).abs() < 1e-6);
        // the same state without the type switch leaves the type off
        let (_, t) = comp_for(&[(20, "0"), (41, "1"), (42, "16"), (43, "160"), (44, "0"), (45, "-24"), (46, "2")]);
        assert_eq!(t.params[COMP_RVOX_TYPE], 0.0);
        assert_eq!(t.params[COMP_REN_LAW], 1.0);
        // the gate (round 190mt): on, gate mode, threshold -40 dB, floor -30 dB, release 100 ms
        let (n, s) = comp_for(&[(20, "0"), (41, "1"), (42, "16"), (43, "160"), (45, "0"), (46, "1"), (57, "1"), (58, "1"), (59, "-40"), (60, "-30"), (61, "130"), (62, "100")]);
        assert_eq!(n, 7);
        assert_eq!(s.params[COMP_RCH_GATE], 1.0);
        assert_eq!(s.params[COMP_RCH_GATE_MODE], 1.0);
        assert!((s.params[COMP_RCH_GATE_THRESHOLD] - 50.0 / 108.0).abs() < 1e-6); // (-40 + 90) / 108
        assert!((s.params[COMP_RCH_GATE_FLOOR] - 60.0 / 90.0).abs() < 1e-6); // (-30 + 90) / 90
        assert!((s.params[COMP_RCH_GATE_RELEASE] - (10f64.ln() / 500.0f64.ln()) as f32).abs() < 1e-6);
        // its threshold at -80 (the slider's -inf) leaves the gate off
        let (_, off) = comp_for(&[(20, "0"), (41, "1"), (45, "0"), (46, "1"), (57, "1"), (58, "1"), (59, "-80"), (60, "-80"), (62, "250")]);
        assert_eq!(off.params[COMP_RCH_GATE], 0.0);
        assert_eq!(make_effect_slot(EffectKind::Compressor).params[COMP_RCH_GATE], 0.0);
        // expander mode (58 = 0)
        let (_, exp) = comp_for(&[(20, "0"), (45, "0"), (46, "1"), (57, "1"), (58, "0"), (59, "-40")]);
        assert_eq!(exp.params[COMP_RCH_GATE], 1.0);
        assert_eq!(exp.params[COMP_RCH_GATE_MODE], 0.0);
        // the EQ (round 190mm): EQ on, band 3 bell +6 dB at 1 kHz Q 1 -> n = 11, the channel law
        let (n, s) = comp_for(&[(10, "1"), (11, "0"), (12, "6"), (13, "1000"), (14, "1"), (20, "1"), (42, "16"), (43, "160"), (45, "0"), (46, "1")]);
        assert_eq!(n, 11);
        assert_eq!(s.params[COMP_REN_LAW], 1.0);
        assert_eq!(s.params[COMP_CHANNEL_LAW], 1.0);
        assert_eq!(s.params[COMP_CHANNEL_ROUTING], 0.0);
        let b = COMP_CHANNEL_BAND0 + 8; // band 3 (k = 2)
        assert_eq!(s.params[b], facet_wave_code_value(FACET_WAVE_REQ_BELL));
        assert!((s.params[b + 1] - facet_hz_value(1000.0)).abs() < 1e-6);
        assert!((s.params[b + 2] - facet_gain_value(6.0)).abs() < 1e-6);
        assert!((s.params[b + 3] - facet_q_value(1.0)).abs() < 1e-6);
        // the other band types: Renaissance shelves on bands 1-2, RBJ on 3-4, cuts on 1 / others
        let (n, s) = comp_for(&[(0, "1"), (1, "1"), (2, "3"), (3, "100"), (15, "1"), (16, "2"), (17, "-3"), (18, "8000"), (20, "1"), (26, "1"), (45, "0"), (46, "1")]);
        assert_eq!(n, 15);
        assert_eq!(s.params[COMP_CHANNEL_BAND0], facet_wave_code_value(FACET_WAVE_REQ_LOW_SHELF));
        assert_eq!(s.params[COMP_CHANNEL_BAND0 + 12], facet_wave_code_value(FACET_WAVE_RBJ_HIGH_SHELF));
        assert_eq!(s.params[COMP_CHANNEL_ROUTING], 1.0); // dynamics first (26)
        let (n, s) = comp_for(&[(0, "1"), (1, "3"), (5, "1"), (6, "3"), (20, "1"), (45, "0"), (46, "1")]);
        assert_eq!(n, 15);
        assert_eq!(s.params[COMP_CHANNEL_BAND0], facet_wave_code_value(FACET_WAVE_REQ_HIGH_PASS));
        assert_eq!(s.params[COMP_CHANNEL_BAND0 + 4], facet_wave_code_value(FACET_WAVE_REQ_LOW_PASS));
        // short list (< 63) / missing threshold (45) / wrong kind: unchanged
        let short = fl_vst3_state(&waves_component("RChannel", &list(50, &[(45, "-24"), (46, "2")]), "SETUP_A"));
        let mut comp = make_effect_slot(EffectKind::Compressor);
        let before = comp.params;
        assert_eq!(translate_waves_rchannel(&short, &mut comp), 0);
        assert_eq!(comp.params, before);
        let missing = fl_vst3_state(&waves_component("RChannel", &list(137, &[(45, "*"), (46, "2")]), "SETUP_A"));
        let mut comp = make_effect_slot(EffectKind::Compressor);
        let before = comp.params;
        assert_eq!(translate_waves_rchannel(&missing, &mut comp), 0);
        assert_eq!(comp.params, before);
        let state = fl_vst3_state(&waves_component("RChannel", &list(137, &[(45, "-24"), (46, "2")]), "SETUP_A"));
        let mut other = make_effect_slot(EffectKind::HushDeEsser);
        let before = other.params;
        assert_eq!(translate_waves_rchannel(&state, &mut other), 0);
        assert_eq!(other.params, before);
        // through the table entry
        let mut id = PluginIdentity { format: ForeignPluginFormat::Vst3, name: "WaveShell1-VST3 16.0_x64".into(), ..Default::default() };
        id.state = state;
        let entry = find_plugin_substitute(&id, false).expect("waves-rchannel entry");
        assert_eq!(entry.key, "waves-rchannel");
        let (slot, n) = make_substitute_slot(&entry, Some(&id));
        assert_eq!(n, 7);
        assert_eq!(slot.params[COMP_REN_LAW], 1.0);
    }

    // The round-190mg verb translators (translateWavesAtlas / translateWavesArPlates); the
    // C++ cases render through the Atrium / Foil engines, so these pin the translator half:
    // the decay / pre-delay laws read back through the verbs' own curves.
    #[test]
    fn waves_atlas_and_ar_plates_translators_round190mg() {
        fn list(n: usize, set: &[(usize, &str)]) -> String {
            let mut v = vec!["0"; n];
            for &(i, s) in set {
                v[i] = s;
            }
            v.join(" ")
        }
        // the skew law round-trips: skewLaw(v) = lo + (hi - lo) v^k
        for (sec, k) in [(2.5f64, 5.717f64), (10.0, 5.717)] {
            let v = verbs_skew_inverse(sec, 0.1, 100.0, k) as f64;
            assert!(((0.1 + 99.9 * v.powf(k)) - sec).abs() < 1e-4);
        }
        // Foil's decay knots read back
        assert_eq!(foil_decay_sec(0.0), 0.5);
        assert_eq!(foil_decay_sec(0.5), 3.0);
        assert_eq!(foil_decay_sec(1.0), 30.0);
        assert!((foil_decay_sec(0.625) - 4.45).abs() < 1e-9); // halfway 3.0..5.9
        assert_eq!(foil_decay_sec(-1.0), 0.5); // clamped to the first knot
        assert_eq!(foil_decay_sec(2.0), 30.0); // clamped to the last

        // Atlas: decay 2.5 s at width 7 (unread), pre-delay 10 ms -> Atrium, 100 % wet
        let state = fl_vst3_state(&waves_component("Atlas Reverb", &list(488, &[(2, "2.5"), (17, "10")]), "SETUP_A"));
        let mut atrium = make_effect_slot(EffectKind::Atrium);
        assert_eq!(translate_waves_atlas(&state, &mut atrium), 3);
        assert_eq!(atrium.params[0], 1.0);
        assert!((atrium.params[1] - 0.02).abs() < 1e-6); // 10 / 500
        assert!((atrium.params[2] - verbs_skew_inverse(2.5, 0.1, 100.0, 5.717)).abs() < 1e-6);
        assert_eq!(atrium.params[ATRIUM_REVISION], 1.0);
        assert_eq!(atrium.mix, 1.0);
        // decay 12 s, pre-delay 250 ms
        let state = fl_vst3_state(&waves_component("Atlas Reverb", &list(488, &[(2, "12"), (17, "250")]), "SETUP_A"));
        let mut atrium = make_effect_slot(EffectKind::Atrium);
        assert_eq!(translate_waves_atlas(&state, &mut atrium), 3);
        assert_eq!(atrium.params[1], 0.5);
        let v = atrium.params[2] as f64;
        assert!(((0.1 + 99.9 * v.powf(5.717)) - 12.0).abs() < 1e-3);
        // short list (< 18) / missing decay (2) / wrong kind: unchanged
        let short = fl_vst3_state(&waves_component("Atlas Reverb", "2.5 10", "SETUP_A"));
        let mut atrium = make_effect_slot(EffectKind::Atrium);
        let before = atrium.params;
        assert_eq!(translate_waves_atlas(&short, &mut atrium), 0);
        assert_eq!(atrium.params, before);
        let missing = fl_vst3_state(&waves_component("Atlas Reverb", &list(488, &[(2, "*")]), "SETUP_A"));
        let mut atrium = make_effect_slot(EffectKind::Atrium);
        let before = atrium.params;
        assert_eq!(translate_waves_atlas(&missing, &mut atrium), 0);
        assert_eq!(atrium.params, before);
        let mut other = make_effect_slot(EffectKind::FoilPlate);
        let before = other.params;
        assert_eq!(translate_waves_atlas(&state, &mut other), 0);
        assert_eq!(other.params, before);
        // through the table entry
        let mut id = PluginIdentity { format: ForeignPluginFormat::Vst3, name: "WaveShell1-VST3 16.0_x64".into(), ..Default::default() };
        id.state = state;
        let entry = find_plugin_substitute(&id, false).expect("waves-atlas entry");
        assert_eq!(entry.key, "waves-atlas");
        let (slot, n) = make_substitute_slot(&entry, Some(&id));
        assert_eq!(n, 3);
        assert_eq!(slot.params[ATRIUM_REVISION], 1.0);

        // Abbey Road Plates: decay 2.6 s, pre-delay 0, treble 0, bass cut off
        let state = fl_vst3_state(&waves_component("Abbey Road Reverb Plates", &list(383, &[(326, "2.6")]), "SETUP_A"));
        let mut foil = make_effect_slot(EffectKind::FoilPlate);
        assert_eq!(translate_waves_ar_plates(&state, &mut foil), 4);
        assert_eq!(foil.params[0], 1.0); // mix
        assert_eq!(foil.params[1], 0.0); // pre-delay 0
        assert!((foil_decay_sec(foil.params[2] as f64) - 2.6).abs() < 1e-6); // decay bisected onto 2.6 s
        // treble 0 -> +5 dB on the shelf law: 0.5 + 5 / 24
        assert!((foil.params[10] - (0.5 + 5.0 / 24.0)).abs() < 1e-6);
        assert_eq!(foil.params[13], 0.0); // bass cut off
        assert_eq!(foil.params[14], 1.0); // the measured plate voicing
        assert_eq!(foil.params[FOIL_REVISION], 1.0);
        assert_eq!(foil.mix, 1.0);
        // decay 8 s (a knot), pre-delay 500 ms, treble -12 (clamped: 5 - 12 = -7 dB), bass cut 320 Hz (3)
        let state = fl_vst3_state(&waves_component("Abbey Road Reverb Plates", &list(383, &[(324, "500"), (326, "8"), (336, "3"), (378, "-20")]), "SETUP_A"));
        let mut foil = make_effect_slot(EffectKind::FoilPlate);
        assert_eq!(translate_waves_ar_plates(&state, &mut foil), 4);
        assert!((foil_decay_sec(foil.params[2] as f64) - 8.0).abs() < 1e-6);
        assert!((foil.params[2] - 0.8).abs() < 1e-6); // the 8 s knot
        assert_eq!(foil.params[1], 1.0); // pre-delay at the top of its skew
        assert!((foil.params[10] - ((0.5f64 - 7.0 / 9.0).max(0.0) as f32)).abs() < 1e-6); // -7 dB: 0.5 + treble/9 clamps
        assert!((foil.params[13] - (16.0f64.ln() / 50.0f64.ln()) as f32).abs() < 1e-6); // 320 / 20
        // treble +12 -> 17 dB: 0.5 + 17 / 24 = 1.208, clamped to 1
        let state = fl_vst3_state(&waves_component("Abbey Road Reverb Plates", &list(383, &[(326, "3"), (378, "12")]), "SETUP_A"));
        let mut foil = make_effect_slot(EffectKind::FoilPlate);
        assert_eq!(translate_waves_ar_plates(&state, &mut foil), 4);
        assert_eq!(foil.params[10], 1.0);
        // short list (< 383) / missing decay (326) / wrong kind: unchanged
        let short = fl_vst3_state(&waves_component("Abbey Road Reverb Plates", &list(100, &[(4, "120")]), "SETUP_A"));
        let mut foil = make_effect_slot(EffectKind::FoilPlate);
        let before = foil.params;
        assert_eq!(translate_waves_ar_plates(&short, &mut foil), 0);
        assert_eq!(foil.params, before);
        let missing = fl_vst3_state(&waves_component("Abbey Road Reverb Plates", &list(383, &[(326, "*")]), "SETUP_A"));
        let mut foil = make_effect_slot(EffectKind::FoilPlate);
        let before = foil.params;
        assert_eq!(translate_waves_ar_plates(&missing, &mut foil), 0);
        assert_eq!(foil.params, before);
        let mut other = make_effect_slot(EffectKind::Atrium);
        let before = other.params;
        assert_eq!(translate_waves_ar_plates(&state, &mut other), 0);
        assert_eq!(other.params, before);
        // through the table entry
        let mut id = PluginIdentity { format: ForeignPluginFormat::Vst3, name: "WaveShell1-VST3 16.0_x64".into(), ..Default::default() };
        id.state = state;
        let entry = find_plugin_substitute(&id, false).expect("waves-ar-plates entry");
        assert_eq!(entry.key, "waves-ar-plates");
        let (slot, n) = make_substitute_slot(&entry, Some(&id));
        assert_eq!(n, 4);
        assert_eq!(slot.params[FOIL_REVISION], 1.0);
    }

    // tests/Parity190jsTests.inc: parity190js_waves_reverbs_are_translated_onto_reeverb2
    // (the translator half: the raw controls read back through Reeverb 2's ranges).
    #[test]
    fn waves_reverb_translator_round190js() {
        fn list(n: usize, set: &[(usize, &str)]) -> String {
            let mut v = vec!["0"; n];
            for &(i, s) in set {
                v[i] = s;
            }
            v.join(" ")
        }
        let raw_for = |name: &str, set: &[(usize, &str)], len: usize| {
            let state = fl_vst3_state(&waves_component(name, &list(len, set), "SETUP_A"));
            let mut slot = make_effect_slot(EffectKind::Reeverb2);
            let n = translate_waves_reverb(&state, &mut slot);
            (n, reeverb2_raw_from_params(&slot.params), slot)
        };
        // RVerb: decay 2.4 s, pre-delay 30 ms
        let (n, rv, slot) = raw_for("RVerb", &[(2, "2.4"), (17, "30")], 96);
        assert_eq!(n, 10);
        assert_eq!(slot.kind, EffectKind::Reeverb2);
        assert_eq!(slot.mix, 1.0);
        assert_eq!(rv[5], 24); // decay control: 2.4 x 1.0 x 10
        assert_eq!(rv[2], 12); // pre-delay: 30 ms x 0.384 = 11.52 -> 12
        assert_eq!(rv[10], 0); // dry off (the slot plays the whole output)
        assert_eq!(rv[1], 96); // high cut
        assert_eq!(rv[6], 29); // high damping
        assert_eq!(rv[11], 160); // early at unity
        assert_eq!(rv[12], (160.0 * 0.54 * 10f64.powf(-8.25 * (2.4f64 / 1.5).log10() / 20.0)).round() as i32);
        assert_eq!(rv[0], 19);
        assert_eq!(rv[3], 13);
        assert_eq!(rv[4], 100);
        assert_eq!(rv[7], 233);
        assert_eq!(rv[8], 2000);
        // a longer RVerb keeps about its level: a lower wet control
        let (_, rv4, _) = raw_for("RVerb", &[(2, "4")], 96);
        assert!(rv4[12] < rv[12]);
        // H-Reverb: reverb time 2.16 (x 1.45 = 3.1 s), pre-delay 24 ms; ducking on (249) with a
        // -9 dB range (59): 2.25 dB less wet
        let (_, h0, _) = raw_for("H-Reverb", &[(5, "2.16"), (16, "24"), (59, "-18")], 269);
        let (_, h1, _) = raw_for("H-Reverb", &[(5, "2.16"), (16, "24"), (59, "-9"), (249, "1")], 269);
        assert_eq!(h0[5], 31); // lround(2.16 x 1.45 x 10)
        assert_eq!(h0[2], 9); // 24 x 0.384 = 9.216 -> 9
        assert_eq!(h0[1], 44);
        assert_eq!(h0[10], 0);
        assert!((20.0 * (h1[12] as f64 / h0[12] as f64).log10() + 2.25).abs() < 0.2);
        // without ducking the range knob does nothing
        let (_, h2, _) = raw_for("H-Reverb", &[(5, "2.16"), (16, "24"), (59, "-9")], 269);
        assert_eq!(h2[12], h0[12]);
        // TrueVerb: decay 1.6 s, distance 4.5, pre-delay 63 ms, reverb -10 dB, early -12 dB
        let (n, t0, tv) = raw_for("TrueVerb", &[(0, "1.6"), (5, "4.5"), (24, "63"), (42, "-10"), (43, "-12")], 50);
        assert_eq!(n, 10);
        assert_eq!(t0[10], 0); // Reeverb's own dry at 0 (round 190lf)
        assert_eq!(tv.params[REEVERB2_DIRECT_LAW], 1.0);
        assert_eq!(t0[1], 221); // high cut (the fit's, before the tail refit keeps it)
        assert_eq!(t0[11], (160.0 * 0.36 * 10f64.powf(-12.0 / 20.0)).round() as i32);
        // the direct law at distance 4.5 m, and the refitted tail (decay 0.54 x knob -> raw 9)
        assert!((tv.params[REEVERB2_DIRECT_LAW + 1] - (0.90024 - 0.003351 * 4.5)).abs() < 1e-6);
        assert!((tv.params[REEVERB2_DIRECT_LAW + 2] - (0.06297 + 0.002666 * 4.5)).abs() < 1e-6);
        assert!((tv.params[REEVERB2_DIRECT_LAW + 3] - (0.69484 + 0.002601 * 4.5)).abs() < 1e-6);
        assert_eq!(t0[5], 9); // lround(1.6 * 5.4)
        assert_eq!(t0[6], 120);
        assert_eq!(t0[7], 130);
        assert_eq!(t0[8], 2000);
        assert_eq!(t0[2], 24); // 63 x 0.384 = 24.192 -> 24
        // with the direct sound off (29 = 1): no direct law, the round-190js tail
        let (_, td, ts) = raw_for("TrueVerb", &[(0, "1.6"), (29, "1")], 50);
        assert_eq!(td[10], 0);
        assert_eq!(ts.params[REEVERB2_DIRECT_LAW], 0.0);
        assert_eq!(td[5], 16); // lround(1.6 x 1.0 x 10)
        assert_eq!(td[6], 126); // the fit's high damping
        assert_eq!(td[7], 266);
        // another Waves reverb name / unreadable decay / wrong kind: unchanged (the entry's
        // preset at the slot's 25 % as before, through the table below)
        let other = fl_vst3_state(&waves_component("Renaissance Reverb", &list(96, &[(2, "2.4")]), "SETUP_A"));
        let mut slot = make_effect_slot(EffectKind::Reeverb2);
        let before = slot.params;
        assert_eq!(translate_waves_reverb(&other, &mut slot), 0);
        assert_eq!(slot.params, before);
        let zero = fl_vst3_state(&waves_component("RVerb", &list(96, &[(2, "0")]), "SETUP_A"));
        let mut slot = make_effect_slot(EffectKind::Reeverb2);
        let before = slot.params;
        assert_eq!(translate_waves_reverb(&zero, &mut slot), 0);
        assert_eq!(slot.params, before);
        let state = fl_vst3_state(&waves_component("RVerb", &list(96, &[(2, "2.4")]), "SETUP_A"));
        let mut other_kind = make_effect_slot(EffectKind::Atrium);
        let before = other_kind.params;
        assert_eq!(translate_waves_reverb(&state, &mut other_kind), 0);
        assert_eq!(other_kind.params, before);
        // through the table entry
        let mut id = PluginIdentity { format: ForeignPluginFormat::Vst3, name: "WaveShell1-VST3 16.0_x64".into(), ..Default::default() };
        id.state = state;
        let entry = find_plugin_substitute(&id, false).expect("waves-reverb entry");
        assert_eq!(entry.key, "waves-reverbs");
        let (slot, n) = make_substitute_slot(&entry, Some(&id));
        assert_eq!(n, 10);
        assert_eq!(slot.mix, 1.0);
    }
}
