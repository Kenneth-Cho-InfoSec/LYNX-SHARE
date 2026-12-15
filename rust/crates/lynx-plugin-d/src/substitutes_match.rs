//! Port of the matcher / parameter-map half of `src/core/PluginSubstitutes.{h,cpp}` over this crate's own table
//! types (`substitutes_data`): `mapValue`, the state readers the maps read (`juceXmlStateAttributes`,
//! `wavesPluginName`, `wavesRealWorldParams`, the FL VST2 float parameters, `originalPresetName`), `pluginIdentity`,
//! `findPluginSubstitute`, `makeSubstituteSlot`, `substituteEffectSlot`, `restoreOriginalPlugin` and
//! `substituteOriginalName`.
//!
//! `lynx-core-e::plugin_substitutes` holds the same laws for its own entry types plus the named state translators
//! (Soundtoys, pitch correctors, Fresh Air, FabFilter). This crate cannot depend on it back (`lynx-core-e` depends
//! on `lynx-plugin-d`), so the laws are ported here against `substitutes_data` types; the named translators and the
//! project-key context (`SubstituteContext` / `substituteContextOf`, needing the pitch-corrector state readers) stay
//! in `lynx-core-e`, as does the `presetName` gate list (`flPluginsForEffect`, in `lynx-core-d`).

use lynx_core::song::mixer::{EffectKind, EffectSlot, MAX_EFFECT_PARAMS};
use lynx_core::song::{ForeignPlugin, ForeignPluginFormat};

use crate::substitutes_data::{device_defaults_for, match_key, plugin_substitutes, Shape, Source, SubstituteEntry, SubstituteParamMap};

// What a substitute is matched on and translated from: the original plugin's identity and its own saved state.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct PluginIdentity {
    pub format: ForeignPluginFormat,
    pub name: String,
    pub path: String,
    pub vst2_id: u32,
    pub class_id: [u8; 16],
    pub has_class_id: bool,
    pub clap_id: String,
    // VST2: FL's state layout; VST3: the component state; CLAP: the raw state
    pub state: Vec<u8>,
}

// The component part of an FL VST3 state (record 3 after the u32 header; core/FlWrapper.cpp splitFlVst3State).
fn vst3_component(state: &[u8]) -> Vec<u8> {
    let mut component = Vec::new();
    if state.len() < 4 || u32_at(state, 0) > 1 {
        return component;
    }
    let mut pos = 4usize;
    while pos + 12 <= state.len() {
        let id = u32_at(state, pos);
        let size = u64_at(state, pos + 4) as usize;
        pos += 12;
        if size > state.len() - pos {
            break;
        }
        if id == 3 {
            component = state[pos..pos + size].to_vec();
        }
        pos += size;
    }
    component
}

fn u32_at(state: &[u8], at: usize) -> u32 {
    u32::from_le_bytes(state[at..at + 4].try_into().unwrap())
}

fn u64_at(state: &[u8], at: usize) -> u64 {
    u64::from_le_bytes(state[at..at + 8].try_into().unwrap())
}

/// `pluginIdentity`: for VST3 the state is the component part of FL's state; for CLAP the raw state after its u32.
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
        ForeignPluginFormat::Vst3 => id.state = vst3_component(&plugin.state),
        ForeignPluginFormat::Clap => {
            if plugin.state.len() > 4 {
                id.state = plugin.state[4..].to_vec();
            }
        }
        _ => id.state = plugin.state.clone(),
    }
    id
}

// The mapped value of the original's parameter, clamped to 0..1 (C++ `mapValue`).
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
            let u = ((value - m.in_lo as f64) / (m.in_hi as f64 - m.in_lo as f64)).clamp(0.0, 1.0);
            (m.out_lo as f64 + u * (m.out_hi as f64 - m.out_lo as f64)) as f32
        }
    }
}

fn find_bytes(data: &[u8], what: &[u8], from: usize) -> Option<usize> {
    if what.is_empty() || data.len() < what.len() || from > data.len() - what.len() {
        return None;
    }
    (from..=data.len() - what.len()).find(|&i| &data[i..i + what.len()] == what)
}

/// `xmlUnescape`: the five named entities; anything else after `&` is kept as written.
pub fn xml_unescape(s: &str) -> String {
    let mut out = String::new();
    let mut i = 0;
    while i < s.len() {
        let c = s[i..].chars().next().unwrap();
        if c != '&' {
            out.push(c);
            i += c.len_utf8();
            continue;
        }
        let Some(end) = s[i..].find(';').map(|e| i + e) else {
            out.push('&');
            i += 1;
            continue;
        };
        match &s[i + 1..end] {
            "amp" => out.push('&'),
            "lt" => out.push('<'),
            "gt" => out.push('>'),
            "quot" => out.push('"'),
            "apos" => out.push('\''),
            _ => out.push_str(&s[i..=end]),
        }
        i = end + 1;
    }
    out
}

fn trim_text(s: &str) -> &str {
    s.trim_matches(|c: char| c.is_whitespace())
}

