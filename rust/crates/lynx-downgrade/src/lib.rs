//! Port of `engine/ProjectDowngrade.cpp` (the release-to-release project
//! document steps): "Save a copy for an older LYNX".
//!
//! A `.lynx` keeps format version 1, so every release reads every newer file
//! and skips what it does not know. That is not enough on its own: a newer
//! effect the older release does not know is dropped, which moves every later
//! slot of that insert (automation, side-chains and links point at slots by
//! position). This writes the project as the chosen release reads it, step by
//! step from the newest format down: what the release cannot hold is flattened
//! into something it can (a newer effect becomes a switched-off Utility in its
//! slot, so the slots keep their places; its automation is detached) or
//! dropped, and each change is listed, so nothing is lost silently. The copy
//! is stamped as saved by that release; the open project is not changed.
//!
//! Adding a release: a new step at the front of `steps` (newest first) that
//! turns the next release's file into the previous one's, with a [`Loss`] for
//! everything it drops; tests alongside it (see `PORTING.md` for the key-path
//! alignment with `lynx-app`'s document shape).

use std::collections::{BTreeMap, HashMap, HashSet};

use lynx_platform::theme_settings::{parse as json_parse, write as json_write, Json};

// ---------------------------------------------------------------------------
// Public types (C++ `Loss` / `Copy`)
// ---------------------------------------------------------------------------

/// One thing the copy loses or changes. `text` is an English UI string with an
/// optional "{0}" filled by `detail`; `sound` = the copy may sound different
/// there, else only the view, a setting or an editing aid is lost.
#[derive(Clone, Debug, PartialEq)]
pub struct Loss {
    pub text: &'static str,
    pub detail: String,
    pub sound: bool,
}

/// The copy of a project for one release.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Copy {
    pub ok: bool,
    pub error: String,
    pub json: String,
    pub lost: Vec<Loss>,
}

type Losses = Vec<Loss>;

// ---------------------------------------------------------------------------
// Constants lifted from the C++ headers the steps read (see PORTING.md)
// ---------------------------------------------------------------------------

const MAX_EFFECT_SLOTS: usize = 25;
const UNITY_FADER: f64 = 0.8;
const CHANNEL_PITCH_PARAM: i64 = 0x10A0;
/// `RemoteAction::launchSelectedClip` (mappings with a higher action go).
const LAUNCH_SELECTED_CLIP: i64 = 17;

// voiceShift (core/VoiceShift.h): pitch, formant, link, mode, drive, mix, midi, law, count
const VOICESHIFT_LAW: usize = 7;
const VOICESHIFT_REVISION: usize = 8;
// mixsuite::ridge (core/MixSuite.h): count = 85, compGrCap, compAttackFine, k4Pink ...
const RIDGE_K4PINK: usize = 87;
const RIDGE_K4GLAW: usize = 90;
const RIDGE_K4EHP: usize = 91;
const RIDGE_H32: usize = 92;
const RIDGE_GEQ_LAW: usize = 93;
const RIDGE_OMNI_LAW: usize = 100;
// mixsuite::hush: allround = 10, count = 27, timing, vocalRevision, essLaw
const HUSH_ALLROUND: usize = 10;
const HUSH_TIMING: usize = 27;
const HUSH_VOCAL_REVISION: usize = 28;
const HUSH_ESS_LAW: usize = 29;
// mixsuite::glow: count = 15, cellLaw; mixsuite::aether: count = 10, vitLaw
const GLOW_CELL_LAW: usize = 15;
const AETHER_VIT_LAW: usize = 10;
// mixsuite::ember: count = 163, revision
const EMBER_REVISION: usize = 163;
// echosuite::echoform: paramCount = 108, revision, lineLaw, hybridLaw ..., valhallaLaw; voicing = 101
const ECHO_VOICING: usize = 101;
const ECHO_REVISION: usize = 108;
const ECHO_LINE_LAW: usize = 109;
const ECHO_HYBRID_LAW: usize = 110;
const ECHO_VALHALLA_LAW: usize = 115;
// echosuite::lattice: paramCount = 37, revision
const LATTICE_REVISION: usize = 37;
// echosuite::spiral: law = 8, paramCount = 9, revision, rateLaw
const SPIRAL_LAW: usize = 8;
const SPIRAL_RATE_LAW: usize = 10;
// echosuite::orbit: paramCount = 7, smLaw
const ORBIT_SM_LAW: usize = 7;
// luxeVerb (core/LuxeVerb.h): 49 controls + 4 sync = 53; Space block 53...68, ducking 68, revision 69
const LUXE_SPACE_FIRST: usize = 53;
const LUXE_SPACE_DUCKING: usize = 68;
const LUXE_SPACE_REVISION: usize = 69;
// verbs (core/LynxVerbs.h)
const EPOCH_ENGINE_LAW: usize = 17;
const EPOCH_REVISION: usize = 18;
const ATRIUM_ENGINE_LAW: usize = 22;
const ATRIUM_REVISION: usize = 23;
const FOIL_ENGINE_LAW: usize = 16;
const FOIL_REVISION: usize = 17;
const HALO_ENGINE_LAW: usize = 12;
const HALO_REVISION: usize = 13;
const HORIZON_ENGINE_LAW: usize = 24;
const HORIZON_REVISION: usize = 25;
const NEBULA_TONE_LAW: usize = 15;
// facet (core/FacetEq.h): paramCount = 117, autoThresholdParam0, +9 dispersionCount, +3 puig, +1 waves, +9 api560
const FACET_AUTO0: usize = 117;
const FACET_DISPERSION_COUNT: usize = 126;
const FACET_PUIG_LAW: usize = 129;
const FACET_WAVES_LAW: usize = 130;
const FACET_API560_LAW: usize = 139;
// dyn::crest (core/DynamicsSuite.h): count = 52, busLaw, fetLaw, revision
const CREST_BUS_LAW: usize = 52;
const CREST_FET_LAW: usize = 53;
const CREST_REVISION: usize = 54;
// dyn::sentry: count = 36, revision
const SENTRY_REVISION: usize = 36;
// dyn::prism: count = 157, revision, lookaheadSwitch, c4Law = count+2, c6Float0 = c4Law+2
const PRISM_REVISION: usize = 157;
const PRISM_C4_LAW: usize = 159;
const PRISM_C6_FLOAT0: usize = 161;
const PRISM_C6_ON: usize = 0; // C6Field::c6On
const PRISM_C6_FIELDS: usize = 8;
fn prism_c6_param(band: usize, field: usize) -> usize {
    PRISM_C6_FLOAT0 + PRISM_C6_FIELDS * band + field
}
// apex::pRevision = paramCount (24)
const APEX_PREVISION: usize = 24;
// limiterlaw (core/LimiterLaw.h)
const LIMITER_LAW_PARAM: usize = 3;
// voicetools::quell: paramCount = 5, zeroLaw, ns1Law; voicetools::gemini: spliceLaw = paramCount (56)
const QUELL_ZERO_LAW: usize = 5;
const QUELL_NS1_LAW: usize = 6;
const GEMINI_SPLICE_LAW: usize = 56;
// core/Effects.h compressor hidden laws
const COMPRESSOR_REN_LAW: usize = 20;
const COMPRESSOR_VOX_LAW: usize = 21;
const COMPRESSOR_API_LAW: usize = 25;
const COMPRESSOR_RVOX_TYPE: usize = 38;
const COMPRESSOR_RCH_GATE: usize = 39;
const COMPRESSOR_CHANNEL_LAW: usize = 48;
// lowlifter::bassLaw = numParams (15); lynxtune::wavesLaw = count (96)
const LOWLIFTER_BASS_LAW: usize = 15;
const LYNXTUNE_WAVES_LAW: usize = 96;
// reeverb2DirectLaw = reeverb2ParamCount (17)
const REEVERB2_DIRECT_LAW: usize = 17;
// khsdsp (core/KiloheartsDsp.h)
const KHS_LAW_PARAM: usize = 12;
const KHS_VALUE_PARAM: usize = 13;
// peakshapes::extraShapeParam (core/PeakShapes.h)
const PEAK_EXTRA_SHAPE: usize = 12;
// noterepeat::maxRatchets (core/NoteRepeat.h)
const MAX_RATCHETS: i64 = 8;
// wt (core/WavetableSynth.h): liveStateSize = 778 = extBase; ext::revision = 0;
// ext4Base = 3437 (ext 411 + ext2 1950 + ext3 298), grainUnison 1, grainReverse 4, specUnison 5
const WT_EXT_BASE: usize = 778;
const WT_REVISION_INDEX: usize = WT_EXT_BASE; // extBase + ext::revision (0)
const WT_REVISION_190MT: f64 = 3.0;
const WT_EXT4_BASE: usize = 3437;
const WT_EXT4_GRAIN_UNISON: usize = 1;
const WT_EXT4_GRAIN_REVERSE: usize = 4;
const WT_EXT4_SPEC_UNISON: usize = 5;

// ---------------------------------------------------------------------------
// Small JSON helpers (the C++ `juce::var` / DynamicObject idioms)
// ---------------------------------------------------------------------------

fn has(v: &Json, key: &str) -> bool {
    v.get(key).is_some()
}

fn get_mut<'a>(v: &'a mut Json, key: &str) -> Option<&'a mut Json> {
    match v {
        Json::Object(m) => m.iter_mut().find(|(k, _)| k == key).map(|(_, x)| x),
        _ => None,
    }
}

/// C++ `drop`: remove `key`, reporting whether it was there.
fn drop_key(v: &mut Json, key: &str) -> bool {
    match v {
        Json::Object(m) => {
            let before = m.len();
            m.retain(|(k, _)| k != key);
            m.len() != before
        }
        _ => false,
    }
}

fn set_key(v: &mut Json, key: &str, value: Json) {
    if let Json::Object(m) = v {
        if let Some(e) = m.iter_mut().find(|(k, _)| k == key) {
            e.1 = value;
        } else {
            m.push((key.to_owned(), value));
        }
    }
}

fn jstr(v: &Json) -> &str {
    v.as_str()
}

fn jnum(v: &Json) -> f64 {
    v.as_f64()
}

fn jint(v: &Json) -> i64 {
    v.as_f64() as i64
}

fn jbool(v: &Json) -> bool {
    v.as_bool()
}

fn str_of(v: Option<&Json>) -> &str {
    v.map(jstr).unwrap_or("")
}

fn num_at(arr: &[Json], i: usize) -> f64 {
    arr.get(i).map(jnum).unwrap_or(0.0)
}

fn f_at(params: &[Json], i: usize) -> f32 {
    num_at(params, i) as f32
}

fn channel_name(c: &Json, index: usize) -> String {
    let name = str_of(c.get("name"));
    if !name.is_empty() {
        format!("\"{name}\"")
    } else {
        format!("#{}", index + 1)
    }
}

fn insert_name(mixer: &Json, track: usize) -> String {
    let name = mixer
        .get_index(track)
        .map(|t| str_of(t.get("name")))
        .unwrap_or("");
    if name.is_empty() {
        format!("#{track}")
    } else {
        format!("#{track} \"{name}\"")
    }
}

/// JSON array indexing helper (the C++ `var[i]`).
trait GetIndex {
    fn get_index(&self, i: usize) -> Option<&Json>;
}
impl GetIndex for Json {
    fn get_index(&self, i: usize) -> Option<&Json> {
        match self {
            Json::Array(items) => items.get(i),
            _ => None,
        }
    }
}
impl GetIndex for [Json] {
    fn get_index(&self, i: usize) -> Option<&Json> {
        self.get(i)
    }
}

/// "a, b, c" (at most four, then "…").
fn list_of(names: &[String]) -> String {
    let shown: Vec<&str> = names.iter().take(4).map(|s| s.as_str()).collect();
    let mut out = shown.join(", ");
    if names.len() > 4 {
        out += ", \u{2026}";
    }
    out
}

fn add_once(list: &mut Vec<String>, item: &str) {
    if !list.iter().any(|x| x == item) {
        list.push(item.to_owned());
    }
}

/// The channel's sampler-settings object: `sampler` in lynx-app's shape,
/// `samplerSettings` in the C++ writer's.
fn sampler_mut(c: &mut Json) -> Option<&mut Json> {
    let key = if has(c, "sampler") { "sampler" } else { "samplerSettings" };
    get_mut(c, key)
}

fn sampler_of(c: &Json) -> Option<&Json> {
    c.get("sampler").or_else(|| c.get("samplerSettings"))
}

/// Every channel object in `root["channels"]`.
fn for_each_channel_mut(root: &mut Json, f: &mut dyn FnMut(&mut Json, usize)) {
    if let Some(Json::Array(channels)) = get_mut(root, "channels") {
        for (i, c) in channels.iter_mut().enumerate() {
            if c.is_object() {
                f(c, i);
            }
        }
    }
}

/// Every clip array of the project: the Playlist, the stored arrangements,
/// the clip grid's slots. In lynx-app's shape a clip-grid entry's `clip` is a
/// single clip array; in the C++ shape it is a list of one clip — both are
/// visited.
fn for_each_clip_mut(root: &mut Json, f: &mut dyn FnMut(&mut Vec<Json>)) {
    fn list(clips: &mut Json, f: &mut dyn FnMut(&mut Vec<Json>)) {
        if let Json::Array(items) = clips {
            for item in items.iter_mut() {
                if let Json::Array(fields) = item {
                    f(fields);
                }
            }
        }
    }
    if let Some(playlist) = get_mut(root, "playlist") {
        list(playlist, f);
    }
    if let Some(Json::Array(arrangements)) = get_mut(root, "arrangements") {
        for a in arrangements.iter_mut() {
            if let Some(clips) = get_mut(a, "clips") {
                list(clips, f);
            }
        }
    }
    if let Some(grid_clips) = get_mut(root, "clipGrid").and_then(|g| get_mut(g, "clips")) {
        if let Json::Array(slots) = grid_clips {
            for slot in slots.iter_mut() {
                if let Some(clip) = get_mut(slot, "clip") {
                    match clip {
                        Json::Array(items) => {
                            if matches!(items.first(), Some(Json::Array(_))) {
                                for item in items.iter_mut() {
                                    if let Json::Array(fields) = item {
                                        f(fields);
                                    }
                                }
                            } else {
                                f(items);
                            }
                        }
                        _ => {}
                    }
                }
            }
        }
    }
}

fn is_effect(v: &Json) -> bool {
    matches!(v.get("kind"), Some(Json::String(_))) && matches!(v.get("params"), Some(Json::Array(_)))
}

/// Every effect object below `v`: `fn(effect, where)`, `where` the insert
/// ("#3 \"Vox\"") of a mixer slot, else "Patcher".
fn for_each_effect_mut(root: &mut Json, f: &mut dyn FnMut(&mut Json, &str)) {
    fn walk(v: &mut Json, f: &mut dyn FnMut(&mut Json, &str)) {
        match v {
            Json::Array(items) => {
                for item in items.iter_mut() {
                    walk(item, f);
                }
            }
            Json::Object(_) => {
                if is_effect(v) {
                    f(v, "Patcher");
                }
                if let Json::Object(m) = v {
                    for (_, value) in m.iter_mut() {
                        walk(value, f);
                    }
                }
            }
            _ => {}
        }
    }
    // Insert names first (immutable read), then the mutable walk.
    let names: Vec<String> = match root.get("mixer") {
        Some(Json::Array(mixer)) => (0..mixer.len()).map(|t| insert_name(&Json::Array(mixer.clone()), t)).collect(),
        _ => Vec::new(),
    };
    if let Some(Json::Array(mixer)) = get_mut(root, "mixer") {
        for (t, track) in mixer.iter_mut().enumerate() {
            if let Some(Json::Array(fx)) = get_mut(track, "effects") {
                for e in fx.iter_mut() {
                    if is_effect(e) {
                        f(e, &names[t].clone());
                    }
                    if let Json::Object(m) = e {
                        for (_, value) in m.iter_mut() {
                            walk(value, f);
                        }
                    }
                }
            }
        }
    }
    if let Some(Json::Array(channels)) = get_mut(root, "channels") {
        for c in channels.iter_mut() {
            if let Json::Object(m) = c {
                for (_, value) in m.iter_mut() {
                    walk(value, f);
                }
            }
        }
    }
}

// ---------------------------------------------------------------------------
// Flattening (a slot the older release does not know becomes a switched-off
// Utility in its place, so later slots keep their places)
// ---------------------------------------------------------------------------

fn flatten_unknown_effect(e: &mut Json, kinds: &[&str]) -> bool {
    if !e.is_object() || !kinds.contains(&str_of(e.get("kind"))) {
        return false;
    }
    let mut replacement: Vec<(String, Json)> =
        vec![("kind".to_owned(), Json::String("utility".into())), ("on".to_owned(), Json::Bool(false))];
    for keep in ["row", "sidechain", "sidechain2"] {
        if let Some(v) = e.get(keep) {
            replacement.push((keep.to_owned(), v.clone()));
        }
    }
    *e = Json::Object(replacement);
    true
}

/// Nested chains (a Patcher's nodes, a rack's branches): every effect object
/// below `v`.
fn flatten_nested(v: &mut Json, count: &mut i32, kinds: &[&str]) {
    match v {
        Json::Array(items) => {
            for item in items.iter_mut() {
                flatten_nested(item, count, kinds);
            }
        }
        Json::Object(members) => {
            // Collect the member names first; the walk mutates values in place.
            let names: Vec<String> = members.iter().map(|(k, _)| k.clone()).collect();
            for name in names {
                let idx = members.iter().position(|(k, _)| *k == name);
                let Some(idx) = idx else { continue };
                let value = &mut members[idx].1;
                let mut handled = false;
                if value.is_object() && kinds.contains(&str_of(value.get("kind"))) && (name == "effect" || name == "head") {
                    if flatten_unknown_effect(value, kinds) {
                        *count += 1;
                    }
                    handled = true;
                }
                if !handled {
                    if name == "chain" || name == "effects" {
                        if let Json::Array(items) = value {
                            for item in items.iter_mut() {
                                if flatten_unknown_effect(item, kinds) {
                                    *count += 1;
                                }
                            }
                        }
                    }
                    flatten_nested(value, count, kinds);
                }
            }
        }
        _ => {}
    }
}

fn is_slot_target(t: &Json, track: i64, slot: i64) -> bool {
    match t {
        Json::Array(items) if items.len() >= 4 => {
            let kind = jstr(&items[0]);
            (kind == "effectParam" || kind == "effectMix") && jint(&items[1]) == track && jint(&items[2]) == slot
        }
        _ => false,
    }
}

/// Automation that drove slot (track, slot)'s parameters or mix now drives
/// nothing ("none").
fn detach_targets(v: &mut Json, track: i64, slot: i64) {
    match v {
        Json::Array(items) => {
            for item in items.iter_mut() {
                detach_targets(item, track, slot);
            }
        }
        Json::Object(members) => {
            for (name, value) in members.iter_mut() {
                if name == "target" && is_slot_target(value, track, slot) {
                    if let Json::Array(items) = value {
                        items[0] = Json::String("none".into());
                    }
                }
                if name == "links" {
                    if let Json::Array(links) = value {
                        for l in links.iter_mut() {
                            if is_slot_target(l, track, slot) {
                                if let Json::Array(items) = l {
                                    items[0] = Json::String("none".into());
                                }
                            }
                        }
                    }
                }
                detach_targets(value, track, slot);
            }
        }
        _ => {}
    }
}

/// Every slot of `kinds` (mixer inserts, Patchers, racks) becomes a
/// switched-off Utility; their automation is detached and one loss line names
/// where they were.
fn flatten_effects(root: &mut Json, kinds: &[&str], loss: &'static str, lost: &mut Losses) {
    let mut wheres: Vec<String> = Vec::new();
    let names: Vec<String> = match root.get("mixer") {
        Some(Json::Array(mixer)) => (0..mixer.len()).map(|t| insert_name(&Json::Array(mixer.clone()), t)).collect(),
        _ => Vec::new(),
    };
    let mut flattened: Vec<(usize, usize)> = Vec::new();
    if let Some(Json::Array(mixer)) = get_mut(root, "mixer") {
        for (t, track) in mixer.iter_mut().enumerate() {
            if let Some(Json::Array(fx)) = get_mut(track, "effects") {
                for s in 0..fx.len() {
                    if flatten_unknown_effect(&mut fx[s], kinds) {
                        flattened.push((t, s));
                    }
                }
            }
        }
    }
    for (t, s) in flattened {
        wheres.push(format!("{} \u{203a} {}", names[t], s + 1));
        detach_targets(root, t as i64, s as i64);
    }
    let mut nested = 0;
    if let Some(Json::Array(mixer)) = get_mut(root, "mixer") {
        for track in mixer.iter_mut() {
            if let Some(fx) = get_mut(track, "effects") {
                flatten_nested(fx, &mut nested, kinds);
            }
        }
    }
    if let Some(Json::Array(channels)) = get_mut(root, "channels") {
        for c in channels.iter_mut() {
            flatten_nested(c, &mut nested, kinds);
        }
    }
    if nested > 0 {
        wheres.push(format!("{nested} \u{00d7} Patcher"));
    }
    if !wheres.is_empty() {
        lost.push(Loss { text: loss, detail: list_of(&wheres), sound: true });
    }
}

// ---------------------------------------------------------------------------
// Base64 (JUCE-compatible enough: standard alphabet, whitespace ignored)
// ---------------------------------------------------------------------------

fn base64_decode(text: &str) -> Option<Vec<u8>> {
    fn val(c: u8) -> Option<u32> {
        match c {
            b'A'..=b'Z' => Some((c - b'A') as u32),
            b'a'..=b'z' => Some((c - b'a' + 26) as u32),
            b'0'..=b'9' => Some((c - b'0' + 52) as u32),
            b'+' => Some(62),
            b'/' => Some(63),
            _ => None,
        }
    }
    let bytes: Vec<u8> = text.bytes().filter(|c| !c.is_ascii_whitespace()).collect();
    if bytes.is_empty() {
        return Some(Vec::new());
    }
    let mut out = Vec::new();
    let mut acc: u32 = 0;
    let mut bits = 0;
    for &c in &bytes {
        if c == b'=' {
            break;
        }
        acc = (acc << 6) | val(c)?;
        bits += 6;
        if bits >= 8 {
            bits -= 8;
            out.push((acc >> bits) as u8);
        }
    }
    Some(out)
}

fn base64_encode(data: &[u8]) -> String {
    const ALPHABET: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::new();
    for chunk in data.chunks(3) {
        let b = [chunk[0], *chunk.get(1).unwrap_or(&0), *chunk.get(2).unwrap_or(&0)];
        let n = ((b[0] as u32) << 16) | ((b[1] as u32) << 8) | b[2] as u32;
        out.push(ALPHABET[(n >> 18) as usize & 63] as char);
        out.push(ALPHABET[(n >> 12) as usize & 63] as char);
        out.push(if chunk.len() > 1 { ALPHABET[(n >> 6) as usize & 63] as char } else { '=' });
        out.push(if chunk.len() > 2 { ALPHABET[n as usize & 63] as char } else { '=' });
    }
    out
}

// ---------------------------------------------------------------------------
// DirectWave document (core/DirectWaveState.cpp): version word + chunk list
// (u32 id, u64 size, body); programs (1) and their zones (3) hold chunks.
// ---------------------------------------------------------------------------

const DW_LYNX_ZONE_RECORD: u32 = 0x4C59;

struct DwNode {
    id: u32,
    body: Vec<u8>,
    kids: Vec<DwNode>,
    container: bool,
}

fn dw_read_list(p: &[u8], depth: usize) -> Option<Vec<DwNode>> {
    let mut out = Vec::new();
    let mut o = 0usize;
    while o < p.len() {
        if p.len() - o < 12 {
            return None;
        }
        let id = u32::from_le_bytes(p[o..o + 4].try_into().ok()?);
        let size = u64::from_le_bytes(p[o + 4..o + 12].try_into().ok()?) as usize;
        if size > p.len() - o - 12 {
            return None;
        }
        let body = &p[o + 12..o + 12 + size];
        let container = (depth == 0 && id == 1) || (depth == 1 && id == 3);
        let mut node = DwNode { id, body: Vec::new(), kids: Vec::new(), container };
        if container {
            node.kids = dw_read_list(body, depth + 1)?;
        } else {
            node.body = body.to_vec();
        }
        out.push(node);
        o += 12 + size;
    }
    Some(out)
}

fn dw_read(state: &[u8]) -> Option<(u32, Vec<DwNode>)> {
    if state.len() < 4 {
        return None;
    }
    let version = u32::from_le_bytes(state[..4].try_into().ok()?);
    if !(36..=38).contains(&version) {
        return None;
    }
    Some((version, dw_read_list(&state[4..], 0)?))
}

fn dw_write_node(node: &DwNode, out: &mut Vec<u8>) {
    let at = out.len();
    out.resize(at + 12, 0);
    out[at..at + 4].copy_from_slice(&node.id.to_le_bytes());
    if node.container {
        for k in &node.kids {
            dw_write_node(k, out);
        }
    } else {
        out.extend_from_slice(&node.body);
    }
    let size = (out.len() - at - 12) as u64;
    out[at + 4..at + 12].copy_from_slice(&size.to_le_bytes());
}

fn dw_write(version: u32, top: &[DwNode]) -> Vec<u8> {
    let mut out = Vec::new();
    out.extend_from_slice(&version.to_le_bytes());
    for n in top {
        dw_write_node(n, &mut out);
    }
    out
}

fn dw_zone_record_size(id: u32) -> usize {
    match id {
        0x1F4 => 25,
        0x1F7 => 40,
        0x1F8 => 8,
        0x1F9 => 14,
        0x1FA | 0x1FD | 0x202 => 16,
        0x1FB | 0x203 => 20,
        0x1FC => 2,
        0x1FE | 0x1FF | 0x200 | 0x201 => 9,
        0x204 => 8,
        _ => 0,
    }
}

/// Gives every zone record shorter than the full size its zeros (the sample
/// format record's bit depth 32), as DirectWave reads it.
fn dw_complete_short_zone_records(top: &mut [DwNode]) -> i32 {
    let mut completed = 0;
    for program in top.iter_mut() {
        if program.id == 1 && program.container {
            for zone in program.kids.iter_mut() {
                if zone.id == 3 && zone.container {
                    for record in zone.kids.iter_mut() {
                        let want = dw_zone_record_size(record.id);
                        if !record.container && record.body.len() < want {
                            let had = record.body.len();
                            record.body.resize(want, 0);
                            if record.id == 0x1F7 && had <= 36 {
                                record.body[36..40].copy_from_slice(&32i32.to_le_bytes());
                            }
                            completed += 1;
                        }
                    }
                }
            }
        }
    }
    completed
}

/// Removes LYNX's own zone records (0x4C59) from every zone; returns how many.
fn dw_strip_lynx_zone_records(nodes: &mut [DwNode]) -> i32 {
    fn strip(nodes: &mut [DwNode]) -> i32 {
        let mut removed = 0;
        for n in nodes.iter_mut() {
            if n.container {
                if n.id == 3 {
                    let before = n.kids.len();
                    n.kids.retain(|k| k.container || k.id != DW_LYNX_ZONE_RECORD);
                    removed += (before - n.kids.len()) as i32;
                }
                removed += strip(&mut n.kids);
            }
        }
        removed
    }
    strip(nodes)
}

// ---------------------------------------------------------------------------
// Newtone native track ("LXNT", core/NewtoneFx.cpp): version 3 -> 2 rewrite
// (the key and each note's voiced end / velocity go; the notes stay).
// ---------------------------------------------------------------------------

fn newtone_version(state: &[u8]) -> u32 {
    if state.len() >= 8 && &state[0..4] == b"LXNT" {
        u32::from_le_bytes(state[4..8].try_into().unwrap())
    } else {
        0
    }
}

struct ByteReader<'a> {
    b: &'a [u8],
    i: usize,
    ok: bool,
}
impl ByteReader<'_> {
    fn need(&mut self, k: usize) -> bool {
        if !self.ok || self.i + k > self.b.len() {
            self.ok = false;
            return false;
        }
        true
    }
    fn u8v(&mut self) -> u8 {
        if !self.need(1) {
            return 0;
        }
        let v = self.b[self.i];
        self.i += 1;
        v
    }
    fn u32v(&mut self) -> u32 {
        if !self.need(4) {
            return 0;
        }
        let v = u32::from_le_bytes(self.b[self.i..self.i + 4].try_into().unwrap());
        self.i += 4;
        v
    }
    fn i32v(&mut self) -> i32 {
        self.u32v() as i32
    }
    fn i64v(&mut self) -> i64 {
        if !self.need(8) {
            return 0;
        }
        let v = i64::from_le_bytes(self.b[self.i..self.i + 8].try_into().unwrap());
        self.i += 8;
        v
    }
    fn f64v(&mut self) -> f64 {
        f64::from_bits(self.i64v() as u64)
    }
    fn skip(&mut self, k: usize) {
        if self.need(k) {
            self.i += k;
        }
    }
}

/// Parses a native Newtone track and rewrites it as version 2. Returns the
/// new state and the track's engine (0 in versions < 4).
fn newtone_downgrade_to_v2(state: &[u8]) -> Option<(Vec<u8>, i32)> {
    if state.len() < 8 || &state[0..4] != b"LXNT" {
        return None;
    }
    let mut r = ByteReader { b: state, i: 4, ok: true };
    let version = r.u32v();
    if !(1..=5).contains(&version) {
        return None;
    }
    let frames = r.i64v();
    let global_formant = r.f64v();
    let (mut centre, mut variation, mut transition) = (0.0, 0.0, 0.0);
    if version >= 2 {
        centre = r.f64v();
        variation = r.f64v();
        transition = r.f64v();
    }
    if version >= 3 {
        r.i32v(); // key
    }
    let mut engine = 0;
    if version >= 4 {
        engine = r.i32v();
    }
    if version >= 5 {
        r.u8v(); // fineSplit
    }
    let count = r.u32v();
    if !r.ok || count > 100000 {
        return None;
    }
    // Per-note fields kept for the version-2 write.
    struct RawNote {
        times: [i64; 4],
        vals: [f64; 16],
        enabled: u8,
        ramps: [f64; 4],
    }
    let mut notes = Vec::new();
    for _ in 0..count {
        if !r.ok {
            return None;
        }
        let mut n = RawNote { times: [0; 4], vals: [0.0; 16], enabled: 0, ramps: [0.0; 4] };
        for t in n.times.iter_mut() {
            *t = r.i64v();
        }
        for v in n.vals.iter_mut() {
            *v = r.f64v();
        }
        n.enabled = r.u8v();
        if version >= 2 {
            for v in n.ramps.iter_mut() {
                *v = r.f64v();
            }
        } else {
            // parseNative: origSmoothIn/Out = smoothIn/Out, ramps stay 0.
            n.ramps[2] = n.vals[6];
            n.ramps[3] = n.vals[7];
        }
        if version >= 3 {
            r.i64v(); // validEnd
            r.f64v(); // velocity
        }
        if version >= 4 {
            r.f64v();
            r.f64v();
            r.f64v();
        }
        notes.push(n);
    }
    if !r.ok || r.i != state.len() {
        return None;
    }
    let mut out: Vec<u8> = b"LXNT".to_vec();
    out.extend_from_slice(&2u32.to_le_bytes());
    out.extend_from_slice(&frames.to_le_bytes());
    for v in [global_formant, centre, variation, transition] {
        out.extend_from_slice(&v.to_le_bytes());
    }
    out.extend_from_slice(&(notes.len() as u32).to_le_bytes());
    for n in &notes {
        for t in n.times {
            out.extend_from_slice(&t.to_le_bytes());
        }
        for v in n.vals {
            out.extend_from_slice(&v.to_le_bytes());
        }
        out.push(n.enabled);
        for v in n.ramps {
            out.extend_from_slice(&v.to_le_bytes());
        }
    }
    Some((out, engine))
}

// ---------------------------------------------------------------------------
// Ogun / Autogun link-velocity probe (core/Ogun.cpp `ogunLinksVelocity`):
// `parseState` in full (validation only — the curve values are not kept);
// the flag is body byte 0xDE (plugin +0x20a). A corrupt articulator or
// curve makes the probe report false, as the C++ does.
// ---------------------------------------------------------------------------

/// FNV-1a 64 of the version 0..9 factory presets whose sound the engine
/// does not match yet (`knownEngineMismatch`): `parseState` rejects them.
const OGUN_KNOWN_MISMATCH_HASHES: [u64; 12] = [
    0x47aee1c6d158445d, 0x957f9e1c98638b2f, 0xc100b171a6e50a05, 0xd63ab3cec092a7c2,
    0xc203c820cb6976e2, 0x1b4b975f98e32700, 0x94da3f7cf2958b97, 0xb617b7abd06fc44a,
    0x6194646160b40d72, 0xb366e38c1d576ebb, 0xed67613f4938554f, 0xdd68b07ababaa4f2,
];

fn ogun_known_engine_mismatch(blob: &[u8]) -> bool {
    let mut h: u64 = 0xcbf29ce484222325;
    for &x in blob {
        h = (h ^ x as u64).wrapping_mul(0x100000001b3);
    }
    OGUN_KNOWN_MISMATCH_HASHES.contains(&h)
}

/// `readCurve` as a skip: type, version, point count (0..=100000), the
/// points (version 0: two f32; 1: two f32 plus a mode byte and 3 skipped
/// bytes; 2+: two f64; all plus an f32 time), then the 5 trailer words.
/// Returns the curve version.
fn ogun_read_curve_skip(r: &mut ByteReader) -> Option<i32> {
    r.i32v(); // type
    let ver = r.i32v();
    let n = r.i32v();
    if !r.ok || n < 0 || n > 100000 {
        return None;
    }
    let point = if ver >= 2 { 16 } else { 8 } + 4 + if ver >= 1 { 4 } else { 0 };
    r.skip(point * n as usize);
    r.skip(20);
    r.ok.then_some(ver)
}

/// One stored articulator (its stored version word, the three amount
/// floats, env / LFO / map curves and the knob words), or the articulators
/// an old version did not store at all (reset to defaults by the loader,
/// so nothing is read for them).
fn ogun_read_art_skip(r: &mut ByteReader, version: u32, k: usize) -> bool {
    if (version < 4 && (k == 4 || k == 5)) || (version < 10 && (k == 11 || k == 12)) {
        return true;
    }
    r.i32v(); // articulator version
    r.skip(12); // base, env amount, LFO amount (f32 each)
    if ogun_read_curve_skip(r).is_none() {
        return false;
    }
    r.skip(16); // ADSR words
    let Some(lfo_ver) = ogun_read_curve_skip(r) else { return false };
    r.skip(16); // LFO knob words
    if lfo_ver >= 3 {
        r.skip(4); // lfoExtra
    }
    for _ in 0..4 {
        if ogun_read_curve_skip(r).is_none() {
            return false;
        }
    }
    r.ok
}

fn ogun_links_velocity(state: &[u8], autogun: bool) -> bool {
    if state.len() < 8 {
        return false;
    }
    let vw = u32::from_le_bytes(state[..4].try_into().unwrap());
    let version = if vw > 0xffff { vw >> 16 } else { vw };
    if version < if autogun { 10 } else { 0 } || vw == 0x7fff_ffff || vw >= 0x130004 {
        return false;
    }
    if version < 10 && ogun_known_engine_mismatch(state) {
        return false;
    }
    let Some(mut body) = lynx_formats::inflate::inflate_zlib(&state[4..], false, 16 << 20) else {
        return false;
    };
    if version < 14 {
        let first = if version < 8 { 8 } else { 12 };
        let n = 0xf4usize
            - (version < 1) as usize
            - 3 * (version < 2) as usize
            - (version < 7) as usize
            - 16 * (version < 9) as usize
            - (version < 11) as usize
            - (version < 12) as usize
            - 6 * (version < 13) as usize;
        if body.len() < first + n {
            return false;
        }
        let mut image = vec![0u8; 0x100];
        image[0xe5] = 1;
        image[0xfc..0x100].copy_from_slice(&0x1aei32.to_le_bytes());
        image[..first].copy_from_slice(&body[..first]);
        image[12..12 + n].copy_from_slice(&body[first..first + n]);
        let tail_start = first + n;
        image.extend_from_slice(&body[tail_start..]);
        body = image;
    }
    if body.len() < 0x100 + 3 + 12 {
        return false;
    }
    let mut r = ByteReader { b: &body, i: 0x100, ok: true };
    r.skip(3 + 12); // delay bytes + EQ band types
    if version < 18 {
        let n = r.i32v();
        if n < 0 || !r.need(n as usize) {
            return false;
        }
        r.skip(n as usize); // the comment bytes
    } else {
        // UTF-16 comment: a byte count, or 0xff + an i32 count.
        let mut v = r.u8v() as i64;
        if v == 0xff {
            let n = r.i32v();
            if n < 0 {
                return false;
            }
            v = n as i64;
        }
        if !r.need(2 * v as usize) {
            return false;
        }
        r.skip(2 * v as usize);
    }
    if autogun && version >= 19 {
        r.skip(4); // Autogun's random-pad seed
    }
    if !r.ok {
        return false;
    }
    for k in 0..13 {
        if !ogun_read_art_skip(&mut r, version, k) {
            return false;
        }
    }
    for j in 0..4 {
        if version < 5 && j == 0 {
            continue; // no Forced-harmonics map before version 5
        }
        if ogun_read_curve_skip(&mut r).is_none() {
            return false;
        }
    }
    if !r.ok {
        return false;
    }
    body.get(0x20a - 0x12c).copied().unwrap_or(0) != 0
}

// ---------------------------------------------------------------------------
// Harmor resynthesis probe (core/Harmor.cpp `harmorUsesResynthesis`): a part
// whose image object has mode != 0 plays FL's resynthesis (engineRev >= 1).
// Current-layout states (version >= 16) are walked in full; old-layout states
// (versions 11..15) go through `upgradeOldState` below first, as the C++
// `parseState` does.
// ---------------------------------------------------------------------------

fn harmor_read_curve_skip(r: &mut ByteReader) -> Option<i32> {
    let kind = r.i32v();
    let ver = r.i32v();
    let n = r.i32v();
    if !r.ok || n < 0 || n >= 5000 || !(0..=3).contains(&ver) {
        return None;
    }
    for _ in 0..n {
        if ver < 2 {
            r.skip(if kind == 6 { 8 } else { 4 } + 4);
            let rest = if ver < 1 { 4 } else { 8 };
            r.skip(rest);
        } else {
            r.skip(16 + 8);
        }
        if !r.ok {
            return None;
        }
    }
    r.skip(20); // 5 header i32
    r.ok.then_some(ver)
}

fn harmor_read_art_skip(r: &mut ByteReader) -> bool {
    r.i32v();
    r.skip(12);
    if harmor_read_curve_skip(r).is_none() {
        return false;
    }
    r.skip(16);
    let Some(ver) = harmor_read_curve_skip(r) else { return false };
    r.skip(16);
    if ver >= 3 {
        r.i32v();
    }
    for _ in 0..9 {
        if harmor_read_curve_skip(r).is_none() {
            return false;
        }
    }
    r.ok
}

fn harmor_image_resynth(t: &[u8]) -> bool {
    if t.len() < 4 + 0x2c {
        return false;
    }
    let version = i32::from_le_bytes(t[0..4].try_into().unwrap());
    if version >= 1 {
        return false;
    }
    let mode = i32::from_le_bytes(t[4..8].try_into().unwrap());
    mode != 0
}

/// Port of core/Harmor.cpp `upgradeOldState`: an old-layout state (version
/// 11..15) rewritten in the current layout, as the DLL's loader re-saves it.
/// A part stores 385 integers (the articulator-33 smoothing, index 376, is
/// inserted as 0; version 11's smoothing times 343..386 are converted);
/// articulator 33 is not stored and gets its defaults. The global block's
/// text becomes an empty string plus the option byte 1.
fn harmor_upgrade_old_state(d: &[u8]) -> Option<Vec<u8>> {
    fn put(out: &mut Vec<u8>, x: i32) {
        out.extend_from_slice(&x.to_le_bytes());
    }
    fn curve(out: &mut Vec<u8>, kind: i32, pts: &[(f64, f64)], hdr: [i32; 5]) {
        put(out, kind);
        put(out, 3);
        put(out, pts.len() as i32);
        for (x, y) in pts {
            out.extend_from_slice(&x.to_le_bytes());
            out.extend_from_slice(&y.to_le_bytes());
            put(out, 0);
            put(out, 0);
        }
        for h in hdr {
            put(out, h);
        }
    }
    if d.len() < 8 {
        return None;
    }
    let mut v = u32::from_le_bytes(d[0..4].try_into().ok()?);
    let mask = u32::from_le_bytes(d[4..8].try_into().ok()?);
    if v > 0xffff {
        v >>= 16;
    }
    if v < 11 || v >= 16 || mask & 3 == 0 || mask & 4 == 0 {
        return None;
    }
    let mut out: Vec<u8> = Vec::new();
    put(&mut out, 0x130003);
    put(&mut out, mask as i32);
    let mut o = 8usize;
    for part in 0..2 {
        if mask >> part & 1 == 0 {
            continue;
        }
        if o + 4 > d.len() {
            return None;
        }
        let sz = u32::from_le_bytes(d[o..o + 4].try_into().ok()?) as usize;
        let end = o + 4 + sz;
        if end > d.len() || sz < 4 * 385 + 0x30 + 0x4b {
            return None;
        }
        let mut p: Vec<i32> = (0..385)
            .map(|i| {
                i32::from_le_bytes(d[o + 4 + 4 * i..o + 8 + 4 * i].try_into().unwrap_or([0; 4]))
            })
            .collect();
        p.insert(376, 0);
        if v < 12 {
            for i in 343..386 {
                let x = ((p[i] as f32) * 0.001f32) as f64;
                let t = (x * 41.0f64.ln()).exp();
                let y = (((t - 1.0) as f32) as f64 * 37.5 * 0.0511 + 1.0).ln();
                p[i] = (y * (1.0 / std::f64::consts::LN_2) * 111.11111111111111).round_ties_even() as i32;
            }
        }
        let size_at = out.len();
        put(&mut out, 0);
        for x in &p {
            put(&mut out, *x);
        }
        let misc_start = o + 4 + 4 * 385;
        let misc_end = misc_start + 0x30 + 0x4b;
        out.extend_from_slice(&d[misc_start..misc_end]);
        let mut r = ByteReader { b: &d[..end], i: misc_end, ok: true };
        for k in 0..43 {
            if k == 33 {
                // The defaults of an articulator: off, amounts 1, envelope
                // at 0.5, LFO at 0.75, flat maps at 0.5.
                put(&mut out, 3);
                put(&mut out, 0);
                put(&mut out, 0x3f800000);
                put(&mut out, 0x3f800000);
                curve(&mut out, 1, &[(0.0, 0.5)], [0, 0, -1, -1, -1]);
                for a in [128, 128, 0, 128] {
                    put(&mut out, a);
                }
                curve(&mut out, 2, &[(0.0, 0.75)], [0, 0, -1, -1, -1]);
                for a in [40898, 0, 0, 0, 0] {
                    put(&mut out, a);
                }
                for _ in 0..9 {
                    curve(&mut out, 3, &[(0.0, 0.5), (1.0, 0.5)], [0, -1, -1, -1, -1]);
                }
                continue;
            }
            let from = r.i;
            if !harmor_read_art_skip(&mut r) {
                return None;
            }
            out.extend_from_slice(&d[from..r.i]);
        }
        out.extend_from_slice(&d[r.i..end]);
        let block_size = (out.len() - size_at - 4) as i32;
        out[size_at..size_at + 4].copy_from_slice(&block_size.to_le_bytes());
        o = end;
    }
    if o + 0xd4 + 0x18 + 0x3d > d.len() {
        return None;
    }
    out.extend_from_slice(&d[o..o + 0xd4 + 0x18 + 0x3d]);
    out.push(0); // the preset text (empty)
    out.push(1); // option byte
    Some(out)
}

fn harmor_uses_resynthesis(state: &[u8]) -> bool {
    if state.len() < 8 {
        return false;
    }
    let vw = u32::from_le_bytes(state[..4].try_into().unwrap());
    let mask = u32::from_le_bytes(state[4..8].try_into().unwrap());
    let version = if vw > 0xffff { vw >> 16 } else { vw };
    if (11..16).contains(&version) {
        // `parseState` upgrades an old-layout state, then parses it current.
        return match harmor_upgrade_old_state(state) {
            Some(up) => harmor_uses_resynthesis(&up),
            None => false,
        };
    }
    if version < 16 || mask & 3 == 0 {
        return false;
    }
    let mut o = 8usize;
    for part in 0..2 {
        if mask >> part & 1 == 0 {
            continue;
        }
        if o + 4 > state.len() {
            return false;
        }
        let sz = u32::from_le_bytes(state[o..o + 4].try_into().unwrap()) as usize;
        let end = o + 4 + sz;
        if end > state.len() || sz < 4 * 386 + 0x30 + 0x4b {
            return false;
        }
        let q = o + 4 + 4 * 386 + 0x30 + 0x4b;
        let mut r = ByteReader { b: state, i: q, ok: true };
        let mut ok = true;
        for _ in 0..43 {
            if !harmor_read_art_skip(&mut r) {
                ok = false;
                break;
            }
        }
        if ok {
            for _ in 0..26 {
                if harmor_read_curve_skip(&mut r).is_none() {
                    ok = false;
                    break;
                }
            }
        }
        if !ok || r.i > end {
            return false;
        }
        if harmor_image_resynth(&state[r.i..end]) {
            return true;
        }
        o = end;
    }
    false
}

// ---------------------------------------------------------------------------
// Kilohearts Effector laws (core/KiloheartsDsp.h)
// ---------------------------------------------------------------------------

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum KhsLaw {
    None,
    RingMod,
    Reverser,
    Resonator,
    PhaseDistortion,
    Shaper,
    Comb,
    Chorus,
    TranceGate,
    Distortion,
    Bitcrush,
    FreqShift,
    Phaser,
    Ensemble,
    NonlinearFilter,
    Flanger,
    DualDelay,
    Ensemble2,
    RingMod2,
    Formant,
    Delay,
    Clipper,
}

fn khs_law_code(law: KhsLaw) -> i64 {
    let k = law as i64;
    if k <= 5 {
        8 * k
    } else {
        41 + (k - 6)
    }
}

fn khs_law_of(v: f64) -> KhsLaw {
    let c = (v * 64.0).round() as i64;
    let all = [
        KhsLaw::None, KhsLaw::RingMod, KhsLaw::Reverser, KhsLaw::Resonator, KhsLaw::PhaseDistortion,
        KhsLaw::Shaper, KhsLaw::Comb, KhsLaw::Chorus, KhsLaw::TranceGate, KhsLaw::Distortion,
        KhsLaw::Bitcrush, KhsLaw::FreqShift, KhsLaw::Phaser, KhsLaw::Ensemble, KhsLaw::NonlinearFilter,
        KhsLaw::Flanger, KhsLaw::DualDelay, KhsLaw::Ensemble2, KhsLaw::RingMod2, KhsLaw::Formant,
        KhsLaw::Delay, KhsLaw::Clipper,
    ];
    if (8..=40).contains(&c) && c % 8 == 0 {
        return all[(c / 8) as usize];
    }
    if (41..=56).contains(&c) {
        return all[(6 + c - 41) as usize];
    }
    KhsLaw::None
}

fn khs_law_value(law: KhsLaw) -> f64 {
    khs_law_code(law) as f64 / 64.0
}

fn khs_ring_hz_value(hz: f64) -> f64 {
    (hz.max(1e-3) / 10.0).ln() / 2048f64.ln()
}

// ---------------------------------------------------------------------------
// Chord names (core/ChordLane.h `chordlane::name`, sharps)
// ---------------------------------------------------------------------------

const CHORD_SHAPES: &[(i64, &[i64], &str)] = &[
    (0, &[], ""), (1, &[], "m"), (0, &[10], "7"), (0, &[11], "maj7"),
    (1, &[10], "m7"), (3, &[], "dim"), (3, &[10], "m7b5"), (3, &[9], "dim7"),
    (2, &[], "aug"), (4, &[], "sus2"), (5, &[], "sus4"), (5, &[10], "7sus4"),
    (0, &[9], "6"), (1, &[9], "m6"), (0, &[14], "add9"), (1, &[14], "madd9"),
    (0, &[10, 14], "9"), (0, &[11, 14], "maj9"), (1, &[10, 14], "m9"), (1, &[11], "m(maj7)"),
    (2, &[10], "7#5"), (2, &[11], "maj7#5"), (0, &[10, 13], "7b9"), (0, &[10, 15], "7#9"),
    (0, &[9, 14], "6/9"), (5, &[10], "9sus4"), (1, &[10, 14, 17], "m11"), (0, &[10, 21], "13"),
    (6, &[], "5"),
];

fn wrap12(n: i64) -> i64 {
    n.rem_euclid(12)
}

fn chord_root_name(pc: i64) -> &'static str {
    const SHARPS: [&str; 12] = ["C", "C#", "D", "D#", "E", "F", "F#", "G", "G#", "A", "A#", "B"];
    SHARPS[wrap12(pc) as usize]
}

/// `chordlane::name` over a saved chord array [start, length, root, quality,
/// extensions?, bass?, ...].
fn chord_name(root: i64, quality: i64, extensions: &[i64], bass: i64) -> String {
    let mut s = chord_root_name(root).to_owned();
    let mut sorted = extensions.to_vec();
    sorted.sort_unstable();
    let shape_idx = CHORD_SHAPES.iter().position(|(q, ext, _)| {
        *q == quality && ext.iter().copied().filter(|e| *e > 0).collect::<Vec<_>>() == sorted.iter().copied().filter(|e| *e > 0).collect::<Vec<_>>()
    });
    if let Some(i) = shape_idx {
        s += CHORD_SHAPES[i].2;
    } else {
        s += match quality {
            1 => "m",
            2 => "aug",
            3 => "dim",
            4 => "sus2",
            5 => "sus4",
            6 => "5",
            _ => "",
        };
        for e in extensions {
            if *e > 0 {
                s += &format!("({e})");
            }
        }
    }
    if bass >= 0 && wrap12(bass) != wrap12(root) {
        s += "/";
        s += chord_root_name(bass);
    }
    s
}

// ---------------------------------------------------------------------------
// LYNX drums (core/LynxDrums.h/.cpp): parameter indices, ranges, defaults
// ---------------------------------------------------------------------------

struct DrumParam {
    index: usize,
    low: f32,
    high: f32,
    default: f32,
}

fn drum_params(kind: &str) -> Vec<DrumParam> {
    match kind {
        "kick" => vec![
            DrumParam { index: 0, low: 30.0, high: 1000.0, default: 155.0 },
            DrumParam { index: 1, low: 20.0, high: 400.0, default: 45.0 },
            DrumParam { index: 2, low: 5.0, high: 1000.0, default: 80.0 },
            DrumParam { index: 3, low: 20.0, high: 4000.0, default: 450.0 },
            DrumParam { index: 4, low: 0.0, high: 200.0, default: 100.0 },
        ],
        "snare" => vec![
            DrumParam { index: 0, low: 60.0, high: 2000.0, default: 240.0 },
            DrumParam { index: 1, low: 40.0, high: 1000.0, default: 180.0 },
            DrumParam { index: 2, low: 5.0, high: 500.0, default: 30.0 },
            DrumParam { index: 3, low: 20.0, high: 2000.0, default: 220.0 },
            DrumParam { index: 4, low: 0.0, high: 200.0, default: 100.0 },
            DrumParam { index: 5, low: 0.0, high: 100.0, default: 50.0 },
            DrumParam { index: 6, low: 0.0, high: 100.0, default: 70.0 },
            DrumParam { index: 7, low: 1.0, high: 95.0, default: 15.0 },
        ],
        "clap" => vec![
            DrumParam { index: 3, low: 20.0, high: 2000.0, default: 300.0 },
            DrumParam { index: 4, low: 0.0, high: 200.0, default: 100.0 },
            DrumParam { index: 7, low: 1.0, high: 95.0, default: 15.0 },
            DrumParam { index: 8, low: 1.0, high: 8.0, default: 3.0 },
            DrumParam { index: 9, low: 2.0, high: 40.0, default: 10.0 },
        ],
        "hat" => vec![
            DrumParam { index: 3, low: 10.0, high: 1500.0, default: 60.0 },
            DrumParam { index: 4, low: 0.0, high: 200.0, default: 100.0 },
        ],
        _ => Vec::new(),
    }
}

fn drum_value(kind: &str, model_params: &[f64], index: usize) -> f64 {
    let params = drum_params(kind);
    let Some(p) = params.iter().find(|p| p.index == index) else { return f64::NAN };
    if index >= model_params.len() {
        return p.default as f64;
    }
    let v = model_params[index];
    if !v.is_finite() {
        return p.default as f64;
    }
    v.clamp(p.low as f64, p.high as f64)
}

/// FL native generator kinds whose slides step once per tick
/// (`RackRenderer::stepsSlides`), by instrument id (both casings accepted:
/// lynx-app writes `keplerExo` / `pocketSuperSaw`, the C++ writer lowercases).
fn steps_slides(instrument: &str) -> bool {
    const KINDS: &[&str] = &[
        "sampler", "sakura", "drumpad", "boobass", "drumsynth", "harmless", "sytrus", "harmor", "gms",
        "morphine", "ogun", "minisynth", "dx10", "kepler", "poizone", "fruitkick", "bassdrum", "toxic",
        "threeosc", "autogun", "transistorbass", "simsynth", "plucked", "beepmap", "sawer", "flkeys",
        "granulizer", "drumaxx", "slayer", "directwave", "patcher", "soundfont", "keplerexo",
        "wavetraveller", "fruityslicer", "slicex", "fpc",
    ];
    KINDS.contains(&instrument.to_ascii_lowercase().as_str())
}

fn sytrus_automatable(p: i64) -> bool {
    (0..=2).contains(&p) || p == 18 || p == 19
}

fn harmor_automatable(k: i64) -> bool {
    k == 52 || k == 64 || k == 438 || k == 450 || (772..=774).contains(&k)
}

fn threeosc_is_fl_target(k: i64) -> bool {
    if (0..=20).contains(&k) {
        return true;
    }
    if (24..=107).contains(&k) {
        return (k - 23) % 17 != 0;
    }
    k == 110 || k == 111 || k == 113
}

const MOD_KIND_NAMES: [&str; 8] = [
    "LFO", "Envelope follower", "ADSR envelope", "Steps", "Random", "Macro", "Keytrack", "Velocity",
];

/// Instrument-id match accepting lynx-app's casing and the C++ writer's.
fn instrument_is(v: &Json, want: &str) -> bool {
    let got = str_of(v.get("instrument"));
    got == want || got.eq_ignore_ascii_case(want)
}

/// The channel's pluginState bytes, if it decodes.
fn channel_plugin_state(c: &Json) -> Option<Vec<u8>> {
    base64_decode(str_of(c.get("pluginState")))
}

// ---------------------------------------------------------------------------
// 0.1.34 -> 0.1.33 (step name in the chain: "0.1.33")
// ---------------------------------------------------------------------------

fn to_release_0133(root: &mut Json, lost: &mut Losses) {
    flatten_effects(
        root,
        &["diptych"],
        "Diptych (the dimension chorus) is not in this release: it becomes a switched-off Utility in its slot, and its automation does nothing ({0})",
        lost,
    );
}

// ---------------------------------------------------------------------------
// 0.1.33 -> 0.1.32
// ---------------------------------------------------------------------------

/// core/NoLength.h `ruleFor` on a saved channel: 1 = no "off" (a LYNX Sampler
/// / audio-clip channel that is no FL plugin stand-in), 2 = one step (a Layer),
/// 0 = the generator rule.
fn no_length_rule_of(channel: &Json) -> i32 {
    let kind = str_of(channel.get("instrument"));
    if kind == "layer" {
        return 2;
    }
    if (kind == "sampler" || kind == "audioClip")
        && !has(channel, "flOrigin")
        && !sampler_of(channel).and_then(|s| s.get("flVelocityLaw")).is_some_and(jbool)
    {
        return 1;
    }
    0
}

/// Channels that play LYNX's own data set ("sample": "lynxdata:..."): kept,
/// with a line (releases before it read FL's file only).
fn own_data_sets(root: &Json, lost: &mut Losses) {
    fn walk(v: &Json, depth: usize, names: &mut Vec<String>) {
        if depth > 64 {
            return;
        }
        match v {
            Json::Array(items) => {
                for item in items {
                    walk(item, depth + 1, names);
                }
            }
            Json::Object(_) => {
                if has(v, "instrument") && str_of(v.get("sample")).starts_with("lynxdata:") {
                    add_once(names, str_of(v.get("name")));
                }
                if let Json::Object(m) = v {
                    for (_, value) in m {
                        if value.is_object() || matches!(value, Json::Array(_)) {
                            walk(value, depth + 1, names);
                        }
                    }
                }
            }
            _ => {}
        }
    }
    let mut names = Vec::new();
    if let Some(channels) = root.get("channels") {
        walk(channels, 0, &mut names);
    }
    if let Some(mixer) = root.get("mixer") {
        walk(mixer, 0, &mut names);
    }
    if !names.is_empty() {
        lost.push(Loss {
            text: "These channels play LYNX SHARE's own data set; this release needs FL Studio's files for their engine and plays them silent: {0}",
            detail: list_of(&names),
            sound: true,
        });
    }
}

fn to_release_0132(root: &mut Json, lost: &mut Losses) {
    own_data_sets(root, lost);

    // Draft lengths (no line: the same sound).
    if let Some(Json::Array(patterns)) = get_mut(root, "patterns") {
        for p in patterns.iter_mut() {
            if p.is_object() && drop_key(p, "draftLength") {
                let has_notes = p.get("notes").is_some_and(|n| matches!(n, Json::Array(a) if !a.is_empty()));
                let has_steps = p.get("autoNotes").is_some_and(|n| matches!(n, Json::Array(a) if !a.is_empty()));
                if has_notes || has_steps {
                    drop_key(p, "length");
                }
            }
        }
    }

    // Pinned Playlist tracks. lynx-app shape: per-track "pinned" flag.
    {
        let mut pinned = drop_key(root, "playlistTracksPinned");
        if let Some(Json::Array(tracks)) = get_mut(root, "playlistTracks") {
            for t in tracks.iter_mut() {
                if t.is_object() {
                    if let Some(v) = get_mut(t, "pinned") {
                        if jbool(v) {
                            pinned = true;
                        }
                        *v = Json::Bool(false);
                    }
                }
            }
        }
        if pinned {
            lost.push(Loss {
                text: "Pinned Playlist tracks scroll with the other tracks in this release",
                detail: String::new(),
                sound: false,
            });
        }
    }

    // Index 26 of a clip (FL's "Show ghost notes" off).
    {
        let mut ghosts = false;
        for_each_clip_mut(root, &mut |fields| {
            if fields.len() > 26 {
                ghosts = ghosts || jbool(&fields[26]);
                fields.truncate(26);
            }
        });
        if ghosts {
            lost.push(Loss {
                text: "\"Show ghost notes\" is on again for every Playlist track in this release",
                detail: String::new(),
                sound: false,
            });
        }
    }

    // The slots' own names.
    {
        let mut named: Vec<String> = Vec::new();
        for_each_effect_mut(root, &mut |e, wh| {
            if !str_of(e.get("title")).is_empty() {
                add_once(&mut named, wh);
            }
            drop_key(e, "title");
        });
        if !named.is_empty() {
            lost.push(Loss {
                text: "Effect slots show their plugin's name, not the name given to the slot: {0}",
                detail: list_of(&named),
                sound: false,
            });
        }
    }

    // Notes of no length on Sampler / audio-clip / Layer channels.
    {
        let mut sampled = 0;
        let channels_snapshot = root.get("channels").cloned();
        if let Some(Json::Array(patterns)) = get_mut(root, "patterns") {
            for p in patterns.iter_mut() {
                if !p.is_object() {
                    continue;
                }
                let Some(held) = p.get("heldNotes").cloned() else { continue };
                let Json::Array(held_items) = held else { continue };
                let notes_snapshot = p.get("notes").cloned();
                let mut kept: Vec<Json> = Vec::new();
                let mut removed_any = false;
                for at in &held_items {
                    let idx = jint(at);
                    let note = notes_snapshot
                        .as_ref()
                        .and_then(|n| n.get_index(idx.max(0) as usize).cloned());
                    let rule = match &note {
                        Some(n) if n.get_index(2).is_some() => {
                            let ch = jint(n.get_index(2).unwrap());
                            channels_snapshot
                                .as_ref()
                                .and_then(|chs| chs.get_index(ch.max(0) as usize))
                                .map(no_length_rule_of)
                                .unwrap_or(0)
                        }
                        _ => 0,
                    };
                    if rule == 0 {
                        kept.push(at.clone());
                    } else {
                        removed_any = true;
                        if rule == 1 {
                            let is_slide = note
                                .as_ref()
                                .and_then(|n| n.get_index(8))
                                .is_some_and(jbool);
                            if !is_slide {
                                sampled += 1;
                            }
                        }
                    }
                }
                if removed_any {
                    if kept.is_empty() {
                        drop_key(p, "heldNotes");
                    } else {
                        set_key(p, "heldNotes", Json::Array(kept));
                    }
                }
            }
        }
        if sampled > 0 {
            lost.push(Loss {
                text: "{0} FL step note(s) on Sampler and audio clip channels end after one step (FL lets them sound on)",
                detail: sampled.to_string(),
                sound: true,
            });
        }
    }

    // LYNX's DirectWave zone record, in any DirectWave state of the project.
    {
        let mut zoned: Vec<String> = Vec::new();
        fn walk(v: &mut Json, depth: usize, zoned: &mut Vec<String>) {
            if depth > 64 {
                return;
            }
            match v {
                Json::Array(items) => {
                    for item in items.iter_mut() {
                        walk(item, depth + 1, zoned);
                    }
                }
                Json::Object(_) => {
                    let is_dw = str_of(v.get("instrument")) == "directwave" && has(v, "pluginState");
                    if is_dw {
                        if let Some(state) = channel_plugin_state(v) {
                            if let Some((version, mut top)) = dw_read(&state) {
                                if dw_strip_lynx_zone_records(&mut top) > 0 {
                                    let name = str_of(v.get("name")).to_owned();
                                    let written = dw_write(version, &top);
                                    set_key(v, "pluginState", Json::String(base64_encode(&written)));
                                    add_once(zoned, &name);
                                }
                            }
                        }
                    }
                    if let Json::Object(m) = v {
                        for (_, value) in m.iter_mut() {
                            if value.is_object() || matches!(value, Json::Array(_)) {
                                walk(value, depth + 1, zoned);
                            }
                        }
                    }
                }
                _ => {}
            }
        }
        if let Some(channels) = get_mut(root, "channels") {
            walk(channels, 0, &mut zoned);
        }
        if let Some(mixer) = get_mut(root, "mixer") {
            walk(mixer, 0, &mut zoned);
        }
        if !zoned.is_empty() {
            lost.push(Loss {
                text: "DirectWave zones imported as release samples or key switches play as plain zones on note-on: {0}",
                detail: list_of(&zoned),
                sound: true,
            });
        }
    }

    // LYNX's Kick, Snare, Clap and Hat knobs (kept).
    {
        let mut tuned: Vec<String> = Vec::new();
        let mut drums: BTreeMap<i64, String> = BTreeMap::new();
        for_each_channel_mut(root, &mut |c, i| {
            let kind = str_of(c.get("instrument")).to_owned();
            if !["kick", "snare", "clap", "hat"].contains(&kind.as_str()) {
                return;
            }
            let name = channel_name(c, i);
            drums.insert(i as i64, name.clone());
            let model: Vec<f64> = str_of(c.get("modelParams"))
                .split_whitespace()
                .map(|t| t.parse::<f64>().unwrap_or(0.0))
                .collect();
            for p in drum_params(&kind) {
                if drum_value(&kind, &model, p.index) != p.default as f64 {
                    add_once(&mut tuned, &name);
                    break;
                }
            }
        });
        let mut targeted: Vec<String> = Vec::new();
        if !drums.is_empty() {
            fn walk(v: &Json, depth: usize, drums: &BTreeMap<i64, String>, targeted: &mut Vec<String>) {
                if depth > 64 {
                    return;
                }
                match v {
                    Json::Array(items) => {
                        if items.len() == 4 && jstr(&items[0]) == "channelParam" {
                            let ch = jint(&items[1]);
                            let param = jint(&items[3]);
                            if let Some(name) = drums.get(&ch) {
                                if (0..10).contains(&param) {
                                    add_once(targeted, name);
                                }
                            }
                        }
                        for item in items {
                            if item.is_object() || matches!(item, Json::Array(_)) {
                                walk(item, depth + 1, drums, targeted);
                            }
                        }
                    }
                    Json::Object(m) => {
                        for (_, value) in m {
                            if value.is_object() || matches!(value, Json::Array(_)) {
                                walk(value, depth + 1, drums, targeted);
                            }
                        }
                    }
                    _ => {}
                }
            }
            walk(root, 0, &drums, &mut targeted);
        }
        if !tuned.is_empty() {
            lost.push(Loss {
                text: "LYNX's Kick, Snare, Clap and Hat play their default sound in this release (the knob settings are kept for a newer LYNX): {0}",
                detail: list_of(&tuned),
                sound: true,
            });
        }
        if !targeted.is_empty() {
            lost.push(Loss {
                text: "Automation and links on the Kick, Snare, Clap and Hat knobs do nothing in this release: {0}",
                detail: list_of(&targeted),
                sound: true,
            });
        }
    }

    // Automation of Slicex's masters and a Slicex channel's PITCH knob.
    {
        let mut slicex_channels: HashSet<i64> = HashSet::new();
        for_each_channel_mut(root, &mut |c, i| {
            if str_of(c.get("instrument")) == "slicex" {
                slicex_channels.insert(i as i64);
            }
        });
        let mut clips: Vec<String> = Vec::new();
        if let Some(Json::Array(automations)) = root.get("automations") {
            for a in automations {
                if let Some(t) = a.get("target") {
                    if let Json::Array(items) = t {
                        if items.len() >= 4
                            && jstr(&items[0]) == "channelParam"
                            && slicex_channels.contains(&jint(&items[1]))
                            && (((2..=7).contains(&jint(&items[3]))) || jint(&items[3]) == CHANNEL_PITCH_PARAM)
                        {
                            add_once(&mut clips, str_of(a.get("name")));
                        }
                    }
                }
            }
        }
        if !clips.is_empty() {
            lost.push(Loss {
                text: "Automation of Slicex's master knobs (level, randomness, LFO, pitch, Mod X / Y) and of a Slicex channel's PITCH knob does nothing in this release: {0}",
                detail: list_of(&clips),
                sound: true,
            });
        }
    }

    item_notes_for_0132(root, lost);

    // FL's per-insert effects switch ("effectsOn": false).
    {
        let names: Vec<String> = match root.get("mixer") {
            Some(Json::Array(mixer)) => (0..mixer.len())
                .map(|t| insert_name(&Json::Array(mixer.clone()), t))
                .collect(),
            _ => Vec::new(),
        };
        let mut off: Vec<String> = Vec::new();
        if let Some(Json::Array(mixer)) = get_mut(root, "mixer") {
            for (t, track) in mixer.iter_mut().enumerate() {
                if track.is_object() && has(track, "effectsOn") {
                    if !jbool(track.get("effectsOn").unwrap()) {
                        if let Some(Json::Array(fx)) = get_mut(track, "effects") {
                            for e in fx.iter_mut() {
                                if e.is_object() {
                                    set_key(e, "on", Json::Bool(false));
                                }
                            }
                        }
                        add_once(&mut off, &names[t]);
                    }
                    drop_key(track, "effectsOn");
                }
            }
        }
        if !off.is_empty() {
            lost.push(Loss {
                text: "Inserts with their effects switched off have every effect slot switched off instead (each slot's own switch is not kept): {0}",
                detail: list_of(&off),
                sound: false,
            });
        }
    }
}

/// Drops the Notes window's per-item notes (tracks, inserts, markers, clips)
/// with one loss line; the project notes (FL's Comments) stay. Handles both
/// shapes: the C++ writer's root arrays (`playlistTrackNotes` /
/// `playlistClipNotes`) and lynx-app's per-track `notes` strings.
pub fn item_notes_for_0132(root: &mut Json, lost: &mut Vec<Loss>) {
    fn rows_len(v: &Json, key: &str) -> i64 {
        match v.get(key) {
            Some(Json::Array(a)) => a.len() as i64,
            _ => 0,
        }
    }
    let mut count: i64 = 0;
    count += rows_len(root, "playlistTrackNotes");
    drop_key(root, "playlistTrackNotes");
    count += rows_len(root, "playlistClipNotes");
    drop_key(root, "playlistClipNotes");
    // lynx-app: per-track notes on playlistTracks[].
    if let Some(Json::Array(tracks)) = get_mut(root, "playlistTracks") {
        for t in tracks.iter_mut() {
            if let Some(v) = get_mut(t, "notes") {
                if !jstr(v).is_empty() {
                    count += 1;
                }
                *v = Json::String(String::new());
            }
            // Embedded track versions (lynx-app shape): clip notes on a version.
            if let Some(Json::Array(versions)) = get_mut(t, "versions") {
                for ver in versions.iter_mut() {
                    count += rows_len(ver, "playlistClipNotes");
                    drop_key(ver, "playlistClipNotes");
                }
            }
        }
    }
    if let Some(Json::Array(mixer)) = get_mut(root, "mixer") {
        for m in mixer.iter_mut() {
            if m.is_object() && drop_key(m, "notes") {
                count += 1;
            }
        }
    }
    if let Some(Json::Array(arrangements)) = get_mut(root, "arrangements") {
        for a in arrangements.iter_mut() {
            if a.is_object() {
                count += rows_len(a, "markerNotes");
                drop_key(a, "markerNotes");
                count += rows_len(a, "playlistClipNotes");
                drop_key(a, "playlistClipNotes");
            }
        }
    }
    if let Some(Json::Array(rows)) = get_mut(root, "playlistTrackVersions") {
        for r in rows.iter_mut() {
            if let Some(Json::Array(versions)) = get_mut(r, "versions") {
                for ver in versions.iter_mut() {
                    count += rows_len(ver, "playlistClipNotes");
                    drop_key(ver, "playlistClipNotes");
                }
            }
        }
    }
    if count > 0 {
        lost.push(Loss {
            text: "{0} note(s) of the Notes window on Playlist tracks, Mixer inserts, markers and clips are left out (the project notes are kept)",
            detail: count.to_string(),
            sound: false,
        });
    }
}

// ---------------------------------------------------------------------------
// 0.1.32 -> 0.1.31 (slots past 10, ratchets/Conditions, engine revisions)
// ---------------------------------------------------------------------------

/// An insert may show more than 10 effect slots ("slotRows") and hold effects
/// in slots 11..25; 0.1.31 and older hold 10 per insert: the effects in the
/// slots past 10 are left out (their automation is detached) and "slotRows"
/// goes.
fn slots_for_0131(root: &mut Json, lost: &mut Losses) {
    const OLD_SLOTS: usize = 10;
    let names: Vec<String> = match root.get("mixer") {
        Some(Json::Array(mixer)) => (0..mixer.len()).map(|t| insert_name(&Json::Array(mixer.clone()), t)).collect(),
        _ => Vec::new(),
    };
    let mut wheres: Vec<String> = Vec::new();
    let mixer_len = match get_mut(root, "mixer") {
        Some(Json::Array(m)) => m.len(),
        _ => 0,
    };
    for t in 0..mixer_len {
        // Row computation needs an immutable read of this track's effects.
        let (rows, n) = {
            let Some(Json::Array(mixer)) = get_mut(root, "mixer") else { continue };
            let track = &mixer[t];
            if !track.is_object() {
                continue;
            }
            // Still drop slotRows below via the mutating pass when there are no effects.
            let fx: &[Json] = match track.get("effects") {
                Some(Json::Array(fx)) => fx,
                _ => &[],
            };
            let n = fx.len();
            let mut rows = vec![0i64; n];
            let mut previous: i64 = -1;
            for (i, e) in fx.iter().enumerate() {
                let wanted = if e.is_object() {
                    e.get("row").map(jint).unwrap_or(-1)
                } else {
                    -1
                };
                previous = if wanted > previous { wanted } else { previous + 1 };
                rows[i] = previous;
            }
            let mut back: i64 = i64::MAX;
            for i in (0..n).rev() {
                let cap = if i == n - 1 { MAX_EFFECT_SLOTS as i64 - 1 } else { back - 1 };
                rows[i] = rows[i].min(cap);
                back = rows[i];
            }
            (rows, n)
        };
        let drop_rows_key = {
            let Some(Json::Array(mixer)) = get_mut(root, "mixer") else { continue };
            let track = &mut mixer[t];
            drop_key(track, "slotRows")
        };
        let _ = drop_rows_key;
        if n == 0 {
            continue;
        }
        let mut keep = n;
        for i in 0..n {
            if rows[i] >= OLD_SLOTS as i64 {
                keep = i;
                break;
            }
        }
        for i in keep..n {
            wheres.push(format!("{} \u{203a} {}", names[t], rows[i] + 1));
            detach_targets(root, t as i64, i as i64);
        }
        if keep < n {
            if let Some(Json::Array(mixer)) = get_mut(root, "mixer") {
                if let Some(Json::Array(fx)) = get_mut(&mut mixer[t], "effects") {
                    fx.truncate(keep);
                }
            }
        }
    }
    if !wheres.is_empty() {
        lost.push(Loss {
            text: "This release holds 10 effect slots per insert: the effects in the slots past 10 are left out: {0}",
            detail: list_of(&wheres),
            sound: true,
        });
    }
}

/// A note's ratchets and Condition (note array [21..25]). Ratchets become
/// their strikes as notes of their own; a Condition can't be kept: the note
/// plays on every pass there.
fn note_repeats_for_0131(root: &mut Json, lost: &mut Losses) {
    let mut ratcheted = 0i64;
    let mut conditioned = 0i64;
    if let Some(Json::Array(patterns)) = get_mut(root, "patterns") {
        for p in patterns.iter_mut() {
            let Some(notes_v) = get_mut(p, "notes") else { continue };
            let Json::Array(notes) = notes_v else { continue };
            let mut out: Vec<Json> = Vec::new();
            let mut split = false;
            for n in notes.iter_mut() {
                let Json::Array(fields) = n else {
                    out.push(n.clone());
                    continue;
                };
                if fields.len() <= 21 {
                    out.push(n.clone());
                    continue;
                }
                let ratchets = jint(&fields[21]).clamp(0, MAX_RATCHETS);
                let bend = num_at(fields, 22) as f32;
                let condition = if fields.len() > 23 { jint(&fields[23]) } else { 0 };
                let cycle = if fields.len() > 24 { jint(&fields[24]) } else { 0 };
                if condition != 0 || cycle > 1 {
                    conditioned += 1;
                }
                fields.truncate(21);
                let start = jint(&fields[0]);
                let length = jint(&fields[1]);
                let repeat = if fields.len() > 20 { jint(&fields[20]) } else { 0 };
                if ratchets <= 1 || repeat != 0 || length < ratchets {
                    out.push(n.clone());
                    continue;
                }
                ratcheted += 1;
                split = true;
                let velocity = num_at(fields, 4) as f32;
                // forEachStrike for ratchets (NoteRepeat.h): even parts.
                let count = ratchets as i64;
                for k in 0..count {
                    let from = start + length * k / count;
                    if from >= start + length {
                        break;
                    }
                    let to = (start + length * (k + 1) / count).min(start + length);
                    let strike_len = (to - from).max(1);
                    let mut strike = fields.clone();
                    strike[0] = Json::Number(from as f64);
                    strike[1] = Json::Number(strike_len as f64);
                    // strikeGain: 1 + bend * min(k, count-1) / (count-1); k=0 -> 1.
                    let gain = if bend == 0.0 || count <= 1 || k <= 0 {
                        1.0f32
                    } else {
                        1.0 + bend * (k.min(count - 1) as f32) / ((count - 1) as f32)
                    };
                    let v = if gain == 1.0 {
                        velocity
                    } else {
                        (velocity * gain).clamp(1.0 / 127.0, 1.0)
                    };
                    if v != velocity {
                        strike[4] = Json::Number(((v * 1000.0).round() as i32 as f64) / 1000.0);
                    }
                    out.push(Json::Array(strike));
                }
            }
            if split {
                out.sort_by(|a, b| {
                    let ka = a.get_index(0).map(jint).unwrap_or(0);
                    let kb = b.get_index(0).map(jint).unwrap_or(0);
                    ka.cmp(&kb)
                });
                *notes = out;
            }
        }
    }
    if ratcheted > 0 {
        lost.push(Loss {
            text: "{0} note(s) with ratchets become their strikes as notes of their own (the sound is the same)",
            detail: ratcheted.to_string(),
            sound: false,
        });
    }
    if conditioned > 0 {
        lost.push(Loss {
            text: "{0} note(s) with a Condition (first pass, fill, cycle) play on every pass in this release",
            detail: conditioned.to_string(),
            sound: true,
        });
    }
}

fn to_release_0131(root: &mut Json, lost: &mut Losses) {
    slots_for_0131(root, lost);
    note_repeats_for_0131(root, lost);

    // The channel PITCH target and a desktop 3x Osc's live automation (lines).
    {
        let mut pitch_clips: Vec<String> = Vec::new();
        let mut osc_clips: Vec<String> = Vec::new();
        let mut osc_channels: HashSet<i64> = HashSet::new();
        for_each_channel_mut(root, &mut |c, i| {
            if str_of(c.get("instrument")) == "threeosc" && jint(c.get("engineRev").unwrap_or(&Json::Null)) >= 4 {
                osc_channels.insert(i as i64);
            }
        });
        let is_pitch = |t: &Json| -> bool {
            matches!(t, Json::Array(a) if a.len() >= 4 && jstr(&a[0]) == "channelParam" && jint(&a[3]) == CHANNEL_PITCH_PARAM)
        };
        let is_osc = |t: &Json| -> bool {
            matches!(t, Json::Array(a) if a.len() >= 4 && jstr(&a[0]) == "channelParam"
                && osc_channels.contains(&jint(&a[1])) && threeosc_is_fl_target(jint(&a[3])))
        };
        if let Some(Json::Array(automations)) = root.get("automations") {
            for a in automations {
                if let Some(t) = a.get("target") {
                    if is_pitch(t) {
                        add_once(&mut pitch_clips, str_of(a.get("name")));
                    }
                    if is_osc(t) {
                        add_once(&mut osc_clips, str_of(a.get("name")));
                    }
                }
            }
        }
        if let Some(Json::Array(patterns)) = root.get("patterns") {
            for p in patterns {
                if let Some(Json::Array(lanes)) = p.get("events") {
                    for l in lanes {
                        if let Some(t) = l.get("target") {
                            if is_pitch(t) {
                                add_once(&mut pitch_clips, str_of(p.get("name")));
                            }
                            if is_osc(t) {
                                add_once(&mut osc_clips, str_of(p.get("name")));
                            }
                        }
                    }
                }
            }
        }
        if !pitch_clips.is_empty() {
            lost.push(Loss {
                text: "Automation of a channel's Pitch knob does nothing in this release: {0}",
                detail: list_of(&pitch_clips),
                sound: true,
            });
        }
        if !osc_clips.is_empty() {
            lost.push(Loss {
                text: "Automation of 3x Osc's parameters does nothing in this release: {0}",
                detail: list_of(&osc_clips),
                sound: true,
            });
        }
    }

    // Effector's Kilohearts laws 50 Flanger, 51 Dual Delay, 52 Ensemble.
    {
        let mut ensemble: Vec<String> = Vec::new();
        let mut flanger_delay: Vec<String> = Vec::new();
        for_each_effect_mut(root, &mut |e, wh| {
            let Some(Json::Array(params)) = e.get("params") else { return };
            if str_of(e.get("kind")) != "effector" || params.len() <= KHS_LAW_PARAM {
                return;
            }
            let law = khs_law_of(num_at(params, KHS_LAW_PARAM));
            if law != KhsLaw::Flanger && law != KhsLaw::DualDelay && law != KhsLaw::Ensemble2 {
                return;
            }
            add_once(if law == KhsLaw::Ensemble2 { &mut ensemble } else { &mut flanger_delay }, wh);
            if let Some(Json::Array(params)) = get_mut(e, "params") {
                params.truncate(KHS_LAW_PARAM);
            }
        });
        if !ensemble.is_empty() {
            lost.push(Loss {
                text: "Effector's newer Kilohearts laws (the Comb Filter, Chorus, Trance Gate, Phaser, Distortion, Bitcrush, Frequency Shifter and Ensemble stand-ins) play Effector's own algorithm: {0}",
                detail: list_of(&ensemble),
                sound: true,
            });
        }
        if !flanger_delay.is_empty() {
            lost.push(Loss {
                text: "Effector's Kilohearts Flanger and Dual Delay laws (the kHs Flanger and kHs Dual Delay stand-ins) play Effector's own Flanger and Delay: {0}",
                detail: list_of(&flanger_delay),
                sound: true,
            });
        }
    }

    // engineRev 5: slide velocity/pan on FL natives, SoundFont velocity curve,
    // BooBass velocity (lines naming the channels that have such notes).
    {
        const SLIDING: &[&str] = &["soundfont", "dx10", "beepmap", "granulizer", "fruitkick", "wavetraveller", "boobass", "patcher"];
        let mut rev5: BTreeMap<i64, (String, String)> = BTreeMap::new();
        for_each_channel_mut(root, &mut |c, i| {
            let kind = str_of(c.get("instrument")).to_owned();
            if SLIDING.contains(&kind.as_str())
                && jint(c.get("engineRev").unwrap_or(&Json::Null)) >= 5
            {
                rev5.insert(i as i64, (kind, str_of(c.get("name")).to_owned()));
            }
        });
        let mut slides: Vec<String> = Vec::new();
        let mut fonts: Vec<String> = Vec::new();
        let mut boobass: Vec<String> = Vec::new();
        if !rev5.is_empty() {
            if let Some(Json::Array(patterns)) = root.get("patterns") {
                for p in patterns {
                    if let Some(Json::Array(notes)) = p.get("notes") {
                        for n in notes {
                            let Json::Array(f) = n else { continue };
                            if f.len() <= 4 {
                                continue;
                            }
                            let Some((kind, name)) = rev5.get(&jint(&f[2])) else { continue };
                            let other_velocity = (num_at(f, 4) - 0.78125).abs() > 0.001;
                            if f.len() > 8 && jbool(&f[8]) {
                                add_once(&mut slides, name);
                            }
                            if other_velocity && kind == "soundfont" {
                                add_once(&mut fonts, name);
                            }
                            if other_velocity && kind == "boobass" {
                                add_once(&mut boobass, name);
                            }
                        }
                    }
                }
            }
        }
        if !slides.is_empty() {
            lost.push(Loss {
                text: "Slide notes move only the pitch on these channels in this release, not the velocity and pan: {0}",
                detail: list_of(&slides),
                sound: true,
            });
        }
        if !fonts.is_empty() {
            lost.push(Loss {
                text: "SoundFont channels play low velocities much quieter in this release (the older velocity curve): {0}",
                detail: list_of(&fonts),
                sound: true,
            });
        }
        if !boobass.is_empty() {
            lost.push(Loss {
                text: "BooBass plays every note at full level in this release, whatever its velocity: {0}",
                detail: list_of(&boobass),
                sound: true,
            });
        }
    }

    // Peak/Envelope Controller links before the first value: a line; slots
    // written at engineRev 2.
    {
        let mut controllers: Vec<String> = Vec::new();
        if let Some(Json::Array(automations)) = root.get("automations") {
            for a in automations {
                let Some(Json::Array(src)) = a.get("source") else { continue };
                if src.len() < 4 {
                    continue;
                }
                let track = jint(&src[0]);
                let slot = jint(&src[1]);
                let channel = jint(&src[3]);
                if channel >= 0 {
                    if let Some(c) = root
                        .get("channels")
                        .and_then(|chs| chs.get_index(channel as usize))
                    {
                        if str_of(c.get("instrument")) == "controller"
                            && jint(c.get("engineRev").unwrap_or(&Json::Null)) >= 6
                        {
                            let nm = channel_name(c, channel as usize);
                            add_once(&mut controllers, &nm);
                        }
                    }
                } else if track >= 0 && slot >= 0 {
                    let e = root
                        .get("mixer")
                        .and_then(|m| m.get_index(track as usize))
                        .and_then(|t| t.get("effects"))
                        .and_then(|fx| fx.get_index(slot as usize));
                    if let Some(e) = e {
                        if str_of(e.get("kind")) == "peakController"
                            && jint(e.get("engineRev").unwrap_or(&Json::Null)) >= 3
                        {
                            let nm = insert_name(root.get("mixer").unwrap(), track as usize);
                            add_once(&mut controllers, &nm);
                        }
                    }
                }
            }
        }
        if !controllers.is_empty() {
            lost.push(Loss {
                text: "Peak and Envelope Controller links set their targets from the start in this release, before the controller has sent a value: {0}",
                detail: list_of(&controllers),
                sound: true,
            });
        }
        for_each_effect_mut(root, &mut |e, _wh| {
            if e.get("engineRev").is_some_and(|v| jint(v) > 2) {
                set_key(e, "engineRev", Json::Number(2.0));
            }
        });
    }

    // Kilohearts laws 53..56; Ring Mod 2 goes back to law 8 re-encoded.
    {
        let mut khs: Vec<String> = Vec::new();
        for_each_effect_mut(root, &mut |e, wh| {
            let Some(Json::Array(params)) = e.get("params") else { return };
            if str_of(e.get("kind")) != "effector" || params.len() <= KHS_LAW_PARAM {
                return;
            }
            let law = khs_law_of(num_at(params, KHS_LAW_PARAM));
            if law != KhsLaw::RingMod2 && law != KhsLaw::Formant && law != KhsLaw::Delay && law != KhsLaw::Clipper {
                return;
            }
            add_once(&mut khs, wh);
            if law == KhsLaw::RingMod2 && params.len() > KHS_VALUE_PARAM {
                let hz = num_at(params, KHS_VALUE_PARAM).clamp(0.0, 1.0) * 32768.0;
                if let Some(Json::Array(params)) = get_mut(e, "params") {
                    params[KHS_LAW_PARAM] = Json::Number(khs_law_value(KhsLaw::RingMod));
                    params[KHS_VALUE_PARAM] = Json::Number(khs_ring_hz_value(hz));
                }
                return;
            }
            if let Some(Json::Array(params)) = get_mut(e, "params") {
                params.truncate(KHS_LAW_PARAM);
            }
        });
        if !khs.is_empty() {
            lost.push(Loss {
                text: "Effector's newer Kilohearts laws (the kHs Ring Mod's oversampled path; the kHs Formant Filter, kHs Delay and kHs Clipper stand-ins) play the earlier Ring Mod law and Effector's own Vowel, Delay and Distort: {0}",
                detail: list_of(&khs),
                sound: true,
            });
        }
    }

    for_each_channel_mut(root, &mut |c, _i| {
        if c.get("engineRev").is_some_and(|v| jint(v) > 3) {
            set_key(c, "engineRev", Json::Number(3.0));
        }
    });
}

// ---------------------------------------------------------------------------
// 0.1.31 -> 0.1.30
// ---------------------------------------------------------------------------

/// The Piano roll's key markers keep their keys in "markerKeys" beside each
/// pattern's marker list. 0.1.30 keeps such markers as named markers with no
/// effect: their keys go, the names stay.
fn key_markers_for_0130(root: &mut Json, lost: &mut Losses) {
    let mut key_markers = 0i64;
    if let Some(Json::Array(patterns)) = get_mut(root, "patterns") {
        for p in patterns.iter_mut() {
            if p.is_object() {
                if let Some(Json::Array(keys)) = p.get("markerKeys") {
                    key_markers += keys.len() as i64;
                }
                drop_key(p, "markerKeys");
            }
        }
    }
    if key_markers > 0 {
        lost.push(Loss {
            text: "{0} key marker(s) in the Piano roll keep their names but not their keys (the rows show the Piano roll's own scale)",
            detail: key_markers.to_string(),
            sound: false,
        });
    }
}

/// JSFX scripts (hosted plugins of the "JSFX" format, which 0.1.30 and older
/// do not have): every JSFX slot becomes empty — a switched-off Utility on an
/// insert (its automation detached), an empty Sampler on a channel.
fn jsfx_for_0130(root: &mut Json, lost: &mut Losses) {
    fn is_jsfx(plugin: &Json) -> bool {
        str_of(plugin.get("id")).starts_with("JSFX-")
    }
    fn empty(e: &mut Json) {
        set_key(e, "kind", Json::String("utility".into()));
        set_key(e, "on", Json::Bool(false));
        set_key(e, "params", Json::Array(Vec::new()));
        for gone in ["plugin", "mix", "engineRev", "displayView", "abOther", "abB", "ara"] {
            drop_key(e, gone);
        }
    }
    let names: Vec<String> = match root.get("mixer") {
        Some(Json::Array(mixer)) => (0..mixer.len()).map(|t| insert_name(&Json::Array(mixer.clone()), t)).collect(),
        _ => Vec::new(),
    };
    let mut wheres: Vec<String> = Vec::new();
    let mut slots: Vec<(i64, i64)> = Vec::new();
    if let Some(Json::Array(mixer)) = get_mut(root, "mixer") {
        for (t, track) in mixer.iter_mut().enumerate() {
            if let Some(Json::Array(fx)) = get_mut(track, "effects") {
                for (s, e) in fx.iter_mut().enumerate() {
                    if str_of(e.get("kind")) == "plugin" && e.get("plugin").is_some_and(is_jsfx) {
                        add_once(&mut wheres, &format!("{} \u{203a} {}", names[t], s + 1));
                        empty(e);
                        slots.push((t as i64, s as i64));
                    }
                }
            }
        }
    }
    for (t, s) in slots {
        detach_targets(root, t, s);
    }
    for_each_effect_mut(root, &mut |e, wh| {
        if str_of(e.get("kind")) == "plugin" && e.get("plugin").is_some_and(is_jsfx) {
            add_once(&mut wheres, wh);
            empty(e);
        }
    });
    for_each_channel_mut(root, &mut |c, i| {
        if str_of(c.get("instrument")) != "plugin" || !c.get("plugin").is_some_and(is_jsfx) {
            return;
        }
        let nm = channel_name(c, i);
        add_once(&mut wheres, &nm);
        set_key(c, "instrument", Json::String("sampler".into()));
        drop_key(c, "plugin");
        drop_key(c, "pluginState");
        drop_key(c, "samplePath");
        drop_key(c, "sample");
    });
    if !wheres.is_empty() {
        lost.push(Loss {
            text: "JSFX scripts are not in this release: their slots become empty (a switched-off Utility on an insert, an empty Sampler on a channel): {0}",
            detail: list_of(&wheres),
            sound: true,
        });
    }
}

fn to_release_0130(root: &mut Json, lost: &mut Losses) {
    jsfx_for_0130(root, lost);

    // LYNX Model: an empty Sampler keeps the channel, its notes and routing.
    {
        let mut lynx_model: Vec<String> = Vec::new();
        for_each_channel_mut(root, &mut |c, i| {
            if !instrument_is(c, "lynxmodel") {
                return;
            }
            lynx_model.push(channel_name(c, i));
            set_key(c, "instrument", Json::String("sampler".into()));
            drop_key(c, "modelParams");
            drop_key(c, "pluginState");
            drop_key(c, "samplePath");
            drop_key(c, "sample");
        });
        if !lynx_model.is_empty() {
            lost.push(Loss {
                text: "LYNX Model is not in this release: its channels become empty Samplers and play nothing: {0}",
                detail: list_of(&lynx_model),
                sound: true,
            });
        }
    }

    // Automation clips linked to several controls: the links' own scales go.
    {
        let mut with_clips: HashSet<i64> = HashSet::new();
        for_each_clip_mut(root, &mut |c| {
            if c.len() >= 7 && jint(&c[5]) == 2 {
                with_clips.insert(jint(&c[6]));
            }
        });
        fn var_part(v: &Json) -> String {
            match v {
                Json::String(s) => s.clone(),
                Json::Number(n) => {
                    if n.fract() == 0.0 && n.abs() < 9.0e15 {
                        format!("{}", *n as i64)
                    } else {
                        format!("{n}")
                    }
                }
                Json::Bool(b) => if *b { "1".into() } else { "0".into() },
                _ => String::new(),
            }
        }
        fn target_key(t: &Json) -> String {
            match t {
                Json::Array(a) if a.len() >= 4 => format!(
                    "{}/{}/{}/{}",
                    var_part(&a[0]), var_part(&a[1]), var_part(&a[2]), var_part(&a[3])
                ),
                _ => String::new(),
            }
        }
        let mut drivers: HashMap<String, i64> = HashMap::new();
        if let Some(Json::Array(automations)) = root.get("automations") {
            for (i, a) in automations.iter().enumerate() {
                if !with_clips.contains(&(i as i64)) {
                    continue;
                }
                match a.get("links") {
                    Some(Json::Array(links)) if !links.is_empty() => {
                        let own: HashSet<String> = links.iter().map(target_key).collect();
                        for k in own {
                            *drivers.entry(k).or_insert(0) += 1;
                        }
                    }
                    _ => {
                        if !has(a, "source") {
                            let k = a.get("target").map(target_key).unwrap_or_default();
                            *drivers.entry(k).or_insert(0) += 1;
                        }
                    }
                }
            }
        }
        let mut changed: Vec<String> = Vec::new();
        if let Some(Json::Array(automations)) = get_mut(root, "automations") {
            for (i, a) in automations.iter_mut().enumerate() {
                let Some(links_v) = get_mut(a, "links") else { continue };
                let Json::Array(links) = links_v else { continue };
                let mut scaled = false;
                let mut shared = false;
                for l in links.iter_mut() {
                    if let Json::Array(fields) = l {
                        if fields.len() > 5 {
                            fields.truncate(5);
                            scaled = true;
                        }
                        shared = shared || (with_clips.contains(&(i as i64)) && drivers.get(&target_key(l)).copied().unwrap_or(0) > 1);
                    }
                }
                if (scaled && with_clips.contains(&(i as i64))) || shared {
                    changed.push(format!("\"{}\"", str_of(a.get("name"))));
                }
            }
        }
        if !changed.is_empty() {
            lost.push(Loss {
                text: "Automation clips linked to several controls move them 1:1 and win over the other clips of those controls: {0}",
                detail: list_of(&changed),
                sound: true,
            });
        }
    }

    // Effector's newer Kilohearts laws (codes 41..): [12..] are cut.
    {
        let mut laws: Vec<String> = Vec::new();
        let mut nonlinear: Vec<String> = Vec::new();
        let mut flanger_delay: Vec<String> = Vec::new();
        for_each_effect_mut(root, &mut |e, wh| {
            let Some(Json::Array(params)) = e.get("params") else { return };
            if str_of(e.get("kind")) != "effector" || params.len() <= KHS_LAW_PARAM {
                return;
            }
            let law = khs_law_of(num_at(params, KHS_LAW_PARAM));
            if khs_law_code(law) < 41 {
                return;
            }
            add_once(
                match law {
                    KhsLaw::NonlinearFilter => &mut nonlinear,
                    KhsLaw::Flanger | KhsLaw::DualDelay => &mut flanger_delay,
                    _ => &mut laws,
                },
                wh,
            );
            if let Some(Json::Array(params)) = get_mut(e, "params") {
                params.truncate(KHS_LAW_PARAM);
            }
        });
        if !laws.is_empty() {
            lost.push(Loss {
                text: "Effector's newer Kilohearts laws (the Comb Filter, Chorus, Trance Gate, Phaser, Distortion, Bitcrush, Frequency Shifter and Ensemble stand-ins) play Effector's own algorithm: {0}",
                detail: list_of(&laws),
                sound: true,
            });
        }
        if !nonlinear.is_empty() {
            lost.push(Loss {
                text: "Effector's Kilohearts Nonlinear Filter law (the kHs Nonlinear Filter stand-in) plays Effector's own Filter: {0}",
                detail: list_of(&nonlinear),
                sound: true,
            });
        }
        if !flanger_delay.is_empty() {
            lost.push(Loss {
                text: "Effector's Kilohearts Flanger and Dual Delay laws (the kHs Flanger and kHs Dual Delay stand-ins) play Effector's own Flanger and Delay: {0}",
                detail: list_of(&flanger_delay),
                sound: true,
            });
        }
    }

    // Helix round 4: the fourth state block is cut, revision taken back to 3.
    {
        let mut helix4: Vec<String> = Vec::new();
        for_each_channel_mut(root, &mut |c, i| {
            if str_of(c.get("instrument")) != "helix" {
                return;
            }
            let text = str_of(c.get("modelParams")).to_owned();
            let mut values: Vec<String> = text.split_whitespace().map(|s| s.to_owned()).collect();
            if values.len() <= WT_EXT4_BASE {
                return;
            }
            let at = |k: usize, values: &[String]| values.get(k).and_then(|s| s.parse::<f64>().ok()).unwrap_or(0.0);
            if at(WT_REVISION_INDEX, &values) >= 3.5
                && (at(WT_EXT4_BASE + WT_EXT4_GRAIN_UNISON, &values).round() > 1.0
                    || at(WT_EXT4_BASE + WT_EXT4_SPEC_UNISON, &values).round() > 1.0
                    || at(WT_EXT4_BASE + WT_EXT4_GRAIN_REVERSE, &values) > 0.0)
            {
                add_once(&mut helix4, &channel_name(c, i));
            }
            values.truncate(WT_EXT4_BASE);
            if at(WT_REVISION_INDEX, &values) > WT_REVISION_190MT {
                values[WT_REVISION_INDEX] = "3".to_owned();
            }
            set_key(c, "modelParams", Json::String(values.join(" ")));
        });
        if !helix4.is_empty() {
            lost.push(Loss {
                text: "Helix's unison on the granular and spectral oscillators and its reverse grains play one voice, forwards (their automation does nothing): {0}",
                detail: list_of(&helix4),
                sound: true,
            });
        }
    }

    // An export of the song follows its Start / Marker skip markers.
    if drop_key(root, "exportMarkers") {
        let mut followed = false;
        if let Some(Json::Array(arrangements)) = root.get("arrangements") {
            for a in arrangements {
                if let Some(Json::Array(markers)) = a.get("markers") {
                    for m in markers {
                        if let Json::Array(fields) = m {
                            if fields.len() >= 5 {
                                followed = followed || jint(&fields[4]) == 2 || (jint(&fields[4]) == 5 && jint(&fields[0]) > 0);
                            }
                        }
                    }
                }
            }
        }
        if followed {
            lost.push(Loss {
                text: "The export plays the song straight through in this release (from bar 1, past the skip markers)",
                detail: String::new(),
                sound: true,
            });
        }
    }

    // FL's slide of the note properties; a Slide arpeggio's first note.
    if drop_key(root, "slideNoteProps") {
        let mut moving = 0i64;
        let mut chords = 0i64;
        if let Some(Json::Array(patterns)) = root.get("patterns") {
            for p in patterns {
                let Some(Json::Array(notes)) = p.get("notes") else { continue };
                struct Props { channel: i64, velocity: f64, pan: f64, mod_x: f64, mod_y: f64, slide: bool }
                let props: Vec<Props> = notes
                    .iter()
                    .filter_map(|n| match n {
                        Json::Array(f) if f.len() >= 5 => Some(Props {
                            channel: jint(&f[2]),
                            velocity: num_at(f, 4),
                            pan: if f.len() >= 8 { num_at(f, 5) } else { 0.0 },
                            mod_x: if f.len() >= 13 { num_at(f, 11) } else { 0.5 },
                            mod_y: if f.len() >= 13 { num_at(f, 12) } else { 0.5 },
                            slide: f.len() >= 9 && jbool(&f[8]),
                        }),
                        _ => None,
                    })
                    .collect();
                for s in &props {
                    if s.slide
                        && props.iter().any(|n| {
                            !n.slide && n.channel == s.channel
                                && (n.velocity != s.velocity || n.pan != s.pan || n.mod_x != s.mod_x || n.mod_y != s.mod_y)
                        })
                    {
                        moving += 1;
                    }
                }
                struct Span { start: f64, end: f64, channel: i64, key: i64, colour: i64, slide: bool }
                let spans: Vec<Span> = notes
                    .iter()
                    .filter_map(|n| match n {
                        Json::Array(f) if f.len() >= 5 => Some(Span {
                            start: num_at(f, 0),
                            end: num_at(f, 0) + num_at(f, 1),
                            channel: jint(&f[2]),
                            key: jint(&f[3]),
                            colour: if f.len() >= 14 { jint(&f[13]) } else { 0 },
                            slide: f.len() >= 9 && jbool(&f[8]),
                        }),
                        _ => None,
                    })
                    .collect();
                for s in &spans {
                    if !s.slide {
                        continue;
                    }
                    let mut first: Option<i64> = None;
                    for n in &spans {
                        if !n.slide && n.channel == s.channel && n.start <= s.start && n.end > s.start {
                            if n.colour != s.colour || (first.is_some() && n.key != first.unwrap()) {
                                chords += 1;
                                break;
                            }
                            first = Some(n.key);
                        }
                    }
                }
            }
        }
        if moving > 0 {
            lost.push(Loss {
                text: "{0} slide note(s) move only the pitch: the sounding notes keep their velocity, pan and Mod X / Y (FL's slide of the note properties)",
                detail: moving.to_string(),
                sound: true,
            });
        }
        if chords > 0 {
            lost.push(Loss {
                text: "{0} slide note(s) over chords or notes of other colours take every held note to the slide note's key (FL moves only its colour's notes, all by one interval)",
                detail: chords.to_string(),
                sound: true,
            });
        }
        let mut slide_arps = 0i64;
        for_each_channel_mut(root, &mut |c, _i| {
            // C++ shape: "arpFl" {"slide": true}; lynx-app shape: "arp" {"slide": ..}.
            let slide = c
                .get("arpFl")
                .and_then(|a| a.get("slide"))
                .is_some_and(jbool)
                || c.get("arp").and_then(|a| a.get("slide")).is_some_and(jbool);
            if slide {
                slide_arps += 1;
            }
        });
        if slide_arps > 0 {
            lost.push(Loss {
                text: "{0} channel(s) with a Slide arpeggio start it at the velocity of the note it plays first, not of the first note held",
                detail: slide_arps.to_string(),
                sound: true,
            });
        }
    }

    // The toolbar's main (monitor) volume.
    if let Some(main) = root.get("mainVolume").cloned() {
        if drop_key(root, "mainVolume") && (jnum(&main) - UNITY_FADER).abs() > 1.0e-6 {
            lost.push(Loss {
                text: "The main (monitor) volume of the toolbar; exports and the mix are the same",
                detail: String::new(),
                sound: false,
            });
        }
    }

    // Gross Beat's ninth parameter (the scratch dial's time offset).
    {
        let mut scratched: Vec<String> = Vec::new();
        for_each_effect_mut(root, &mut |e, wh| {
            let Some(Json::Array(params)) = e.get("params") else { return };
            if str_of(e.get("kind")) != "grossBeat" || params.len() <= 8 {
                return;
            }
            if num_at(params, 8) != 0.0 {
                add_once(&mut scratched, wh);
            }
            if let Some(Json::Array(params)) = get_mut(e, "params") {
                params.truncate(8);
            }
        });
        if !scratched.is_empty() {
            lost.push(Loss {
                text: "Gross Beat's scratch offset (Time offset (scratching)) plays without the offset: {0}",
                detail: list_of(&scratched),
                sound: true,
            });
        }
    }

    // SimSynth's velocity law (engineRev 2).
    {
        let mut simsynth: Vec<String> = Vec::new();
        for_each_channel_mut(root, &mut |c, i| {
            if str_of(c.get("instrument")) == "simsynth" && jint(c.get("engineRev").unwrap_or(&Json::Null)) >= 2 {
                set_key(c, "engineRev", Json::Number(1.0));
                let nm = channel_name(c, i);
                add_once(&mut simsynth, &nm);
            }
        });
        if !simsynth.is_empty() {
            lost.push(Loss {
                text: "SimSynth plays every note at full level in this release (the note velocity is left out): {0}",
                detail: list_of(&simsynth),
                sound: true,
            });
        }
    }

    // The tracker editor's view settings.
    if drop_key(root, "tracker") {
        lost.push(Loss {
            text: "The tracker's view settings (rows per beat, columns, track groups) are left out; the notes are unchanged",
            detail: String::new(),
            sound: false,
        });
    }

    // Track clips and "Clips own their notes".
    {
        let mut track_clips = 0i64;
        if let Some(Json::Array(patterns)) = get_mut(root, "patterns") {
            for p in patterns.iter_mut() {
                if p.is_object() && drop_key(p, "trackClip") {
                    track_clips += 1;
                }
            }
        }
        let own_tracks = drop_key(root, "playlistOwnClips");
        if track_clips > 0 || own_tracks {
            lost.push(Loss {
                text: "{0} track clip(s) show as ordinary patterns, and instrument tracks lose \"Clips own their notes\"",
                detail: track_clips.to_string(),
                sound: false,
            });
        }
    }

    // Live's Solo / Cue.
    {
        let mut cue = false;
        if let Some(grid) = get_mut(root, "clipGrid") {
            cue = drop_key(grid, "cue") || cue;
        }
        if let Some(Json::Array(mixer)) = get_mut(root, "mixer") {
            for t in mixer.iter_mut() {
                if t.is_object() {
                    cue = drop_key(t, "cue") || cue;
                }
            }
        }
        if cue {
            lost.push(Loss {
                text: "Live's Solo/Cue settings (Cue mode, Cue Out, Cue Volume and the tracks' Cue switches); the Main mix plays the same",
                detail: String::new(),
                sound: false,
            });
        }
    }

    key_markers_for_0130(root, lost);

    // FL's step notes on generators, held ("heldNotes").
    {
        let mut held = 0i64;
        if let Some(Json::Array(patterns)) = get_mut(root, "patterns") {
            for p in patterns.iter_mut() {
                if !p.is_object() {
                    continue;
                }
                if let Some(Json::Array(h)) = p.get("heldNotes") {
                    let notes_snapshot = p.get("notes").cloned();
                    for at in h.iter() {
                        let idx = jint(at);
                        let note = if idx >= 0 {
                            notes_snapshot.as_ref().and_then(|n| n.get_index(idx as usize))
                        } else {
                            None
                        };
                        let is_slide = note.and_then(|n| n.get_index(8)).is_some_and(jbool);
                        held += if note.is_none() || is_slide { 0 } else { 1 };
                        if note.is_none() {
                            held += 1;
                        }
                    }
                }
                drop_key(p, "heldNotes");
            }
        }
        if held > 0 {
            lost.push(Loss {
                text: "{0} FL step note(s) on generators end after one step (FL lets them sound on)",
                detail: held.to_string(),
                sound: true,
            });
        }
    }

    // The Sections lane: each section becomes a plain Playlist marker.
    {
        let mut converted = 0i64;
        if let Some(Json::Array(arrangements)) = get_mut(root, "arrangements") {
            for a in arrangements.iter_mut() {
                if !a.is_object() {
                    continue;
                }
                let Some(list) = a.get("sections").cloned() else { continue };
                if !drop_key(a, "sections") {
                    continue;
                }
                let Json::Array(sections) = list else { continue };
                let mut markers: Vec<Json> = match a.get("markers") {
                    Some(Json::Array(m)) => m.clone(),
                    _ => Vec::new(),
                };
                for sec in &sections {
                    let Json::Array(f) = sec else { continue };
                    if f.len() < 3 {
                        continue;
                    }
                    let tick = jint(&f[0]);
                    let name = jstr(&f[2]).to_owned();
                    let there = markers.iter().any(|m| match m {
                        Json::Array(mf) if mf.len() >= 4 => {
                            jint(&mf[0]) == tick
                                && jstr(&mf[1]) == name
                                && jint(&mf[2]) == 0
                                && (mf.len() < 5 || jint(&mf[4]) == 0)
                        }
                        _ => false,
                    });
                    if !there {
                        markers.push(Json::Array(vec![
                            Json::Number(tick as f64),
                            Json::String(name),
                            Json::Number(0.0),
                            Json::Number(4.0),
                        ]));
                    }
                    converted += 1;
                }
                markers.sort_by(|x, y| {
                    let kx = x.get_index(0).map(jint).unwrap_or(0);
                    let ky = y.get_index(0).map(jint).unwrap_or(0);
                    kx.cmp(&ky)
                });
                set_key(a, "markers", Json::Array(markers));
            }
        }
        if converted > 0 {
            lost.push(Loss {
                text: "{0} song section(s) of the Sections lane become plain Playlist markers at their starts",
                detail: converted.to_string(),
                sound: false,
            });
        }
    }

    // The Chord lane: each chord becomes a plain Playlist marker.
    {
        let mut converted = 0i64;
        if let Some(Json::Array(arrangements)) = get_mut(root, "arrangements") {
            for a in arrangements.iter_mut() {
                if !a.is_object() {
                    continue;
                }
                let Some(list) = a.get("chords").cloned() else { continue };
                if !drop_key(a, "chords") {
                    continue;
                }
                let Json::Array(chords) = list else { continue };
                let mut markers: Vec<Json> = match a.get("markers") {
                    Some(Json::Array(m)) => m.clone(),
                    _ => Vec::new(),
                };
                for v in &chords {
                    let Json::Array(f) = v else { continue };
                    if f.len() < 4 {
                        continue;
                    }
                    let root_pc = jint(&f[2]);
                    let quality = jint(&f[3]).clamp(0, 6);
                    let extensions: Vec<i64> = if f.len() >= 5 {
                        match &f[4] {
                            Json::Array(ext) => ext.iter().map(jint).collect(),
                            _ => Vec::new(),
                        }
                    } else {
                        Vec::new()
                    };
                    let bass = if f.len() >= 6 { jint(&f[5]) } else { -1 };
                    let tick = jint(&f[0]);
                    let name = chord_name(root_pc, quality, &extensions, bass);
                    let there = markers.iter().any(|m| match m {
                        Json::Array(mf) if mf.len() >= 4 => {
                            jint(&mf[0]) == tick && jstr(&mf[1]) == name && jint(&mf[2]) == 0
                        }
                        _ => false,
                    });
                    if !there {
                        markers.push(Json::Array(vec![
                            Json::Number(tick as f64),
                            Json::String(name),
                            Json::Number(0.0),
                            Json::Number(4.0),
                        ]));
                    }
                    converted += 1;
                }
                markers.sort_by(|x, y| {
                    let kx = x.get_index(0).map(jint).unwrap_or(0);
                    let ky = y.get_index(0).map(jint).unwrap_or(0);
                    kx.cmp(&ky)
                });
                set_key(a, "markers", Json::Array(markers));
            }
        }
        if converted > 0 {
            lost.push(Loss {
                text: "{0} chord(s) of the Chord lane become plain Playlist markers at their starts",
                detail: converted.to_string(),
                sound: false,
            });
        }
        let mut following = 0i64;
        for_each_channel_mut(root, &mut |c, _i| {
            if drop_key(c, "followChords") {
                following += 1;
            }
        });
        if following > 0 {
            lost.push(Loss {
                text: "{0} channel(s) followed the Chord lane; they play their patterns' own notes",
                detail: following.to_string(),
                sound: true,
            });
        }
    }

    // FL's wrapper GUI settings on every plugin reference.
    {
        let mut editors: Vec<String> = Vec::new();
        fn walk(v: &mut Json, editors: &mut Vec<String>) {
            match v {
                Json::Array(items) => {
                    for item in items.iter_mut() {
                        walk(item, editors);
                    }
                }
                Json::Object(_) => {
                    let name = str_of(v.get("name")).to_owned();
                    let dpi = drop_key(v, "dpiAware");
                    let dims = drop_key(v, "scaleEditorDimensions");
                    if dpi || dims {
                        add_once(editors, if name.is_empty() { "?" } else { &name });
                    }
                    if let Json::Object(m) = v {
                        for (_, value) in m.iter_mut() {
                            walk(value, editors);
                        }
                    }
                }
                _ => {}
            }
        }
        walk(root, &mut editors);
        if !editors.is_empty() {
            lost.push(Loss {
                text: "FL's wrapper GUI settings (DPI aware off, Scale editor dimensions) are left out: these plugin windows open with the default ones: {0}",
                detail: list_of(&editors),
                sound: false,
            });
        }
    }

    // The Simple layout's "Duck under..." slots (a view line only).
    {
        let mut ducks = 0i64;
        for_each_effect_mut(root, &mut |e, _wh| {
            if str_of(e.get("kind")) == "fruityLimiter" && jint(e.get("goal").unwrap_or(&Json::Null)) == 9 {
                ducks += 1;
            }
        });
        if ducks > 0 {
            lost.push(Loss {
                text: "{0} \"Duck under...\" effect(s) of the Simple layout show as an ordinary Fruity Limiter with its side input (the sound is the same)",
                detail: ducks.to_string(),
                sound: false,
            });
        }
    }

    // Effect engineRev 2 written at 1; channel smartDisable dropped (no lines).
    for_each_effect_mut(root, &mut |e, _wh| {
        if e.get("engineRev").is_some_and(|v| jint(v) > 1) {
            set_key(e, "engineRev", Json::Number(1.0));
        }
    });
    for_each_channel_mut(root, &mut |c, _i| {
        drop_key(c, "smartDisable");
    });

    // Key/MIDI mappings of Overdub, the Loop switch, Punch-In/Out.
    if let Some(Json::Array(mappings)) = get_mut(root, "remoteMappings") {
        let mut newer = 0i64;
        let mut i = mappings.len();
        while i > 0 {
            i -= 1;
            let action = mappings[i].get("action").map(jint).unwrap_or(-1);
            if action > LAUNCH_SELECTED_CLIP {
                mappings.remove(i);
                newer += 1;
            }
        }
        if mappings.is_empty() {
            drop_key(root, "remoteMappings");
        }
        if newer > 0 {
            lost.push(Loss {
                text: "{0} key / MIDI mapping(s) of Overdub, the Loop switch, Punch-in or Punch-out are left out",
                detail: newer.to_string(),
                sound: false,
            });
        }
    }

    // The automation clips' rows in the Channel rack (no line).
    if let Some(Json::Array(automations)) = get_mut(root, "automations") {
        for a in automations.iter_mut() {
            if a.is_object() {
                drop_key(a, "rackSlot");
            }
        }
    }

    // Hidden Playlist tracks. lynx-app shape: per-track "hidden" flag.
    {
        let root_count = match root.get("playlistTracksHidden") {
            Some(Json::Array(a)) => Some(a.len() as i64),
            _ => None,
        };
        if let Some(count) = root_count {
            drop_key(root, "playlistTracksHidden");
            lost.push(Loss {
                text: "{0} hidden Playlist track(s) show again",
                detail: count.to_string(),
                sound: false,
            });
        } else if let Some(Json::Array(tracks)) = get_mut(root, "playlistTracks") {
            let mut count = 0i64;
            for t in tracks.iter_mut() {
                if let Some(v) = get_mut(t, "hidden") {
                    if jbool(v) {
                        count += 1;
                    }
                    *v = Json::Bool(false);
                }
            }
            if count > 0 {
                lost.push(Loss {
                    text: "{0} hidden Playlist track(s) show again",
                    detail: count.to_string(),
                    sound: false,
                });
            }
        }
    }

    // Deactivated channels and inserts come back muted.
    {
        let mut units: Vec<String> = Vec::new();
        for_each_channel_mut(root, &mut |c, i| {
            if drop_key(c, "deactivated") {
                units.push(channel_name(c, i));
                set_key(c, "muted", Json::Bool(true));
            }
        });
        let names: Vec<String> = match root.get("mixer") {
            Some(Json::Array(mixer)) => (0..mixer.len()).map(|t| insert_name(&Json::Array(mixer.clone()), t)).collect(),
            _ => Vec::new(),
        };
        if let Some(Json::Array(mixer)) = get_mut(root, "mixer") {
            for (t, track) in mixer.iter_mut().enumerate() {
                if track.is_object() && drop_key(track, "deactivated") {
                    units.push(names[t].clone());
                    set_key(track, "muted", Json::Bool(true));
                }
            }
        }
        if !units.is_empty() {
            lost.push(Loss {
                text: "Deactivated channels and inserts load their plugins again and come back muted: {0}",
                detail: list_of(&units),
                sound: false,
            });
        }
    }

    // Automation clip rows: their steps/notes, MIN/MAX knobs, muted clips.
    {
        let mut triggers = 0i64;
        if let Some(Json::Array(patterns)) = get_mut(root, "patterns") {
            for p in patterns.iter_mut() {
                if p.is_object() {
                    if let Some(Json::Array(notes)) = p.get("autoNotes") {
                        triggers += notes.len() as i64;
                    }
                    drop_key(p, "autoNotes");
                }
            }
        }
        if triggers > 0 {
            lost.push(Loss {
                text: "{0} step(s) or note(s) on automation clip rows start no clip (the clips in the Playlist play as before)",
                detail: triggers.to_string(),
                sound: true,
            });
        }
        let mut muted: Vec<String> = Vec::new();
        let mut lfo_range = false;
        if let Some(Json::Array(automations)) = get_mut(root, "automations") {
            for a in automations.iter_mut() {
                if !a.is_object() {
                    continue;
                }
                if let Some(Json::Array(range)) = a.get("range").cloned() {
                    if range.len() >= 4 {
                        let (r_min, r_max, p_min, p_max) =
                            (num_at(&range, 0), num_at(&range, 1), num_at(&range, 2), num_at(&range, 3));
                        if r_min != p_min || r_max != p_max {
                            if let Some(Json::Array(points)) = get_mut(a, "points") {
                                for pt in points.iter_mut() {
                                    if let Json::Array(fields) = pt {
                                        if fields.len() >= 2 {
                                            let span = p_max - p_min;
                                            let x = if span.abs() > 1.0e-9 {
                                                (num_at(fields, 1) - p_min) / span
                                            } else {
                                                0.0
                                            };
                                            let v = (r_min + (r_max - r_min) * x).clamp(0.0, 1.0);
                                            fields[1] = Json::Number((v * 10000.0).round() / 10000.0);
                                        }
                                    }
                                }
                            }
                            if let Some(Json::Array(lfo)) = a.get("lfo") {
                                if !lfo.is_empty() && jbool(&lfo[0]) {
                                    lfo_range = true;
                                }
                            }
                        }
                        drop_key(a, "range");
                    }
                }
                if drop_key(a, "muted") {
                    muted.push(str_of(a.get("name")).to_owned());
                    set_key(
                        a,
                        "target",
                        Json::Array(vec![Json::String("none".into()), Json::Number(0.0), Json::Number(0.0), Json::Number(0.0)]),
                    );
                }
            }
        }
        if lfo_range {
            lost.push(Loss {
                text: "An automation clip's LFO keeps the clip's first range (its MIN / MAX knobs are written into the points)",
                detail: String::new(),
                sound: true,
            });
        }
        if !muted.is_empty() {
            lost.push(Loss {
                text: "Muted automation clips lose their target, so they stay silent: {0}",
                detail: list_of(&muted),
                sound: false,
            });
        }
    }

    // Stage-2 modulators and hosted-plugin modulation routes.
    {
        let mut kinds: Vec<String> = Vec::new();
        let mut hosted: Vec<String> = Vec::new();
        if let Some(Json::Array(more)) = root.get("modulators190ox") {
            for m in more {
                let kind = m.get("kind").map(jint).unwrap_or(0).clamp(0, 7) as usize;
                add_once(&mut kinds, &format!("{} ({})", str_of(m.get("name")), MOD_KIND_NAMES[kind]));
            }
        }
        drop_key(root, "modulators190ox");
        if let Some(Json::Array(mods)) = get_mut(root, "modulators") {
            for m in mods.iter_mut() {
                if !m.is_object() {
                    continue;
                }
                drop_key(m, "at");
                drop_key(m, "host");
                let nm = str_of(m.get("name")).to_owned();
                if let Some(Json::Array(routes)) = get_mut(m, "routes") {
                    let mut i = routes.len();
                    while i > 0 {
                        i -= 1;
                        let hosted_route = matches!(&routes[i], Json::Array(r) if r.len() >= 6);
                        if hosted_route {
                            routes.remove(i);
                            add_once(&mut hosted, &nm);
                        }
                    }
                }
            }
        }
        let mut macro_clips = 0i64;
        if let Some(Json::Array(automations)) = get_mut(root, "automations") {
            for a in automations.iter_mut() {
                let is_macro = a.get("target").is_some_and(|t| match t {
                    Json::Array(items) => !items.is_empty() && jstr(&items[0]) == "modulatorMacro",
                    _ => false,
                });
                if is_macro {
                    set_key(
                        a,
                        "target",
                        Json::Array(vec![Json::String("none".into()), Json::Number(0.0), Json::Number(0.0), Json::Number(0.0)]),
                    );
                    macro_clips += 1;
                }
            }
        }
        if !kinds.is_empty() {
            lost.push(Loss {
                text: "These modulators are not in this release (it has LFO modulators only): their targets keep their own values: {0}",
                detail: list_of(&kinds),
                sound: true,
            });
        }
        if !hosted.is_empty() {
            lost.push(Loss {
                text: "Modulation of hosted plugins' parameters is not in this release: these modulators move LYNX's own controls only: {0}",
                detail: list_of(&hosted),
                sound: true,
            });
        }
        if macro_clips > 0 {
            lost.push(Loss {
                text: "{0} automation clip(s) of a Macro modulator's knob stay as unlinked clips",
                detail: macro_clips.to_string(),
                sound: true,
            });
        }
    }

    // An ARA plugin on a mixer insert plays as an ordinary insert effect.
    {
        let mut inserts: Vec<String> = Vec::new();
        for_each_effect_mut(root, &mut |e, wh| {
            if drop_key(e, "ara") {
                add_once(&mut inserts, wh);
            }
        });
        if !inserts.is_empty() {
            lost.push(Loss {
                text: "ARA plugins on mixer inserts play as ordinary insert effects in this release (the audio clips routed there play without their edits): {0}",
                detail: list_of(&inserts),
                sound: true,
            });
        }
    }

    // Controls several patterns drive; notes' own curves in Playlist clips.
    {
        let mut lane_patterns: BTreeMap<String, Vec<String>> = BTreeMap::new();
        let mut curved_in_clips: Vec<String> = Vec::new();
        let mut placed: HashSet<i64> = HashSet::new();
        if let Some(Json::Array(clips)) = root.get("playlist") {
            for c in clips {
                if let Json::Array(f) = c {
                    if f.len() >= 6 && jint(&f[5]) == 0 {
                        placed.insert(jint(&f[0]));
                    }
                }
            }
        }
        if let Some(Json::Array(patterns)) = root.get("patterns") {
            for (pi, p) in patterns.iter().enumerate() {
                let name = if str_of(p.get("name")).is_empty() {
                    format!("Pattern {}", pi + 1)
                } else {
                    str_of(p.get("name")).to_owned()
                };
                if let Some(Json::Array(lanes)) = p.get("events") {
                    for l in lanes {
                        if let Some(Json::Array(events)) = l.get("events") {
                            if !events.is_empty() {
                                let key = l.get("target").map(json_write).unwrap_or_default();
                                let v = lane_patterns.entry(key).or_default();
                                add_once(v, &name);
                            }
                        }
                    }
                }
                if placed.contains(&(pi as i64)) {
                    if let Some(Json::Array(notes)) = p.get("notes") {
                        let any = notes.iter().any(|n| match n {
                            Json::Array(f) => f.len() > 19 && !matches!(f[19], Json::Null),
                            _ => false,
                        });
                        if any {
                            add_once(&mut curved_in_clips, &name);
                        }
                    }
                }
            }
        }
        let mut shared: Vec<String> = Vec::new();
        for (_target, names) in &lane_patterns {
            if names.len() > 1 {
                for n in names {
                    add_once(&mut shared, n);
                }
            }
        }
        if !shared.is_empty() {
            lost.push(Loss {
                text: "Controls that several patterns' event lanes drive follow only the last pattern's lane in this release: {0}",
                detail: list_of(&shared),
                sound: true,
            });
        }
        if !curved_in_clips.is_empty() {
            lost.push(Loss {
                text: "In Song mode these patterns' notes play without their own pitch / timbre / pressure curves in this release: {0}",
                detail: list_of(&curved_in_clips),
                sound: true,
            });
        }
    }

    // The automation write mode; the range on chosen tracks.
    if let Some(mode) = root.get("automationWriteMode").map(|v| jstr(v).to_owned()) {
        if !mode.is_empty() {
            drop_key(root, "automationWriteMode");
            if mode != "read" {
                let mut chars = mode.chars();
                let first = chars.next().unwrap_or(' ').to_uppercase().collect::<String>();
                let capped = format!("{first}{}", chars.collect::<String>());
                lost.push(Loss {
                    text: "The automation write mode ({0}) goes back to FL's Record automation (Read)",
                    detail: capped,
                    sound: false,
                });
            }
        }
    }
    if drop_key(root, "trackRange") {
        lost.push(Loss {
            text: "The range selected on some Playlist tracks is left out",
            detail: String::new(),
            sound: false,
        });
    }

    // Ogun/Autogun link velocity; Sytrus main-knob automation (lines).
    {
        let mut oguns: Vec<String> = Vec::new();
        let mut sytrus_clips: Vec<String> = Vec::new();
        let mut sytrus_channels: HashSet<i64> = HashSet::new();
        for_each_channel_mut(root, &mut |c, i| {
            let kind = str_of(c.get("instrument")).to_owned();
            if kind == "sytrus" {
                sytrus_channels.insert(i as i64);
            }
            if (kind != "ogun" && kind != "autogun") || jint(c.get("engineRev").unwrap_or(&Json::Null)) < 2 {
                return;
            }
            set_key(c, "engineRev", Json::Number(1.0));
            if let Some(state) = channel_plugin_state(c) {
                if ogun_links_velocity(&state, kind == "autogun") {
                    let nm = channel_name(c, i);
                    add_once(&mut oguns, &nm);
                }
            }
        });
        if let Some(Json::Array(automations)) = root.get("automations") {
            for a in automations {
                if let Some(Json::Array(t)) = a.get("target") {
                    if t.len() >= 4
                        && jstr(&t[0]) == "channelParam"
                        && sytrus_channels.contains(&jint(&t[1]))
                        && sytrus_automatable(jint(&t[3]))
                    {
                        add_once(&mut sytrus_clips, str_of(a.get("name")));
                    }
                }
            }
        }
        if !oguns.is_empty() {
            lost.push(Loss {
                text: "Ogun and Autogun play every note at the channel's level in this release (FL's link velocity is left out): {0}",
                detail: list_of(&oguns),
                sound: true,
            });
        }
        if !sytrus_clips.is_empty() {
            lost.push(Loss {
                text: "Automation of Sytrus' main knobs (master level, LFO, pitch, Mod X / Y) does nothing in this release: {0}",
                detail: list_of(&sytrus_clips),
                sound: true,
            });
        }
    }

    // Harmor filter/Mod automation from engineRev 3 on (lines; data stays).
    {
        let mut harmor_clips: Vec<String> = Vec::new();
        let mut harmor_channels: HashSet<i64> = HashSet::new();
        for_each_channel_mut(root, &mut |c, i| {
            if str_of(c.get("instrument")) != "harmor" || jint(c.get("engineRev").unwrap_or(&Json::Null)) < 3 {
                return;
            }
            set_key(c, "engineRev", Json::Number(2.0));
            harmor_channels.insert(i as i64);
        });
        let drives = |t: &Json| -> bool {
            matches!(t, Json::Array(a) if a.len() >= 4 && jstr(&a[0]) == "channelParam"
                && harmor_channels.contains(&jint(&a[1])) && harmor_automatable(jint(&a[3])))
        };
        if let Some(Json::Array(automations)) = root.get("automations") {
            for a in automations {
                if a.get("target").is_some_and(|t| drives(t)) {
                    add_once(&mut harmor_clips, str_of(a.get("name")));
                }
            }
        }
        if let Some(Json::Array(patterns)) = root.get("patterns") {
            for p in patterns {
                if let Some(Json::Array(lanes)) = p.get("events") {
                    for l in lanes {
                        if l.get("target").is_some_and(|t| drives(t)) {
                            add_once(&mut harmor_clips, str_of(p.get("name")));
                        }
                    }
                }
            }
        }
        if !harmor_clips.is_empty() {
            lost.push(Loss {
                text: "Automation of Harmor's filter frequencies and Mod X / Y / Z does nothing in this release: {0}",
                detail: list_of(&harmor_clips),
                sound: true,
            });
        }
    }

    // Sytrus hands the notes' Mod X / Y to its voices from engineRev 3 on.
    {
        let mut sytrus_notes: Vec<String> = Vec::new();
        let mut sytrus_channels: BTreeMap<i64, String> = BTreeMap::new();
        for_each_channel_mut(root, &mut |c, i| {
            if str_of(c.get("instrument")) != "sytrus" || jint(c.get("engineRev").unwrap_or(&Json::Null)) < 3 {
                return;
            }
            set_key(c, "engineRev", Json::Number(2.0));
            sytrus_channels.insert(i as i64, channel_name(c, i));
        });
        if !sytrus_channels.is_empty() {
            if let Some(Json::Array(patterns)) = root.get("patterns") {
                for p in patterns {
                    if let Some(Json::Array(notes)) = p.get("notes") {
                        for n in notes {
                            if let Json::Array(f) = n {
                                if f.len() >= 13 {
                                    if let Some(name) = sytrus_channels.get(&jint(&f[2])) {
                                        if (num_at(f, 11) - 0.5).abs() > 1.0e-3 || (num_at(f, 12) - 0.5).abs() > 1.0e-3 {
                                            add_once(&mut sytrus_notes, name);
                                        }
                                    }
                                }
                            }
                        }
                    }
                }
            }
        }
        if !sytrus_notes.is_empty() {
            lost.push(Loss {
                text: "Sytrus plays every note at the default Mod X / Y in this release: {0}",
                detail: list_of(&sytrus_notes),
                sound: true,
            });
        }
    }

    // Every other channel at engine revision 3 is written at 2.
    for_each_channel_mut(root, &mut |c, _i| {
        if c.get("engineRev").is_some_and(|v| jint(v) > 2) {
            set_key(c, "engineRev", Json::Number(2.0));
        }
    });
}

// ---------------------------------------------------------------------------
// 0.1.30 -> 0.1.28 (the rollup step) and 0.1.28 -> 0.1.27
// ---------------------------------------------------------------------------

fn dispersion_sections(v: f64) -> i64 {
    ((v * 64.0).round() as i64).clamp(0, 64)
}

fn puig_law(v: f64) -> i64 {
    if v > 0.0 {
        ((v * 16.0).round() as i64).clamp(0, 3)
    } else {
        0
    }
}

fn peak_shape_id(v: f64) -> i64 {
    let id = (v * 64.0).round() as i64;
    if (1..=11).contains(&id) { id } else { 0 }
}

/// Clip-grid slot objects in both shapes: `clipGrid.clips[]` entries (C++) and
/// `clipGrid.slots[]` entries (lynx-app).
fn for_each_clip_grid_slot_mut(root: &mut Json, f: &mut dyn FnMut(&mut Json)) {
    for key in ["clips", "slots"] {
        let Some(grid) = get_mut(root, "clipGrid") else { continue };
        let Some(Json::Array(slots)) = get_mut(grid, key) else { continue };
        for s in slots.iter_mut() {
            if s.is_object() {
                f(s);
            }
        }
    }
}

/// Tracks in `playlistTracks` with a true flag: count, reset to false.
fn reset_track_flag(root: &mut Json, key: &str) -> i64 {
    let mut count = 0;
    if let Some(Json::Array(tracks)) = get_mut(root, "playlistTracks") {
        for t in tracks.iter_mut() {
            if let Some(v) = get_mut(t, key) {
                if jbool(v) {
                    count += 1;
                }
                *v = Json::Bool(false);
            }
        }
    }
    count
}

fn to_release_0128_from_rollup_030(root: &mut Json, lost: &mut Losses) {
    for (kind, text) in [
        ("corrode", "Corrode (an imported Live Erosion) is not in this release: it becomes a switched-off Utility in its slot, and its automation does nothing ({0})"),
        ("platter", "Platter (an imported Live Vinyl Distortion) is not in this release: it becomes a switched-off Utility in its slot, and its automation does nothing ({0})"),
        ("soundboard", "Soundboard (an imported Live Corpus) is not in this release: it becomes a switched-off Utility in its slot, and its automation does nothing ({0})"),
        ("timeprism", "Timeprism (an imported Live Spectral Time) is not in this release: it becomes a switched-off Utility in its slot, and its automation does nothing ({0})"),
        ("harmonia", "Harmonia (an imported Live Spectral Resonator) is not in this release: it becomes a switched-off Utility in its slot, and its automation does nothing ({0})"),
    ] {
        flatten_effects(root, &[kind], text, lost);
    }

    // Tetra / Helix / Braid become empty Samplers; DirectWave states completed.
    {
        let mut tetra: Vec<String> = Vec::new();
        let mut helix: Vec<String> = Vec::new();
        let mut braid: Vec<String> = Vec::new();
        for_each_channel_mut(root, &mut |c, i| {
            let instrument = str_of(c.get("instrument")).to_owned();
            if instrument == "tetra" || instrument == "helix" || instrument == "braid" {
                let nm = channel_name(c, i);
                match instrument.as_str() {
                    "tetra" => tetra.push(nm),
                    "helix" => helix.push(nm),
                    _ => braid.push(nm),
                }
                set_key(c, "instrument", Json::String("sampler".into()));
                drop_key(c, "modelParams");
                drop_key(c, "pluginState");
                drop_key(c, "samplePath");
                drop_key(c, "sample");
            } else if instrument == "directwave" {
                if let Some(state) = channel_plugin_state(c) {
                    if let Some((version, mut top)) = dw_read(&state) {
                        if dw_complete_short_zone_records(&mut top) > 0 {
                            let written = dw_write(version, &top);
                            set_key(c, "pluginState", Json::String(base64_encode(&written)));
                        }
                    }
                }
            }
        });
        if !tetra.is_empty() {
            lost.push(Loss { text: "Tetra is not in this release: its channels become empty Samplers and play nothing: {0}", detail: list_of(&tetra), sound: true });
        }
        if !helix.is_empty() {
            lost.push(Loss { text: "Helix is not in this release: its channels become empty Samplers and play nothing: {0}", detail: list_of(&helix), sound: true });
        }
        if !braid.is_empty() {
            lost.push(Loss { text: "Braid is not in this release: its channels become empty Samplers and play nothing: {0}", detail: list_of(&braid), sound: true });
        }
    }

    // Notes: index 19 (MPE curves) and 20 (FL note repeat) go.
    {
        let mut curved = 0i64;
        let mut repeated = 0i64;
        if let Some(Json::Array(patterns)) = get_mut(root, "patterns") {
            for p in patterns.iter_mut() {
                if let Some(Json::Array(notes)) = get_mut(p, "notes") {
                    for n in notes.iter_mut() {
                        if let Json::Array(fields) = n {
                            if fields.len() > 19 {
                                if !matches!(fields[19], Json::Null) {
                                    curved += 1;
                                }
                                if fields.len() > 20 && jint(&fields[20]) != 0 {
                                    repeated += 1;
                                }
                                fields.truncate(19);
                            }
                        }
                    }
                }
            }
        }
        if curved > 0 {
            lost.push(Loss { text: "{0} note(s) lose their MPE curves (pitch bend, slide, pressure)", detail: curved.to_string(), sound: true });
        }
        if repeated > 0 {
            lost.push(Loss { text: "{0} note(s) play once instead of repeating (FL's note Repeat)", detail: repeated.to_string(), sound: true });
        }
    }

    // Pattern Blocks: a muted third element is left out; the rest keep two.
    {
        let mut muted = 0i64;
        fn blocks(list: &mut Json, muted: &mut i64) {
            if let Json::Array(items) = list {
                let mut i = items.len();
                while i > 0 {
                    i -= 1;
                    let muted_block = match &items[i] {
                        Json::Array(b) => b.len() > 2 && jint(&b[2]) != 0,
                        _ => false,
                    };
                    if muted_block {
                        items.remove(i);
                        *muted += 1;
                        continue;
                    }
                    if let Json::Array(b) = &mut items[i] {
                        if b.len() > 2 {
                            b.truncate(2);
                        }
                    }
                }
            }
        }
        if let Some(b) = get_mut(root, "blocks") {
            blocks(b, &mut muted);
        }
        if let Some(Json::Array(arrangements)) = get_mut(root, "arrangements") {
            for a in arrangements.iter_mut() {
                if let Some(b) = get_mut(a, "blocks") {
                    blocks(b, &mut muted);
                }
            }
        }
        if muted > 0 {
            lost.push(Loss { text: "{0} muted Pattern Block(s) are left out (they play nothing)", detail: muted.to_string(), sound: false });
        }
    }

    // Clips: pitch clamped to ±12 semitones (index 13).
    {
        let mut transposed = 0i64;
        for_each_clip_mut(root, &mut |clip| {
            if clip.len() > 13 {
                let pitch = num_at(clip, 13);
                if pitch.abs() > 12.0 {
                    clip[13] = Json::Number(pitch.clamp(-12.0, 12.0));
                    transposed += 1;
                }
            }
        });
        if transposed > 0 {
            lost.push(Loss { text: "{0} clip(s) transposed by more than 12 semitones play at ±12", detail: transposed.to_string(), sound: true });
        }
    }

    // Clip slots: the Start marker inside the loop, the clip's own scale.
    {
        let mut markers = 0i64;
        let mut scales = 0i64;
        for_each_clip_grid_slot_mut(root, &mut |slot| {
            if drop_key(slot, "startMarker") {
                markers += 1;
            }
            if drop_key(slot, "clipScale") {
                scales += 1;
            }
        });
        if markers > 0 {
            lost.push(Loss { text: "{0} clip slot(s) launch from their loop start (the Start marker inside the loop)", detail: markers.to_string(), sound: true });
        }
        if scales > 0 {
            lost.push(Loss { text: "Clip scales (Scale Mode) of {0} clip slot(s)", detail: scales.to_string(), sound: false });
        }
    }

    // Effect revisions and hidden laws past the 0.1.28 counts.
    {
        let mut thump: Vec<String> = Vec::new();
        let mut pink: Vec<String> = Vec::new();
        let mut console_filters: Vec<String> = Vec::new();
        let mut line_law: Vec<String> = Vec::new();
        let mut hybrid_loop: Vec<String> = Vec::new();
        let mut valhalla_loop: Vec<String> = Vec::new();
        let mut luxe_space: Vec<String> = Vec::new();
        let mut hush_timing: Vec<String> = Vec::new();
        let mut hush_vocal: Vec<String> = Vec::new();
        let mut echo_voicings: Vec<String> = Vec::new();
        let mut lattice_taps: Vec<String> = Vec::new();
        let mut luxe_ducking: Vec<String> = Vec::new();
        let mut verb_revisions: Vec<String> = Vec::new();
        let mut omni: Vec<String> = Vec::new();
        let mut hush_ren: Vec<String> = Vec::new();
        let mut g_law: Vec<String> = Vec::new();
        for_each_effect_mut(root, &mut |e, wh| {
            let Some(Json::Array(params)) = e.get("params").cloned() else { return };
            let kind = str_of(e.get("kind")).to_owned();
            let len = params.len();
            let ge = |i: usize| -> bool { len > i && f_at(&params, i) >= 0.5 };
            let truncate = |e: &mut Json, to: usize| {
                if let Some(Json::Array(p)) = get_mut(e, "params") {
                    p.truncate(to);
                }
            };
            if kind == "voiceShift" && len > VOICESHIFT_REVISION {
                if ge(VOICESHIFT_LAW) && ge(VOICESHIFT_REVISION) {
                    add_once(&mut thump, wh);
                }
                truncate(e, VOICESHIFT_REVISION);
            } else if kind == "ridgeStrip" && len > RIDGE_K4PINK {
                if ge(RIDGE_K4PINK) {
                    add_once(&mut pink, wh);
                }
                if ge(RIDGE_OMNI_LAW) {
                    add_once(&mut omni, wh);
                }
                if ge(RIDGE_GEQ_LAW) {
                    add_once(&mut g_law, wh);
                }
                for hidden in [RIDGE_K4GLAW, RIDGE_K4EHP, RIDGE_H32] {
                    if ge(hidden) {
                        add_once(&mut console_filters, wh);
                    }
                }
                truncate(e, RIDGE_K4PINK);
            } else if kind == "hushDeEsser" && len > HUSH_TIMING {
                if ge(HUSH_ESS_LAW) {
                    add_once(&mut hush_ren, wh);
                }
                if ge(HUSH_TIMING) && ge(HUSH_ALLROUND) {
                    add_once(&mut hush_timing, wh);
                }
                if ge(HUSH_VOCAL_REVISION) && !ge(HUSH_ALLROUND) {
                    add_once(&mut hush_vocal, wh);
                }
                truncate(e, HUSH_TIMING);
            } else if kind == "echoform" && len > ECHO_REVISION {
                if ge(ECHO_REVISION) && ge(ECHO_VOICING) {
                    add_once(&mut echo_voicings, wh);
                }
                if ge(ECHO_LINE_LAW) {
                    add_once(&mut line_law, wh);
                }
                if ge(ECHO_HYBRID_LAW) {
                    add_once(&mut hybrid_loop, wh);
                }
                if ge(ECHO_VALHALLA_LAW) {
                    add_once(&mut valhalla_loop, wh);
                }
                truncate(e, ECHO_REVISION);
            } else if kind == "latticeMod" && len > LATTICE_REVISION {
                if ge(LATTICE_REVISION) {
                    add_once(&mut lattice_taps, wh);
                }
                truncate(e, LATTICE_REVISION);
            } else if kind == "luxeVerb" && len > LUXE_SPACE_DUCKING {
                if len > LUXE_SPACE_DUCKING && num_at(&params, LUXE_SPACE_DUCKING) > 0.0 {
                    add_once(&mut luxe_ducking, wh);
                }
                if ge(LUXE_SPACE_REVISION) && ge(LUXE_SPACE_FIRST) {
                    add_once(&mut luxe_space, wh);
                }
                truncate(e, LUXE_SPACE_DUCKING);
            } else {
                for (id, law, rev) in [
                    ("epochVerb", EPOCH_ENGINE_LAW, EPOCH_REVISION),
                    ("atrium", ATRIUM_ENGINE_LAW, ATRIUM_REVISION),
                    ("foilPlate", FOIL_ENGINE_LAW, FOIL_REVISION),
                    ("halo", HALO_ENGINE_LAW, HALO_REVISION),
                ] {
                    if kind == id && len > rev {
                        if ge(rev) && ge(law) {
                            add_once(&mut verb_revisions, wh);
                        }
                        truncate(e, rev);
                    }
                }
            }
        });
        let lines: &[(&[String], &str)] = &[
            (&thump, "Voice Shift's Measured law plays its earlier version (a low thump at sung onsets): {0}"),
            (&pink, "Ridge Strip's 4K Pink EQ plays as the Black EQ: {0}"),
            (&console_filters, "Ridge Strip's measured SSL 4K G / 4K E filters and its 32C voicing are left out: {0}"),
            (&line_law, "Echoform's Timeless 3 line law plays as its own echo: {0}"),
            (&valhalla_loop, "Echoform's ValhallaDelay loop law (the ValhallaDelay stand-in) plays as its own echo: {0}"),
            (&luxe_space, "LuxeVerb's Space engine plays its earlier version (not the Pro-R 2 laws): {0}"),
            (&hybrid_loop, "Echoform's H-Delay loop law (the Waves H-Delay stand-in) plays as its plain hybrid echo: {0}"),
            (&hush_timing, "Hush De-esser's Allround mode plays its earlier timing: {0}"),
            (&hush_vocal, "Hush De-esser's Single Vocal mode plays its earlier version: {0}"),
            (&omni, "Ridge Strip's omni law (the Waves Scheps Omni Channel stand-in) is left out: it plays Ridge's own strip: {0}"),
            (&g_law, "Ridge Strip's G-Channel EQ law (the Waves SSL G-Channel stand-in) plays Ridge's own E bands: {0}"),
            (&hush_ren, "Hush De-esser's Renaissance law (the Waves RDeEsser stand-in) plays Hush's own de-esser: {0}"),
            (&echo_voicings, "Echoform's echo voicings play their earlier loop: {0}"),
            (&verb_revisions, "Epoch Verb, Atrium, Foil Plate and Halo play the 0.1.27 version of their Measured law: {0}"),
            (&lattice_taps, "Lattice Mod plays its earlier tap network: {0}"),
            (&luxe_ducking, "LuxeVerb's Space ducking is not in this release: {0}"),
        ];
        for (names, text) in lines {
            if !names.is_empty() {
                lost.push(Loss { text, detail: list_of(names), sound: true });
            }
        }
    }

    // Warp engines (round 190ik): Beats' pitch-aware law, Texture / Complex Pro.
    {
        let mut pitch_aware: Vec<String> = Vec::new();
        let mut new_engines: Vec<String> = Vec::new();
        let mut knob_pitch: Vec<String> = Vec::new();
        let mut warped = false;
        let marked = root.get("warpLaw190ik").is_some_and(jbool);
        for_each_channel_mut(root, &mut |c, i| {
            let nm = channel_name(c, i);
            let Some(sampler) = sampler_mut(c) else { return };
            let method = sampler.get("stretchMethod").map(jint).unwrap_or(0);
            let stretched = sampler.get("stretchBeats").map(jnum).unwrap_or(0.0) > 0.0;
            let keeps_pitch = sampler.get("keepPitch").is_some_and(jbool);
            warped = warped || stretched;
            let listed = sampler.get("warpModes").is_some_and(|l| matches!(l, Json::Array(a) if a.len() >= 9));
            let (beats_law, warp_law, complex_pro) = match sampler.get("warpModes") {
                Some(Json::Array(list)) => (
                    if listed && list.len() > 9 { num_at(list, 9) } else { 2.0 },
                    if listed && list.len() > 10 { num_at(list, 10) } else { 1.0 },
                    listed && num_at(list, 8) != 0.0,
                ),
                _ => (2.0, 1.0, false),
            };
            if marked && stretched && keeps_pitch && method == 3 && beats_law >= 1.5 {
                pitch_aware.push(nm.clone());
            }
            if marked && stretched && keeps_pitch && warp_law >= 0.5 && (method == 5 || (method == 6 && complex_pro)) {
                new_engines.push(nm.clone());
            }
            if let Some(Json::Array(list)) = get_mut(sampler, "warpModes") {
                if list.len() > 10 {
                    if beats_law >= 1.5 {
                        list[9] = Json::Number(1.0);
                    }
                    list.truncate(10);
                }
            }
            let baked = sampler.get("stretchPitch").map(jnum).unwrap_or(0.0);
            if baked != 0.0 && method != 3 {
                let pitch = sampler.get("pitch").map(jnum).unwrap_or(0.0);
                set_key(sampler, "pitch", Json::Number((pitch + baked).clamp(-24.0, 24.0)));
                drop_key(sampler, "stretchPitch");
                knob_pitch.push(nm);
            }
        });
        if !pitch_aware.is_empty() {
            lost.push(Loss { text: "Beats' pitch-aware cuts play as the Measured law: {0}", detail: list_of(&pitch_aware), sound: true });
        }
        if !new_engines.is_empty() {
            lost.push(Loss { text: "Texture and Complex Pro play their earlier engine (no grains or formants): {0}", detail: list_of(&new_engines), sound: true });
        }
        if !knob_pitch.is_empty() {
            lost.push(Loss { text: "Complex Pro and Texture transpositions play through the Pitch knob: {0}", detail: list_of(&knob_pitch), sound: true });
        }
        let mut tempo_automation = false;
        if let Some(Json::Array(automations)) = root.get("automations") {
            for a in automations {
                if let Some(Json::Array(t)) = a.get("target") {
                    tempo_automation = tempo_automation || (!t.is_empty() && jstr(&t[0]) == "tempo");
                }
            }
        }
        if warped && tempo_automation {
            lost.push(Loss { text: "Warped samples do not follow tempo changes in this release: they keep the project tempo", detail: String::new(), sound: true });
        }
    }

    // Deactivated clip slots ("inactive") play again.
    {
        let mut inactive = 0i64;
        for_each_clip_grid_slot_mut(root, &mut |slot| {
            if drop_key(slot, "inactive") {
                inactive += 1;
            }
        });
        if inactive > 0 {
            lost.push(Loss { text: "{0} deactivated clip slot(s) play again", detail: inactive.to_string(), sound: true });
        }
    }

    // Scene follow actions.
    {
        let mut follows = 0i64;
        if let Some(grid) = get_mut(root, "clipGrid") {
            if let Some(Json::Array(scenes)) = get_mut(grid, "scenes") {
                for s in scenes.iter_mut() {
                    if s.is_object() && drop_key(s, "follow") {
                        follows += 1;
                    }
                }
            }
        }
        if follows > 0 {
            lost.push(Loss { text: "{0} scene follow action(s) are left out", detail: follows.to_string(), sound: true });
        }
    }

    // Facet EQ's automatic dynamic thresholds and later laws.
    {
        let mut auto_bands: Vec<String> = Vec::new();
        let mut dispersion: Vec<String> = Vec::new();
        let mut puig: Vec<String> = Vec::new();
        let mut waves_eq: Vec<String> = Vec::new();
        let mut api560: Vec<String> = Vec::new();
        for_each_effect_mut(root, &mut |e, wh| {
            let Some(Json::Array(params)) = e.get("params") else { return };
            if str_of(e.get("kind")) != "facetEq" || params.len() <= FACET_AUTO0 {
                return;
            }
            for b in 0..8 {
                if FACET_AUTO0 + b < params.len() && f_at(params, FACET_AUTO0 + b) >= 0.5 {
                    add_once(&mut auto_bands, wh);
                }
            }
            if params.len() > FACET_DISPERSION_COUNT && dispersion_sections(num_at(params, FACET_DISPERSION_COUNT)) > 0 {
                add_once(&mut dispersion, wh);
            }
            if params.len() > FACET_PUIG_LAW && puig_law(num_at(params, FACET_PUIG_LAW)) > 0 {
                add_once(&mut puig, wh);
            }
            if params.len() > FACET_WAVES_LAW && f_at(params, FACET_WAVES_LAW) >= 0.5 {
                add_once(&mut waves_eq, wh);
            }
            if params.len() > FACET_API560_LAW && f_at(params, FACET_API560_LAW) >= 0.5 {
                add_once(&mut api560, wh);
            }
            if let Some(Json::Array(p)) = get_mut(e, "params") {
                p.truncate(FACET_AUTO0);
            }
        });
        let lines: &[(&[String], &str)] = &[
            (&auto_bands, "Facet EQ's automatic dynamic thresholds play with the bands' manual threshold: {0}"),
            (&dispersion, "Facet EQ's all-pass dispersion (the Kilohearts Disperser stand-in) is left out: {0}"),
            (&puig, "Facet EQ's PuigTec law (the Waves PuigTec stand-in: its output stage and mains hum) is left out: {0}"),
            (&waves_eq, "Facet EQ's Waves design law (the Renaissance EQ and Q10 stand-ins) plays Facet's own band shapes: {0}"),
            (&api560, "Facet EQ's API-560 law (the Waves API-560 stand-in) plays Facet's own bands: {0}"),
        ];
        for (names, text) in lines {
            if !names.is_empty() {
                lost.push(Loss { text, detail: list_of(names), sound: true });
            }
        }
    }

    // MIDI Out channels and plugins' output reach only plugins here.
    {
        let mut hardware: Vec<String> = Vec::new();
        for_each_channel_mut(root, &mut |c, i| {
            let midi_out = str_of(c.get("instrument")) == "midiOut"
                || c.get("plugin").is_some_and(|p| has(p, "midiOutPort"));
            if midi_out {
                let nm = channel_name(c, i);
                add_once(&mut hardware, &nm);
            }
        });
        if !hardware.is_empty() {
            lost.push(Loss { text: "MIDI Out channels and plugins' MIDI output reach only plugins in this release, not hardware MIDI outputs: {0}", detail: list_of(&hardware), sound: true });
        }
    }

    // Sample-accurate automation of hosted CLAP/VST3 plugins (a line only).
    {
        fn hosted(plugin: &Json) -> bool {
            let id = str_of(plugin.get("id"));
            id.starts_with("VST3-") || id.starts_with("CLAP-")
        }
        fn walk(root: &Json, v: &Json, timed: &mut bool) {
            if *timed {
                return;
            }
            match v {
                Json::Array(items) => {
                    for item in items {
                        walk(root, item, timed);
                    }
                }
                Json::Object(m) => {
                    if let Some(Json::Array(t)) = v.get("target") {
                        if t.len() >= 4 {
                            let kind = jstr(&t[0]);
                            let index = jint(&t[1]);
                            let slot = jint(&t[2]);
                            if kind == "channelParam" && index >= 0 {
                                if let Some(c) = root.get("channels").and_then(|chs| chs.get_index(index as usize)) {
                                    *timed = str_of(c.get("instrument")) == "plugin"
                                        && c.get("plugin").is_some_and(hosted);
                                }
                            } else if kind == "effectParam" && index >= 0 && slot >= 0 {
                                let e = root
                                    .get("mixer")
                                    .and_then(|mx| mx.get_index(index as usize))
                                    .and_then(|tr| tr.get("effects"))
                                    .and_then(|fx| fx.get_index(slot as usize));
                                if let Some(e) = e {
                                    *timed = str_of(e.get("kind")) == "plugin"
                                        && e.get("plugin").is_some_and(hosted);
                                }
                            }
                        }
                    }
                    for (_, value) in m {
                        walk(root, value, timed);
                    }
                }
                _ => {}
            }
        }
        let mut timed = false;
        for key in ["automations", "patterns", "playlistTracks"] {
            if let Some(v) = root.get(key) {
                walk(root, v, &mut timed);
            }
            if timed {
                break;
            }
        }
        if timed {
            lost.push(Loss { text: "Automation of hosted CLAP and VST3 plugins changes once per 128 samples in this release (0.1.30 places each change at its own sample)", detail: String::new(), sound: true });
        }
    }

    // Slide notes on FL's native generators glide instead of stepping.
    {
        let mut stepped: Vec<String> = Vec::new();
        let channels_snapshot = root.get("channels").cloned();
        if let Some(Json::Array(patterns)) = root.get("patterns") {
            for p in patterns {
                if let Some(Json::Array(notes)) = p.get("notes") {
                    for n in notes {
                        let Json::Array(f) = n else { continue };
                        if f.len() < 9 || !jbool(&f[8]) {
                            continue;
                        }
                        let ch = jint(&f[2]);
                        let Some(c) = channels_snapshot
                            .as_ref()
                            .and_then(|chs| if ch >= 0 { chs.get_index(ch as usize) } else { None })
                        else {
                            continue;
                        };
                        let instrument = str_of(c.get("instrument"));
                        if instrument != "slicex" && steps_slides(instrument) {
                            let nm = channel_name(c, ch as usize);
                            add_once(&mut stepped, &nm);
                        }
                    }
                }
            }
        }
        if !stepped.is_empty() {
            lost.push(Loss { text: "Slide notes on FL's native generators glide instead of stepping once per tick: {0}", detail: list_of(&stepped), sound: true });
        }
    }

    // Live's crossfader and return tracks.
    {
        let names: Vec<String> = match root.get("mixer") {
            Some(Json::Array(mixer)) => (0..mixer.len()).map(|t| insert_name(&Json::Array(mixer.clone()), t)).collect(),
            _ => Vec::new(),
        };
        let mut assigned: Vec<String> = Vec::new();
        let mut returns: Vec<String> = Vec::new();
        if let Some(Json::Array(mixer)) = get_mut(root, "mixer") {
            for (t, track) in mixer.iter_mut().enumerate() {
                if !track.is_object() {
                    continue;
                }
                if drop_key(track, "crossfade") {
                    add_once(&mut assigned, &names[t]);
                }
                if track.get("liveReturn").is_some_and(jbool) {
                    add_once(&mut returns, &names[t]);
                }
                drop_key(track, "liveReturn");
                drop_key(track, "returnPre");
                drop_key(track, "returnSendsOn");
            }
        }
        drop_key(root, "crossfader");
        drop_key(root, "crossfadeCurve");
        if !assigned.is_empty() {
            lost.push(Loss { text: "The crossfader (Live's Crossfade Assign) is not in this release: these inserts play at their full level, and its automation does nothing: {0}", detail: list_of(&assigned), sound: true });
        }
        if !returns.is_empty() {
            lost.push(Loss { text: "Live return tracks show as ordinary mixer inserts: {0}", detail: list_of(&returns), sound: false });
        }
    }

    // The Simple dock's own knob mapping.
    {
        let names: Vec<String> = match root.get("mixer") {
            Some(Json::Array(mixer)) => (0..mixer.len()).map(|t| insert_name(&Json::Array(mixer.clone()), t)).collect(),
            _ => Vec::new(),
        };
        let mut mapped: Vec<String> = Vec::new();
        if let Some(Json::Array(mixer)) = get_mut(root, "mixer") {
            for (t, track) in mixer.iter_mut().enumerate() {
                if track.is_object() && drop_key(track, "smartControls") {
                    add_once(&mut mapped, &names[t]);
                }
            }
        }
        if !mapped.is_empty() {
            lost.push(Loss { text: "The Simple Controls tab's own knob mappings: {0}", detail: list_of(&mapped), sound: false });
        }
    }

    // EffectSlot::engineRev and ChannelDef::smartDisable (dropped, no lines).
    for_each_effect_mut(root, &mut |e, _wh| {
        drop_key(e, "engineRev");
    });
    for_each_channel_mut(root, &mut |c, _i| {
        drop_key(c, "smartDisable");
    });

    // Harmor resynthesis (engineRev 1) and Newtone state version 3 -> 2.
    {
        let mut resynth: Vec<String> = Vec::new();
        let mut newtone: Vec<String> = Vec::new();
        let mut natural: Vec<String> = Vec::new();
        for_each_channel_mut(root, &mut |c, i| {
            let rev = jint(c.get("engineRev").unwrap_or(&Json::Null));
            if drop_key(c, "engineRev") && rev >= 1 && str_of(c.get("instrument")) == "harmor" {
                if let Some(state) = channel_plugin_state(c) {
                    if harmor_uses_resynthesis(&state) {
                        let nm = channel_name(c, i);
                        add_once(&mut resynth, &nm);
                    }
                }
            }
        });
        for_each_effect_mut(root, &mut |e, wh| {
            if str_of(e.get("kind")) != "newtone" {
                return;
            }
            let Some(state) = e.get("state").and_then(|s| base64_decode(jstr(s))) else { return };
            if newtone_version(&state) < 3 {
                return;
            }
            if let Some((older, engine)) = newtone_downgrade_to_v2(&state) {
                set_key(e, "state", Json::String(base64_encode(&older)));
                add_once(&mut newtone, wh);
                if engine != 0 {
                    add_once(&mut natural, wh);
                }
            }
        });
        if !resynth.is_empty() {
            lost.push(Loss { text: "Harmor parts with a sample in the IMG section play their timbres instead of the resynthesis: {0}", detail: list_of(&resynth), sound: true });
        }
        if !newtone.is_empty() {
            lost.push(Loss { text: "Newtone's detected key and note velocities are left out: {0}", detail: list_of(&newtone), sound: false });
        }
        if !natural.is_empty() {
            lost.push(Loss { text: "Newtone's natural pitch engine, pitch modulation and pitch drift are left out (the notes play with the first engine): {0}", detail: list_of(&natural), sound: true });
        }
    }

    // Peak Controller shapes, Crest laws, lock states, take lanes.
    {
        let mut shapes: Vec<String> = Vec::new();
        let mut console: Vec<String> = Vec::new();
        let mut locked: Vec<String> = Vec::new();
        let mut fet: Vec<String> = Vec::new();
        let mut crest_laws: Vec<String> = Vec::new();
        for_each_effect_mut(root, &mut |e, wh| {
            let Some(Json::Array(params)) = e.get("params") else { return };
            let kind = str_of(e.get("kind")).to_owned();
            if kind == "peakController" && params.len() > PEAK_EXTRA_SHAPE {
                if peak_shape_id(num_at(params, PEAK_EXTRA_SHAPE)) != 0 {
                    add_once(&mut shapes, wh);
                }
                if let Some(Json::Array(p)) = get_mut(e, "params") {
                    p.truncate(PEAK_EXTRA_SHAPE);
                }
            } else if kind == "crestCompressor" && params.len() > CREST_BUS_LAW {
                let at = |i: usize| -> f32 {
                    if params.len() > i { f_at(params, i) } else { 0.0 }
                };
                if at(CREST_BUS_LAW) >= 0.5 {
                    add_once(&mut console, wh);
                }
                if at(CREST_FET_LAW) > 0.0 {
                    add_once(&mut fet, wh);
                } else if at(CREST_REVISION) >= 0.5 && at(CREST_BUS_LAW) < 0.5 {
                    add_once(&mut crest_laws, wh);
                }
                if let Some(Json::Array(p)) = get_mut(e, "params") {
                    p.truncate(CREST_BUS_LAW);
                }
            }
        });
        let names: Vec<String> = match root.get("mixer") {
            Some(Json::Array(mixer)) => (0..mixer.len()).map(|t| insert_name(&Json::Array(mixer.clone()), t)).collect(),
            _ => Vec::new(),
        };
        let mut soloed = false;
        if let Some(Json::Array(mixer)) = get_mut(root, "mixer") {
            for (t, track) in mixer.iter_mut().enumerate() {
                if !track.is_object() {
                    continue;
                }
                soloed = soloed || track.get("solo").is_some_and(jbool);
                if drop_key(track, "lockState") {
                    add_once(&mut locked, &names[t]);
                }
            }
        }
        for_each_channel_mut(root, &mut |c, _i| {
            if let Some(plugin) = get_mut(c, "plugin") {
                drop_key(plugin, "recordOwnNotes");
            }
        });
        let mut slot_locks = false;
        for_each_effect_mut(root, &mut |e, _wh| {
            slot_locks = drop_key(e, "lockState") || slot_locks;
        });
        let mut track_locks = drop_key(root, "playlistTrackSoloLocks");
        if reset_track_flag(root, "soloLock") > 0 {
            track_locks = true;
        }
        if slot_locks || track_locks {
            lost.push(Loss { text: "Lock states of effect slots and Playlist tracks", detail: String::new(), sound: false });
        }
        if let Some(Json::Array(mixer)) = get_mut(root, "mixer") {
            for track in mixer.iter_mut() {
                if let Some(Json::Array(fx)) = get_mut(track, "effects") {
                    for e in fx.iter_mut() {
                        if let Some(plugin) = get_mut(e, "plugin") {
                            drop_key(plugin, "recordOwnNotes");
                        }
                    }
                }
            }
        }
        if !shapes.is_empty() {
            lost.push(Loss { text: "The Peak Controller's LYNX LFO shapes play its FL Shape: {0}", detail: list_of(&shapes), sound: true });
        }
        if !console.is_empty() {
            lost.push(Loss { text: "Crest Compressor's console law (the Waves SSLComp stand-in) plays as its Bus style: {0}", detail: list_of(&console), sound: true });
        }
        if !fet.is_empty() {
            lost.push(Loss { text: "Crest Compressor's FET law (the Waves CLA-76 stand-in) plays as its style: {0}", detail: list_of(&fet), sound: true });
        }
        if !crest_laws.is_empty() {
            lost.push(Loss { text: "Crest Compressor's styles play their earlier laws (not the reference's): {0}", detail: list_of(&crest_laws), sound: true });
        }
        if !locked.is_empty() {
            lost.push(Loss { text: "Mixer lock states (a solo silences these inserts, and Unmute all unmutes them): {0}", detail: list_of(&locked), sound: soloed });
        }
        // Imported take lanes. lynx-app shape: per-track "takeLane" flag.
        let root_lanes = match root.get("playlistTakeLanes") {
            Some(Json::Array(a)) => Some(a.len() as i64),
            _ => None,
        };
        if let Some(count) = root_lanes {
            drop_key(root, "playlistTakeLanes");
            if count > 0 {
                lost.push(Loss { text: "{0} imported take lane(s) get their own columns in the clip grid and the Session mixer", detail: count.to_string(), sound: false });
            }
        } else {
            let count = reset_track_flag(root, "takeLane");
            if count > 0 {
                lost.push(Loss { text: "{0} imported take lane(s) get their own columns in the clip grid and the Session mixer", detail: count.to_string(), sound: false });
            }
        }
    }

    // The view: nested folders, second display views, zipped rows, colours.
    {
        let root_nests = match root.get("playlistTrackNest") {
            Some(Json::Array(a)) => Some(a.len() as i64),
            _ => None,
        };
        if let Some(count) = root_nests {
            drop_key(root, "playlistTrackNest");
            if count > 0 {
                lost.push(Loss { text: "{0} track(s) in nested Playlist folders open one level deep", detail: count.to_string(), sound: false });
            }
        } else if let Some(Json::Array(tracks)) = get_mut(root, "playlistTracks") {
            let mut count = 0i64;
            for t in tracks.iter_mut() {
                if let Some(v) = get_mut(t, "nest") {
                    if jint(v) != 0 {
                        count += 1;
                    }
                    *v = Json::Number(0.0);
                }
            }
            if count > 0 {
                lost.push(Loss { text: "{0} track(s) in nested Playlist folders open one level deep", detail: count.to_string(), sound: false });
            }
        }
        let mut views: Vec<String> = Vec::new();
        let mut speeds: Vec<String> = Vec::new();
        for_each_effect_mut(root, &mut |e, wh| {
            let multiband = str_of(e.get("kind")) == "fruityMultiband";
            if drop_key(e, "displayView") {
                add_once(if multiband { &mut speeds } else { &mut views }, wh);
            }
        });
        if !views.is_empty() {
            lost.push(Loss { text: "Fruity Limiter's CURVE view (its display shows the scrolling graph): {0}", detail: list_of(&views), sound: false });
        }
        if !speeds.is_empty() {
            lost.push(Loss { text: "Fruity Multiband Compressor's display SPEED goes back to its default: {0}", detail: list_of(&speeds), sound: false });
        }
        let mut zipped = 0i64;
        for_each_channel_mut(root, &mut |c, _i| {
            if drop_key(c, "zipped") {
                zipped += 1;
            }
        });
        if zipped > 0 {
            lost.push(Loss { text: "{0} zipped channel(s) show at full height in the Channel rack", detail: zipped.to_string(), sound: false });
        }
        let mut colours = false;
        if let Some(Json::Array(automations)) = get_mut(root, "automations") {
            for a in automations.iter_mut() {
                if a.is_object() {
                    colours = drop_key(a, "colour") || colours;
                }
            }
        }
        if colours {
            lost.push(Loss { text: "Automation clip colours", detail: String::new(), sound: false });
        }
        if drop_key(root, "mixSnapshots") {
            lost.push(Loss { text: "Mix snapshots (the Mixer menu)", detail: String::new(), sound: false });
        }
    }

    // Hidden laws of Ember, Prism, Limiter, Glow, Reeverb 2, Quell.
    {
        let mut saturn: Vec<String> = Vec::new();
        let mut pro_mb: Vec<String> = Vec::new();
        let mut l2: Vec<String> = Vec::new();
        let mut cell: Vec<String> = Vec::new();
        let mut direct: Vec<String> = Vec::new();
        let mut zero: Vec<String> = Vec::new();
        let mut c4: Vec<String> = Vec::new();
        let mut ns1: Vec<String> = Vec::new();
        let mut c6: Vec<String> = Vec::new();
        for_each_effect_mut(root, &mut |e, wh| {
            let Some(Json::Array(params)) = e.get("params") else { return };
            let kind = str_of(e.get("kind")).to_owned();
            let len = params.len();
            fn cut(e: &mut Json, from: usize, list: &mut Vec<String>, wh: &str) {
                let Some(Json::Array(params)) = e.get("params") else { return };
                if params.len() <= from {
                    return;
                }
                if params[from..].iter().any(|p| jnum(p) as f32 != 0.0) {
                    add_once(list, wh);
                }
                if let Some(Json::Array(p)) = get_mut(e, "params") {
                    p.truncate(from);
                }
            }
            if kind == "ember" {
                if len > EMBER_REVISION && f_at(params, EMBER_REVISION) >= 0.5 {
                    add_once(&mut saturn, wh);
                }
                if len > EMBER_REVISION {
                    if let Some(Json::Array(p)) = get_mut(e, "params") {
                        p.truncate(EMBER_REVISION);
                    }
                }
            } else if kind == "prismMultiband" {
                if len > PRISM_C4_LAW && num_at(params, PRISM_C4_LAW) > 0.0 {
                    add_once(&mut c4, wh);
                    for band in 0..2 {
                        let on = prism_c6_param(band, PRISM_C6_ON);
                        if len > on && f_at(params, on) >= 0.5 {
                            add_once(&mut c6, wh);
                        }
                    }
                    if let Some(Json::Array(p)) = get_mut(e, "params") {
                        p.truncate(PRISM_C4_LAW);
                    }
                }
                cut(e, PRISM_REVISION, &mut pro_mb, wh);
            } else if kind == "limiter" {
                if len > LIMITER_LAW_PARAM && num_at(params, LIMITER_LAW_PARAM) >= 0.5 / 16.0 {
                    add_once(&mut l2, wh);
                }
                if len > LIMITER_LAW_PARAM {
                    if let Some(Json::Array(p)) = get_mut(e, "params") {
                        p.truncate(LIMITER_LAW_PARAM);
                    }
                }
            } else if kind == "glowLeveler" {
                cut(e, GLOW_CELL_LAW, &mut cell, wh);
            } else if kind == "reeverb2" {
                cut(e, REEVERB2_DIRECT_LAW, &mut direct, wh);
            } else if kind == "quellDenoiser" {
                if len > QUELL_NS1_LAW && num_at(params, QUELL_NS1_LAW) > 0.0 {
                    add_once(&mut ns1, wh);
                    if let Some(Json::Array(p)) = get_mut(e, "params") {
                        p.truncate(QUELL_NS1_LAW);
                    }
                }
                cut(e, QUELL_ZERO_LAW, &mut zero, wh);
            }
        });
        let lines: &[(&[String], &str)] = &[
            (&saturn, "Ember's Saturn styles play their earlier measured characters (not the reference's): {0}"),
            (&pro_mb, "Prism Multiband's Pro-MB band law plays its measured detector: {0}"),
            (&l2, "The Limiter's L2 law (the Waves L2 stand-in) plays as the classic Limiter: {0}"),
            (&cell, "Glow Leveler's cell law (the Waves CLA-2A stand-in) plays as its Opto voicing: {0}"),
            (&direct, "Reeverb 2's measured direct sound (the Waves TrueVerb stand-in) is left out: {0}"),
            (&zero, "Quell's zero law (the Waves NS1 stand-in) is left out: its lowest Amount settings play the matched engine: {0}"),
            (&c4, "Prism Multiband's C4 law (the Waves C4 stand-in) plays as Prism's own engine: {0}"),
            (&ns1, "Quell's NS1 law (the Waves NS1 stand-in) plays the matched engine: {0}"),
            (&c6, "Prism Multiband's floating bands (the Waves C6 stand-in) are left out: {0}"),
        ];
        for (names, text) in lines {
            if !names.is_empty() {
                lost.push(Loss { text, detail: list_of(names), sound: true });
            }
        }
    }

    // Apex/Sentry/Spiral hidden revisions.
    {
        let mut apex_laws: Vec<String> = Vec::new();
        let mut sentry_laws: Vec<String> = Vec::new();
        let mut spiral_rate: Vec<String> = Vec::new();
        for_each_effect_mut(root, &mut |e, wh| {
            let Some(Json::Array(params)) = e.get("params") else { return };
            let kind = str_of(e.get("kind")).to_owned();
            let at = |i: usize| -> f32 {
                if i < params.len() { f_at(params, i) } else { 0.0 }
            };
            let cut_from = |e: &mut Json, from: usize| {
                if let Some(Json::Array(p)) = get_mut(e, "params") {
                    if p.len() > from {
                        p.truncate(from);
                    }
                }
            };
            if kind == "apexLimiter" {
                if at(APEX_PREVISION) >= 0.5 {
                    add_once(&mut apex_laws, wh);
                }
                cut_from(e, APEX_PREVISION);
            } else if kind == "sentryGate" {
                if at(SENTRY_REVISION) >= 0.5 {
                    add_once(&mut sentry_laws, wh);
                }
                cut_from(e, SENTRY_REVISION);
            } else if kind == "spiralEcho" {
                if at(SPIRAL_RATE_LAW) >= 0.5 && at(SPIRAL_LAW) >= 0.5 {
                    add_once(&mut spiral_rate, wh);
                }
                cut_from(e, SPIRAL_RATE_LAW);
            }
        });
        if !apex_laws.is_empty() {
            lost.push(Loss { text: "Apex Limiter's styles play their earlier fitted laws (not the reference's): {0}", detail: list_of(&apex_laws), sound: true });
        }
        if !sentry_laws.is_empty() {
            lost.push(Loss { text: "Sentry Gate plays its earlier measured gate (not the reference's): {0}", detail: list_of(&sentry_laws), sound: true });
        }
        if !spiral_rate.is_empty() {
            lost.push(Loss { text: "Spiral Echo's Measured loop plays its earlier phase at sample rates other than 48 kHz: {0}", detail: list_of(&spiral_rate), sound: true });
        }
    }

    // Valhalla/Waves hidden laws.
    {
        let mut horizon_laws: Vec<String> = Vec::new();
        let mut nebula_tone: Vec<String> = Vec::new();
        let mut orbit_laws: Vec<String> = Vec::new();
        let mut ren_law: Vec<String> = Vec::new();
        let mut splice: Vec<String> = Vec::new();
        let mut waves_tune: Vec<String> = Vec::new();
        let mut vox_law: Vec<String> = Vec::new();
        let mut api_law: Vec<String> = Vec::new();
        let mut channel_eq: Vec<String> = Vec::new();
        let mut bass_law: Vec<String> = Vec::new();
        let mut vitamin: Vec<String> = Vec::new();
        let mut rvox_type: Vec<String> = Vec::new();
        let mut rch_gate: Vec<String> = Vec::new();
        for_each_effect_mut(root, &mut |e, wh| {
            let Some(Json::Array(params)) = e.get("params") else { return };
            let kind = str_of(e.get("kind")).to_owned();
            fn cut(e: &mut Json, from: usize, list: &mut Vec<String>, wh: &str) {
                let Some(Json::Array(params)) = e.get("params") else { return };
                if params.len() <= from {
                    return;
                }
                if params[from..].iter().any(|p| jnum(p) as f32 != 0.0) {
                    add_once(list, wh);
                }
                if let Some(Json::Array(p)) = get_mut(e, "params") {
                    p.truncate(from);
                }
            }
            match kind.as_str() {
                "horizon" => {
                    let law_on = params.len() > HORIZON_ENGINE_LAW && f_at(params, HORIZON_ENGINE_LAW) >= 0.5;
                    if law_on {
                        cut(e, HORIZON_REVISION, &mut horizon_laws, wh);
                    } else if params.len() > HORIZON_REVISION {
                        if let Some(Json::Array(p)) = get_mut(e, "params") {
                            p.truncate(HORIZON_REVISION);
                        }
                    }
                }
                "nebula" => cut(e, NEBULA_TONE_LAW, &mut nebula_tone, wh),
                "orbit" => cut(e, ORBIT_SM_LAW, &mut orbit_laws, wh),
                "compressor" => {
                    let on = |i: usize| -> bool { params.len() > i && f_at(params, i) >= 0.5 };
                    if on(COMPRESSOR_VOX_LAW) {
                        add_once(&mut vox_law, wh);
                    }
                    if on(COMPRESSOR_API_LAW) {
                        add_once(&mut api_law, wh);
                    }
                    if on(COMPRESSOR_CHANNEL_LAW) {
                        add_once(&mut channel_eq, wh);
                    }
                    if on(COMPRESSOR_RVOX_TYPE) {
                        add_once(&mut rvox_type, wh);
                    }
                    if on(COMPRESSOR_RCH_GATE) {
                        add_once(&mut rch_gate, wh);
                    }
                    if on(COMPRESSOR_REN_LAW)
                        || !(on(COMPRESSOR_VOX_LAW) || on(COMPRESSOR_API_LAW) || on(COMPRESSOR_CHANNEL_LAW) || on(COMPRESSOR_RVOX_TYPE) || on(COMPRESSOR_RCH_GATE))
                    {
                        cut(e, COMPRESSOR_REN_LAW, &mut ren_law, wh);
                    } else if params.len() > COMPRESSOR_REN_LAW {
                        if let Some(Json::Array(p)) = get_mut(e, "params") {
                            p.truncate(COMPRESSOR_REN_LAW);
                        }
                    }
                }
                "flLowLifter" => cut(e, LOWLIFTER_BASS_LAW, &mut bass_law, wh),
                "aether" => cut(e, AETHER_VIT_LAW, &mut vitamin, wh),
                "geminiDoubler" => cut(e, GEMINI_SPLICE_LAW, &mut splice, wh),
                "lynxTune" => cut(e, LYNXTUNE_WAVES_LAW, &mut waves_tune, wh),
                _ => {}
            }
        });
        let lines: &[(&[String], &str)] = &[
            (&horizon_laws, "Horizon plays its earlier reverb and echo modes (not the ValhallaFutureVerb laws): {0}"),
            (&nebula_tone, "Nebula's classic modes play without the ValhallaSupermassive tone: {0}"),
            (&orbit_laws, "Orbit plays its own voices and levels (not the ValhallaSpaceModulator laws): {0}"),
            (&ren_law, "Compressor's Renaissance law (the Waves Renaissance Compressor stand-in) plays as its vintage voicing: {0}"),
            (&splice, "Gemini Doubler's splice law (the Waves Doubler stand-in) plays its measured read head: {0}"),
            (&waves_tune, "LYNX Tune's Waves Tune Real-Time law is left out (the uncorrected sound is re-synthesised): {0}"),
            (&vox_law, "Compressor's Vox law (the Waves Renaissance Vox stand-in) plays as the plain Compressor: {0}"),
            (&api_law, "Compressor's bus law (the Waves API-2500 stand-in) plays as the plain Compressor: {0}"),
            (&channel_eq, "Compressor's channel EQ (the Waves RChannel stand-in) is left out: {0}"),
            (&rvox_type, "Compressor's RVox type (the Waves RChannel stand-in) plays the Renaissance law's own curve: {0}"),
            (&rch_gate, "Compressor's gate (the Waves RChannel stand-in) is left out: {0}"),
            (&bass_law, "Low Lifter's bass law (the Waves MaxxBass and Renaissance Bass stand-ins) plays as Low Lifter: {0}"),
            (&vitamin, "Aether's Vitamin law (the Waves Vitamin stand-in) plays Aether's own enhancer: {0}"),
        ];
        for (names, text) in lines {
            if !names.is_empty() {
                lost.push(Loss { text, detail: list_of(names), sound: true });
            }
        }
    }

    // Notes on audio-clip channels (the clipNotes190lq mark).
    {
        let mut fl: Vec<String> = Vec::new();
        let mut played: Vec<bool> = Vec::new();
        if let Some(Json::Array(patterns)) = root.get("patterns") {
            for p in patterns {
                if let Some(Json::Array(notes)) = p.get("notes") {
                    for n in notes {
                        if let Json::Array(f) = n {
                            if f.len() > 2 {
                                let c = jint(&f[2]);
                                if (0..4096).contains(&c) {
                                    if played.len() <= c as usize {
                                        played.resize(c as usize + 1, false);
                                    }
                                    played[c as usize] = true;
                                }
                            }
                        }
                    }
                }
            }
        }
        let marked = drop_key(root, "clipNotes190lq");
        for_each_channel_mut(root, &mut |c, i| {
            if str_of(c.get("instrument")) != "audioClip" {
                return;
            }
            let mut legacy = !marked;
            if let Some(sampler) = sampler_mut(c) {
                legacy = drop_key(sampler, "clipNoteLegacy") || legacy;
            }
            if !legacy && i < played.len() && played[i] {
                fl.push(channel_name(c, i));
            }
        });
        if !fl.is_empty() {
            lost.push(Loss { text: "Notes on audio clip channels play cut at each note's end and at the clip's own pitch: {0}", detail: list_of(&fl), sound: true });
        }
    }

    // ARA edits and polyphonic note edits play unedited.
    {
        let mut edited: Vec<String> = Vec::new();
        for_each_channel_mut(root, &mut |c, i| {
            if drop_key(c, "ara") {
                edited.push(channel_name(c, i));
            }
        });
        for_each_effect_mut(root, &mut |e, wh| {
            if drop_key(e, "ara") {
                edited.push(wh.to_owned());
            }
        });
        drop_key(root, "araDocuments");
        if !edited.is_empty() {
            lost.push(Loss { text: "Audio clips edited in an ARA plugin (Melodyne...) play without those edits: {0}", detail: list_of(&edited), sound: false });
        }
    }
    {
        let mut edited: Vec<String> = Vec::new();
        for_each_channel_mut(root, &mut |c, i| {
            if drop_key(c, "polyEdit") {
                edited.push(channel_name(c, i));
            }
        });
        if !edited.is_empty() {
            lost.push(Loss { text: "Audio clips with notes edited in the polyphonic note editor play without those edits: {0}", detail: list_of(&edited), sound: false });
        }
    }

    // The Current mixer track; the window layout saved with the project.
    {
        let names: Vec<String> = match root.get("mixer") {
            Some(Json::Array(mixer)) => (0..mixer.len()).map(|t| insert_name(&Json::Array(mixer.clone()), t)).collect(),
            _ => Vec::new(),
        };
        let mut current: Vec<String> = Vec::new();
        if let Some(Json::Array(mixer)) = get_mut(root, "mixer") {
            for (t, track) in mixer.iter_mut().enumerate() {
                if track.is_object() && track.get("current").is_some_and(jbool) {
                    add_once(&mut current, &names[t]);
                    drop_key(track, "current");
                }
            }
        }
        if !current.is_empty() {
            lost.push(Loss { text: "The Current mixer track shows as an ordinary insert: its effects no longer process the selected track: {0}", detail: list_of(&current), sound: true });
        }
        if drop_key(root, "windowLayout") {
            lost.push(Loss { text: "The window layout saved with the project is not restored", detail: String::new(), sound: false });
        }
    }

    // Effector's Kilohearts laws (round 190nb's five).
    {
        let mut khs_laws: Vec<String> = Vec::new();
        for_each_effect_mut(root, &mut |e, wh| {
            let Some(Json::Array(params)) = e.get("params") else { return };
            if str_of(e.get("kind")) != "effector" || params.len() <= KHS_LAW_PARAM {
                return;
            }
            if khs_law_of(num_at(params, KHS_LAW_PARAM)) != KhsLaw::None {
                add_once(&mut khs_laws, wh);
            }
            if let Some(Json::Array(p)) = get_mut(e, "params") {
                p.truncate(KHS_LAW_PARAM);
            }
        });
        if !khs_laws.is_empty() {
            lost.push(Loss { text: "Effector's Kilohearts laws (the Ring Mod, Reverser, Resonator, Phase Distortion and Shaper stand-ins) play Effector's own algorithm: {0}", detail: list_of(&khs_laws), sound: true });
        }
    }

    // Launched pattern clips play without their pattern's events.
    {
        let mut launched_events: Vec<String> = Vec::new();
        let patterns_snapshot = root.get("patterns").cloned();
        let grid_clips = root
            .get("clipGrid")
            .and_then(|g| g.get("clips"))
            .and_then(|c| match c {
                Json::Array(a) => Some(a.clone()),
                _ => None,
            })
            .unwrap_or_default();
        for s in &grid_clips {
            let Some(clip) = s.get("clip") else { continue };
            let clip_list: Vec<&Json> = match clip {
                Json::Array(items) if matches!(items.first(), Some(Json::Array(_))) => items.iter().collect(),
                Json::Array(_) => vec![clip],
                _ => continue,
            };
            for one in clip_list {
                let Json::Array(c) = one else { continue };
                if c.len() >= 4 && (c.len() < 6 || jint(&c[5]) == 0) {
                    let pattern = jint(&c[0]);
                    if pattern < 0 {
                        continue;
                    }
                    if let Some(p) = patterns_snapshot
                        .as_ref()
                        .and_then(|ps| ps.get_index(pattern as usize))
                    {
                        if let Some(Json::Array(lanes)) = p.get("events") {
                            if !lanes.is_empty() {
                                let nm = if str_of(p.get("name")).is_empty() {
                                    format!("#{}", pattern + 1)
                                } else {
                                    format!("\"{}\"", str_of(p.get("name")))
                                };
                                add_once(&mut launched_events, &nm);
                            }
                        }
                    }
                }
            }
        }
        if !launched_events.is_empty() {
            lost.push(Loss { text: "Launched pattern clips play without their pattern's events (recorded knob moves): {0}", detail: list_of(&launched_events), sound: true });
        }
    }
}

fn to_release_0128(root: &mut Json, lost: &mut Losses) {
    let mut level_automation = false;
    if let Some(Json::Array(automations)) = root.get("automations") {
        for a in automations {
            if let Some(Json::Array(t)) = a.get("target") {
                if !t.is_empty() {
                    let kind = jstr(&t[0]);
                    if kind == "mixerVolume" || kind == "mixerPan" || kind == "mixerSend" || kind == "vcaLevel" {
                        level_automation = true;
                    }
                }
            }
        }
    }
    if drop_key(root, "mixerLevelPdc190hq") && level_automation {
        lost.push(Loss {
            text: "Mixer \u{203a} Plugin delay compensation \u{203a} \"Compensate fader and route automations too\" is not in this release: that automation plays a little early behind plugins with latency",
            detail: String::new(),
            sound: true,
        });
    }
    let mut markers = 0i64;
    if let Some(Json::Array(automations)) = get_mut(root, "automations") {
        for a in automations.iter_mut() {
            if a.is_object() && drop_key(a, "tempoMarkers") {
                if let Some(Json::Array(points)) = a.get("points") {
                    markers += (points.len() as i64 - 1).max(0);
                }
            }
        }
    }
    if markers > 0 {
        lost.push(Loss { text: "{0} tempo marker(s) on the ruler become a plain tempo automation clip (the tempo plays the same)", detail: markers.to_string(), sound: false });
    }
    let mut sidechain = false;
    if let Some(Json::Array(mixer)) = root.get("mixer") {
        for t in mixer {
            if let Some(Json::Array(fx)) = t.get("effects") {
                for e in fx {
                    sidechain = sidechain
                        || e.get("sidechain").map(jint).unwrap_or(-1) > 0
                        || e.get("sidechain2").map(jint).unwrap_or(-1) > 0;
                }
            }
        }
    }
    if sidechain {
        lost.push(Loss { text: "Side-chains are not lined up with plugin delay compensation in this release: behind plugins with latency, ducking may be a few milliseconds off", detail: String::new(), sound: true });
    }
    to_release_0128_from_rollup_030(root, lost);
}

fn to_release_0127(root: &mut Json, lost: &mut Losses) {
    flatten_effects(
        root,
        &["anvilBus"],
        "Anvil Bus is not in this release: it becomes a switched-off Utility in its slot, and its automation does nothing ({0})",
        lost,
    );

    // Channels.
    {
        let mut cut: Vec<String> = Vec::new();
        let mut pads: Vec<String> = Vec::new();
        let mut warp: Vec<String> = Vec::new();
        let mut frozen: Vec<String> = Vec::new();
        let mut beats: Vec<String> = Vec::new();
        let mut soundfonts: Vec<String> = Vec::new();
        let mut scales = false;
        for_each_channel_mut(root, &mut |c, i| {
            let name = channel_name(c, i);
            let cut_hit = drop_key(c, "cutOthersOnly") | drop_key(c, "cutAtNoteEnd");
            if cut_hit {
                cut.push(name.clone());
            }
            scales = drop_key(c, "editorScale") || scales;
            if drop_key(c, "simplePad") {
                pads.push(name.clone());
            }
            if drop_key(c, "trackFreeze") {
                frozen.push(name.clone());
            }
            if let Some(sampler) = sampler_mut(c) {
                if drop_key(sampler, "warpModes") {
                    warp.push(name.clone());
                }
                if jint(sampler.get("stretchMethod").unwrap_or(&Json::Null)) == 3 {
                    beats.push(name.clone());
                }
            }
            if str_of(c.get("instrument")) == "soundfont" {
                soundfonts.push(name.clone());
            }
        });
        if !cut.is_empty() {
            lost.push(Loss { text: "Cut group modes (\"Cut others only\", \"Cut at the note's end\"): {0}", detail: list_of(&cut), sound: true });
        }
        if !pads.is_empty() {
            lost.push(Loss { text: "Simple workflow pad settings (mode, tone, release, group): {0}", detail: list_of(&pads), sound: true });
        }
        if !warp.is_empty() {
            lost.push(Loss { text: "Warp mode settings (Preserve, loop mode, grain sizes) go back to their defaults: {0}", detail: list_of(&warp), sound: true });
        }
        if !frozen.is_empty() {
            lost.push(Loss { text: "Freeze Track: these channels play live again (the same sound, more CPU): {0}", detail: list_of(&frozen), sound: false });
        }
        if scales {
            lost.push(Loss { text: "Plugin window sizes (Scale)", detail: String::new(), sound: false });
        }
        if drop_key(root, "beatsLaw190gx") && !beats.is_empty() {
            lost.push(Loss { text: "Beats warping uses this release's older (Classic) law: {0}", detail: list_of(&beats), sound: true });
        }
        if drop_key(root, "sfModBase190he") && !soundfonts.is_empty() {
            lost.push(Loss { text: "Soundfont modulation knobs centre at this release's older value: {0}", detail: list_of(&soundfonts), sound: true });
        }
    }

    // Clips: groove (index 24) and envelopes (index 25) are new.
    {
        let mut grooves = 0i64;
        let mut envelopes = 0i64;
        for_each_clip_mut(root, &mut |clip| {
            if clip.len() > 24 && jint(&clip[24]) != 0 {
                grooves += 1;
            }
            if clip.len() > 25 && jint(&clip[25]) >= 0 {
                envelopes += 1;
            }
            if clip.len() > 24 {
                clip.truncate(24);
            }
        });
        if drop_key(root, "clipEnvelopes") && envelopes > 0 {
            lost.push(Loss { text: "{0} audio clip envelope(s): those clips play at their own level and pan", detail: envelopes.to_string(), sound: true });
        }
        if grooves > 0 {
            lost.push(Loss { text: "{0} Playlist clip groove(s): those clips play straight", detail: grooves.to_string(), sound: true });
        }
    }

    // Automation clips with several target links: 0.1.27 drives the first, 1:1.
    {
        let mut linked: Vec<String> = Vec::new();
        if let Some(Json::Array(automations)) = get_mut(root, "automations") {
            for a in automations.iter_mut() {
                if !a.is_object() {
                    continue;
                }
                let links = a.get("links").cloned();
                let (link_count, formula) = match &links {
                    Some(Json::Array(items)) if !items.is_empty() => {
                        let f = match &items[0] {
                            Json::Array(first) if first.len() >= 5 => jstr(&first[4]).to_owned(),
                            _ => String::new(),
                        };
                        (items.len(), f)
                    }
                    _ => (0, String::new()),
                };
                if drop_key(a, "links") && (link_count > 1 || !formula.is_empty()) {
                    linked.push(format!("\"{}\"", str_of(a.get("name"))));
                }
            }
        }
        if !linked.is_empty() {
            lost.push(Loss { text: "Automation clips with several targets or a formula drive only their first target, 1:1: {0}", detail: list_of(&linked), sound: true });
        }
    }

    // The song.
    if has(root, "beatUnit") {
        let unit = jint(root.get("beatUnit").unwrap());
        drop_key(root, "beatUnit");
        lost.push(Loss { text: "The time signature's beat unit: n/{0} becomes n/4", detail: unit.to_string(), sound: true });
    }
    if drop_key(root, "linkTracksToMixer") {
        lost.push(Loss { text: "\"Link Playlist tracks to mixer tracks\" (a setting)", detail: String::new(), sound: false });
    }
    if drop_key(root, "midiGenerate") {
        lost.push(Loss { text: "MIDI generator settings", detail: String::new(), sound: false });
    }
    if drop_key(root, "playlistRowHeight") {
        lost.push(Loss { text: "The Playlist's row height", detail: String::new(), sound: false });
    }
}

// ---------------------------------------------------------------------------
// Public API (C++ `releases` / `forRelease` / `copyName`)
// ---------------------------------------------------------------------------

struct Step {
    release: &'static str,
    apply: fn(&mut Json, &mut Losses),
}

// newest first: a copy for release R runs every step down to R's
const STEPS: &[Step] = &[
    Step { release: "0.1.33", apply: to_release_0133 },
    Step { release: "0.1.32", apply: to_release_0132 },
    Step { release: "0.1.31", apply: to_release_0131 },
    Step { release: "0.1.30", apply: to_release_0130 },
    Step { release: "0.1.28", apply: to_release_0128 },
    Step { release: "0.1.27", apply: to_release_0127 },
];

/// The releases a copy can be saved for, newest first.
pub fn releases() -> Vec<&'static str> {
    STEPS.iter().map(|s| s.release).collect()
}

// The track-version pre-pass is `trackversions::keepActiveOnly` (core/
// TrackVersions.cpp), ported in lynx-core as
// `song::trackversions::keep_active_only` with `takecleanup::automationUses`
// kept local there: it counts the Playlist, the stored arrangements other
// than the current one (whose clips are the Playlist's), the clip grid and
// the non-active versions' clips, plus every track's and version's lanes,
// and removes a dropped lane's curve when nothing else plays it — with no
// live-link exemption (unlike `unusedAutomations`, the C++ keepActiveOnly
// has none). Delegated rather than copied so the two ports cannot drift.

/// The copy of `project_json` for release `release` (one of `releases()`).
pub fn copy_for_release_json(project_json: &str, release: &str) -> Copy {
    let mut copy = Copy::default();
    if !releases().contains(&release) {
        copy.error = format!("no such release: {release}");
        return copy;
    }
    let Some(mut root) = json_parse(project_json) else {
        copy.error = "not a project".to_owned();
        return copy;
    };
    if !root.is_object() {
        copy.error = "not a project".to_owned();
        return copy;
    }
    let from = str_of(root.get("savedBy")).to_owned();

    // round 190pe (P20): track versions are newer than every release a copy is for.
    if has(&root, "playlistTrackVersions") {
        match lynx_app::project_file::from_json(project_json) {
            Ok(mut song) => {
                let dropped = lynx_core::song::trackversions::keep_active_only(&mut song);
                if dropped > 0 {
                    copy.lost.push(Loss {
                        text: "{0} track version(s) that are not active are left out: each track keeps the version it plays",
                        detail: dropped.to_string(),
                        sound: false,
                    });
                }
                let again_json = lynx_app::project_file::to_json(&song, false);
                if let Some(again) = json_parse(&again_json) {
                    // what the song does not hold (e.g. window layout) stays as it was
                    if let (Json::Object(orig), Json::Object(mut next)) = (root.clone(), again) {
                        for (k, v) in orig {
                            if k == "playlistTrackVersions" {
                                continue;
                            }
                            if !next.iter().any(|(nk, _)| nk == &k) {
                                next.push((k, v));
                            }
                        }
                        root = Json::Object(next);
                    } else {
                        // shouldn't happen; fall back to parsed result
                        if let Some(again2) = json_parse(&again_json) { root = again2; }
                    }
                }
            }
            Err(_) => {
                drop_key(&mut root, "playlistTrackVersions");
            }
        }
    }

    for step in STEPS {
        (step.apply)(&mut root, &mut copy.lost);
        if release == step.release {
            break;
        }
    }
    // stamped as that release's own file; where it came from, for us
    set_key(&mut root, "savedBy", Json::String(release.to_owned()));
    if !from.is_empty() {
        set_key(&mut root, "copiedFrom", Json::String(from));
    }
    copy.json = json_write(&root);
    copy.ok = true;
    copy
}

/// The copy of `song` for release `release`.
pub fn copy_for_release(song: &lynx_core::song::song::Song, release: &str) -> Copy {
    let json = lynx_app::project_file::to_json(song, false);
    copy_for_release_json(&json, release)
}

/// "<name> (for LYNX 0.1.27)": the copy's suggested file name, without extension.
pub fn copy_name(project_name: &str, release: &str) -> String {
    let base = if project_name.is_empty() { "Untitled" } else { project_name };
    format!("{base} (for LYNX {release})")
}


#[cfg(test)]
mod tests {
    use super::*;

    fn obj(pairs: Vec<(&str, Json)>) -> Json {
        Json::Object(pairs.into_iter().map(|(k, v)| (k.to_owned(), v)).collect())
    }
    fn arr(items: Vec<Json>) -> Json { Json::Array(items) }
    fn s(v: &str) -> Json { Json::String(v.to_owned()) }
    fn n(v: f64) -> Json { Json::Number(v) }
    fn b(v: bool) -> Json { Json::Bool(v) }
    fn as_arr(v: &Json) -> &Vec<Json> {
        match v {
            Json::Array(a) => a,
            _ => panic!("expected a JSON array"),
        }
    }

    #[test]
    fn releases_newest_first() {
        assert_eq!(releases(), vec!["0.1.33", "0.1.32", "0.1.31", "0.1.30", "0.1.28", "0.1.27"]);
    }

    #[test]
    fn copy_name_formats() {
        assert_eq!(copy_name("My Song", "0.1.27"), "My Song (for LYNX 0.1.27)");
        assert_eq!(copy_name("", "0.1.32"), "Untitled (for LYNX 0.1.32)");
    }

    #[test]
    fn copy_rejects_unknown_release() {
        let c = copy_for_release_json("{}", "0.0.1");
        assert!(!c.ok);
        assert!(c.error.contains("no such release"));
    }

    #[test]
    fn copy_rejects_invalid_json() {
        let c = copy_for_release_json("{", "0.1.27");
        assert!(!c.ok);
        assert_eq!(c.error, "not a project");
    }

    #[test]
    fn copy_stamps_release_and_keeps_origin() {
        let root = obj(vec![("savedBy", s("0.1.34")), ("name", s("x"))]);
        let c = copy_for_release_json(&json_write(&root), "0.1.33");
        assert!(c.ok);
        let out = json_parse(&c.json).unwrap();
        assert_eq!(str_of(out.get("savedBy")), "0.1.33");
        assert_eq!(str_of(out.get("copiedFrom")), "0.1.34");
    }

    #[test]
    fn to_0127_drops_song_level_fields() {
        let root = obj(vec![
            ("savedBy", s("0.1.34")),
            ("beatUnit", n(8.0)),
            ("linkTracksToMixer", b(true)),
            ("midiGenerate", obj(vec![("on", b(true))])),
            ("playlistRowHeight", n(24.0)),
        ]);
        let c = copy_for_release_json(&json_write(&root), "0.1.27");
        assert!(c.ok);
        let out = json_parse(&c.json).unwrap();
        assert!(out.get("beatUnit").is_none());
        assert!(out.get("linkTracksToMixer").is_none());
        assert!(out.get("midiGenerate").is_none());
        assert!(out.get("playlistRowHeight").is_none());
        assert!(c.lost.iter().any(|l| l.text.contains("beat unit")));
        assert!(c.lost.iter().any(|l| l.text.contains("Link Playlist tracks")));
        assert!(c.lost.iter().any(|l| l.text.contains("MIDI generator")));
        assert!(c.lost.iter().any(|l| l.text.contains("row height")));
    }

    #[test]
    fn to_0127_channels_drop_fields() {
        let mut root = obj(vec![
            ("beatsLaw190gx", b(true)),
            ("sfModBase190he", b(true)),
            ("channels", arr(vec![
                obj(vec![
                    ("name", s("A")),
                    ("cutOthersOnly", b(true)),
                    ("cutAtNoteEnd", b(false)),
                    ("editorScale", n(2.0)),
                    ("simplePad", obj(vec![("mode", n(1.0))])),
                    ("trackFreeze", b(true)),
                    ("samplerSettings", obj(vec![
                        ("warpModes", arr(vec![n(1.0)])),
                        ("stretchMethod", n(3.0)),
                    ])),
                ]),
                obj(vec![
                    ("name", s("SF")),
                    ("instrument", s("soundfont")),
                    ("samplerSettings", obj(vec![("stretchMethod", n(3.0))])),
                ]),
            ])),
        ]);
        let mut lost = Vec::new();
        to_release_0127(&mut root, &mut lost);
        let channels = as_arr(root.get("channels").unwrap());
        for gone in ["cutOthersOnly", "cutAtNoteEnd", "editorScale", "simplePad", "trackFreeze"] {
            assert!(channels[0].get(gone).is_none(), "{gone} kept");
        }
        let sampler = channels[0].get("samplerSettings").unwrap();
        assert!(sampler.get("warpModes").is_none());
        assert!(root.get("beatsLaw190gx").is_none());
        assert!(root.get("sfModBase190he").is_none());
        let detail = |needle: &str| -> String {
            lost.iter().find(|l| l.text.contains(needle)).unwrap().detail.clone()
        };
        assert_eq!(detail("Cut group modes"), "\"A\"");
        assert_eq!(detail("Simple workflow pad"), "\"A\"");
        assert_eq!(detail("Warp mode settings"), "\"A\"");
        assert_eq!(detail("Freeze Track"), "\"A\"");
        assert_eq!(detail("Beats warping"), "\"A\", \"SF\"");
        assert_eq!(detail("Soundfont modulation"), "\"SF\"");
        let scale = lost.iter().find(|l| l.text.contains("Plugin window sizes")).unwrap();
        assert_eq!(scale.detail, "");
        assert!(!scale.sound);
    }

    #[test]
    fn to_0127_clips_drop_groove_and_envelopes() {
        let clip = |len: usize, groove: f64, envelope: f64| {
            let mut f = vec![n(0.0); len];
            if len > 24 {
                f[24] = n(groove);
            }
            if len > 25 {
                f[25] = n(envelope);
            }
            Json::Array(f)
        };
        let mut root = obj(vec![
            ("clipEnvelopes", b(true)),
            ("playlist", arr(vec![clip(27, 2.0, 0.0), clip(26, 0.0, -1.0), clip(20, 0.0, 0.0)])),
        ]);
        let mut lost = Vec::new();
        to_release_0127(&mut root, &mut lost);
        assert!(root.get("clipEnvelopes").is_none());
        let playlist = as_arr(root.get("playlist").unwrap());
        assert_eq!(as_arr(&playlist[0]).len(), 24);
        assert_eq!(as_arr(&playlist[1]).len(), 24);
        assert_eq!(as_arr(&playlist[2]).len(), 20);
        let grooves = lost.iter().find(|l| l.text.contains("clip groove")).unwrap();
        assert_eq!(grooves.detail, "1");
        assert!(grooves.sound);
        let envelopes = lost.iter().find(|l| l.text.contains("audio clip envelope")).unwrap();
        assert_eq!(envelopes.detail, "1");
        assert!(envelopes.sound);

        // without the "clipEnvelopes" key the envelope count alone says nothing
        let mut root = obj(vec![("playlist", arr(vec![clip(26, 0.0, 0.0)]))]);
        let mut lost = Vec::new();
        to_release_0127(&mut root, &mut lost);
        assert!(!lost.iter().any(|l| l.text.contains("audio clip envelope")));
    }

    #[test]
    fn to_0127_automation_links() {
        let link = |formula: &str| arr(vec![
            s("mixerVolume"), n(0.0), n(0.0), n(0.0),
            s(formula),
        ]);
        let mut root = obj(vec![
            ("automations", arr(vec![
                obj(vec![("name", s("Multi")), ("links", arr(vec![link(""), link("")]))]),
                obj(vec![("name", s("Formula")), ("links", arr(vec![link("x*2")]))]),
                obj(vec![("name", s("Single")), ("links", arr(vec![link("")]))]),
                obj(vec![("name", s("NoLinks"))]),
            ])),
        ]);
        let mut lost = Vec::new();
        to_release_0127(&mut root, &mut lost);
        let autos = as_arr(root.get("automations").unwrap());
        assert!(autos[0].get("links").is_none());
        assert!(autos[1].get("links").is_none());
        assert!(autos[2].get("links").is_none());
        let line = lost.iter().find(|l| l.text.contains("several targets or a formula")).unwrap();
        assert_eq!(line.detail, "\"Multi\", \"Formula\"");
        assert!(line.sound);
    }

    #[test]
    fn to_0128_directwave_short_zone_records() {
        let mut short = vec![1u8, 2, 3];
        short.resize(36, 0); // 0x1F7 short of its 40 bytes, depth not yet written
        let top = vec![DwNode {
            id: 1,
            body: Vec::new(),
            container: true,
            kids: vec![DwNode {
                id: 3,
                body: Vec::new(),
                container: true,
                kids: vec![
                    DwNode { id: 0x1F4, body: vec![9, 9, 9], kids: Vec::new(), container: false },
                    DwNode { id: 0x1F7, body: short, kids: Vec::new(), container: false },
                ],
            }],
        }];
        let state = dw_write(37, &top);
        let mut root = obj(vec![
            ("channels", arr(vec![obj(vec![
                ("name", s("DW")),
                ("instrument", s("directwave")),
                ("pluginState", s(&base64_encode(&state))),
            ])])),
        ]);
        let mut lost = Vec::new();
        to_release_0128_from_rollup_030(&mut root, &mut lost);
        let text = str_of(as_arr(root.get("channels").unwrap())[0].get("pluginState"));
        let (version, out) = dw_read(&base64_decode(text).unwrap()).unwrap();
        assert_eq!(version, 37);
        let records = &out[0].kids[0].kids;
        assert_eq!(records[0].body.len(), 25);
        assert_eq!(records[1].body.len(), 40);
        assert_eq!(&records[1].body[36..40], &32i32.to_le_bytes());
    }

    #[test]
    fn to_0128_newtone_state_rewritten_to_v2() {
        let mut state: Vec<u8> = b"LXNT".to_vec();
        state.extend_from_slice(&3u32.to_le_bytes());
        let frames = 96i64;
        state.extend_from_slice(&frames.to_le_bytes());
        for v in [1.5f64, 2.5, 3.5, 4.5] {
            state.extend_from_slice(&v.to_le_bytes());
        }
        state.extend_from_slice(&7i32.to_le_bytes()); // key
        state.extend_from_slice(&1u32.to_le_bytes()); // notes
        let times = [1i64, 2, 3, 4];
        for t in times {
            state.extend_from_slice(&t.to_le_bytes());
        }
        let vals: Vec<f64> = (0..16).map(|i| i as f64).collect();
        for v in &vals {
            state.extend_from_slice(&v.to_le_bytes());
        }
        state.push(9); // enabled
        let ramps = [0.1f64, 0.2, 0.3, 0.4];
        for v in ramps {
            state.extend_from_slice(&v.to_le_bytes());
        }
        state.extend_from_slice(&100i64.to_le_bytes()); // validEnd
        state.extend_from_slice(&0.9f64.to_le_bytes()); // velocity

        let mut expected: Vec<u8> = b"LXNT".to_vec();
        expected.extend_from_slice(&2u32.to_le_bytes());
        expected.extend_from_slice(&frames.to_le_bytes());
        for v in [1.5f64, 2.5, 3.5, 4.5] {
            expected.extend_from_slice(&v.to_le_bytes());
        }
        expected.extend_from_slice(&1u32.to_le_bytes());
        for t in times {
            expected.extend_from_slice(&t.to_le_bytes());
        }
        for v in &vals {
            expected.extend_from_slice(&v.to_le_bytes());
        }
        expected.push(9);
        for v in ramps {
            expected.extend_from_slice(&v.to_le_bytes());
        }

        let mut root = obj(vec![
            ("mixer", arr(vec![obj(vec![
                ("name", s("Main")),
                ("effects", arr(vec![obj(vec![
                    ("kind", s("newtone")),
                    ("params", arr(vec![])),
                    ("state", s(&base64_encode(&state))),
                ])])),
            ])])),
        ]);
        let mut lost = Vec::new();
        to_release_0128_from_rollup_030(&mut root, &mut lost);
        let fx = as_arr(as_arr(root.get("mixer").unwrap())[0].get("effects").unwrap());
        let written = base64_decode(str_of(fx[0].get("state"))).unwrap();
        assert_eq!(written, expected);
        assert!(lost.iter().any(|l| l.text.contains("detected key and note velocities")));
        assert!(!lost.iter().any(|l| l.text.contains("natural pitch engine")));
    }

    #[test]
    fn item_notes_for_0132_drops_notes_and_counts() {
        let mut root = obj(vec![
            ("playlistTrackNotes", arr(vec![obj(vec![("track", n(0.0)), ("text", s("hi"))])])),
            ("playlistClipNotes", arr(vec![obj(vec![("id", n(1.0))])])),
            ("mixer", arr(vec![
                obj(vec![("name", s("Main")), ("notes", s("mix note"))]),
                obj(vec![("name", s("Drums"))]),
            ])),
            ("arrangements", arr(vec![
                obj(vec![("markerNotes", arr(vec![obj(vec![("m", n(1.0))])]))]),
            ])),
        ]);
        let mut lost = Vec::new();
        item_notes_for_0132(&mut root, &mut lost);
        assert!(root.get("playlistTrackNotes").is_none());
        assert!(root.get("playlistClipNotes").is_none());
        let mixer = as_arr(root.get("mixer").unwrap());
        assert!(mixer[0].get("notes").is_none());
        let arrs = as_arr(root.get("arrangements").unwrap());
        assert!(arrs[0].get("markerNotes").is_none());
        assert_eq!(lost.len(), 1);
        assert_eq!(lost[0].detail, "4");
        assert!(!lost[0].sound);
    }

    #[test]
    fn flatten_unknown_effect_becomes_utility() {
        let mut root = obj(vec![
            ("mixer", arr(vec![
                obj(vec![("name", s("Main")), ("effects", arr(vec![
                    obj(vec![("kind", s("someNewFx")), ("params", arr(vec![n(1.0), n(2.0)])), ("on", b(true))]),
                ]))]),
            ])),
        ]);
        let mut lost = Vec::new();
        flatten_effects(&mut root, &["someNewFx"], "X is not in this release: {0}", &mut lost);
        let fx = as_arr(as_arr(root.get("mixer").unwrap())[0].get("effects").unwrap());
        assert_eq!(str_of(fx[0].get("kind")), "utility");
        assert_eq!(jbool(fx[0].get("on").unwrap()), false);
        assert_eq!(lost.len(), 1);
    }

    #[test]
    fn to_0133_flattens_diptych() {
        let root = obj(vec![
            ("savedBy", s("0.1.34")),
            ("mixer", arr(vec![
                obj(vec![("name", s("Main")), ("effects", arr(vec![
                    obj(vec![("kind", s("diptych")), ("on", b(true))]),
                ]))]),
            ])),
        ]);
        let c = copy_for_release_json(&json_write(&root), "0.1.33");
        assert!(c.ok);
        let out = json_parse(&c.json).unwrap();
        let fx = as_arr(as_arr(out.get("mixer").unwrap())[0].get("effects").unwrap());
        assert_eq!(str_of(fx[0].get("kind")), "utility");
        assert!(!jbool(fx[0].get("on").unwrap()));
        assert_eq!(c.lost.len(), 1);
        assert!(c.lost[0].text.starts_with("Diptych"));
        assert!(c.lost[0].sound);
    }

    #[test]
    fn to_0133_check_190vo_slots_and_keys() {
        // Derived from src/Round190voCheck.inc: Diptych in the middle, first and
        // last slot, flattened in place, automation detached, every other key kept.
        fn effect(kind: &str, params: Vec<Json>, on: bool) -> Json {
            obj(vec![("kind", s(kind)), ("params", arr(params)), ("on", b(on))])
        }
        fn kinds(root: &Json, insert: usize) -> String {
            let fx = as_arr(as_arr(root.get("mixer").unwrap())[insert].get("effects").unwrap());
            fx.iter()
                .map(|e| {
                    let mut k = str_of(e.get("kind")).to_owned();
                    if e.get("on").is_some_and(|v| !jbool(v)) {
                        k.push_str("(off)");
                    }
                    k
                })
                .collect::<Vec<_>>()
                .join(" ")
        }
        fn key_paths(v: &Json, path: &str, out: &mut Vec<String>) {
            match v {
                Json::Object(m) => {
                    for (k, val) in m {
                        if k == "effects" || k == "params" {
                            continue; // the slots: compared by kinds
                        }
                        let p = format!("{path}/{k}");
                        out.push(p.clone());
                        key_paths(val, &p, out);
                    }
                }
                Json::Array(items) => {
                    for item in items {
                        key_paths(item, &format!("{path}[]"), out);
                    }
                }
                _ => {}
            }
        }

        let root = obj(vec![
            ("savedBy", s("0.1.34")),
            ("mixer", arr(vec![
                obj(vec![("name", s("Master"))]),
                obj(vec![("name", s("Insert 1")), ("effects", arr(vec![
                    effect("utility", vec![n(0.2)], true),
                    effect("diptych", vec![n(0.7)], true),
                    effect("reverb", vec![], true),
                ]))]),
                obj(vec![("name", s("Insert 2")), ("effects", arr(vec![
                    effect("diptych", vec![], true),
                    effect("utility", vec![n(0.4)], true),
                    effect("diptych", vec![], true),
                ]))]),
                obj(vec![("name", s("Insert 3")), ("effects", arr(vec![effect("reverb", vec![], true)]))]),
            ])),
            ("patterns", arr(vec![obj(vec![("events", arr(vec![
                obj(vec![("target", arr(vec![s("effectParam"), n(1.0), n(1.0), n(0.0)]))]),
                obj(vec![("target", arr(vec![s("channelPan"), n(4.0), n(0.0), n(0.0)]))]),
            ]))])])),
            ("channels", arr(vec![
                obj(vec![("name", s("C0"))]),
                obj(vec![("name", s("C1"))]),
                obj(vec![("name", s("C2"))]),
                obj(vec![("name", s("C3"))]),
                obj(vec![("name", s("C4"))]),
                obj(vec![("name", s("Morphine 190vo")), ("instrument", s("morphine")), ("pluginState", s("AAEC"))]),
            ])),
            ("clipGrid", obj(vec![("clips", arr(vec![])), ("followChain", arr(vec![n(0.0), n(2.0)]))])),
        ]);

        let copy = copy_for_release_json(&json_write(&root), "0.1.33");
        assert!(copy.ok, "{}", copy.error);
        assert_eq!(copy.lost.len(), 1);
        assert!(copy.lost[0].text.starts_with("Diptych (the dimension chorus) is not in this release"));
        assert!(copy.lost[0].sound);
        assert!(!copy.lost[0].detail.split(',').next().unwrap().is_empty());

        let out = json_parse(&copy.json).unwrap();
        assert_eq!(str_of(out.get("savedBy")), "0.1.33");
        assert!(!str_of(out.get("copiedFrom")).is_empty());
        assert_eq!(kinds(&out, 1), "utility utility(off) reverb");
        assert_eq!(kinds(&out, 2), "utility(off) utility utility(off)");
        assert_eq!(kinds(&out, 3), "reverb");
        assert!(!copy.json.contains("\"diptych\""));

        let mut before = Vec::new();
        let mut after = Vec::new();
        key_paths(&root, "", &mut before);
        key_paths(&out, "", &mut after);
        before.sort();
        before.dedup();
        after.sort();
        after.dedup();
        for side in [&mut before, &mut after] {
            side.retain(|k| k != "/copiedFrom");
        }
        for k in &before {
            assert!(k == "/savedBy" || after.contains(k), "the copy lost the key {k}");
        }
        for k in &after {
            assert!(before.contains(k), "the copy gained the key {k}");
        }

        assert_eq!(out.get("clipGrid"), root.get("clipGrid"));
        assert_eq!(
            str_of(as_arr(out.get("channels").unwrap())[5].get("pluginState")),
            "AAEC"
        );
        let events = as_arr(as_arr(as_arr(out.get("patterns").unwrap())[0].get("events").unwrap())[0].get("target").unwrap());
        assert_eq!(str_of(Some(&events[0])), "none"); // the Diptych knob's automation is detached

        // the 0.1.32 copy is this copy plus the 0.1.32 step: the Diptych line once
        for release in ["0.1.32", "0.1.31", "0.1.30", "0.1.28"] {
            let older = copy_for_release_json(&json_write(&root), release);
            assert!(older.ok, "{release}: {}", older.error);
            let lines = older.lost.iter().filter(|l| l.text.starts_with("Diptych (the dimension chorus)")).count();
            assert_eq!(lines, 1, "{release}: Diptych line");
            assert!(!older.json.contains("\"diptych\""), "{release}: keeps a Diptych");
            let older_root = json_parse(&older.json).unwrap();
            assert_eq!(as_arr(as_arr(older_root.get("mixer").unwrap())[1].get("effects").unwrap()).len(), 3);
            assert_eq!(as_arr(as_arr(older_root.get("mixer").unwrap())[2].get("effects").unwrap()).len(), 3);
        }
        // saving the 0.1.33 copy again for 0.1.32 does not name Diptych a second time
        let twice = copy_for_release_json(&copy.json, "0.1.32");
        assert!(!twice.lost.iter().any(|l| l.text.starts_with("Diptych")));

        let plain = copy_for_release_json(&json_write(&obj(vec![("savedBy", s("0.1.34")), ("name", s("Default"))])), "0.1.33");
        assert!(plain.ok);
        assert!(plain.lost.is_empty());
    }

    #[test]
    fn to_0130_check_190ov_link_scales() {
        // Derived from src/AutoLinks190ovCheck.inc: a linked automation clip's
        // control scales go (0.1.30 plays links 1:1), one sound line names it.
        let linked = obj(vec![
            ("name", s("Sends up")),
            ("target", arr(vec![s("mixerVolume"), n(1.0), n(0.0), n(0.0)])),
            ("links", arr(vec![
                arr(vec![s("mixerVolume"), n(1.0), n(0.0), n(0.0)]),
                arr(vec![s("mixerVolume"), n(2.0), n(0.0), n(0.0), n(0.125), n(0.3333333), n(0.875)]),
            ])),
            ("points", arr(vec![arr(vec![n(0.0), n(0.25)]), arr(vec![n(96.0), n(0.75)])])),
        ]);
        let plain = obj(vec![
            ("name", s("Fader 1")),
            ("target", arr(vec![s("mixerVolume"), n(1.0), n(0.0), n(0.0)])),
            ("points", arr(vec![arr(vec![n(0.0), n(0.5)])])),
        ]);
        let clip = |automation: f64, track: f64| {
            arr(vec![n(0.0), n(96.0), n(0.0), n(0.0), n(0.0), n(2.0), n(automation), n(track)])
        };
        let root = obj(vec![
            ("savedBy", s("0.1.33")),
            ("playlist", arr(vec![clip(0.0, 4.0), clip(1.0, 5.0)])),
            ("automations", arr(vec![linked.clone(), plain.clone()])),
        ]);
        let c = copy_for_release_json(&json_write(&root), "0.1.30");
        assert!(c.ok, "{}", c.error);
        let lines: Vec<&Loss> = c
            .lost
            .iter()
            .filter(|l| l.text.starts_with("Automation clips linked to several controls"))
            .collect();
        assert_eq!(lines.len(), 1);
        assert!(lines[0].detail.contains("\"Sends up\""));
        assert!(lines[0].sound);
        let out = json_parse(&c.json).unwrap();
        let autos = as_arr(out.get("automations").unwrap());
        assert_eq!(autos.len(), 2);
        let links = as_arr(autos[0].get("links").unwrap());
        assert_eq!(links.len(), 2);
        assert_eq!(as_arr(&links[1]).len(), 5); // the scale is gone
        assert_eq!(jint(&as_arr(&links[1])[1]), 2); // the second link's target is kept

        // LYNX's own links (no scale, no other clip of their controls): no line
        let mut own_links = as_arr(autos[0].get("links").unwrap())[1].clone();
        if let Json::Array(fields) = &mut own_links {
            fields.truncate(5);
        }
        let own = obj(vec![
            ("savedBy", s("0.1.33")),
            ("playlist", arr(vec![clip(0.0, 4.0)])),
            ("automations", arr(vec![
                obj(vec![
                    ("name", s("Sends up")),
                    ("target", arr(vec![s("mixerVolume"), n(1.0), n(0.0), n(0.0)])),
                    ("links", arr(vec![as_arr(autos[0].get("links").unwrap())[0].clone(), own_links])),
                ]),
            ])),
        ]);
        let c = copy_for_release_json(&json_write(&own), "0.1.30");
        assert!(c.ok);
        assert!(!c.lost.iter().any(|l| l.text.starts_with("Automation clips linked to several controls")));
    }

    #[test]
    fn to_0132_check_190tf_additions() {
        // Derived from src/Downgrade0132_190tfCheck.inc: exercises every 0.1.33 addition
        // when downgrading to 0.1.32 (and verifies older releases run 0.1.32 too).
        let mut clip_27: Vec<Json> = (0..26).map(|_| n(0.0)).collect();
        clip_27.push(b(true)); // index 26: noGhosts = true
        let mut clip_27b: Vec<Json> = (0..26).map(|_| n(0.0)).collect();
        clip_27b.push(b(false)); // the second clip: ghost notes shown

        // A DirectWave state with one ordinary zone record and LYNX's own one.
        let dw_state = {
            let zone = DwNode {
                id: 3,
                body: Vec::new(),
                container: true,
                kids: vec![
                    DwNode { id: 0x1F7, body: vec![0; dw_zone_record_size(0x1F7)], kids: Vec::new(), container: false },
                    DwNode { id: DW_LYNX_ZONE_RECORD, body: vec![1, 2, 3], kids: Vec::new(), container: false },
                ],
            };
            let program = DwNode { id: 1, body: Vec::new(), container: true, kids: vec![zone] };
            base64_encode(&dw_write(37, &[program]))
        };

        let root = obj(vec![
            ("savedBy", s("0.1.33")),
            ("flAutomationPpq", n(96.0)),
            ("info", obj(vec![("comments", s("Project notes 190tj"))])),
            ("playlistTracksPinned", arr(vec![n(0.0)])),
            ("playlistTrackNotes", arr(vec![obj(vec![("track", n(0.0)), ("text", s("Track notes 190tj"))])])),
            ("playlistClipNotes", arr(vec![obj(vec![("id", n(1.0)), ("text", s("Clip notes 190tj"))])])),
            ("playlist", arr(vec![Json::Array(clip_27), Json::Array(clip_27b)])),
            ("channels", arr(vec![
                obj(vec![("name", s("Kick")), ("instrument", s("kick")), ("modelParams", s("0 900"))]),
                obj(vec![("name", s("Snare")), ("instrument", s("snare"))]),
                obj(vec![("name", s("Synth")), ("instrument", s("synth"))]),
                obj(vec![("name", s("Sampler 190tf")), ("instrument", s("sampler"))]),
                obj(vec![("name", s("Layer 190tf")), ("instrument", s("layer"))]),
                obj(vec![("name", s("Slicex 190ti")), ("instrument", s("slicex"))]),
                obj(vec![("name", s("Bass 190tf")), ("instrument", s("transistorbass")), ("sample", s("lynxdata:tb303.wav"))]),
                obj(vec![("name", s("DirectWave 190tf")), ("instrument", s("directwave")), ("pluginState", s(&dw_state))]),
            ])),
            ("patterns", arr(vec![
                obj(vec![
                    ("notes", arr(vec![
                        arr(vec![n(0.0), n(1.0), n(2.0)]), // synth (ch 2)
                        arr(vec![n(0.0), n(1.0), n(3.0)]), // sampler (ch 3)
                        arr(vec![n(0.0), n(1.0), n(4.0)]), // layer (ch 4)
                    ])),
                    ("heldNotes", arr(vec![n(0.0), n(1.0), n(2.0)])),
                    ("draftLength", n(16.0)),
                    ("length", n(16.0)),
                ]),
            ])),
            ("mixer", arr(vec![
                obj(vec![("name", s("Main"))]),
                obj(vec![
                    ("name", s("Insert 1")),
                    ("notes", s("Insert notes 190tj")),
                    ("effectsOn", b(false)),
                    ("effects", arr(vec![
                        obj(vec![("kind", s("utility")), ("params", arr(vec![])), ("title", s("Bus utility 190tf")), ("on", b(true))]),
                    ])),
                ]),
            ])),
            ("arrangements", arr(vec![
                obj(vec![("markerNotes", arr(vec![obj(vec![("m", n(0.0)), ("text", s("Marker notes 190tj"))])]))]),
            ])),
            ("automations", arr(vec![
                obj(vec![
                    ("name", s("Slicex pitch 190ti")),
                    ("target", arr(vec![s("channelParam"), n(5.0), n(0.0), n(5.0)])),
                ]),
                obj(vec![
                    ("name", s("Slicex channel pitch 190ti")),
                    ("target", arr(vec![s("channelParam"), n(5.0), n(0.0), n(CHANNEL_PITCH_PARAM as f64)])),
                ]),
                obj(vec![
                    ("name", s("Snare tone 190tf")),
                    ("target", arr(vec![s("channelParam"), n(1.0), n(0.0), n(1.0)])),
                ]),
            ])),
        ]);

        let c = copy_for_release_json(&json_write(&root), "0.1.32");
        assert!(c.ok);
        let out = json_parse(&c.json).unwrap();
        assert_eq!(str_of(out.get("savedBy")), "0.1.32");
        assert!(out.get("playlistTracksPinned").is_none());
        assert_eq!(jint(out.get("flAutomationPpq").unwrap()), 96);

        let playlist = as_arr(out.get("playlist").unwrap());
        assert_eq!(playlist.len(), 2);
        for clip in playlist {
            assert_eq!(as_arr(clip).len(), 26); // index 26 (ghost notes) is gone on both
        }

        let pat = &as_arr(out.get("patterns").unwrap())[0];
        assert!(pat.get("draftLength").is_none());
        assert!(pat.get("length").is_none());
        let held = as_arr(pat.get("heldNotes").unwrap());
        assert_eq!(held.len(), 1);
        assert_eq!(jint(&held[0]), 0);
        // the kept held note is the generator's (Synth, channel 2), not the Sampler's or the Layer's
        let kept_note = &as_arr(pat.get("notes").unwrap())[jint(&held[0]) as usize];
        assert_eq!(jint(&as_arr(kept_note)[2]), 2);

        let mixer1 = &as_arr(out.get("mixer").unwrap())[1];
        assert!(mixer1.get("effectsOn").is_none());
        assert!(mixer1.get("notes").is_none());
        let fx0 = &as_arr(mixer1.get("effects").unwrap())[0];
        assert!(fx0.get("title").is_none());
        assert!(!jbool(fx0.get("on").unwrap()));

        let channels = as_arr(out.get("channels").unwrap());
        let dw = channels.iter().find(|ch| str_of(ch.get("name")) == "DirectWave 190tf").unwrap();
        let state = base64_decode(str_of(dw.get("pluginState"))).unwrap();
        let (_, top) = dw_read(&state).unwrap();
        let zone = top[0].kids.iter().find(|k| k.id == 3).unwrap();
        assert!(!zone.kids.iter().any(|k| k.id == DW_LYNX_ZONE_RECORD));
        assert!(zone.kids.iter().any(|k| k.id == 0x1F7));

        let kick = channels.iter().find(|ch| str_of(ch.get("name")) == "Kick").unwrap();
        assert_eq!(str_of(kick.get("modelParams")), "0 900");
        let bass = channels.iter().find(|ch| str_of(ch.get("name")) == "Bass 190tf").unwrap();
        assert_eq!(str_of(bass.get("sample")), "lynxdata:tb303.wav");
        assert_eq!(as_arr(out.get("automations").unwrap()).len(), 3);

        assert!(out.get("playlistTrackNotes").is_none());
        assert!(out.get("playlistClipNotes").is_none());
        assert!(!c.json.contains("markerNotes"));
        assert!(c.json.contains("Project notes 190tj"));
        assert!(!c.json.contains("Track notes 190tj"));
        assert!(!c.json.contains("Clip notes 190tj"));

        let notes_line = c.lost.iter().find(|l| l.text.starts_with("{0} note(s)")).unwrap();
        assert_eq!(notes_line.detail, "4");
        assert!(!notes_line.sound);
        let slicex_line = c.lost.iter().find(|l| l.text.starts_with("Automation of Slicex's")).unwrap();
        assert!(slicex_line.detail.contains("Slicex pitch 190ti"));
        assert!(slicex_line.detail.contains("Slicex channel pitch 190ti"));
        assert!(slicex_line.sound);

        let expected_prefixes = [
            "These channels play LYNX SHARE's own data set",
            "Pinned Playlist tracks scroll with the other tracks",
            "\"Show ghost notes\" is on again for every Playlist track",
            "Effect slots show their plugin's name",
            "{0} FL step note(s) on Sampler and audio clip channels end after one step",
            "DirectWave zones imported as release samples or key switches play as plain zones",
            "LYNX's Kick, Snare, Clap and Hat play their default sound",
            "Automation and links on the Kick, Snare, Clap and Hat knobs",
            "{0} note(s) of the Notes window on Playlist tracks, Mixer inserts, markers and clips",
            "Automation of Slicex's master knobs",
            "Inserts with their effects switched off have every effect slot switched off instead",
        ];
        for prefix in expected_prefixes {
            let count = c.lost.iter().filter(|l| l.text.starts_with(prefix)).count();
            assert_eq!(count, 1, "expected 1 loss starting with {prefix:?}, got {count}");
        }
        assert_eq!(c.lost.len(), expected_prefixes.len());

        // Older copies run the 0.1.32 step first: each line once there too.
        for release in ["0.1.31", "0.1.30", "0.1.28"] {
            let older = copy_for_release_json(&json_write(&root), release);
            assert!(older.ok, "{release}: {}", older.error);
            for prefix in expected_prefixes {
                let count = older.lost.iter().filter(|l| l.text.starts_with(prefix)).count();
                assert_eq!(count, 1, "{release}: expected 1 loss starting with {prefix:?}, got {count}");
            }
        }
    }

    #[test]
    fn to_0132_default_song_has_no_losses() {
        let root = obj(vec![("savedBy", s("0.1.33")), ("name", s("Default"))]);
        let c = copy_for_release_json(&json_write(&root), "0.1.32");
        assert!(c.ok);
        assert!(c.lost.is_empty());
    }

    // -----------------------------------------------------------------------
    // Property tests over the whole step chain (deterministic seeds)
    // -----------------------------------------------------------------------

    /// xorshift64*: tiny deterministic generator, so the cases never change.
    struct PropRng(u64);

    impl PropRng {
        fn new(seed: u64) -> Self {
            PropRng(seed.wrapping_mul(0x9E37_79B9_7F4A_7C15) | 1)
        }
        fn next(&mut self) -> u64 {
            let mut x = self.0;
            x ^= x >> 12;
            x ^= x << 25;
            x ^= x >> 27;
            self.0 = x;
            x.wrapping_mul(0x2545_F491_4F6C_DD1D)
        }
        fn below(&mut self, n: usize) -> usize {
            (self.next() % n as u64) as usize
        }
    }

    const PROP_KEYS: &[&str] = &[
        "savedBy", "name", "mixer", "channels", "patterns", "playlist", "automations",
        "arrangements", "clipGrid", "playlistTrackVersions", "info", "tracker",
        "remoteMappings", "exportMarkers", "slideNoteProps", "mainVolume", "beatUnit",
        "linkTracksToMixer", "midiGenerate", "playlistRowHeight", "playlistTracksPinned",
        "playlistTrackNotes", "playlistClipNotes", "flAutomationPpq", "projectId",
        "modulators", "effects", "params", "notes", "events", "links", "target",
        "version", "kind", "instrument", "pluginState", "modelParams", "sample",
    ];

    fn prop_string(rng: &mut PropRng) -> String {
        match rng.below(10) {
            0 => String::new(),
            1 => "0.1.34".to_owned(),
            2 => "utility".to_owned(),
            3 => "diptych".to_owned(),
            4 => "sampler".to_owned(),
            5 => "morphine".to_owned(),
            6 => "channelParam".to_owned(),
            7 => "AAEC".to_owned(),
            _ => format!("s{}", rng.below(1000)),
        }
    }

    fn prop_key(rng: &mut PropRng) -> String {
        if rng.below(3) == 0 {
            PROP_KEYS[rng.below(PROP_KEYS.len())].to_owned()
        } else {
            format!("zzProp{}", rng.below(1000))
        }
    }

    /// Bounded random JSON: at most 4 deep, 4 members per list.
    fn prop_json(rng: &mut PropRng, depth: usize) -> Json {
        let choices = if depth >= 4 { 4 } else { 8 };
        match rng.below(choices) {
            0 => Json::Null,
            1 => Json::Bool(rng.below(2) == 0),
            2 => Json::Number(rng.below(100) as f64 / 4.0),
            3 => Json::String(prop_string(rng)),
            4 | 5 => Json::Array((0..rng.below(4)).map(|_| prop_json(rng, depth + 1)).collect()),
            6 | 7 => Json::Object(
                (0..rng.below(4))
                    .map(|_| (prop_key(rng), prop_json(rng, depth + 1)))
                    .collect(),
            ),
            _ => Json::Null,
        }
    }

    /// One bounded edit somewhere in the tree.
    fn prop_mutate(v: &mut Json, rng: &mut PropRng, depth: usize) {
        let roll = rng.below(100);
        match v {
            Json::Object(members) => {
                if roll < 20 && !members.is_empty() {
                    let i = rng.below(members.len());
                    members.remove(i);
                } else if roll < 40 {
                    let key = prop_key(rng);
                    members.push((key, prop_json(rng, depth + 1)));
                } else if roll < 80 && !members.is_empty() && depth < 5 {
                    let i = rng.below(members.len());
                    prop_mutate(&mut members[i].1, rng, depth + 1);
                } else if !members.is_empty() {
                    let i = rng.below(members.len());
                    members[i].1 = prop_json(rng, depth + 1);
                }
            }
            Json::Array(items) => {
                if roll < 20 && !items.is_empty() {
                    let i = rng.below(items.len());
                    items.remove(i);
                } else if roll < 40 {
                    items.push(prop_json(rng, depth + 1));
                } else if roll < 80 && !items.is_empty() && depth < 5 {
                    let i = rng.below(items.len());
                    prop_mutate(&mut items[i], rng, depth + 1);
                } else if !items.is_empty() {
                    let i = rng.below(items.len());
                    items[i] = prop_json(rng, depth + 1);
                }
            }
            _ => {
                if roll < 60 {
                    *v = prop_json(rng, depth + 1);
                }
            }
        }
    }

    fn prop_version(v: &str) -> Option<(u64, u64, u64)> {
        let mut parts = v.split('.');
        let major = parts.next()?.parse().ok()?;
        let minor = parts.next()?.parse().ok()?;
        let patch = parts.next()?.parse().ok()?;
        if parts.next().is_some() {
            return None;
        }
        Some((major, minor, patch))
    }

    fn prop_top_keys(v: &Json) -> std::collections::BTreeSet<String> {
        match v {
            Json::Object(members) => members.iter().map(|(k, _)| k.clone()).collect(),
            _ => std::collections::BTreeSet::new(),
        }
    }

    fn prop_call(json: &str, release: &str) -> Copy {
        let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            copy_for_release_json(json, release)
        }));
        match result {
            Ok(copy) => copy,
            Err(_) => panic!("copy_for_release_json panicked for release {release}\ninput: {json}"),
        }
    }

    #[test]
    fn property_chain_keeps_fields_and_drops_monotonically() {
        // A real default song, randomly edited, then run through every release.
        let base = lynx_app::project_file::to_json(&lynx_core::song::song::Song::default(), false);
        let seeds = [1u64, 2, 3, 7, 11, 42, 99, 1234, 0xDEAD, 0xBEEF];
        let mut seen_releases = Vec::new();
        for seed in seeds {
            let mut rng = PropRng::new(seed);
            let mut root = json_parse(&base).expect("default song JSON parses");
            for _ in 0..=rng.below(6) {
                if rng.below(2) == 0 {
                    prop_mutate(&mut root, &mut rng, 0);
                } else if let Json::Object(members) = &mut root {
                    let key = PROP_KEYS[rng.below(PROP_KEYS.len())].to_owned();
                    let value = prop_json(&mut rng, 1);
                    match members.iter_mut().find(|(k, _)| *k == key) {
                        Some((_, v)) => *v = value,
                        None => members.push((key, value)),
                    }
                }
            }
            if let Json::Object(members) = &mut root {
                members.retain(|(k, _)| k != "savedBy");
                members.push(("savedBy".to_owned(), Json::String("0.1.34".to_owned())));
            }
            // Unknown top-level fields: no step knows them, so every copy keeps them.
            let sentinels: Vec<(String, Json)> = (0..3)
                .map(|i| (format!("zzPropSentinel{i}"), prop_json(&mut rng, 3)))
                .collect();
            if let Json::Object(members) = &mut root {
                for (k, v) in &sentinels {
                    members.push((k.clone(), v.clone()));
                }
            }
            let input = json_write(&root);
            let mut newer_keys: Option<std::collections::BTreeSet<String>> = None;
            for release in releases() {
                let copy = prop_call(&input, release);
                assert!(copy.ok, "seed {seed}, release {release}: {}", copy.error);
                let out = json_parse(&copy.json).expect("copy is valid JSON");
                let out_keys = prop_top_keys(&out);
                assert_eq!(
                    out.get("savedBy").and_then(|v| match v { Json::String(s) => Some(s.as_str()), _ => None }),
                    Some(release),
                    "seed {seed}: savedBy is the target release"
                );
                assert_eq!(
                    out.get("copiedFrom").and_then(|v| match v { Json::String(s) => Some(s.as_str()), _ => None }),
                    Some("0.1.34"),
                    "seed {seed}, release {release}: origin kept"
                );
                for (k, v) in &sentinels {
                    assert_eq!(out.get(k), Some(v), "seed {seed}, release {release}: unknown field {k} changed");
                }
                if let Some(prev) = &newer_keys {
                    for k in &out_keys {
                        assert!(prev.contains(k), "seed {seed}: key {k} came back at older release {release}");
                    }
                }
                newer_keys = Some(out_keys);
                seen_releases.push(release);
            }
        }
        // The release list itself is strictly newest to oldest.
        let versions: Vec<(u64, u64, u64)> = releases().iter().map(|r| prop_version(r).unwrap()).collect();
        for pair in versions.windows(2) {
            assert!(pair[0] > pair[1], "releases are not strictly decreasing: {pair:?}");
        }
        assert!(seen_releases.len() >= 6);
    }

    // Ogun state builders (core/Ogun.cpp `parseState` / `readCurve` layout;
    // the link-velocity flag at plugin +0x20a of FlParity190piTests.inc):
    // a version >= 14 body — 256 parameter bytes, delay/EQ words, comment,
    // 13 articulators, 4 maps. Curve versions 0/1/2 exercise every point
    // size; `corrupt_env` writes a point count past readCurve's 100000 cap.
    fn ogun_curve(ver: i32, corrupt: bool) -> Vec<u8> {
        fn put(v: &mut Vec<u8>, x: i32) {
            v.extend_from_slice(&x.to_le_bytes());
        }
        let mut v = Vec::new();
        put(&mut v, 3);
        put(&mut v, ver);
        put(&mut v, if corrupt { 100001 } else { 1 });
        if ver >= 2 {
            v.extend_from_slice(&0.0f64.to_le_bytes());
            v.extend_from_slice(&0.5f64.to_le_bytes());
        } else {
            v.extend_from_slice(&0.0f32.to_le_bytes());
            v.extend_from_slice(&0.5f32.to_le_bytes());
        }
        v.extend_from_slice(&0.0f32.to_le_bytes()); // point time
        if ver >= 1 {
            v.push(0); // point mode, then 3 skipped bytes
            v.resize(v.len() + 3, 0);
        }
        for _ in 0..5 {
            put(&mut v, 0);
        }
        v
    }

    fn ogun_art(corrupt_env: bool) -> Vec<u8> {
        fn put(v: &mut Vec<u8>, x: i32) {
            v.extend_from_slice(&x.to_le_bytes());
        }
        let mut v = Vec::new();
        put(&mut v, 3); // articulator version word
        v.resize(v.len() + 12, 0); // base / env amount / LFO amount
        v.extend_from_slice(&ogun_curve(0, corrupt_env)); // env, curve version 0
        v.resize(v.len() + 16, 0); // ADSR words
        v.extend_from_slice(&ogun_curve(1, false)); // LFO, version 1 (no lfoExtra)
        v.resize(v.len() + 16, 0); // LFO knob words
        for _ in 0..4 {
            v.extend_from_slice(&ogun_curve(2, false)); // key / vel / X / Y maps
        }
        v
    }

    fn ogun_state(
        version: u32,
        flag: u8,
        long_comment: bool,
        autogun_seed: bool,
        corrupt_env: bool,
        truncate: bool,
    ) -> Vec<u8> {
        let mut body = vec![0u8; 0x100];
        body[0xde] = flag; // plugin +0x20a (link velocity)
        body.resize(0x103, 0); // delay bytes
        body.resize(body.len() + 12, 0); // EQ band types
        if version < 18 {
            body.extend_from_slice(&2i32.to_le_bytes());
            body.extend_from_slice(b"hi");
        } else if long_comment {
            body.push(0xff);
            body.extend_from_slice(&2i32.to_le_bytes());
            body.extend_from_slice(&[b'h', 0, b'i', 0]);
        } else {
            body.push(2);
            body.extend_from_slice(&[b'h', 0, b'i', 0]);
        }
        if autogun_seed {
            body.resize(body.len() + 4, 0);
        }
        for k in 0..13 {
            body.extend_from_slice(&ogun_art(corrupt_env && k == 0));
        }
        for _ in 0..4 {
            body.extend_from_slice(&ogun_curve(2, false));
        }
        if truncate {
            let n = body.len() - 10;
            body.truncate(n);
        }
        let mut state = version.to_le_bytes().to_vec();
        state.extend_from_slice(&lynx_formats::inflate::zlib_stored(&body));
        state
    }

    #[test]
    fn ogun_link_velocity_valid_state_flag() {
        assert!(ogun_links_velocity(&ogun_state(14, 1, false, false, false, false), false));
        assert!(!ogun_links_velocity(&ogun_state(14, 0, false, false, false, false), false));
    }

    #[test]
    fn ogun_link_velocity_comment_forms_and_autogun_seed() {
        // version >= 18, 0xff long-form UTF-16 comment.
        assert!(ogun_links_velocity(&ogun_state(18, 1, true, false, false, false), false));
        // Autogun version >= 19 stores a 4-byte random-pad seed after the
        // comment; without it the articulator walk desynchronises.
        assert!(ogun_links_velocity(&ogun_state(19, 1, false, true, false, false), true));
        assert!(!ogun_links_velocity(&ogun_state(19, 1, false, false, false, false), true));
    }

    #[test]
    fn ogun_link_velocity_corrupt_curve_rejected_despite_flag() {
        // readCurve rejects a point count over 100000: parseState fails, so
        // no link-velocity loss line (the pre-full-parse probe reported it).
        assert!(!ogun_links_velocity(&ogun_state(14, 1, false, false, true, false), false));
        // A body truncated inside the last map curve is likewise rejected.
        assert!(!ogun_links_velocity(&ogun_state(14, 1, false, false, false, true), false));
    }

    // Harmor state builders (core/Harmor.cpp `readCurve` / `readArt` /
    // `parseCurrent` / `upgradeOldState` layouts): a version-3 curve with no
    // points, an articulator, a part and a whole state. `resynth` sets the
    // image object's mode word (parseImage: mode != 0 is resynthesis).
    fn harmor_curve() -> Vec<u8> {
        let mut v = Vec::new();
        for x in [1i32, 3, 0] {
            v.extend_from_slice(&x.to_le_bytes());
        }
        v.resize(v.len() + 20, 0);
        v
    }

    fn harmor_art(corrupt: bool) -> Vec<u8> {
        fn put(v: &mut Vec<u8>, x: i32) {
            v.extend_from_slice(&x.to_le_bytes());
        }
        let mut v = Vec::new();
        put(&mut v, 0);
        for _ in 0..3 {
            put(&mut v, 0);
        }
        if corrupt {
            for x in [1i32, 3, 5000] {
                put(&mut v, x);
            }
            v.resize(v.len() + 20, 0);
        } else {
            v.extend_from_slice(&harmor_curve());
        }
        for _ in 0..4 {
            put(&mut v, 0);
        }
        v.extend_from_slice(&harmor_curve()); // LFO curve, version 3 …
        for _ in 0..5 {
            put(&mut v, 0); // … its 4 knobs plus the version-3 extra word
        }
        for _ in 0..9 {
            v.extend_from_slice(&harmor_curve());
        }
        v
    }

    fn harmor_part(old_layout: bool, resynth: bool, corrupt_first_art: bool) -> Vec<u8> {
        let mut body: Vec<u8> = Vec::new();
        for _ in 0..if old_layout { 385 } else { 386 } {
            body.extend_from_slice(&0i32.to_le_bytes());
        }
        body.resize(body.len() + 0x30 + 0x4b, 0);
        for k in 0..43 {
            if old_layout && k == 33 {
                continue; // articulator 33 is not stored in the old layout
            }
            body.extend_from_slice(&harmor_art(corrupt_first_art && k == 0));
        }
        for _ in 0..26 {
            body.extend_from_slice(&harmor_curve());
        }
        body.extend_from_slice(&0i32.to_le_bytes()); // image object version
        body.extend_from_slice(&(resynth as i32).to_le_bytes()); // image mode
        body.resize(body.len() + 40, 0); // to the 4 + 0x2c image header
        let mut out = (body.len() as u32).to_le_bytes().to_vec();
        out.extend_from_slice(&body);
        out
    }

    fn harmor_state(
        version_word: u32,
        mask: u32,
        old_layout: bool,
        parts: [Option<bool>; 2],
        global_block: bool,
        corrupt_first_art: bool,
    ) -> Vec<u8> {
        let mut v = version_word.to_le_bytes().to_vec();
        v.extend_from_slice(&mask.to_le_bytes());
        for (i, part) in parts.iter().enumerate() {
            if mask >> i & 1 == 1 {
                if let Some(resynth) = part {
                    v.extend_from_slice(&harmor_part(old_layout, *resynth, corrupt_first_art));
                }
            }
        }
        if global_block {
            v.resize(v.len() + 0xd4 + 0x18 + 0x3d, 0);
        }
        v
    }

    #[test]
    fn harmor_old_layout_v11_resynthesis_detected() {
        // Version 11 also converts the smoothing times (upgradeOldState);
        // the probe must still reach the image object.
        let state = harmor_state(11, 0b101, true, [Some(true), None], true, false);
        assert!(harmor_uses_resynthesis(&state));
        let plain = harmor_state(11, 0b101, true, [Some(false), None], true, false);
        assert!(!harmor_uses_resynthesis(&plain));
    }

    #[test]
    fn harmor_old_layout_v15_second_part_resynthesis_detected() {
        // Encoded version word (vw > 0xffff: version in the high word), only
        // part B present, resynthesis mode there.
        let state = harmor_state(15 << 16, 0b110, true, [None, Some(true)], true, false);
        assert!(harmor_uses_resynthesis(&state));
    }

    #[test]
    fn harmor_old_layout_rejections() {
        // No global block: upgradeOldState fails, parseCurrent never runs.
        let no_global = harmor_state(13, 0b101, true, [Some(true), None], false, false);
        assert!(!harmor_uses_resynthesis(&no_global));
        // Mask without the global bit (upgradeOldState requires mask & 4).
        let no_global_bit = harmor_state(13, 0b001, true, [Some(true), None], true, false);
        assert!(!harmor_uses_resynthesis(&no_global_bit));
        // A corrupt curve (5000 points) in the first stored articulator.
        let corrupt = harmor_state(14, 0b101, true, [Some(true), None], true, true);
        assert!(!harmor_uses_resynthesis(&corrupt));
        // Version 10 is below the old layout: neither parser accepts it.
        let v10 = harmor_state(10, 0b101, true, [Some(true), None], true, false);
        assert!(!harmor_uses_resynthesis(&v10));
    }

    #[test]
    fn harmor_current_layout_still_detected() {
        let state = harmor_state(19, 0b101, false, [Some(true), None], true, false);
        assert!(harmor_uses_resynthesis(&state));
        let plain = harmor_state(19, 0b101, false, [Some(false), None], true, false);
        assert!(!harmor_uses_resynthesis(&plain));
    }

    #[test]
    fn harmor_old_layout_resynthesis_named_in_0128_copy() {
        // The 0.1.28 step reports Harmor resynthesis channels by name.
        let state = harmor_state(13, 0b101, true, [Some(true), None], true, false);
        let root = obj(vec![
            ("savedBy", s("0.1.34")),
            ("channels", arr(vec![obj(vec![
                ("name", s("Lead")),
                ("instrument", s("harmor")),
                ("engineRev", n(1.0)),
                ("pluginState", s(&base64_encode(&state))),
            ])])),
            ("mixer", arr(vec![])),
            ("patterns", arr(vec![])),
            ("playlist", arr(vec![])),
        ]);
        let copy = copy_for_release_json(&json_write(&root), "0.1.28");
        assert!(copy.ok, "{}", copy.error);
        let line = copy
            .lost
            .iter()
            .find(|l| l.text.starts_with("Harmor parts with a sample in the IMG section"))
            .expect("resynthesis loss line for the old-layout state");
        assert_eq!(line.detail, "\"Lead\"");
        assert!(line.sound);
    }

    #[test]
    fn property_no_panic_on_malformed_song_json() {
        let seeds = [5u64, 13, 21, 34, 55, 89, 144, 233, 377, 610, 987, 1597];
        for seed in seeds {
            let mut rng = PropRng::new(seed);
            // Random JSON rooted at song-like keys, right or wrong types.
            let mut roots = vec![prop_json(&mut rng, 0)];
            for _ in 0..2 {
                let members: Vec<(String, Json)> = (0..4 + rng.below(8))
                    .map(|_| (prop_key(&mut rng), prop_json(&mut rng, 1)))
                    .collect();
                roots.push(Json::Object(members));
            }
            for root in roots {
                let text = json_write(&root);
                for release in releases() {
                    let copy = prop_call(&text, release);
                    if copy.ok {
                        let out = json_parse(&copy.json).expect("accepted input gives valid JSON");
                        assert!(out.is_object(), "seed {seed}: copy is a JSON object");
                    } else {
                        assert!(!copy.error.is_empty(), "seed {seed}: rejected input has an error");
                    }
                }
            }
            // Broken text: truncations and byte edits of a valid project.
            let valid = json_write(&obj(vec![
                ("savedBy", s("0.1.34")),
                ("name", s("fuzz")),
                ("mixer", arr(vec![obj(vec![("effects", arr(vec![obj(vec![("kind", s("diptych"))])]))])])),
                ("playlist", arr(vec![arr((0..27).map(|i| n(i as f64)).collect())])),
            ]));
            let bytes = valid.as_bytes();
            for _ in 0..8 {
                let mut broken = bytes.to_vec();
                match rng.below(4) {
                    0 if !broken.is_empty() => broken.truncate(rng.below(broken.len())),
                    1 if !broken.is_empty() => {
                        let alphabet = b"{}[]\",:0123456789abcnulltruefalse";
                        let i = rng.below(broken.len());
                        broken[i] = alphabet[rng.below(alphabet.len())];
                    }
                    2 => {
                        let alphabet = b"{}[],:\"\\ x0";
                        let i = rng.below(broken.len() + 1);
                        broken.insert(i, alphabet[rng.below(alphabet.len())]);
                    }
                    _ if !broken.is_empty() => {
                        let i = rng.below(broken.len());
                        broken.remove(i);
                    }
                    _ => {}
                }
                let Ok(text) = String::from_utf8(broken) else { continue };
                let release = releases()[rng.below(releases().len())];
                let copy = prop_call(&text, release);
                if copy.ok {
                    assert!(json_parse(&copy.json).is_some(), "seed {seed}: broken input gave invalid JSON");
                }
            }
        }
    }

    #[test]
    fn slots_for_0131_keeps_ten_and_names_the_rest() {
        let fx: Vec<Json> = (0..12)
            .map(|i| obj(vec![("kind", s("plugin")), ("row", n(i as f64))]))
            .collect();
        let mut root = obj(vec![
            ("mixer", arr(vec![
                obj(vec![("name", s("Main")), ("slotRows", n(12.0)), ("effects", arr(fx))]),
            ])),
            ("automation", arr(vec![
                obj(vec![
                    ("target", arr(vec![s("effectParam"), n(0.0), n(11.0), n(5.0)])),
                    ("links", arr(vec![arr(vec![s("effectMix"), n(0.0), n(3.0), n(1.0)])])),
                ]),
            ])),
        ]);
        let mut lost = Vec::new();
        slots_for_0131(&mut root, &mut lost);
        let track = &as_arr(root.get("mixer").unwrap())[0];
        assert_eq!(as_arr(track.get("effects").unwrap()).len(), 10);
        assert!(track.get("slotRows").is_none());
        assert_eq!(lost.len(), 1);
        assert_eq!(lost[0].detail, "#0 \"Main\" \u{203a} 11, #0 \"Main\" \u{203a} 12");
        assert!(lost[0].sound);
        let automation = &as_arr(root.get("automation").unwrap())[0];
        let target = as_arr(automation.get("target").unwrap());
        assert_eq!(str_of(Some(&target[0])), "none");
        let link = as_arr(&as_arr(automation.get("links").unwrap())[0]);
        assert_eq!(str_of(Some(&link[0])), "effectMix");
    }

    #[test]
    fn slots_for_0131_squeezes_rows_into_ten() {
        // rows 0, 30, 31: the backward pass caps them at 24..22, so slot 2 is
        // dropped and slot 3 keeps its place.
        let mut root = obj(vec![
            ("mixer", arr(vec![
                obj(vec![
                    ("effects", arr(vec![
                        obj(vec![("kind", s("a")), ("row", n(0.0))]),
                        obj(vec![("kind", s("b")), ("row", n(30.0))]),
                        obj(vec![("kind", s("c")), ("row", n(31.0))]),
                    ])),
                ]),
            ])),
        ]);
        let mut lost = Vec::new();
        slots_for_0131(&mut root, &mut lost);
        let fx = as_arr(as_arr(root.get("mixer").unwrap())[0].get("effects").unwrap());
        assert_eq!(fx.len(), 1);
        assert_eq!(lost[0].detail, "#0 \u{203a} 24, #0 \u{203a} 25");
    }

    fn note(
        start: i64,
        length: i64,
        velocity: f64,
        repeat: i64,
        ratchets: i64,
        bend: f64,
        condition: i64,
        cycle: i64,
    ) -> Json {
        let mut f = vec![n(0.0); 21];
        f[0] = n(start as f64);
        f[1] = n(length as f64);
        f[4] = n(velocity);
        f[20] = n(repeat as f64);
        f.push(n(ratchets as f64));
        f.push(n(bend));
        f.push(n(condition as f64));
        f.push(n(cycle as f64));
        Json::Array(f)
    }

    fn patterns_with_notes(notes: Vec<Json>) -> Json {
        obj(vec![("patterns", arr(vec![obj(vec![("notes", arr(notes))])]))])
    }

    fn notes_of(root: &Json) -> &Vec<Json> {
        let pattern = &as_arr(root.get("patterns").unwrap())[0];
        as_arr(pattern.get("notes").unwrap())
    }

    #[test]
    fn note_repeats_ratchets_become_strikes() {
        let mut root = patterns_with_notes(vec![note(8, 16, 100.0, 0, 4, 0.0, 0, 0)]);
        let mut lost = Vec::new();
        note_repeats_for_0131(&mut root, &mut lost);
        let notes = notes_of(&root);
        assert_eq!(notes.len(), 4);
        for (k, strike) in notes.iter().enumerate() {
            let fields = as_arr(strike);
            assert_eq!(fields.len(), 21);
            assert_eq!(jint(&fields[0]), 8 + 4 * k as i64);
            assert_eq!(jint(&fields[1]), 4);
            assert_eq!(jnum(&fields[4]), 100.0);
        }
        assert_eq!(lost.len(), 1);
        assert_eq!(lost[0].detail, "1");
        assert!(!lost[0].sound);
    }

    #[test]
    fn note_repeats_ratchet_velocity_bend() {
        let mut root = patterns_with_notes(vec![note(0, 8, 0.5, 0, 4, 0.5, 0, 0)]);
        let mut lost = Vec::new();
        note_repeats_for_0131(&mut root, &mut lost);
        let velocities: Vec<f64> = notes_of(&root).iter().map(|n| jnum(&as_arr(n)[4])).collect();
        assert_eq!(velocities[0], 0.5);
        let want = [0.5, 0.583, 0.667, 0.75];
        for (got, want) in velocities.iter().zip(want) {
            assert!((got - want).abs() < 0.01, "got {got}, want {want}");
        }
    }

    #[test]
    fn note_repeats_ratchets_clamped_to_eight() {
        let mut root = patterns_with_notes(vec![note(0, 8, 100.0, 0, 20, 0.0, 0, 0)]);
        let mut lost = Vec::new();
        note_repeats_for_0131(&mut root, &mut lost);
        assert_eq!(notes_of(&root).len(), 8);
    }

    #[test]
    fn note_repeats_no_split_cases_still_truncate() {
        let cases = [
            note(0, 8, 100.0, 1, 4, 0.0, 0, 0), // FL repeat set: no ratchet split
            note(0, 3, 100.0, 0, 4, 0.0, 0, 0), // shorter than the ratchets
            note(0, 8, 100.0, 0, 1, 0.0, 0, 0), // one ratchet
        ];
        for case in cases {
            let mut root = patterns_with_notes(vec![case]);
            let mut lost = Vec::new();
            note_repeats_for_0131(&mut root, &mut lost);
            let notes = notes_of(&root);
            assert_eq!(notes.len(), 1);
            assert_eq!(as_arr(&notes[0]).len(), 21);
            assert!(lost.is_empty());
        }
    }

    #[test]
    fn note_repeats_conditions_play_every_pass() {
        let mut root = patterns_with_notes(vec![
            note(0, 8, 100.0, 0, 1, 0.0, 2, 0), // condition
            note(8, 8, 100.0, 0, 1, 0.0, 0, 2), // cycle > 1
            note(16, 8, 100.0, 0, 1, 0.0, 0, 1), // cycle 1: fine
        ]);
        let mut lost = Vec::new();
        note_repeats_for_0131(&mut root, &mut lost);
        assert_eq!(lost.len(), 1);
        assert_eq!(lost[0].detail, "2");
        assert!(lost[0].sound);
    }

    #[test]
    fn note_repeats_strikes_sorted_by_start() {
        let mut root = patterns_with_notes(vec![
            note(100, 8, 100.0, 0, 1, 0.0, 0, 0),
            note(8, 8, 100.0, 0, 2, 0.0, 0, 0),
        ]);
        let mut lost = Vec::new();
        note_repeats_for_0131(&mut root, &mut lost);
        let starts: Vec<i64> = notes_of(&root).iter().map(|n| jint(&as_arr(n)[0])).collect();
        assert_eq!(starts, vec![8, 12, 100]);
    }

    #[test]
    fn key_markers_for_0130_counts_and_drops() {
        let mut root = obj(vec![
            ("patterns", arr(vec![
                obj(vec![("markerKeys", arr(vec![obj(vec![("k", n(1.0))]), obj(vec![("k", n(2.0))])]))]),
                obj(vec![("name", s("no keys"))]),
                obj(vec![("markerKeys", arr(vec![]))]),
                obj(vec![("markerKeys", arr(vec![obj(vec![("k", n(3.0))])]))]),
            ])),
        ]);
        let mut lost = Vec::new();
        key_markers_for_0130(&mut root, &mut lost);
        for p in as_arr(root.get("patterns").unwrap()) {
            assert!(p.get("markerKeys").is_none());
        }
        assert_eq!(lost.len(), 1);
        assert_eq!(lost[0].detail, "3");
        assert!(!lost[0].sound);
    }

    #[test]
    fn jsfx_for_0130_insert_becomes_utility() {
        let mut root = obj(vec![
            ("mixer", arr(vec![
                obj(vec![
                    ("name", s("Main")),
                    ("effects", arr(vec![
                        obj(vec![("kind", s("utility")), ("on", b(true)), ("params", arr(vec![]))]),
                        obj(vec![
                            ("kind", s("plugin")),
                            ("plugin", obj(vec![("id", s("JSFX-loop.jsfx"))])),
                            ("params", arr(vec![n(1.0)])),
                            ("mix", n(0.5)),
                            ("engineRev", n(1.0)),
                            ("displayView", n(2.0)),
                            ("abOther", n(1.0)),
                            ("abB", b(true)),
                            ("ara", n(3.0)),
                        ]),
                    ])),
                ]),
            ])),
            ("automation", arr(vec![
                obj(vec![("target", arr(vec![s("effectParam"), n(0.0), n(1.0), n(5.0)]))]),
            ])),
        ]);
        let mut lost = Vec::new();
        jsfx_for_0130(&mut root, &mut lost);
        let fx = as_arr(as_arr(root.get("mixer").unwrap())[0].get("effects").unwrap());
        assert_eq!(str_of(fx[0].get("kind")), "utility");
        assert_eq!(str_of(fx[1].get("kind")), "utility");
        assert_eq!(jbool(fx[1].get("on").unwrap()), false);
        assert_eq!(as_arr(fx[1].get("params").unwrap()).len(), 0);
        for gone in ["plugin", "mix", "engineRev", "displayView", "abOther", "abB", "ara"] {
            assert!(fx[1].get(gone).is_none(), "{gone} kept");
        }
        let target = as_arr(as_arr(root.get("automation").unwrap())[0].get("target").unwrap());
        assert_eq!(str_of(Some(&target[0])), "none");
        assert_eq!(lost.len(), 1);
        assert_eq!(lost[0].detail, "#0 \"Main\" \u{203a} 2");
        assert!(lost[0].sound);
    }

    #[test]
    fn jsfx_for_0130_channel_and_patcher() {
        let mut root = obj(vec![
            ("mixer", arr(vec![
                obj(vec![
                    ("name", s("Drums")),
                    ("effects", arr(vec![obj(vec![
                        ("kind", s("patcher")),
                        ("params", arr(vec![])),
                        ("chain", arr(vec![obj(vec![
                            ("kind", s("plugin")),
                            ("plugin", obj(vec![("id", s("JSFX-osc.jsfx"))])),
                            ("params", arr(vec![])),
                        ])])),
                    ])])),
                ]),
            ])),
            ("channels", arr(vec![
                obj(vec![
                    ("name", s("Bass")),
                    ("instrument", s("plugin")),
                    ("plugin", obj(vec![("id", s("JSFX-bass.jsfx"))])),
                    ("pluginState", s("state")),
                    ("samplePath", s("a.wav")),
                    ("sample", s("b.wav")),
                ]),
                obj(vec![
                    ("name", s("Keys")),
                    ("instrument", s("plugin")),
                    ("plugin", obj(vec![("id", s("VST-keys"))])),
                ]),
            ])),
        ]);
        let mut lost = Vec::new();
        jsfx_for_0130(&mut root, &mut lost);
        let chain = as_arr(as_arr(as_arr(root.get("mixer").unwrap())[0].get("effects").unwrap())[0].get("chain").unwrap());
        assert_eq!(str_of(chain[0].get("kind")), "utility");
        let channels = as_arr(root.get("channels").unwrap());
        assert_eq!(str_of(channels[0].get("instrument")), "sampler");
        for gone in ["plugin", "pluginState", "samplePath", "sample"] {
            assert!(channels[0].get(gone).is_none(), "{gone} kept");
        }
        assert_eq!(str_of(channels[1].get("instrument")), "plugin");
        assert_eq!(lost.len(), 1);
        assert_eq!(lost[0].detail, "Patcher, \"Bass\"");
    }

    #[test]
    fn to_0128_notes_drop_mpe_and_repeat() {
        let with_curves = Json::Array(vec![n(0.0); 19].into_iter().chain([obj(vec![("bend", n(1.0))]), n(2.0)]).collect());
        let bare = Json::Array(vec![n(0.0); 19].into_iter().chain([Json::Null, n(0.0)]).collect());
        let short = Json::Array(vec![n(0.0); 19]);
        let mut root = obj(vec![
            ("patterns", arr(vec![obj(vec![("notes", arr(vec![with_curves, bare, short]))])])),
        ]);
        let mut lost = Vec::new();
        to_release_0128_from_rollup_030(&mut root, &mut lost);
        let pattern = &as_arr(root.get("patterns").unwrap())[0];
        let notes = as_arr(pattern.get("notes").unwrap());
        assert_eq!(as_arr(&notes[0]).len(), 19);
        assert_eq!(as_arr(&notes[1]).len(), 19);
        assert_eq!(as_arr(&notes[2]).len(), 19);
        let curved = lost.iter().find(|l| l.text.contains("MPE curves")).unwrap();
        assert_eq!(curved.detail, "1");
        assert!(curved.sound);
        let repeated = lost.iter().find(|l| l.text.contains("note Repeat")).unwrap();
        assert_eq!(repeated.detail, "1");
        assert!(repeated.sound);
    }

    #[test]
    fn to_0128_blocks_drop_muted() {
        let mut root = obj(vec![
            ("blocks", arr(vec![
                arr(vec![n(0.0), n(1.0), n(0.0)]),
                arr(vec![n(2.0), n(3.0), n(1.0)]),
                arr(vec![n(4.0), n(5.0)]),
            ])),
            ("arrangements", arr(vec![obj(vec![("blocks", arr(vec![arr(vec![n(6.0), n(7.0), n(2.0)])]))])])),
        ]);
        let mut lost = Vec::new();
        to_release_0128_from_rollup_030(&mut root, &mut lost);
        let blocks = as_arr(root.get("blocks").unwrap());
        assert_eq!(blocks.len(), 2);
        assert_eq!(as_arr(&blocks[0]).len(), 2);
        assert_eq!(as_arr(&blocks[1]).len(), 2);
        assert_eq!(jint(&as_arr(&blocks[0])[0]), 0);
        assert_eq!(jint(&as_arr(&blocks[1])[0]), 4);
        assert_eq!(as_arr(root.get("arrangements").unwrap()).len(), 1);
        assert_eq!(as_arr(as_arr(root.get("arrangements").unwrap())[0].get("blocks").unwrap()).len(), 0);
        let line = lost.iter().find(|l| l.text.contains("muted Pattern Block")).unwrap();
        assert_eq!(line.detail, "2");
        assert!(!line.sound);
    }

    #[test]
    fn to_0128_clip_pitch_clamped() {
        let clip = |pitch: f64| Json::Array(vec![n(0.0), n(96.0), n(0.0), n(0.0), n(0.0), n(2.0), n(0.0), n(0.0), n(0.0), n(0.0), n(0.0), n(0.0), n(0.0), n(pitch)]);
        let mut root = obj(vec![
            ("playlist", arr(vec![clip(20.0), clip(-15.0), clip(5.0), clip(12.0)])),
            ("arrangements", arr(vec![obj(vec![("clips", arr(vec![clip(-13.0)]))])])),
        ]);
        let mut lost = Vec::new();
        to_release_0128_from_rollup_030(&mut root, &mut lost);
        let playlist = as_arr(root.get("playlist").unwrap());
        assert_eq!(jnum(&as_arr(&playlist[0])[13]), 12.0);
        assert_eq!(jnum(&as_arr(&playlist[1])[13]), -12.0);
        assert_eq!(jnum(&as_arr(&playlist[2])[13]), 5.0);
        assert_eq!(jnum(&as_arr(&playlist[3])[13]), 12.0);
        let arrangement = &as_arr(as_arr(root.get("arrangements").unwrap())[0].get("clips").unwrap())[0];
        assert_eq!(jnum(&as_arr(arrangement)[13]), -12.0);
        let line = lost.iter().find(|l| l.text.contains("transposed by more than 12")).unwrap();
        assert_eq!(line.detail, "3");
        assert!(line.sound);
    }

    #[test]
    fn to_0128_clip_slots_drop_marker_and_scale() {
        let mut root = obj(vec![
            ("clipGrid", obj(vec![
                ("clips", arr(vec![
                    obj(vec![("startMarker", n(4.0)), ("clipScale", s("minor")), ("name", s("a"))]),
                    obj(vec![("startMarker", n(8.0))]),
                    obj(vec![("name", s("b"))]),
                ])),
                ("slots", arr(vec![obj(vec![("clipScale", s("major"))])])),
            ])),
        ]);
        let mut lost = Vec::new();
        to_release_0128_from_rollup_030(&mut root, &mut lost);
        let clips = as_arr(root.get("clipGrid").unwrap().get("clips").unwrap());
        assert!(clips[0].get("startMarker").is_none() && clips[0].get("clipScale").is_none());
        assert!(clips[1].get("startMarker").is_none());
        assert!(clips[2].get("name").is_some());
        let slots = as_arr(root.get("clipGrid").unwrap().get("slots").unwrap());
        assert!(slots[0].get("clipScale").is_none());
        let markers = lost.iter().find(|l| l.text.contains("Start marker")).unwrap();
        assert_eq!(markers.detail, "2");
        assert!(markers.sound);
        let scales = lost.iter().find(|l| l.text.contains("Clip scales")).unwrap();
        assert_eq!(scales.detail, "2");
        assert!(!scales.sound);
    }

    #[test]
    fn to_0128_pdc_line_needs_level_automation() {
        let root_with = |target: Json| obj(vec![
            ("mixerLevelPdc190hq", b(true)),
            ("automations", arr(vec![obj(vec![("target", target)])])),
        ]);
        let mut root = root_with(arr(vec![s("mixerVolume"), n(0.0), n(0.0), n(0.0)]));
        let mut lost = Vec::new();
        to_release_0128(&mut root, &mut lost);
        assert!(root.get("mixerLevelPdc190hq").is_none());
        assert!(lost.iter().any(|l| l.text.contains("Compensate fader") && l.sound));

        let mut root = root_with(arr(vec![s("effectParam"), n(0.0), n(0.0), n(0.0)]));
        let mut lost = Vec::new();
        to_release_0128(&mut root, &mut lost);
        assert!(root.get("mixerLevelPdc190hq").is_none());
        assert!(!lost.iter().any(|l| l.text.contains("Compensate fader")));
    }

    #[test]
    fn to_0128_tempo_markers_counted() {
        let mut root = obj(vec![
            ("automations", arr(vec![
                obj(vec![("tempoMarkers", b(true)), ("points", arr(vec![n(0.0), n(1.0), n(2.0), n(3.0)]))]),
                obj(vec![("tempoMarkers", b(true))]),
                obj(vec![("name", s("plain"))]),
            ])),
        ]);
        let mut lost = Vec::new();
        to_release_0128(&mut root, &mut lost);
        let autos = as_arr(root.get("automations").unwrap());
        assert!(autos[0].get("tempoMarkers").is_none());
        assert!(autos[1].get("tempoMarkers").is_none());
        let line = lost.iter().find(|l| l.text.contains("tempo marker")).unwrap();
        assert_eq!(line.detail, "3");
        assert!(!line.sound);
    }

    #[test]
    fn to_0128_sidechain_line() {
        let root_with = |sidechain: f64, sidechain2: f64| obj(vec![
            ("mixer", arr(vec![obj(vec![("effects", arr(vec![obj(vec![
                ("kind", s("compressor")),
                ("sidechain", n(sidechain)),
                ("sidechain2", n(sidechain2)),
            ])]))])])),
        ]);
        for (a, b, want) in [(1.0, -1.0, true), (-1.0, 2.0, true), (0.0, -1.0, false)] {
            let mut root = root_with(a, b);
            let mut lost = Vec::new();
            to_release_0128(&mut root, &mut lost);
            assert_eq!(lost.iter().any(|l| l.text.contains("Side-chains")), want, "sidechain {a}/{b}");
        }
    }

    #[test]
    fn to_0131_pitch_and_3xosc_automation_lines() {
        let mut root = obj(vec![
            ("channels", arr(vec![
                obj(vec![("name", s("Osc")), ("instrument", s("threeosc")), ("engineRev", n(4.0))]),
            ])),
            ("automations", arr(vec![
                obj(vec![("name", s("Pitch clip")), ("target", arr(vec![s("channelParam"), n(0.0), n(0.0), n(4256.0)]))]),
                obj(vec![("name", s("Osc clip")), ("target", arr(vec![s("channelParam"), n(0.0), n(0.0), n(0.0)]))]),
            ])),
            ("patterns", arr(vec![obj(vec![
                ("name", s("P1")),
                ("events", arr(vec![obj(vec![("target", arr(vec![s("channelParam"), n(0.0), n(0.0), n(4256.0)]))])])),
            ])])),
        ]);
        let mut lost = Vec::new();
        to_release_0131(&mut root, &mut lost);
        let pitch = lost.iter().find(|l| l.text.contains("Pitch knob")).unwrap();
        assert_eq!(pitch.detail, "Pitch clip, P1");
        assert!(pitch.sound);
        let osc = lost.iter().find(|l| l.text.contains("3x Osc")).unwrap();
        assert_eq!(osc.detail, "Osc clip");
        assert!(osc.sound);
    }

    #[test]
    fn to_0131_engine_rev_clamped_and_controller_links() {
        let mut root = obj(vec![
            ("channels", arr(vec![
                obj(vec![("name", s("Env")), ("instrument", s("controller")), ("engineRev", n(6.0))]),
                obj(vec![("name", s("Old")), ("instrument", s("controller")), ("engineRev", n(5.0))]),
            ])),
            ("mixer", arr(vec![obj(vec![
                ("name", s("Main")),
                ("effects", arr(vec![
                    obj(vec![("kind", s("peakController")), ("engineRev", n(3.0)), ("params", arr(vec![]))]),
                    obj(vec![("kind", s("delay")), ("engineRev", n(5.0)), ("params", arr(vec![]))]),
                ])),
            ])])),
            ("automations", arr(vec![
                obj(vec![("source", arr(vec![n(-1.0), n(-1.0), n(0.0), n(0.0)]))]),
                obj(vec![("source", arr(vec![n(0.0), n(0.0), n(0.0), n(-1.0)]))]),
            ])),
        ]);
        let mut lost = Vec::new();
        to_release_0131(&mut root, &mut lost);
        let line = lost.iter().find(|l| l.text.contains("set their targets from the start")).unwrap();
        assert_eq!(line.detail, "\"Env\", #0 \"Main\"");
        assert!(line.sound);
        let fx = as_arr(as_arr(root.get("mixer").unwrap())[0].get("effects").unwrap());
        assert_eq!(jint(fx[0].get("engineRev").unwrap()), 2);
        assert_eq!(jint(fx[1].get("engineRev").unwrap()), 2);
        let channels = as_arr(root.get("channels").unwrap());
        assert_eq!(jint(channels[0].get("engineRev").unwrap()), 3);
        assert_eq!(jint(channels[1].get("engineRev").unwrap()), 3);
    }

    #[test]
    fn to_0131_effector_laws() {
        let mut params = vec![n(0.0); 14];
        params[KHS_LAW_PARAM] = n(khs_law_value(KhsLaw::Flanger));
        let flanger = obj(vec![("kind", s("effector")), ("params", Json::Array(params))]);
        let mut params = vec![n(0.0); 14];
        params[KHS_LAW_PARAM] = n(khs_law_value(KhsLaw::Ensemble2));
        let ensemble = obj(vec![("kind", s("effector")), ("params", Json::Array(params))]);
        let mut params = vec![n(0.0); 14];
        params[KHS_LAW_PARAM] = n(khs_law_value(KhsLaw::RingMod2));
        params[KHS_VALUE_PARAM] = n(0.5);
        let ring = obj(vec![("kind", s("effector")), ("params", Json::Array(params))]);
        let mut params = vec![n(0.0); 14];
        params[KHS_LAW_PARAM] = n(khs_law_value(KhsLaw::Formant));
        let formant = obj(vec![("kind", s("effector")), ("params", Json::Array(params))]);
        let mut root = obj(vec![
            ("mixer", arr(vec![obj(vec![
                ("name", s("Main")),
                ("effects", arr(vec![flanger, ensemble, ring, formant])),
            ])])),
        ]);
        let mut lost = Vec::new();
        to_release_0131(&mut root, &mut lost);
        let fx = as_arr(as_arr(root.get("mixer").unwrap())[0].get("effects").unwrap());
        assert_eq!(as_arr(fx[0].get("params").unwrap()).len(), KHS_LAW_PARAM);
        let ensemble_line = lost.iter().find(|l| l.text.contains("Ensemble stand-ins")).unwrap();
        assert_eq!(ensemble_line.detail, "#0 \"Main\"");
        let flanger_line = lost.iter().find(|l| l.text.contains("kHs Flanger and kHs Dual Delay")).unwrap();
        assert_eq!(flanger_line.detail, "#0 \"Main\"");
        let ring_params = as_arr(fx[2].get("params").unwrap());
        assert_eq!(jnum(&ring_params[KHS_LAW_PARAM]), khs_law_value(KhsLaw::RingMod));
        assert_eq!(jnum(&ring_params[KHS_VALUE_PARAM]), khs_ring_hz_value(0.5 * 32768.0));
        assert_eq!(as_arr(fx[3].get("params").unwrap()).len(), KHS_LAW_PARAM);
    }

    fn params_with(len: usize, settings: &[(usize, f64)]) -> Json {
        let mut p = vec![n(0.0); len];
        for &(i, v) in settings {
            p[i] = n(v);
        }
        Json::Array(p)
    }

    fn fx_of(root: &Json) -> &Vec<Json> {
        as_arr(as_arr(root.get("mixer").unwrap())[0].get("effects").unwrap())
    }

    fn loss_lines<'a>(lost: &'a [Loss], prefix: &str) -> Vec<&'a Loss> {
        lost.iter().filter(|l| l.text.starts_with(prefix)).collect()
    }

    #[test]
    fn to_0128_rollup_effect_revisions_and_hidden_laws() {
        // Derived from ProjectDowngrade.cpp toRelease0128FromRollup030's effects
        // block (round 190ho/190iq and rollup steps 3, 5, 8-13): each newer hidden
        // law past the 0.1.28 count is cut (params truncated at the count) and named
        // once per insert; conditions mirror the C++ >= 0.5f tests.
        let fx = arr(vec![
            obj(vec![("kind", s("voiceShift")), ("params", params_with(10, &[(VOICESHIFT_LAW, 1.0), (VOICESHIFT_REVISION, 1.0)]))]),
            obj(vec![("kind", s("ridgeStrip")), ("params", params_with(102, &[(RIDGE_K4PINK, 1.0), (RIDGE_K4GLAW, 1.0), (RIDGE_GEQ_LAW, 1.0), (RIDGE_OMNI_LAW, 1.0)]))]),
            obj(vec![("kind", s("hushDeEsser")), ("params", params_with(30, &[(HUSH_ALLROUND, 1.0), (HUSH_TIMING, 1.0), (HUSH_ESS_LAW, 1.0)]))]),
            obj(vec![("kind", s("hushDeEsser")), ("params", params_with(30, &[(HUSH_VOCAL_REVISION, 1.0)]))]),
            obj(vec![("kind", s("echoform")), ("params", params_with(117, &[(ECHO_VOICING, 1.0), (ECHO_REVISION, 1.0), (ECHO_LINE_LAW, 1.0), (ECHO_HYBRID_LAW, 1.0), (ECHO_VALHALLA_LAW, 1.0)]))]),
            obj(vec![("kind", s("latticeMod")), ("params", params_with(38, &[(LATTICE_REVISION, 1.0)]))]),
            obj(vec![("kind", s("luxeVerb")), ("params", params_with(70, &[(LUXE_SPACE_FIRST, 1.0), (LUXE_SPACE_DUCKING, 0.25), (LUXE_SPACE_REVISION, 1.0)]))]),
            obj(vec![("kind", s("epochVerb")), ("params", params_with(19, &[(EPOCH_ENGINE_LAW, 1.0), (EPOCH_REVISION, 1.0)]))]),
            obj(vec![("kind", s("halo")), ("params", params_with(14, &[(HALO_ENGINE_LAW, 1.0), (HALO_REVISION, 1.0)]))]),
        ]);
        let track = obj(vec![("name", s("Main")), ("effects", fx)]);
        let mut root = obj(vec![("mixer", arr(vec![track]))]);
        let mut lost = Vec::new();
        to_release_0128_from_rollup_030(&mut root, &mut lost);
        for prefix in [
            "Voice Shift's Measured law",
            "Ridge Strip's 4K Pink EQ",
            "Ridge Strip's measured SSL 4K G",
            "Ridge Strip's omni law",
            "Ridge Strip's G-Channel EQ law",
            "Hush De-esser's Allround mode",
            "Hush De-esser's Single Vocal mode",
            "Hush De-esser's Renaissance law",
            "Echoform's echo voicings",
            "Echoform's Timeless 3 line law",
            "Echoform's H-Delay loop law",
            "Echoform's ValhallaDelay loop law",
            "Lattice Mod plays",
            "LuxeVerb's Space engine",
            "LuxeVerb's Space ducking",
            "Epoch Verb, Atrium, Foil Plate and Halo",
        ] {
            let lines = loss_lines(&lost, prefix);
            assert_eq!(lines.len(), 1, "{prefix}");
            assert_eq!(lines[0].detail, "#0 \"Main\"", "{prefix}");
            assert!(lines[0].sound, "{prefix}");
        }
        let effects = fx_of(&root);
        let lens: Vec<usize> = effects.iter().map(|e| as_arr(e.get("params").unwrap()).len()).collect();
        assert_eq!(lens, vec![VOICESHIFT_REVISION, RIDGE_K4PINK, HUSH_TIMING, HUSH_TIMING, ECHO_REVISION, LATTICE_REVISION, LUXE_SPACE_DUCKING, EPOCH_REVISION, HALO_REVISION]);
    }
    #[test]
    fn to_0128_facet_crest_and_peak_hidden_laws() {
        // Derived from the rollup's Facet EQ block (round 190jh, steps 9/11/12/13)
        // and its Peak Controller / Crest block (rounds 190kl/190kt, steps 8/11):
        // hidden params past the count are cut; the FET line takes precedence over
        // the Crest-styles line (else-if in the C++).
        let fx = arr(vec![
            obj(vec![("kind", s("facetEq")), ("params", params_with(140, &[(FACET_AUTO0, 1.0), (FACET_DISPERSION_COUNT, 8.0 / 64.0), (FACET_PUIG_LAW, 1.0 / 16.0), (FACET_WAVES_LAW, 1.0), (FACET_API560_LAW, 1.0)]))]),
            obj(vec![("kind", s("crestCompressor")), ("params", params_with(55, &[(CREST_BUS_LAW, 1.0), (CREST_FET_LAW, 0.5)]))]),
            obj(vec![("kind", s("crestCompressor")), ("params", params_with(55, &[(CREST_REVISION, 1.0)]))]),
            obj(vec![("kind", s("peakController")), ("params", params_with(13, &[(PEAK_EXTRA_SHAPE, 3.0 / 64.0)]))]),
            obj(vec![("kind", s("peakController")), ("params", params_with(13, &[]))]),
        ]);
        let track = obj(vec![("name", s("Main")), ("effects", fx)]);
        let mut root = obj(vec![("mixer", arr(vec![track]))]);
        let mut lost = Vec::new();
        to_release_0128_from_rollup_030(&mut root, &mut lost);
        for prefix in [
            "Facet EQ's automatic dynamic thresholds",
            "Facet EQ's all-pass dispersion",
            "Facet EQ's PuigTec law",
            "Facet EQ's Waves design law",
            "Facet EQ's API-560 law",
            "Crest Compressor's console law",
            "Crest Compressor's FET law",
            "Crest Compressor's styles play their earlier laws",
            "The Peak Controller's LYNX LFO shapes",
        ] {
            let lines = loss_lines(&lost, prefix);
            assert_eq!(lines.len(), 1, "{prefix}");
            assert_eq!(lines[0].detail, "#0 \"Main\"", "{prefix}");
            assert!(lines[0].sound, "{prefix}");
        }
        let effects = fx_of(&root);
        let lens: Vec<usize> = effects.iter().map(|e| as_arr(e.get("params").unwrap()).len()).collect();
        assert_eq!(lens, vec![FACET_AUTO0, CREST_BUS_LAW, CREST_BUS_LAW, PEAK_EXTRA_SHAPE, PEAK_EXTRA_SHAPE]);
    }

    #[test]
    fn to_0128_warp_engines_and_baked_pitch() {
        // Derived from rollup step 3 (round 190ik): Beats pitch-aware law and the
        // Texture / Complex Pro engines are named only on a marked project
        // (warpLaw190ik), the 11th warpModes entry goes (a pitch-aware Beats law
        // reads back as Measured = 1.0), and a baked transposition on a non-Beats
        // channel moves to the Pitch knob, clamped to \u{00b1}24.
        let warp_modes = || arr(vec![n(0.0), n(0.0), n(0.0), n(0.0), n(0.0), n(0.0), n(0.0), n(0.0), n(1.0), n(2.0), n(1.0)]);
        let beats = obj(vec![
            ("name", s("Beats")),
            ("samplerSettings", obj(vec![("stretchMethod", n(3.0)), ("stretchBeats", n(4.0)), ("keepPitch", b(true)), ("warpModes", warp_modes())])),
        ]);
        let complex = obj(vec![
            ("name", s("Complex")),
            ("samplerSettings", obj(vec![("stretchMethod", n(6.0)), ("stretchBeats", n(4.0)), ("keepPitch", b(true)), ("warpModes", warp_modes())])),
        ]);
        let texture = obj(vec![
            ("name", s("Texture")),
            ("samplerSettings", obj(vec![("stretchMethod", n(5.0)), ("stretchBeats", n(4.0)), ("keepPitch", b(true)), ("warpModes", warp_modes()), ("stretchPitch", n(3.0)), ("pitch", n(30.0))])),
        ]);
        let mut root = obj(vec![
            ("warpLaw190ik", b(true)),
            ("channels", arr(vec![beats, complex, texture])),
            ("automations", arr(vec![obj(vec![("target", arr(vec![s("tempo")]))])])),
        ]);
        let mut lost = Vec::new();
        to_release_0128_from_rollup_030(&mut root, &mut lost);
        let pitch_aware = loss_lines(&lost, "Beats' pitch-aware cuts");
        assert_eq!(pitch_aware.len(), 1);
        assert_eq!(pitch_aware[0].detail, "\"Beats\"");
        let engines = loss_lines(&lost, "Texture and Complex Pro play their earlier engine");
        assert_eq!(engines.len(), 1);
        assert_eq!(engines[0].detail, "\"Complex\", \"Texture\"");
        let knob = loss_lines(&lost, "Complex Pro and Texture transpositions play through the Pitch knob");
        assert_eq!(knob.len(), 1);
        assert_eq!(knob[0].detail, "\"Texture\"");
        assert_eq!(loss_lines(&lost, "Warped samples do not follow tempo changes").len(), 1);
        let channels = as_arr(root.get("channels").unwrap());
        let settings0 = channels[0].get("samplerSettings").unwrap();
        let warp = as_arr(settings0.get("warpModes").unwrap());
        assert_eq!(warp.len(), 10);
        assert_eq!(jnum(&warp[9]), 1.0);
        let settings2 = channels[2].get("samplerSettings").unwrap();
        assert_eq!(jnum(settings2.get("pitch").unwrap()), 24.0);
        assert!(settings2.get("stretchPitch").is_none());
    }

    #[test]
    fn to_0128_tetra_helix_braid_and_flattened_imports() {
        // Derived from the rollup's opening blocks (rounds 190kk/190ko, 190hs/
        // 190ja): Live-import engines become switched-off Utilities (automation
        // detached, nested Patcher slots counted once), and Tetra/Helix/Braid
        // channels become empty Samplers keeping name and routing.
        let degen = |name: &str, instrument: &str| {
            obj(vec![
                ("name", s(name)),
                ("instrument", s(instrument)),
                ("modelParams", s("1 2")),
                ("pluginState", s("AA==")),
                ("samplePath", s("x.wav")),
            ])
        };
        let mut patcher = degen("Patch", "patcher");
        set_key(&mut patcher, "chain", arr(vec![obj(vec![("kind", s("harmonia")), ("params", arr(vec![]))])]));
        let mut root = obj(vec![
            ("channels", arr(vec![degen("Tet", "tetra"), degen("Hel", "helix"), degen("Br", "braid"), patcher])),
            ("mixer", arr(vec![obj(vec![
                ("name", s("Main")),
                ("effects", arr(vec![obj(vec![("kind", s("corrode")), ("params", arr(vec![])), ("on", b(true))])])),
            ])])),
            ("automations", arr(vec![obj(vec![
                ("name", s("Depth")),
                ("target", arr(vec![s("effectParam"), n(0.0), n(0.0), n(0.0)])),
            ])])),
        ]);
        let mut lost = Vec::new();
        to_release_0128_from_rollup_030(&mut root, &mut lost);
        let channels = as_arr(root.get("channels").unwrap());
        for ch in &channels[..3] {
            assert_eq!(str_of(ch.get("instrument")), "sampler");
            assert!(ch.get("modelParams").is_none());
            assert!(ch.get("pluginState").is_none());
            assert!(ch.get("samplePath").is_none());
        }
        for (prefix, detail) in [
            ("Tetra is not in this release", "\"Tet\""),
            ("Helix is not in this release", "\"Hel\""),
            ("Braid is not in this release", "\"Br\""),
            ("Corrode (an imported Live Erosion)", "#0 \"Main\" \u{203a} 1"),
            ("Harmonia (an imported Live Spectral Resonator)", "1 \u{00d7} Patcher"),
        ] {
            let lines = loss_lines(&lost, prefix);
            assert_eq!(lines.len(), 1, "{prefix}");
            assert_eq!(lines[0].detail, detail, "{prefix}");
            assert!(lines[0].sound, "{prefix}");
        }
        let fx = &fx_of(&root)[0];
        assert_eq!(str_of(fx.get("kind")), "utility");
        assert!(!jbool(fx.get("on").unwrap()));
        assert!(fx.get("params").is_none());
        let target = as_arr(as_arr(root.get("automations").unwrap())[0].get("target").unwrap());
        assert_eq!(str_of(Some(&target[0])), "none");
        let chain = as_arr(channels[3].get("chain").unwrap());
        assert_eq!(str_of(chain[0].get("kind")), "utility");
    }

    #[test]
    fn to_0131_rev5_slides_and_controller_first_value() {
        // Derived from toRelease0131's round-190qo block (engineRev 5: slide
        // velocity/pan, SoundFont curve, BooBass velocity; a note at FL's 100,
        // 0.78125, names nothing) and round-190qz controller block (Peak slot
        // engineRev 3 / Envelope channel engineRev 6 linked by an automation
        // source; slots then written at 2, channels at 3).
        let note = |channel: f64, velocity: f64, slide: bool| {
            arr(vec![n(0.0), n(1.0), n(channel), n(60.0), n(velocity), n(0.0), n(0.0), n(0.0), b(slide)])
        };
        let mut root = obj(vec![
            ("channels", arr(vec![
                obj(vec![("name", s("Font")), ("instrument", s("soundfont")), ("engineRev", n(5.0))]),
                obj(vec![("name", s("Bass")), ("instrument", s("boobass")), ("engineRev", n(5.0))]),
                obj(vec![("name", s("Env")), ("instrument", s("controller")), ("engineRev", n(6.0))]),
                obj(vec![("name", s("OldFont")), ("instrument", s("soundfont")), ("engineRev", n(4.0))]),
            ])),
            ("patterns", arr(vec![obj(vec![("notes", arr(vec![
                note(0.0, 0.5, true),
                note(1.0, 0.9, false),
                note(1.0, 0.78125, true),
                note(3.0, 0.5, true),
            ]))])])),
            ("mixer", arr(vec![obj(vec![
                ("name", s("Main")),
                ("effects", arr(vec![obj(vec![("kind", s("peakController")), ("params", arr(vec![])), ("engineRev", n(3.0))])])),
            ])])),
            ("automations", arr(vec![
                obj(vec![("name", s("Env link")), ("source", arr(vec![n(0.0), n(0.0), n(0.0), n(2.0)]))]),
                obj(vec![("name", s("Peak link")), ("source", arr(vec![n(0.0), n(0.0), n(0.0), n(-1.0)]))]),
            ])),
        ]);
        let mut lost = Vec::new();
        to_release_0131(&mut root, &mut lost);
        let slides = loss_lines(&lost, "Slide notes move only the pitch");
        assert_eq!(slides.len(), 1);
        assert_eq!(slides[0].detail, "Font, Bass");
        let fonts = loss_lines(&lost, "SoundFont channels play low velocities");
        assert_eq!(fonts.len(), 1);
        assert_eq!(fonts[0].detail, "Font");
        let boobass = loss_lines(&lost, "BooBass plays every note at full level");
        assert_eq!(boobass.len(), 1);
        assert_eq!(boobass[0].detail, "Bass");
        let controllers = loss_lines(&lost, "Peak and Envelope Controller links");
        assert_eq!(controllers.len(), 1);
        assert_eq!(controllers[0].detail, "\"Env\", #0 \"Main\"");
        assert!(controllers[0].sound);
        assert_eq!(jint(fx_of(&root)[0].get("engineRev").unwrap()), 2);
        let channels = as_arr(root.get("channels").unwrap());
        assert_eq!(jint(channels[0].get("engineRev").unwrap()), 3);
        assert_eq!(jint(channels[2].get("engineRev").unwrap()), 3);
        assert_eq!(jint(channels[3].get("engineRev").unwrap()), 3);
    }

    #[test]
    fn to_0130_lynxmodel_effector_part2_and_grossbeat() {
        // Derived from toRelease0130 (round 190ni LYNX Model -> empty Sampler;
        // round 190nh/190oc/190py Effector codes >= 41 cut at [12], the older
        // eighths codes 8..40 stay; round 190oa Gross Beat [8..] cut).
        let effector = |law: KhsLaw| {
            let mut params = vec![n(0.0); 14];
            params[KHS_LAW_PARAM] = n(khs_law_value(law));
            obj(vec![("kind", s("effector")), ("params", Json::Array(params))])
        };
        let mut gross = vec![n(0.0); 10];
        gross[8] = n(0.5);
        let mut root = obj(vec![
            ("channels", arr(vec![obj(vec![
                ("name", s("Model")),
                ("instrument", s("lynxmodel")),
                ("modelParams", s("1")),
                ("samplePath", s("x.wav")),
            ])])),
            ("mixer", arr(vec![obj(vec![
                ("name", s("Main")),
                ("effects", arr(vec![
                    effector(KhsLaw::Comb),
                    effector(KhsLaw::NonlinearFilter),
                    effector(KhsLaw::DualDelay),
                    effector(KhsLaw::RingMod),
                    obj(vec![("kind", s("grossBeat")), ("params", Json::Array(gross))]),
                ])),
            ])])),
        ]);
        let mut lost = Vec::new();
        to_release_0130(&mut root, &mut lost);
        let model = loss_lines(&lost, "LYNX Model is not in this release");
        assert_eq!(model.len(), 1);
        assert_eq!(model[0].detail, "\"Model\"");
        let channels = as_arr(root.get("channels").unwrap());
        assert_eq!(str_of(channels[0].get("instrument")), "sampler");
        assert!(channels[0].get("modelParams").is_none());
        assert!(channels[0].get("samplePath").is_none());
        for (prefix, detail) in [
            ("Effector's newer Kilohearts laws (the Comb Filter", "#0 \"Main\""),
            ("Effector's Kilohearts Nonlinear Filter law", "#0 \"Main\""),
            ("Effector's Kilohearts Flanger and Dual Delay laws", "#0 \"Main\""),
            ("Gross Beat's scratch offset", "#0 \"Main\""),
        ] {
            let lines = loss_lines(&lost, prefix);
            assert_eq!(lines.len(), 1, "{prefix}");
            assert_eq!(lines[0].detail, detail, "{prefix}");
            assert!(lines[0].sound, "{prefix}");
        }
        let effects = fx_of(&root);
        let lens: Vec<usize> = effects.iter().map(|e| as_arr(e.get("params").unwrap()).len()).collect();
        assert_eq!(lens, vec![KHS_LAW_PARAM, KHS_LAW_PARAM, KHS_LAW_PARAM, 14, 8]);
    }

    #[test]
    fn to_0130_helix_ext4_cut_and_export_skip_markers() {
        // Derived from toRelease0130's round-190oc Helix block (a fourth state
        // block past ext4Base is cut, the revision taken back to 3, a line only
        // when unison/reverse grains actually play) and round-190pr export
        // markers (action 2, or action 5 past bar 1; the key always goes).
        let helix_params = |revision: &str, grain_unison: &str| {
            let mut toks = vec!["0".to_owned(); 3450];
            toks[WT_REVISION_INDEX] = revision.to_owned();
            toks[WT_EXT4_BASE + WT_EXT4_GRAIN_UNISON] = grain_unison.to_owned();
            toks.join(" ")
        };
        let mut root = obj(vec![
            ("channels", arr(vec![
                obj(vec![("name", s("Helix4")), ("instrument", s("helix")), ("modelParams", s(&helix_params("4", "3")))]),
                obj(vec![("name", s("Helix3")), ("instrument", s("helix")), ("modelParams", s(&helix_params("3", "1")))]),
            ])),
            ("exportMarkers", b(true)),
            ("arrangements", arr(vec![obj(vec![("markers", arr(vec![
                arr(vec![n(0.0), s(""), n(0.0), n(4.0), n(5.0)]),
                arr(vec![n(10.0), s("skip"), n(0.0), n(4.0), n(2.0)]),
            ]))])])),
        ]);
        let mut lost = Vec::new();
        to_release_0130(&mut root, &mut lost);
        let helix = loss_lines(&lost, "Helix's unison on the granular");
        assert_eq!(helix.len(), 1);
        assert_eq!(helix[0].detail, "\"Helix4\"");
        assert_eq!(loss_lines(&lost, "The export plays the song straight through").len(), 1);
        assert!(root.get("exportMarkers").is_none());
        let channels = as_arr(root.get("channels").unwrap());
        for ch in channels {
            let toks: Vec<&str> = str_of(ch.get("modelParams")).split_whitespace().collect();
            assert_eq!(toks.len(), WT_EXT4_BASE);
            assert_eq!(toks[WT_REVISION_INDEX], "3");
        }
        // Only a Start marker at bar 1: key dropped, no line.
        let mut root = obj(vec![
            ("exportMarkers", b(true)),
            ("arrangements", arr(vec![obj(vec![("markers", arr(vec![
                arr(vec![n(0.0), s(""), n(0.0), n(4.0), n(5.0)]),
            ]))])])),
        ]);
        let mut lost = Vec::new();
        to_release_0130(&mut root, &mut lost);
        assert!(root.get("exportMarkers").is_none());
        assert!(loss_lines(&lost, "The export plays the song straight through").is_empty());
    }

    #[test]
    fn to_0130_slide_note_props_main_volume_and_simsynth() {
        // Derived from toRelease0130's round-190od slide-of-note-properties
        // block (a slide whose velocity/pan/Mod differs from a sounding note of
        // its channel moves it; a slide over two keys of one colour counts as a
        // chord slide), the 190pi Slide-arpeggio count, round 190oa main volume
        // and SimSynth, and round 190nw the tracker view key.
        let note = |start: f64, key: f64, velocity: f64, pan: f64, slide: bool| {
            arr(vec![n(start), n(4.0), n(0.0), n(key), n(velocity), n(pan), n(0.0), n(0.0), b(slide), n(0.0), n(0.0), n(0.5), n(0.5), n(0.0)])
        };
        let mut root = obj(vec![
            ("slideNoteProps", b(true)),
            ("mainVolume", n(1.2)),
            ("tracker", obj(vec![("rowsPerBeat", n(4.0))])),
            ("channels", arr(vec![
                obj(vec![("name", s("Synth")), ("instrument", s("synth")), ("arpFl", obj(vec![("slide", b(true))]))]),
                obj(vec![("name", s("Sim")), ("instrument", s("simsynth")), ("engineRev", n(2.0))]),
            ])),
            ("patterns", arr(vec![obj(vec![("notes", arr(vec![
                note(0.0, 60.0, 0.5, 0.0, false),
                note(0.0, 64.0, 0.5, 0.0, false),
                note(1.0, 62.0, 0.9, 0.3, true),
            ]))])])),
        ]);
        let mut lost = Vec::new();
        to_release_0130(&mut root, &mut lost);
        assert!(root.get("slideNoteProps").is_none());
        let moving = loss_lines(&lost, "{0} slide note(s) move only the pitch");
        assert_eq!(moving.len(), 1);
        assert_eq!(moving[0].detail, "1");
        let chords = loss_lines(&lost, "{0} slide note(s) over chords");
        assert_eq!(chords.len(), 1);
        assert_eq!(chords[0].detail, "1");
        let arps = loss_lines(&lost, "{0} channel(s) with a Slide arpeggio");
        assert_eq!(arps.len(), 1);
        assert_eq!(arps[0].detail, "1");
        let main = loss_lines(&lost, "The main (monitor) volume of the toolbar");
        assert_eq!(main.len(), 1);
        assert!(!main[0].sound);
        assert!(root.get("mainVolume").is_none());
        let sim = loss_lines(&lost, "SimSynth plays every note at full level");
        assert_eq!(sim.len(), 1);
        assert_eq!(sim[0].detail, "\"Sim\"");
        let channels = as_arr(root.get("channels").unwrap());
        assert_eq!(jint(channels[1].get("engineRev").unwrap()), 1);
        assert_eq!(loss_lines(&lost, "The tracker's view settings").len(), 1);
        assert!(root.get("tracker").is_none());
    }

    #[test]
    fn to_0130_sections_chords_wrapper_gui_and_duck() {
        // Derived from toRelease0130's round-190ol Sections lane and round-190pf
        // Chord lane blocks (each becomes a plain Playlist marker at its start,
        // a marker already there is not duplicated but still counts, markers end
        // sorted by tick; followChords channels are named), round-190oh wrapper
        // GUI keys anywhere in the document, and round-190ot "Duck under..."
        // goal-9 limiters (a view line; engineRev 2 slots written at 1).
        let mut root = obj(vec![
            ("arrangements", arr(vec![
                obj(vec![
                    ("sections", arr(vec![
                        arr(vec![n(192.0), n(192.0), s("Intro")]),
                        arr(vec![n(0.0), n(192.0), s("Start")]),
                    ])),
                    ("markers", arr(vec![arr(vec![n(192.0), s("Intro"), n(0.0), n(4.0)])])),
                ]),
                obj(vec![
                    ("chords", arr(vec![
                        arr(vec![n(0.0), n(96.0), n(0.0), n(1.0)]),
                        arr(vec![n(96.0), n(96.0), n(9.0), n(0.0), arr(vec![n(10.0), n(14.0)]), n(2.0)]),
                    ])),
                    ("markers", arr(vec![arr(vec![n(96.0), s("A9/D"), n(0.0), n(4.0)])])),
                ]),
            ])),
            ("channels", arr(vec![obj(vec![
                ("name", s("Keys")),
                ("instrument", s("synth")),
                ("followChords", b(true)),
                ("smartDisable", b(true)),
                ("plugin", obj(vec![("name", s("Verb")), ("dpiAware", b(false))])),
            ])])),
            ("mixer", arr(vec![obj(vec![
                ("name", s("Main")),
                ("effects", arr(vec![
                    obj(vec![("kind", s("fruityLimiter")), ("params", arr(vec![])), ("goal", n(9.0)), ("engineRev", n(2.0))]),
                    obj(vec![("kind", s("utility")), ("params", arr(vec![])), ("plugin", obj(vec![("scaleEditorDimensions", b(true))]))]),
                ])),
            ])])),
        ]);
        let mut lost = Vec::new();
        to_release_0130(&mut root, &mut lost);
        let sections = loss_lines(&lost, "{0} song section(s) of the Sections lane");
        assert_eq!(sections.len(), 1);
        assert_eq!(sections[0].detail, "2");
        assert!(!sections[0].sound);
        let chords = loss_lines(&lost, "{0} chord(s) of the Chord lane");
        assert_eq!(chords.len(), 1);
        assert_eq!(chords[0].detail, "2");
        let following = loss_lines(&lost, "{0} channel(s) followed the Chord lane");
        assert_eq!(following.len(), 1);
        assert_eq!(following[0].detail, "1");
        assert!(following[0].sound);
        let arrangements = as_arr(root.get("arrangements").unwrap());
        assert!(arrangements[0].get("sections").is_none());
        assert!(arrangements[1].get("chords").is_none());
        let first_markers = as_arr(arrangements[0].get("markers").unwrap());
        assert_eq!(first_markers.len(), 2);
        assert_eq!(jint(&as_arr(&first_markers[0])[0]), 0);
        assert_eq!(str_of(Some(&as_arr(&first_markers[0])[1])), "Start");
        assert_eq!(jint(&as_arr(&first_markers[1])[0]), 192);
        let second_markers = as_arr(arrangements[1].get("markers").unwrap());
        assert_eq!(second_markers.len(), 2);
        assert_eq!(str_of(Some(&as_arr(&second_markers[0])[1])), "Cm");
        assert_eq!(str_of(Some(&as_arr(&second_markers[1])[1])), "A9/D");
        let channels = as_arr(root.get("channels").unwrap());
        assert!(channels[0].get("followChords").is_none());
        assert!(channels[0].get("smartDisable").is_none());
        assert!(channels[0].get("plugin").unwrap().get("dpiAware").is_none());
        let gui = loss_lines(&lost, "FL's wrapper GUI settings");
        assert_eq!(gui.len(), 1);
        assert_eq!(gui[0].detail, "Verb, ?");
        assert!(!gui[0].sound);
        let ducks = loss_lines(&lost, "{0} \"Duck under...\" effect(s)");
        assert_eq!(ducks.len(), 1);
        assert_eq!(ducks[0].detail, "1");
        assert!(!ducks[0].sound);
        let fx = &fx_of(&root)[0];
        assert_eq!(jint(fx.get("engineRev").unwrap()), 1);
        assert_eq!(jint(fx.get("goal").unwrap()), 9); // the goal stays in the copy
    }

    #[test]
    fn track_versions_prepass_drops_inactive_and_prunes_only_their_curves() {
        // Derived from forRelease's round-190pe pre-pass (ProjectDowngrade.cpp)
        // delegating to trackversions::keepActiveOnly, and tracks190pe's
        // older-copy check (Tracks190peShot.inc): a copy for 0.1.30 carries one
        // track-version line, no "playlistTrackVersions" key, and the curve
        // only the dropped version's lane used is gone with it (the curve a
        // Playlist clip also plays, and an unrelated curve, stay). The window
        // layout the Song does not hold survives the round trip for 0.1.30.
        let project = r#"{"format":"lynx-project","version":1,"savedBy":"0.1.34","bpm":120,
          "playlist":[[0,0,0,960,0,0,-1],[0,1,0,960,0,2,1]],
          "playlistTracks":[[0,"Drums",false],[1,"Vox",false]],
          "playlistTrackVersions":[{"track":0,"active":1,"arrangement":0,"versions":[
            {"name":"old","clips":[[0,0,0,480,0,0,-1]],"lanes":[[0,40],[1,30]],"chain":[]},
            {"name":"new"}]}],
          "automations":[
            {"name":"dropped lane curve","target":["mixerVolume",0,0,0],"points":[[0,0.5],[960,0.8]]},
            {"name":"playlist clip curve","target":["mixerVolume",1,0,0],"points":[[0,0.5],[960,0.8]]},
            {"name":"unrelated curve","target":["mixerVolume",2,0,0],"points":[[0,0.5],[960,0.8]]}],
          "windowLayout":{"0":"rollup step 13"}}"#;
        let c = copy_for_release_json(project, "0.1.30");
        assert!(c.ok, "{}", c.error);
        let lines: Vec<&Loss> = c.lost.iter().filter(|l| l.text.contains("track version")).collect();
        assert_eq!(lines.len(), 1);
        assert_eq!(lines[0].detail, "1");
        assert!(!lines[0].sound);
        let out = json_parse(&c.json).unwrap();
        assert!(out.get("playlistTrackVersions").is_none());
        assert!(out.get("windowLayout").is_some()); // (a 0.1.30 copy keeps it)
        assert!(!c.lost.iter().any(|l| l.text.contains("window layout")));
        assert_eq!(str_of(out.get("savedBy")), "0.1.30");
        assert_eq!(str_of(out.get("copiedFrom")), "0.1.34");
        let names: Vec<String> = as_arr(out.get("automations").unwrap())
            .iter()
            .map(|a| str_of(a.get("name")).to_owned())
            .collect();
        assert_eq!(names, vec!["playlist clip curve".to_owned(), "unrelated curve".to_owned()]);
    }

    #[test]
    fn window_layout_line_only_on_the_0128_copy() {
        // Derived from Main.cpp's rollup030 step-13 window-layout check and
        // toRelease0128FromRollup030's step-13 block (round 190mr): a copy for
        // 0.1.28 drops the saved window layout with one view line; a plain
        // project (no layout, no track versions) reports neither loss.
        let project = r#"{"format":"lynx-project","version":1,"savedBy":"0.1.34","bpm":120,
          "windowLayout":{"0":"rollup step 13"}}"#;
        let laid = copy_for_release_json(project, "0.1.28");
        assert!(laid.ok, "{}", laid.error);
        let out = json_parse(&laid.json).unwrap();
        assert!(out.get("windowLayout").is_none());
        let lines: Vec<&Loss> = laid.lost.iter().filter(|l| l.text.starts_with("The window layout saved")).collect();
        assert_eq!(lines.len(), 1);
        assert!(!lines[0].sound);

        let plain = copy_for_release_json(r#"{"format":"lynx-project","version":1,"bpm":120}"#, "0.1.28");
        assert!(plain.ok, "{}", plain.error);
        assert!(!plain.lost.iter().any(|l| l.text.contains("window layout") || l.text.contains("track version")));
    }

    #[test]
    fn to_0128_rollup_step9_ember_prism_limiter_hidden_laws() {
        // Derived from toRelease0128FromRollup030's step-9 block
        // (ProjectDowngrade.cpp, rounds 190kw/190lg/190lf and step 11's
        // 190mg C4/NS1 laws): hidden params past each slot's count are cut
        // and named once per insert. Ember names only at revision >= 0.5
        // (a lawRate alone changes nothing), the Limiter only at the L2
        // value 1/16 (limiterlaw::isL2: >= 0.5/16), Prism's C4 law truncates
        // to c4Law first so its Pro-MB cut then reads [revision .. c4Law],
        // and the C6 floating bands name only on the C4 law with a band on.
        let fx = arr(vec![
            obj(vec![("kind", s("ember")), ("params", params_with(EMBER_REVISION + 1, &[(EMBER_REVISION, 1.0)]))]),
            obj(vec![("kind", s("prismMultiband")), ("params", params_with(160, &[(PRISM_REVISION, 1.0)]))]),
            obj(vec![("kind", s("prismMultiband")), ("params", params_with(PRISM_C6_FLOAT0 + 16, &[(PRISM_REVISION, 1.0), (PRISM_C4_LAW, 0.125), (prism_c6_param(0, PRISM_C6_ON), 1.0)]))]),
            obj(vec![("kind", s("limiter")), ("params", params_with(LIMITER_LAW_PARAM + 1, &[(LIMITER_LAW_PARAM, 1.0 / 16.0)]))]),
            obj(vec![("kind", s("glowLeveler")), ("params", params_with(GLOW_CELL_LAW + 1, &[(GLOW_CELL_LAW, 1.0)]))]),
            obj(vec![("kind", s("reeverb2")), ("params", params_with(REEVERB2_DIRECT_LAW + 1, &[(REEVERB2_DIRECT_LAW, 1.0)]))]),
            obj(vec![("kind", s("quellDenoiser")), ("params", params_with(QUELL_NS1_LAW + 1, &[(QUELL_ZERO_LAW, 1.0), (QUELL_NS1_LAW, 1.0)]))]),
            obj(vec![("kind", s("quellDenoiser")), ("params", params_with(QUELL_NS1_LAW + 1, &[(QUELL_NS1_LAW, 1.0)]))]),
        ]);
        let mut root = obj(vec![("mixer", arr(vec![obj(vec![("name", s("Main")), ("effects", fx)])]))]);
        let mut lost = Vec::new();
        to_release_0128_from_rollup_030(&mut root, &mut lost);
        for prefix in [
            "Ember's Saturn styles",
            "Prism Multiband's Pro-MB band law",
            "The Limiter's L2 law",
            "Glow Leveler's cell law",
            "Reeverb 2's measured direct sound",
            "Quell's zero law",
            "Prism Multiband's C4 law",
            "Quell's NS1 law",
            "Prism Multiband's floating bands",
        ] {
            let lines = loss_lines(&lost, prefix);
            assert_eq!(lines.len(), 1, "{prefix}");
            assert_eq!(lines[0].detail, "#0 \"Main\"", "{prefix}");
            assert!(lines[0].sound, "{prefix}");
        }
        let lens: Vec<usize> = fx_of(&root).iter().map(|e| as_arr(e.get("params").unwrap()).len()).collect();
        assert_eq!(lens, vec![EMBER_REVISION, PRISM_REVISION, PRISM_REVISION, LIMITER_LAW_PARAM, GLOW_CELL_LAW, REEVERB2_DIRECT_LAW, QUELL_ZERO_LAW, QUELL_ZERO_LAW]);
        // Below-threshold / zero hidden laws are still cut, but name nothing:
        // Ember at 0.25, the Limiter under isL2, a Prism with neither law
        // set, and a Quell with zero and NS1 both 0.
        let fx = arr(vec![
            obj(vec![("kind", s("ember")), ("params", params_with(EMBER_REVISION + 1, &[(EMBER_REVISION, 0.25)]))]),
            obj(vec![("kind", s("limiter")), ("params", params_with(LIMITER_LAW_PARAM + 1, &[(LIMITER_LAW_PARAM, 0.01)]))]),
            obj(vec![("kind", s("prismMultiband")), ("params", params_with(160, &[]))]),
            obj(vec![("kind", s("quellDenoiser")), ("params", params_with(QUELL_NS1_LAW + 1, &[]))]),
        ]);
        let mut root = obj(vec![("mixer", arr(vec![obj(vec![("name", s("Main")), ("effects", fx)])]))]);
        let mut lost = Vec::new();
        to_release_0128_from_rollup_030(&mut root, &mut lost);
        for prefix in ["Ember's Saturn styles", "Prism Multiband's Pro-MB band law", "The Limiter's L2 law", "Prism Multiband's C4 law", "Quell's zero law", "Quell's NS1 law", "Prism Multiband's floating bands"] {
            assert!(loss_lines(&lost, prefix).is_empty(), "{prefix}");
        }
        let lens: Vec<usize> = fx_of(&root).iter().map(|e| as_arr(e.get("params").unwrap()).len()).collect();
        assert_eq!(lens, vec![EMBER_REVISION, LIMITER_LAW_PARAM, PRISM_REVISION, QUELL_ZERO_LAW]);
    }

    #[test]
    fn to_0128_rollup_step10_apex_sentry_spiral_revisions() {
        // Derived from the step-10 block (round 190lp's Apex/Sentry revision
        // 1, every new one; round 190ly's Spiral rate law, heard only with
        // Law = Measured, i.e. both law and rateLaw >= 0.5): each hidden
        // revision past the slot's count is cut and named once per insert.
        let fx = arr(vec![
            obj(vec![("kind", s("apexLimiter")), ("params", params_with(APEX_PREVISION + 1, &[(APEX_PREVISION, 1.0)]))]),
            obj(vec![("kind", s("sentryGate")), ("params", params_with(SENTRY_REVISION + 1, &[(SENTRY_REVISION, 1.0)]))]),
            obj(vec![("kind", s("spiralEcho")), ("params", params_with(SPIRAL_RATE_LAW + 1, &[(SPIRAL_LAW, 1.0), (SPIRAL_RATE_LAW, 1.0)]))]),
            obj(vec![("kind", s("spiralEcho")), ("params", params_with(SPIRAL_RATE_LAW + 1, &[(SPIRAL_LAW, 1.0)]))]),
        ]);
        let mut root = obj(vec![("mixer", arr(vec![obj(vec![("name", s("Main")), ("effects", fx)])]))]);
        let mut lost = Vec::new();
        to_release_0128_from_rollup_030(&mut root, &mut lost);
        for prefix in ["Apex Limiter's styles", "Sentry Gate plays its earlier measured gate", "Spiral Echo's Measured loop"] {
            let lines = loss_lines(&lost, prefix);
            assert_eq!(lines.len(), 1, "{prefix}");
            assert_eq!(lines[0].detail, "#0 \"Main\"", "{prefix}");
            assert!(lines[0].sound, "{prefix}");
        }
        let lens: Vec<usize> = fx_of(&root).iter().map(|e| as_arr(e.get("params").unwrap()).len()).collect();
        assert_eq!(lens, vec![APEX_PREVISION, SENTRY_REVISION, SPIRAL_RATE_LAW, SPIRAL_RATE_LAW]);
        // Revisions below 0.5, and a Spiral rate law without the Measured
        // law (or the law without the rate law), are cut but name nothing.
        let fx = arr(vec![
            obj(vec![("kind", s("apexLimiter")), ("params", params_with(APEX_PREVISION + 1, &[(APEX_PREVISION, 0.25)]))]),
            obj(vec![("kind", s("sentryGate")), ("params", params_with(SENTRY_REVISION + 1, &[]))]),
            obj(vec![("kind", s("spiralEcho")), ("params", params_with(SPIRAL_RATE_LAW + 1, &[(SPIRAL_RATE_LAW, 1.0)]))]),
            obj(vec![("kind", s("spiralEcho")), ("params", params_with(SPIRAL_RATE_LAW + 1, &[(SPIRAL_LAW, 1.0)]))]),
        ]);
        let mut root = obj(vec![("mixer", arr(vec![obj(vec![("name", s("Main")), ("effects", fx)])]))]);
        let mut lost = Vec::new();
        to_release_0128_from_rollup_030(&mut root, &mut lost);
        for prefix in ["Apex Limiter's styles", "Sentry Gate plays its earlier measured gate", "Spiral Echo's Measured loop"] {
            assert!(loss_lines(&lost, prefix).is_empty(), "{prefix}");
        }
        let lens: Vec<usize> = fx_of(&root).iter().map(|e| as_arr(e.get("params").unwrap()).len()).collect();
        assert_eq!(lens, vec![APEX_PREVISION, SENTRY_REVISION, SPIRAL_RATE_LAW, SPIRAL_RATE_LAW]);
    }

    #[test]
    fn to_0128_rollup_step11_horizon_and_waves_hidden_laws() {
        // Derived from the step-11 block (round 190mb/190mj's Horizon
        // revision, heard only with its engine law on, Nebula's tone and
        // Orbit's SpaceModulator laws; round 190mg's Waves laws on the
        // Compressor/gemini/lynxTune and the step-12 LowLifter/Aether cuts
        // in the same block): hidden params past each slot's count are cut
        // and named once per insert.
        let fx = arr(vec![
            obj(vec![("kind", s("horizon")), ("params", params_with(HORIZON_REVISION + 1, &[(HORIZON_ENGINE_LAW, 1.0), (HORIZON_REVISION, 1.0)]))]),
            obj(vec![("kind", s("horizon")), ("params", params_with(HORIZON_REVISION + 1, &[(HORIZON_REVISION, 1.0)]))]),
            obj(vec![("kind", s("nebula")), ("params", params_with(NEBULA_TONE_LAW + 1, &[(NEBULA_TONE_LAW, 1.0)]))]),
            obj(vec![("kind", s("orbit")), ("params", params_with(ORBIT_SM_LAW + 2, &[(ORBIT_SM_LAW, 1.0), (ORBIT_SM_LAW + 1, 1.0)]))]),
            obj(vec![("kind", s("compressor")), ("params", params_with(COMPRESSOR_REN_LAW + 1, &[(COMPRESSOR_REN_LAW, 1.0)]))]),
            obj(vec![("kind", s("geminiDoubler")), ("params", params_with(GEMINI_SPLICE_LAW + 1, &[(GEMINI_SPLICE_LAW, 1.0)]))]),
            obj(vec![("kind", s("lynxTune")), ("params", params_with(LYNXTUNE_WAVES_LAW + 1, &[(LYNXTUNE_WAVES_LAW, 1.0)]))]),
            obj(vec![("kind", s("flLowLifter")), ("params", params_with(LOWLIFTER_BASS_LAW + 1, &[(LOWLIFTER_BASS_LAW, 1.0)]))]),
            obj(vec![("kind", s("aether")), ("params", params_with(AETHER_VIT_LAW + 1, &[(AETHER_VIT_LAW, 1.0)]))]),
        ]);
        let mut root = obj(vec![("mixer", arr(vec![obj(vec![("name", s("Main")), ("effects", fx)])]))]);
        let mut lost = Vec::new();
        to_release_0128_from_rollup_030(&mut root, &mut lost);
        for prefix in [
            "Horizon plays its earlier reverb and echo modes",
            "Nebula's classic modes",
            "Orbit plays its own voices and levels",
            "Compressor's Renaissance law",
            "Gemini Doubler's splice law",
            "LYNX Tune's Waves Tune Real-Time law",
            "Low Lifter's bass law",
            "Aether's Vitamin law",
        ] {
            let lines = loss_lines(&lost, prefix);
            assert_eq!(lines.len(), 1, "{prefix}");
            assert_eq!(lines[0].detail, "#0 \"Main\"", "{prefix}");
            assert!(lines[0].sound, "{prefix}");
        }
        for prefix in ["Compressor's Vox law", "Compressor's bus law", "Compressor's channel EQ", "Compressor's RVox type", "Compressor's gate"] {
            assert!(loss_lines(&lost, prefix).is_empty(), "{prefix}");
        }
        let lens: Vec<usize> = fx_of(&root).iter().map(|e| as_arr(e.get("params").unwrap()).len()).collect();
        assert_eq!(lens, vec![HORIZON_REVISION, HORIZON_REVISION, NEBULA_TONE_LAW, ORBIT_SM_LAW, COMPRESSOR_REN_LAW, GEMINI_SPLICE_LAW, LYNXTUNE_WAVES_LAW, LOWLIFTER_BASS_LAW, AETHER_VIT_LAW]);
        // Compressor precedence (steps 12/13 in the same block): a Vox, API,
        // RChannel EQ, RVox or gate law takes its own line and suppresses
        // the Renaissance tail cut's line when the Renaissance law itself
        // is off (the cut runs only on the law or when no other law is on);
        // a Horizon whose engine law is off is cut silently.
        let comp = |settings: &[(usize, f64)]| obj(vec![("kind", s("compressor")), ("params", params_with(COMPRESSOR_CHANNEL_LAW + 2, settings))]);
        let fx = arr(vec![
            obj(vec![("kind", s("horizon")), ("params", params_with(HORIZON_REVISION + 1, &[(HORIZON_REVISION, 1.0)]))]),
            comp(&[(COMPRESSOR_VOX_LAW, 1.0), (COMPRESSOR_REN_LAW + 2, 1.0)]),
            comp(&[(COMPRESSOR_API_LAW, 1.0)]),
            comp(&[(COMPRESSOR_CHANNEL_LAW, 1.0)]),
            comp(&[(COMPRESSOR_RVOX_TYPE, 1.0)]),
            comp(&[(COMPRESSOR_RCH_GATE, 1.0)]),
        ]);
        let mut root = obj(vec![("mixer", arr(vec![obj(vec![("name", s("Main")), ("effects", fx)])]))]);
        let mut lost = Vec::new();
        to_release_0128_from_rollup_030(&mut root, &mut lost);
        assert!(loss_lines(&lost, "Horizon plays its earlier reverb and echo modes").is_empty());
        assert!(loss_lines(&lost, "Compressor's Renaissance law").is_empty());
        for prefix in ["Compressor's Vox law", "Compressor's bus law", "Compressor's channel EQ", "Compressor's RVox type", "Compressor's gate"] {
            let lines = loss_lines(&lost, prefix);
            assert_eq!(lines.len(), 1, "{prefix}");
            assert_eq!(lines[0].detail, "#0 \"Main\"", "{prefix}");
            assert!(lines[0].sound, "{prefix}");
        }
        let lens: Vec<usize> = fx_of(&root).iter().map(|e| as_arr(e.get("params").unwrap()).len()).collect();
        assert_eq!(lens, vec![HORIZON_REVISION, COMPRESSOR_REN_LAW, COMPRESSOR_REN_LAW, COMPRESSOR_REN_LAW, COMPRESSOR_REN_LAW, COMPRESSOR_REN_LAW]);
    }

}