/// `juceXmlStateAttributes`: the attributes of the first element after the XML declaration of a JUCE state
/// (after "VC2!" or the first "<?xml").
pub fn juce_xml_state_attributes(state: &[u8]) -> Vec<(String, String)> {
    let mut attributes = Vec::new();
    let mut start = find_bytes(state, b"VC2!", 0);
    start = find_bytes(state, b"<?xml", start.unwrap_or(0));
    let Some(start) = start else { return attributes };
    let mut i = start + 5;
    while i < state.len() && state[i] != b'>' {
        i += 1;
    }
    while i < state.len() && state[i] != b'<' {
        i += 1;
    }
    if i >= state.len() {
        return attributes;
    }
    let mut end = i;
    let mut quote = 0u8;
    while end < state.len() {
        let c = state[end];
        if quote != 0 {
            if c == quote {
                quote = 0;
            }
        } else if c == b'"' || c == b'\'' {
            quote = c;
        } else if c == b'>' {
            break;
        } else if c == 0 {
            return attributes;
        }
        end += 1;
    }
    let tag = String::from_utf8_lossy(&state[i + 1..end]);
    let t = tag.as_bytes();
    let mut p = 0;
    while p < t.len() && !t[p].is_ascii_whitespace() && t[p] != b'/' {
        p += 1;
    }
    while p < t.len() {
        while p < t.len() && (t[p].is_ascii_whitespace() || t[p] == b'/') {
            p += 1;
        }
        let name_start = p;
        while p < t.len() && t[p] != b'=' && !t[p].is_ascii_whitespace() {
            p += 1;
        }
        let name = &tag[name_start..p];
        while p < t.len() && t[p].is_ascii_whitespace() {
            p += 1;
        }
        if p >= t.len() || t[p] != b'=' {
            break;
        }
        p += 1;
        while p < t.len() && t[p].is_ascii_whitespace() {
            p += 1;
        }
        if p >= t.len() || (t[p] != b'"' && t[p] != b'\'') {
            break;
        }
        let q = t[p];
        p += 1;
        let Some(close) = tag[p..].find(q as char) else { break };
        attributes.push((name.to_string(), xml_unescape(&tag[p..p + close])));
        p += close + 1;
    }
    attributes
}

/// `wavesPluginName`: the <PluginName> of a Waves preset chunk ("" when not a Waves state).
pub fn waves_plugin_name(state: &[u8]) -> String {
    let Some(chunk) = find_bytes(state, b"<PresetChunkXMLTree", 0) else { return String::new() };
    let Some(a) = find_bytes(state, b"<PluginName>", chunk) else { return String::new() };
    let Some(b) = find_bytes(state, b"</PluginName>", a) else { return String::new() };
    xml_unescape(trim_text(&String::from_utf8_lossy(&state[a + 12..b])))
}

/// `wavesParametersText`: the text of the active setup's <Parameters> block of a Waves preset chunk.
pub fn waves_parameters_text(state: &[u8]) -> String {
    let Some(start) = find_bytes(state, b"<PresetChunkXMLTree", 0) else { return String::new() };
    let xml = String::from_utf8_lossy(&state[start..]).into_owned();
    let mut setup = "SETUP_A";
    if let Some(a) = xml.find("<ActiveSetup>") {
        if let Some(b) = xml[a..].find("</ActiveSetup>") {
            setup = trim_text(&xml[a + 13..a + b]);
        }
    }
    let Some(data) = xml.find(&format!("<PresetData Setup=\"{setup}\"")) else { return String::new() };
    let Some(params) = xml[data..].find("<Parameters") else { return String::new() };
    let params = data + params;
    let Some(open_rel) = xml[params..].find('>') else { return String::new() };
    let open = params + open_rel;
    let Some(close_rel) = xml[params..].find("</Parameters>") else { return String::new() };
    let close = params + close_rel;
    if close < open {
        return String::new();
    }
    xml[open + 1..close].to_string()
}

/// `wavesRealWorldParams`: the parameter values of the active setup in real-world units ("*" and non-numbers are NaN).
pub fn waves_real_world_params(state: &[u8]) -> Vec<f64> {
    let text = waves_parameters_text(state);
    let mut values = Vec::new();
    for token in text.split_whitespace() {
        if token == "*" {
            values.push(f64::NAN);
        } else {
            values.push(token.parse::<f64>().unwrap_or(f64::NAN));
        }
    }
    values
}

/// `originalPresetName`: a Waves chunk's `<Preset Name="...">`, else a Valhalla state's `presetName` attribute.
pub fn original_preset_name(state: &[u8]) -> String {
    if let Some(chunk) = find_bytes(state, b"<PresetChunkXMLTree", 0) {
        let Some(a) = find_bytes(state, b"<Preset Name=\"", chunk) else { return String::new() };
        let start = a + 14;
        let Some(b) = find_bytes(state, b"\"", start) else { return String::new() };
        if b - start > 200 {
            return String::new();
        }
        return xml_unescape(trim_text(&String::from_utf8_lossy(&state[start..b])));
    }
    for (name, value) in juce_xml_state_attributes(state) {
        if name == "presetName" {
            return trim_text(&value).to_string();
        }
    }
    String::new()
}

// The float parameters of an FL VST2 state (core/FlWrapper.cpp parseFlVst2State, the parts the maps read):
// version, flags (all-programs bit), current program and the raw parameters. None = not a decodable state / a chunk.
struct Vst2Params {
    params: Vec<f32>,
    current_program: i32,
    all_programs: bool,
}

fn vst2_params(state: &[u8]) -> Option<Vst2Params> {
    let mut pos = 0usize;
    let i32v = |pos: &mut usize| -> Option<i32> {
        if *pos + 4 > state.len() {
            return None;
        }
        let v = i32::from_le_bytes(state[*pos..*pos + 4].try_into().unwrap());
        *pos += 4;
        Some(v)
    };
    let v = i32v(&mut pos)?;
    if v >= 0 || v < -9 {
        return None; // ≥ 0 (and the 123456 marker): older layouts, not decoded
    }
    let mut flags = 0u8;
    if v <= -6 {
        if pos >= state.len() {
            return None;
        }
        flags = state[pos];
        pos += 1;
    }
    let size = |pos: &mut usize| -> Option<i64> {
        let marker = i32v(pos)?;
        if marker != -2 {
            return Some(marker as i64);
        }
        if *pos + 8 > state.len() {
            return None;
        }
        let v = i64::from_le_bytes(state[*pos..*pos + 8].try_into().unwrap());
        *pos += 8;
        Some(v)
    };
    let mut chunk_size: i64 = -3;
    if v <= -5 {
        chunk_size = size(&mut pos)?;
    }
    if v == -7 && chunk_size == 0 {
        i32v(&mut pos)?; // an extra count only this version writes
    }
    let mut current_program = 0;
    if v <= -6 || v == -5 || v == -4 {
        current_program = i32v(&mut pos)?;
    }
    if v >= -4 {
        chunk_size = size(&mut pos)?;
    }
    if chunk_size < 0 || chunk_size as usize > state.len() - pos {
        // (chunkSize == -1: "no chunk" marker; the C++ only rejects chunkSize > remaining)
        if chunk_size > (state.len() - pos) as i64 {
            return None;
        }
    }
    if chunk_size > 0 {
        pos += chunk_size as usize;
    }
    // raw parameters: read only when there is no chunk (or for version −2)
    let mut params = Vec::new();
    if v == -2 || (v <= -5 && (chunk_size == 0 || chunk_size == -1)) {
        let n = i32v(&mut pos)?;
        if n < 0 || (n as usize) > (state.len() - pos) / 4 {
            return None;
        }
        for k in 0..n as usize {
            params.push(f32::from_le_bytes(state[pos + 4 * k..pos + 4 * k + 4].try_into().unwrap()));
        }
    }
    Some(Vst2Params { params, current_program, all_programs: flags & 1 != 0 })
}

fn file_stem_key(path: &str) -> String {
    let mut file = path.replace('\\', "/");
    if let Some(slash) = file.rfind('/') {
        file = file[slash + 1..].to_string();
    }
    if let Some(dot) = file.rfind('.') {
        file.truncate(dot);
    }
    match_key(&file)
}

/// `findPluginSubstitute` over `entries`: by VST2 id, VST3 class id, CLAP id, Waves sub-plugin name (read from the
/// state), then by plugin / file name (a WaveShell file name never matches by name).
pub fn find_plugin_substitute_in<'a>(entries: &'a [SubstituteEntry], plugin: &PluginIdentity, instrument: bool) -> Option<&'a SubstituteEntry> {
    let candidates = |matches: &dyn Fn(&SubstituteEntry) -> bool| entries.iter().find(|e| e.instrument == instrument && matches(e));
    // 1) format identifiers
    if plugin.vst2_id != 0 && (plugin.format == ForeignPluginFormat::Vst2 || plugin.format == ForeignPluginFormat::None) {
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
    let waves = match_key(&waves_plugin_name(&plugin.state));
    if !waves.is_empty() {
        if let Some(e) = candidates(&|x: &SubstituteEntry| x.waves_names.contains(&waves)) {
            return Some(e);
        }
    }
    // 3) names (never the shell's file name: it holds many plugins)
    let name_key = match_key(&plugin.name);
    if name_key.starts_with("waveshell") {
        return None;
    }
    let mut keys = Vec::new();
    if !name_key.is_empty() {
        keys.push(name_key);
    }
    let file_key = file_stem_key(&plugin.path);
    if !file_key.is_empty() && !file_key.starts_with("waveshell") {
        keys.push(file_key);
    }
    for key in keys {
        if let Some(e) = candidates(&|x: &SubstituteEntry| x.names.contains(&key) || (!waves.is_empty() && x.waves_names.contains(&key))) {
            return Some(e);
        }
    }
    None
}

/// `findPluginSubstitute` in the registered table.
pub fn find_plugin_substitute(plugin: &PluginIdentity, instrument: bool) -> Option<SubstituteEntry> {
    find_plugin_substitute_in(&plugin_substitutes(), plugin, instrument).cloned()
}

/// `makeSubstituteSlot`: a fresh slot of the entry's effect, its preset, then (for a replaced original) the
/// `replaced` items and the device's own default, then the parameters the saved state lets us translate.
/// Returns the slot and how many parameters came from the state. Named state translators are not run here
/// (they live in `lynx-core-e`); the Crest/Apex/Sentry revision zeroing also stays with the DSP engines there.
pub fn make_substitute_slot(entry: &SubstituteEntry, original: Option<&PluginIdentity>) -> (EffectSlot, i32) {
    let mut slot = lynx_effect_registry::make_effect_slot(entry.effect);
    for &(index, value) in &entry.preset {
        if (0..MAX_EFFECT_PARAMS as i32).contains(&index) {
            slot.params[index as usize] = value;
        }
    }
    slot.mix = entry.mix;
    if let Some(orig) = original {
        for &(index, value) in &entry.replaced_preset {
            if (0..MAX_EFFECT_PARAMS as i32).contains(&index) {
                slot.params[index as usize] = value;
            }
        }
        // the replaced device's own default preset, when the entry carries one
        let keys = [match_key(&orig.name), file_stem_key(&orig.path)];
        for d in device_defaults_for(&entry.key) {
            if keys.iter().any(|k| !k.is_empty() && *k == d.name_key) {
                for &(index, value) in &d.preset {
                    if (0..MAX_EFFECT_PARAMS as i32).contains(&index) {
                        slot.params[index as usize] = value;
                    }
                }
                slot.mix = d.slot_mix;
                break;
            }
        }
    }

    let mut count = 0i32;
    if let Some(orig) = original.filter(|o| !o.state.is_empty()) {
        if !entry.params.is_empty() {
            let mut vst2: Option<Option<Vst2Params>> = None;
            let mut attributes: Vec<(String, String)> = Vec::new();
            let mut waves: Vec<f64> = Vec::new();
            let mut attributes_read = false;
            let mut waves_read = false;
            for m in &entry.params {
                let value: Option<f64> = match m.source {
                    Source::Vst2 => {
                        let st = vst2.get_or_insert_with(|| vst2_params(&orig.state));
                        st.as_ref().and_then(|st| {
                            if st.params.is_empty() {
                                return None;
                            }
                            // all programs saved: the current one's block (needs the parameter count)
                            let (base, per) = if st.all_programs {
                                let n = entry.vst2_params;
                                if n > 0 && st.params.len() % n as usize == 0 && (0..st.params.len() / n as usize).contains(&(st.current_program.max(0) as usize)) {
                                    (st.current_program.max(0) as usize * n as usize, n as usize)
                                } else if n > 0 && st.params.len() >= n as usize && st.current_program == 0 {
                                    (0, n as usize)
                                } else {
                                    return None; // which block is current is not known
                                }
                            } else {
                                (0, st.params.len())
                            };
                            (m.index >= 0 && (m.index as usize) < per).then(|| st.params[base + m.index as usize] as f64)
                        })
                    }
                    Source::Xml => {
                        if !attributes_read {
                            attributes = juce_xml_state_attributes(&orig.state);
                            attributes_read = true;
                        }
                        attributes.iter().find(|(name, _)| name == &m.attribute).and_then(|(_, text)| text.trim().parse::<f32>().ok()).map(f64::from)
                    }
                    Source::Waves => {
                        if !waves_read {
                            waves = waves_real_world_params(&orig.state);
                            waves_read = true;
                        }
                        (m.index >= 0 && (m.index as usize) < waves.len() && waves[m.index as usize].is_finite()).then_some(waves[m.index as usize])
                    }
                };
                let Some(value) = value else { continue };
                let v = map_value(m, value);
                if m.to_slot_mix {
                    slot.mix = v;
                } else if (0..MAX_EFFECT_PARAMS as i32).contains(&m.target) {
                    slot.params[m.target as usize] = v;
                }
                count += 1;
            }
        }
    }
    (slot, count)
}

/// `substituteEffectSlot` over `entries`: replaces a plugin slot by its substitute, keeping the original reference
/// in `substitute_for` and the slot's on/off, dry/wet (multiplied by the substitute's) and side-chain routing.
pub fn substitute_effect_slot_in(slot: &mut EffectSlot, identity: &PluginIdentity, entries: &[SubstituteEntry]) -> bool {
    if slot.kind != EffectKind::Plugin {
        return false;
    }
    let Some(entry) = find_plugin_substitute_in(entries, identity, false) else { return false };
    let (mut replacement, _translated) = make_substitute_slot(entry, Some(identity));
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

/// `substituteEffectSlot` in the registered table.
pub fn substitute_effect_slot(slot: &mut EffectSlot, identity: &PluginIdentity) -> bool {
    substitute_effect_slot_in(slot, identity, &plugin_substitutes())
}

/// `restoreOriginalPlugin`: a substitute slot back to its original plugin (kind = Plugin, plugin = substituteFor).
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

/// `substituteOriginalName`: display name of the original plugin of a substitute slot ("" when not a substitute).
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

const FOREIGN_TEXT_MAGIC: u32 = 0x3146_4C4C; // "LLF1"

fn put_u32(out: &mut Vec<u8>, v: u32) {
    out.extend_from_slice(&v.to_le_bytes());
}
fn put_string(out: &mut Vec<u8>, s: &str) {
    let bytes = s.as_bytes();
    put_u32(out, bytes.len() as u32);
    out.extend_from_slice(bytes);
}
fn put_bytes(out: &mut Vec<u8>, bytes: &[u8]) {
    put_u32(out, bytes.len() as u32);
    out.extend_from_slice(bytes);
}

struct BinReader<'a> {
    data: &'a [u8],
    pos: usize,
    ok: bool,
}
impl<'a> BinReader<'a> {
    fn new(data: &'a [u8]) -> Self {
        Self { data, pos: 0, ok: true }
    }
    fn u32(&mut self) -> u32 {
        if self.pos + 4 > self.data.len() {
            self.ok = false;
            return 0;
        }
        let mut b = [0u8; 4];
        b.copy_from_slice(&self.data[self.pos..self.pos + 4]);
        self.pos += 4;
        u32::from_le_bytes(b)
    }
    fn str(&mut self) -> String {
        let n = self.u32() as usize;
        if self.pos + n > self.data.len() {
            self.ok = false;
            return String::new();
        }
        let s = String::from_utf8_lossy(&self.data[self.pos..self.pos + n]).into_owned();
        self.pos += n;
        s
    }
    fn bytes(&mut self) -> Vec<u8> {
        let n = self.u32() as usize;
        if self.pos + n > self.data.len() {
            self.ok = false;
            return Vec::new();
        }
        let out = self.data[self.pos..self.pos + n].to_vec();
        self.pos += n;
        out
    }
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
    match v {
        0 => Some(ForeignPluginFormat::None),
        1 => Some(ForeignPluginFormat::Vst2),
        2 => Some(ForeignPluginFormat::Vst3),
        3 => Some(ForeignPluginFormat::Clap),
        4 => Some(ForeignPluginFormat::Other),
        _ => None,
    }
}

/// Base64 of a versioned binary record of an `.flp` plugin reference (lossless text form, `.lynx` keeps it for
/// substitutes). `foreign_from_text(foreign_to_text(p)) == p`, state byte for byte.
pub fn foreign_to_text(plugin: &ForeignPlugin) -> String {
    let mut out = Vec::new();
    put_u32(&mut out, FOREIGN_TEXT_MAGIC);
    put_u32(&mut out, format_to_u32(plugin.format));
    put_u32(&mut out, plugin.vst2_id);
    out.extend_from_slice(&plugin.class_id);
    put_u32(&mut out, if plugin.has_class_id { 1 } else { 0 });
    put_string(&mut out, &plugin.clap_id);
    put_string(&mut out, &plugin.name);
    put_string(&mut out, &plugin.path);
    put_bytes(&mut out, &plugin.state);
    put_u32(&mut out, plugin.midi_in_port as u32);
    put_u32(&mut out, plugin.midi_out_port as u32);
    base64_encode(&out)
}

pub fn foreign_from_text(text: &str, out: &mut ForeignPlugin) -> bool {
    let Some(data) = base64_decode(text) else { return false; };
    let mut r = BinReader::new(&data);
    if r.u32() != FOREIGN_TEXT_MAGIC {
        return false;
    }
    let Some(format) = format_from_u32(r.u32()) else { return false; };
    let vst2_id = r.u32();
    if r.pos + 16 > data.len() {
        return false;
    }
    let mut class_id = [0u8; 16];
    class_id.copy_from_slice(&data[r.pos..r.pos + 16]);
    r.pos += 16;
    let has_class_id = r.u32() != 0;
    let clap_id = r.str();
    let name = r.str();
    let path = r.str();
    let state = r.bytes();
    let midi_in_port = r.u32() as i32;
    let midi_out_port = r.u32() as i32;
    if !r.ok {
        return false;
    }
    let mut p = ForeignPlugin::default();
    p.format = format;
    p.vst2_id = vst2_id;
    p.class_id = class_id;
    p.has_class_id = has_class_id;
    p.clap_id = clap_id;
    p.name = name;
    p.path = path;
    p.state = state;
    p.midi_in_port = midi_in_port;
    p.midi_out_port = midi_out_port;
    *out = p;
    true
}

pub fn base64_encode(data: &[u8]) -> String {
    const TABLE: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::with_capacity((data.len() + 2) / 3 * 4);
    let mut i = 0;
    while i < data.len() {
        let b0 = data[i] as u32;
        let b1 = if i + 1 < data.len() { data[i + 1] as u32 } else { 0 };
        let b2 = if i + 2 < data.len() { data[i + 2] as u32 } else { 0 };
        let v = (b0 << 16) | (b1 << 8) | b2;
        out.push(TABLE[((v >> 18) & 63) as usize] as char);
        out.push(TABLE[((v >> 12) & 63) as usize] as char);
        out.push(if i + 1 < data.len() { TABLE[((v >> 6) & 63) as usize] as char } else { '=' });
        out.push(if i + 2 < data.len() { TABLE[(v & 63) as usize] as char } else { '=' });
        i += 3;
    }
    out
}

pub fn base64_decode(text: &str) -> Option<Vec<u8>> {
    let mut out = Vec::new();
    let mut buffer: u32 = 0;
    let mut bits: i32 = 0;
    let mut padding: i32 = 0;
    for c in text.chars() {
        let v: i32 = if c >= 'A' && c <= 'Z' {
            (c as u8 - b'A') as i32
        } else if c >= 'a' && c <= 'z' {
            (c as u8 - b'a') as i32 + 26
        } else if c >= '0' && c <= '9' {
            (c as u8 - b'0') as i32 + 52
        } else if c == '+' {
            62
        } else if c == '/' {
            63
        } else if c == '=' {
            padding += 1;
            continue;
        } else if c.is_whitespace() {
            continue;
        } else {
            return None;
        };
        if padding > 0 {
            return None; // data after padding
        }
        buffer = (buffer << 6) | (v as u32);
        bits += 6;
        if bits >= 8 {
            bits -= 8;
            out.push(((buffer >> bits) & 0xff) as u8);
        }
    }
    if padding <= 2 { Some(out) } else { None }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::substitutes_data::{parse_substitute_table, Shape, Source};
    use lynx_core::song::channel::PluginRef;

    fn class_id_of(hex: &str) -> [u8; 16] {
        let mut id = [0u8; 16];
        for i in 0..16 {
            id[i] = u8::from_str_radix(&hex[2 * i..2 * i + 2], 16).unwrap();
        }
        id
    }

    fn put_record(out: &mut Vec<u8>, id: u32, data: &[u8]) {
        out.extend_from_slice(&id.to_le_bytes());
        out.extend_from_slice(&(data.len() as u64).to_le_bytes());
        out.extend_from_slice(data);
    }

    // FL's VST3 state (record 0x35): u32 0 + records (3 = component, 4 = parameter slots); tests/SubstituteTests.inc
    fn fl_vst3_state(component: &[u8]) -> Vec<u8> {
        let mut state = vec![0, 0, 0, 0];
        put_record(&mut state, 4, &[1, 0, 0, 0, 0x12, 0, 0, 0]);
        put_record(&mut state, 3, component);
        state
    }

    fn juce_xml_component(element: &str) -> Vec<u8> {
        let mut c = b"VstW\0\0\0\x08".to_vec();
        c.extend(std::iter::repeat(0).take(40));
        let xml = format!("<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n{element}");
        c.extend_from_slice(b"VC2!");
        c.extend_from_slice(&(xml.len() as u32 + 1).to_le_bytes());
        c.extend_from_slice(xml.as_bytes());
        c.push(0);
        c.extend_from_slice(&[0x00, 0x01, 0x02, 0xFF]);
        c
    }

    fn waves_component(plugin: &str, params_a: &str, active: &str) -> Vec<u8> {
        let mut c = b"\0\0\x03\xe2\0\0\0\x03\0\0\0\x01URCSsetA\0\0\x03\xc6XPst".to_vec();
        c.push(0);
        let xml = format!(
            "<PresetChunkXMLTree version=\"3\">\n <Preset Name=\"\" GenericType=\"ARCS\">\n  <PresetHeader>\n   <PluginName>{plugin}</PluginName>\n   <ActiveSetup>{active}</ActiveSetup>\n  </PresetHeader>\n  <PresetData Setup=\"SETUP_A\">\n   <Parameters Type=\"RealWorld\">\n{params_a}\n</Parameters>\n  </PresetData>\n  <PresetData Setup=\"SETUP_B\">\n   <Parameters Type=\"RealWorld\">\n7 8 9\n</Parameters>\n  </PresetData>\n </Preset>\n</PresetChunkXMLTree>\n"
        );
        c.extend_from_slice(xml.as_bytes());
        c
    }

    // writeFlVst2State (version -9) with the given flags/current/params
    fn fl_vst2_state(flags: u8, current: i32, params: &[f32]) -> Vec<u8> {
        let mut s = Vec::new();
        s.extend_from_slice(&(-9i32).to_le_bytes());
        s.push(flags);
        s.extend_from_slice(&(-2i32).to_le_bytes());
        s.extend_from_slice(&0i64.to_le_bytes()); // chunk size 0
        s.extend_from_slice(&current.to_le_bytes());
        s.extend_from_slice(&(params.len() as i32).to_le_bytes());
        for p in params {
            s.extend_from_slice(&p.to_le_bytes());
        }
        s.extend_from_slice(&1i32.to_le_bytes()); // one program name follows
        let mut name = [0u8; 25];
        name[0] = b'A';
        s.extend_from_slice(&name);
        s
    }

    #[test]
    fn parameter_map_shapes() {
        let (entries, errors) = parse_substitute_table(
            "[t]\nlynx = Compressor\nvst2 = TsT1\n\
             map = vst2:3 -> Threshold | 0 100 -20 0\n\
             map = waves:1 -> Ratio | curve 0:0.2 50:0.5 100:1\n\
             map = xml:On -> Limiter | steps 0:0 1:1\n\
             map = vst2:4 -> mix\n",
        );
        assert_eq!(errors, 0);
        let e = &entries[0];
        let lin = &e.params[0];
        // C++ `mapValue`, linear: u clamped to 0..1, returns outLo + u*(outHi-outLo) (not clamped to 0..1)
        assert!((map_value(lin, 50.0) - (-10.0)).abs() < 1e-6);
        assert_eq!(map_value(lin, -50.0), -20.0); // clamped input: u=0 -> out_lo
        assert!((map_value(lin, 150.0) - 0.0).abs() < 1e-6); // u clamped to 1 -> out_hi = 0
        let curve = &e.params[1];
        assert_eq!(map_value(curve, -5.0), 0.2);
        assert!((map_value(curve, 25.0) - 0.35).abs() < 1e-6);
        assert_eq!(map_value(curve, 500.0), 1.0);
        let steps = &e.params[2];
        assert_eq!(map_value(steps, 0.9999985), 0.0); // more than 1e-6 below the step point at 1
        assert_eq!(map_value(steps, 0.9999995), 1.0); // within the 1e-6 tolerance of the step point
        assert_eq!(map_value(steps, 1.0 - 9e-7), 1.0);
        assert_eq!(map_value(steps, 2.0), 1.0);
    }

    #[test]
    fn identity_and_matching() {
        // tests/SubstituteTests.inc: substitute_vst2_ids_names_and_float_params (matching parts)
        let (entries, errors) = parse_substitute_table(
            "[echo]\nlynx = Compressor\nvst2 = StEB\nnames = Renamed Thing\n\
             [geb]\nlynx = Reeverb 2\nvst3 = 00112233445566778899aabbccddeeff\nclap = org.example.geb\nwaves = RComp\nnames = Geb Verb\nrole = instrument\n",
        );
        assert_eq!(errors, 0, "{errors}");

        // by VST2 id (format vst2 or none only)
        let id = PluginIdentity { format: ForeignPluginFormat::Vst2, vst2_id: 0x53744542, name: "Some renamed plugin".into(), ..Default::default() };
        assert_eq!(find_plugin_substitute_in(&entries, &id, false).map(|e| e.key.as_str()), Some("echo"));
        let mut as_vst3 = id.clone();
        as_vst3.format = ForeignPluginFormat::Vst3;
        assert_eq!(find_plugin_substitute_in(&entries, &as_vst3, false), None); // a VST3 plugin's id field is not a VST2 id
        // the geb entry is an instrument entry: effects skip it, instrument lookup finds it by class id
        let mut geb = PluginIdentity { format: ForeignPluginFormat::Vst3, has_class_id: true, ..Default::default() };
        geb.class_id = class_id_of("00112233445566778899aabbccddeeff");
        assert_eq!(find_plugin_substitute_in(&entries, &geb, false), None);
        assert_eq!(find_plugin_substitute_in(&entries, &geb, true).map(|e| e.key.as_str()), Some("geb"));
        // by CLAP id, by waves name from the state, by file name
        let clap = PluginIdentity { format: ForeignPluginFormat::Clap, clap_id: "org.example.geb".into(), ..Default::default() };
        assert_eq!(find_plugin_substitute_in(&entries, &clap, true).map(|e| e.key.as_str()), Some("geb"));
        let mut shell = PluginIdentity { format: ForeignPluginFormat::Vst3, name: "WaveShell1-VST3 15.5_x64".into(), state: waves_component("RComp", "0", "SETUP_A"), ..Default::default() };
        assert_eq!(find_plugin_substitute_in(&entries, &shell, true).map(|e| e.key.as_str()), Some("geb"));
        shell.state = waves_component("Vocal Rider", "0", "SETUP_A");
        assert_eq!(find_plugin_substitute_in(&entries, &shell, true), None); // shell file name must not match
        // by name, case and punctuation aside; unknown name: nothing
        let proq = PluginIdentity { name: "renamed thing!".into(), ..Default::default() };
        assert_eq!(find_plugin_substitute_in(&entries, &proq, false).map(|e| e.key.as_str()), Some("echo"));
        let unknown = PluginIdentity { name: "Serum".into(), ..Default::default() };
        assert_eq!(find_plugin_substitute_in(&entries, &unknown, false), None);
        // pluginIdentity: CLAP strips its u32, VST3 takes the component record
        let mut fp = ForeignPlugin::default();
        fp.format = ForeignPluginFormat::Clap;
        fp.state = vec![9, 9, 9, 9, 1, 2, 3];
        assert_eq!(plugin_identity(&fp).state, vec![1, 2, 3]);
        fp.format = ForeignPluginFormat::Vst3;
        fp.state = fl_vst3_state(b"component-bytes");
        assert_eq!(plugin_identity(&fp).state, b"component-bytes");
        fp.state = vec![1, 2, 3];
        assert!(plugin_identity(&fp).state.is_empty());
    }

    #[test]
    fn waves_and_xml_state_readers() {
        // tests/SubstituteTests.inc: substitute_waves_shell_by_plugin_name (reader parts)
        let component = waves_component("RComp", "160.31 -15 0 * * 0.5", "SETUP_A");
        assert_eq!(waves_plugin_name(&component), "RComp");
        let values = waves_real_world_params(&component);
        assert_eq!(values.len(), 6);
        assert!((values[0] - 160.31).abs() < 1e-9 && values[1] == -15.0 && values[3].is_nan() && values[5] == 0.5);
        let b = waves_component("RComp", "1 2", "SETUP_B");
        assert_eq!(waves_real_world_params(&b), vec![7.0, 8.0, 9.0]); // the active setup is the one read

        // tests/SubstituteTests.inc: substitute_valhalla_vst3_translates_mix_and_keeps_original (reader part)
        let component = juce_xml_component("<ValhallaVintageVerb pluginVersion=\"4.0.5\" presetName=\"Big &amp; Wide\" Mix=\"0.42\" Decay=\"0.3\"/>");
        let attrs = juce_xml_state_attributes(&component);
        assert_eq!(attrs.len(), 4);
        assert_eq!(attrs[1], ("presetName".into(), "Big & Wide".into()));
        assert_eq!(attrs[2].1, "0.42");
        assert_eq!(original_preset_name(&component), "Big & Wide");
        assert_eq!(original_preset_name(&waves_component("RComp", "0", "SETUP_A")), ""); // Waves chunk: its <Preset Name=""> is empty
        assert!(juce_xml_state_attributes(b"no xml").is_empty());
    }

    #[test]
    fn vst2_float_params_and_slot_translation() {
        // tests/SubstituteTests.inc: substitute_vst2_ids_names_and_float_params (registered-entry part)
        let (entries, errors) = parse_substitute_table(
            "[test-vst2-floats]\nproduct = Test Verb\nlynx = Reeverb 2\nvst2 = TsT1\nvst2params = 3\n\
             map = vst2:2 -> Wet | 0 1 0 0.5\nmap = vst2:0 -> mix\nmap = vst2:9 -> Decay\n",
        );
        assert_eq!(errors, 0);
        let entry = &entries[0];
        assert_eq!(entry.params[0].source, Source::Vst2);
        assert_eq!(entry.params[2].shape, Shape::Linear);

        let mut t = PluginIdentity { format: ForeignPluginFormat::Vst2, vst2_id: 0x54735431, state: fl_vst2_state(1, 1, &[0.1, 0.2, 0.3, 0.6, 0.7, 0.8]), ..Default::default() };
        // all programs, current = program 1: Wet from param 2 of block 1 (0.8 -> 0.4), mix from param 0 (0.6)
        let (slot, translated) = make_substitute_slot(entry, Some(&t));
        assert_eq!(translated, 2); // parameter 9 doesn't exist
        assert!((slot.params[12] - 0.4).abs() < 1e-6, "{}", slot.params[12]);
        assert!((slot.mix - 0.6).abs() < 1e-6);

        // without vst2params the current block of an all-programs state is not known: nothing translates
        let mut no_count = entry.clone();
        no_count.vst2_params = 0;
        let (_slot, translated) = make_substitute_slot(&no_count, Some(&t));
        assert_eq!(translated, 0);

        // not all-programs: the whole list is the one program
        t.state = fl_vst2_state(0, 0, &[0.25, 0.5, 1.0]);
        let (slot, translated) = make_substitute_slot(entry, Some(&t));
        assert_eq!(translated, 2);
        assert!((slot.params[12] - 0.5).abs() < 1e-6 && (slot.mix - 0.25).abs() < 1e-6);

        // unreadable state (a chunk state has no float parameters): defaults kept
        t.state = b"chunk-bytes".to_vec();
        let (slot, translated) = make_substitute_slot(entry, Some(&t));
        assert_eq!(translated, 0);
        assert_eq!(slot.mix, 1.0);
    }

    #[test]
    fn preset_replaced_and_device_default_application() {
        let (entries, errors) = parse_substitute_table(
            "[role]\nproduct = Role\nlynx = Reeverb 2\nvst2 = Rol1\npreset = Dry=0.25\nreplaced = Dry=0.75\n\
             default = Meep Verb | Dry=0.5; mix=0.4\ndefault = Other | Dry=0.1\n\
             map = xml:Wet -> Wet\n",
        );
        assert_eq!(errors, 0, "{errors}");
        let entry = &entries[0];
        let dry_index = crate::substitutes_data::param_named(entry.effect, "Dry");
        assert!(dry_index >= 0);

        // hand-added substitute: preset only, no replaced items, no maps
        let (slot, translated) = make_substitute_slot(entry, None);
        assert_eq!(translated, 0);
        assert_eq!(slot.params[dry_index as usize], 0.25);
        assert_eq!(slot.mix, 1.0);

        // replaced original with no readable state: replaced items apply
        let meep = PluginIdentity { name: "Meep Verb".into(), state: Vec::new(), ..Default::default() };
        let (slot, _) = make_substitute_slot(entry, Some(&meep));
        assert_eq!(slot.params[dry_index as usize], 0.5); // its own default over the replaced preset
        assert_eq!(slot.mix, 0.4);

        let other = PluginIdentity { name: "Unrelated".into(), path: "C:\\plugs\\Meep Verb.dll".into(), ..Default::default() };
        let (slot, _) = make_substitute_slot(entry, Some(&other));
        assert_eq!(slot.params[dry_index as usize], 0.5); // matched by file name too
        assert_eq!(slot.mix, 0.4);

        let plain = PluginIdentity { name: "Unrelated".into(), ..Default::default() };
        let (slot, _) = make_substitute_slot(entry, Some(&plain));
        assert_eq!(slot.params[dry_index as usize], 0.75); // replaced preset, no device default
        assert_eq!(slot.mix, 1.0);
    }

    #[test]
    fn substitute_and_restore_round_trip() {
        // tests/SubstituteTests.inc: substitute_valhalla_vst3_translates_mix_and_keeps_original (shape of it)
        let (entries, errors) = parse_substitute_table(
            "[vvv]\nproduct = VV\nlynx = Reeverb 2\nvst3 = 7654535665657633616c68616c6c6176\nmix = 0.8\npreset = Dry=0.25\nmap = xml:Wet -> Wet\n",
        );
        assert_eq!(errors, 0);
        let mut fp = ForeignPlugin::default();
        fp.format = ForeignPluginFormat::Vst3;
        fp.class_id = class_id_of("7654535665657633616c68616c6c6176");
        fp.has_class_id = true;
        fp.name = "ValhallaVintageVerb".into();
        fp.path = "C:\\VST3\\ValhallaVintageVerb.vst3".into();
        fp.state = fl_vst3_state(&juce_xml_component("<ValhallaVintageVerb Wet=\"0.42\"/>"));
        let identity = plugin_identity(&fp);

        let mut slot = EffectSlot::default();
        slot.kind = EffectKind::Plugin;
        slot.plugin = PluginRef { name: fp.name.clone(), foreign: fp.clone(), ..Default::default() };
        slot.mix = 0.5;
        slot.enabled = false;
        slot.sidechain = 4;
        let before = slot.plugin.clone();
        assert!(substitute_effect_slot_in(&mut slot, &identity, &entries));
        assert_eq!(slot.kind, EffectKind::Reeverb2);
        assert!(slot.is_substitute());
        let wet = crate::substitutes_data::param_named(EffectKind::Reeverb2, "Wet");
        assert!((slot.params[wet as usize] - 0.42).abs() < 1e-6);
        assert!((slot.mix - 0.4).abs() < 1e-6); // 0.5 slot mix × 0.8 entry mix
        assert!(!slot.enabled && slot.sidechain == 4);
        assert_eq!(slot.substitute_for, before);
        assert_eq!(substitute_original_name(&slot), "ValhallaVintageVerb");
        // a second substitution doesn't apply; restoring gives the original back unchanged
        assert!(!substitute_effect_slot_in(&mut slot, &identity, &entries));
        assert!(restore_original_plugin(&mut slot));
        assert_eq!(slot.kind, EffectKind::Plugin);
        assert_eq!(slot.plugin, before);
        assert!(!slot.is_substitute() && !slot.enabled && slot.sidechain == 4);
        assert!(!restore_original_plugin(&mut slot));
    }

    #[test]
    fn builtin_registry_matches_and_translates() {
        // the registered built-in table: Valhalla VintageVerb by class id, RComp by waves name in the state
        let mut vv = PluginIdentity { format: ForeignPluginFormat::Vst3, has_class_id: true, name: "ValhallaVintageVerb".into(), ..Default::default() };
        vv.class_id = class_id_of("7654535665657633616c68616c6c6176");
        let entry = find_plugin_substitute(&vv, false).expect("valhalla entry");
        assert_eq!(entry.key, "valhalla-vintageverb");
        assert!(find_plugin_substitute(&vv, true).is_none()); // not an instrument

        let shell = PluginIdentity {
            format: ForeignPluginFormat::Vst3,
            name: "WaveShell1-VST3 15.5_x64".into(),
            path: "C:\\VST3\\WaveShell1-VST3 15.5_x64.vst3".into(),
            state: waves_component("RComp", "160.31 -15 0 * * 0.5", "SETUP_A"),
            ..Default::default()
        };
        let entry = find_plugin_substitute(&shell, false).expect("rcomp entry");
        assert_eq!(entry.key, "waves-rcomp");
        assert_eq!(entry.effect, EffectKind::Compressor);
    }
}
