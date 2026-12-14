//! Project packages for Online Sessions. Slice of `src/engine/SessionPack.{h,cpp}` (round 168a).
//!
//! A `.lynxpack` is a ZIP with the project, every media file it uses (stored once by content hash), the stand-in
//! renders of third-party plugin parts and a `manifest.json` (format, LYNX version, who it is from and for, what
//! the friend may keep, the media with their SHA-256, the plugins used).
//!
//! Boundary: C++ looks plugins up through `PluginHost` (JUCE formats) and renders through `ExportJob`'s engine.
//! Here those are the [`PluginHost`] trait and [`crate::exporter::OfflineRenderer`]; the planning (which channels /
//! inserts need stand-ins, their hashes, the kept-vs-rerendered decision, plugin resolving, the JUCE ZIP layout)
//! is ported for real. The project JSON a hash is taken over is the caller's (`source_hash` takes the serializer,
//! C++'s `ProjectFile::toJson`).

use std::collections::BTreeMap;

use lynx_core::song::automation::{AutomationTarget, AutomationTargetKind};
use lynx_core::song::channel::{ChannelDef, ForeignPlugin, InstrumentKind, PluginRef};
use lynx_core::song::clip::ClipKind;
use lynx_core::song::mixer::{EffectKind, MixerTrack, PatcherDoc};
use lynx_core::song::project::{PlayMode, SessionParticipant};
use lynx_core::song::session_ids::tag_of;
use lynx_core::song::song::Song;
use lynx_core::song::values::{FreezeState, StandIn};
use lynx_formats::zip::{NewEntry, Reader};

use crate::export_options::{DitherMode, Format as FileFormat, Options as ExportOptions, Range, TailMode};
use crate::exporter::{ExportJob, OfflineRenderer, RenderedAudio};

use crate::project_downgrade::Json;

pub const EXTENSION: &str = ".lynxpack";
pub const FORMAT_VERSION: i32 = 1;

pub const PROJECT_ENTRY: &str = "project.lynx";
pub const MANIFEST_ENTRY: &str = "manifest.json";

/// A media file in the package.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MediaEntry {
    /// "sha256-<64 hex>": the bytes' identity (the same file twice is stored once)
    pub id: String,
    /// The original file name
    pub name: String,
    pub size: i64,
    /// Where it is in the zip ("media/<hex>.<ext>")
    pub entry: String,
}

/// A third-party plugin the song uses (its portable identity; never the whole plugin list).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct PluginIdentity {
    pub reference: String,
    pub name: String,
    pub format: String,
    pub manufacturer: String,
    pub version: String,
    pub file: String,
    pub unique_id: i32,
    pub deprecated_uid: i32,
    pub instrument: bool,
}

/// The package's `manifest.json`.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Manifest {
    /// "part" (a guest's area sent back) or "project"
    pub part: bool,
    /// The LYNX SHARE that made it
    pub lynx_version: String,
    pub project_name: String,
    pub project_id: String,
    pub created: String,
    /// Who made it / who it is for (project packages; `to.keep_full` = decision 1)
    pub from: SessionParticipant,
    pub to: SessionParticipant,
    pub media: Vec<MediaEntry>,
    pub plugins: Vec<PluginIdentity>,
    /// Samples the sender's PC did not have (left out)
    pub missing: Vec<String>,
    /// Stand-in renders inside
    pub stand_ins: i32,
}

/// The zip entry a media file gets: "media/<sha256 hex><extension, lower case>".
pub fn media_entry(hash: &str, extension: &str) -> String {
    format!("media/{hash}{}", extension.to_ascii_lowercase())
}

fn colour_hex(c: u32) -> String {
    format!("{:06x}", c & 0xFFFFFF)
}

fn colour_from(v: Option<&Json>) -> u32 {
    let Some(Json::String(s)) = v else {
        return 0xFF000000;
    };
    let mut hex = 0u32;
    for ch in s.chars() {
        let Some(d) = ch.to_digit(16) else { break };
        hex = hex.wrapping_mul(16).wrapping_add(d);
    }
    0xFF000000 | hex
}

fn participant_to_json(p: &SessionParticipant) -> Json {
    let mut members = vec![
        ("tag".to_owned(), Json::Number(p.tag as f64)),
        ("name".to_owned(), Json::String(p.name.clone())),
        ("colour".to_owned(), Json::String(colour_hex(p.colour))),
    ];
    if p.insert_count > 0 {
        members.push(("inserts".to_owned(), Json::Array(vec![Json::Number(p.insert_first as f64), Json::Number(p.insert_count as f64)])));
    }
    if p.row_count > 0 {
        members.push(("rows".to_owned(), Json::Array(vec![Json::Number(p.row_first as f64), Json::Number(p.row_count as f64)])));
    }
    members.push(("keepFull".to_owned(), Json::Bool(p.keep_full)));
    Json::Object(members)
}

fn int_of(v: Option<&Json>) -> i64 {
    match v {
        Some(Json::Number(n)) => *n as i64,
        Some(Json::Bool(b)) => i64::from(*b),
        _ => 0,
    }
}

fn text_of(v: Option<&Json>) -> String {
    match v {
        Some(Json::String(s)) => s.clone(),
        Some(Json::Number(n)) => n.to_string(),
        Some(Json::Bool(b)) => b.to_string(),
        _ => String::new(),
    }
}

fn participant_from_json(v: Option<&Json>) -> SessionParticipant {
    let mut p = SessionParticipant::default();
    let Some(v) = v else { return p };
    p.tag = int_of(v.get("tag")).clamp(0, 0xFFFFFF) as u32;
    p.name = text_of(v.get("name"));
    p.colour = colour_from(v.get("colour"));
    if let Some(Json::Array(r)) = v.get("inserts") {
        if r.len() == 2 {
            p.insert_first = int_of(r.first()) as i32;
            p.insert_count = int_of(r.get(1)) as i32;
        }
    }
    if let Some(Json::Array(r)) = v.get("rows") {
        if r.len() == 2 {
            p.row_first = int_of(r.first()) as i32;
            p.row_count = int_of(r.get(1)) as i32;
        }
    }
    p.keep_full = matches!(v.get("keepFull"), Some(Json::Bool(true)));
    p
}

/// The manifest as compact JSON (juce::JSON::toString with no indentation).
pub fn manifest_to_json(m: &Manifest) -> String {
    let mut root = vec![
        ("format".to_owned(), Json::String("lynxpack".to_owned())),
        ("version".to_owned(), Json::Number(FORMAT_VERSION as f64)),
        ("kind".to_owned(), Json::String(if m.part { "part" } else { "project" }.to_owned())),
        ("lynxVersion".to_owned(), Json::String(m.lynx_version.clone())),
        ("projectName".to_owned(), Json::String(m.project_name.clone())),
        ("projectId".to_owned(), Json::String(m.project_id.clone())),
        ("created".to_owned(), Json::String(m.created.clone())),
        ("from".to_owned(), participant_to_json(&m.from)),
    ];
    if !m.part {
        root.push(("to".to_owned(), participant_to_json(&m.to)));
    }
    let media = m
        .media
        .iter()
        .map(|e| {
            Json::Object(vec![
                ("id".to_owned(), Json::String(e.id.clone())),
                ("name".to_owned(), Json::String(e.name.clone())),
                ("size".to_owned(), Json::Number(e.size as f64)),
                ("entry".to_owned(), Json::String(e.entry.clone())),
            ])
        })
        .collect();
    root.push(("media".to_owned(), Json::Array(media)));
    let plugins = m
        .plugins
        .iter()
        .map(|p| {
            Json::Object(vec![
                ("ref".to_owned(), Json::String(p.reference.clone())),
                ("name".to_owned(), Json::String(p.name.clone())),
                ("format".to_owned(), Json::String(p.format.clone())),
                ("manufacturer".to_owned(), Json::String(p.manufacturer.clone())),
                ("version".to_owned(), Json::String(p.version.clone())),
                ("file".to_owned(), Json::String(p.file.clone())),
                ("uniqueId".to_owned(), Json::Number(p.unique_id as f64)),
                ("deprecatedUid".to_owned(), Json::Number(p.deprecated_uid as f64)),
                ("instrument".to_owned(), Json::Bool(p.instrument)),
            ])
        })
        .collect();
    root.push(("plugins".to_owned(), Json::Array(plugins)));
    if !m.missing.is_empty() {
        root.push(("missing".to_owned(), Json::Array(m.missing.iter().map(|s| Json::String(s.clone())).collect())));
    }
    root.push(("standIns".to_owned(), Json::Number(m.stand_ins as f64)));
    Json::Object(root).to_text()
}

/// The manifest from its JSON; `Err` with the reason when it is not a package of a version this build reads.
pub fn manifest_from_json(json: &str) -> Result<Manifest, String> {
    let root = Json::parse(json).ok_or_else(|| "not a LYNX SHARE package".to_owned())?;
    if !matches!(root.get("format"), Some(Json::String(s)) if s == "lynxpack") {
        return Err("not a LYNX SHARE package".to_owned());
    }
    if int_of(root.get("version")) > FORMAT_VERSION as i64 {
        return Err("the package was made by a newer LYNX SHARE".to_owned());
    }
    let mut m = Manifest::default();
    m.part = matches!(root.get("kind"), Some(Json::String(s)) if s == "part");
    m.lynx_version = text_of(root.get("lynxVersion"));
    m.project_name = text_of(root.get("projectName"));
    m.project_id = text_of(root.get("projectId"));
    m.created = text_of(root.get("created"));
    m.from = participant_from_json(root.get("from"));
    if root.has("to") {
        m.to = participant_from_json(root.get("to"));
    }
    if let Some(Json::Array(media)) = root.get("media") {
        for o in media {
            m.media.push(MediaEntry {
                id: text_of(o.get("id")),
                name: text_of(o.get("name")),
                size: int_of(o.get("size")),
                entry: text_of(o.get("entry")),
            });
        }
    }
    if let Some(Json::Array(plugins)) = root.get("plugins") {
        for o in plugins {
            m.plugins.push(PluginIdentity {
                reference: text_of(o.get("ref")),
                name: text_of(o.get("name")),
                format: text_of(o.get("format")),
                manufacturer: text_of(o.get("manufacturer")),
                version: text_of(o.get("version")),
                file: text_of(o.get("file")),
                unique_id: int_of(o.get("uniqueId")) as i32,
                deprecated_uid: int_of(o.get("deprecatedUid")) as i32,
                instrument: matches!(o.get("instrument"), Some(Json::Bool(true))),
            });
        }
    }
    if let Some(Json::Array(missing)) = root.get("missing") {
        for s in missing {
            m.missing.push(text_of(Some(s)));
        }
    }
    m.stand_ins = int_of(root.get("standIns")) as i32;
    Ok(m)
}

/// The entries of a package: the media first, then the project and the manifest (the C++ builder's order).
pub fn pack_entries(project: &str, manifest: &Manifest, media: &[(String, Vec<u8>)]) -> Vec<NewEntry> {
    let mut entries: Vec<NewEntry> =
        media.iter().map(|(name, data)| NewEntry { name: name.clone(), data: data.clone() }).collect();
    entries.push(NewEntry { name: PROJECT_ENTRY.to_owned(), data: project.as_bytes().to_vec() });
    entries.push(NewEntry { name: MANIFEST_ENTRY.to_owned(), data: manifest_to_json(manifest).into_bytes() });
    entries
}

/// The package as a ZIP archive.
pub fn pack_archive(project: &str, manifest: &Manifest, media: &[(String, Vec<u8>)]) -> Result<Vec<u8>, String> {
    lynx_formats::zip::write(&pack_entries(project, manifest, media))
}

/// What an archive holds.
#[derive(Clone, Debug, PartialEq)]
pub struct Unpacked {
    pub project: String,
    pub manifest: Manifest,
}

/// The project and manifest of a `.lynxpack`; `Err` when it is not one or a media file is missing.
pub fn unpack_archive(data: &[u8]) -> Result<Unpacked, String> {
    let reader = Reader::open(data).map_err(|e| format!("not a package: {e}"))?;
    let manifest_json = reader.extract_name(MANIFEST_ENTRY, 16 << 20).map_err(|_| "the package has no manifest.json".to_owned())?;
    let manifest = manifest_from_json(&String::from_utf8_lossy(&manifest_json))?;
    let project = reader.extract_name(PROJECT_ENTRY, 1 << 30).map_err(|_| "the package has no project.lynx".to_owned())?;
    for media in &manifest.media {
        if reader.find(&media.entry).is_none() {
            return Err(format!("the package is missing {}", media.entry));
        }
    }
    Ok(Unpacked { project: String::from_utf8_lossy(&project).into_owned(), manifest })
}

// --- SHA-256 (the C++ juce::SHA256InputStream; media ids and stand-in hashes) -------------------

const SHA_K: [u32; 64] = [
    0x428a2f98, 0x71374491, 0xb5c0fbcf, 0xe9b5dba5, 0x3956c25b, 0x59f111f1, 0x923f82a4, 0xab1c5ed5, 0xd807aa98,
    0x12835b01, 0x243185be, 0x550c7dc3, 0x72be5d74, 0x80deb1fe, 0x9bdc06a7, 0xc19bf174, 0xe49b69c1, 0xefbe4786,
    0x0fc19dc6, 0x240ca1cc, 0x2de92c6f, 0x4a7484aa, 0x5cb0a9dc, 0x76f988da, 0x983e5152, 0xa831c66d, 0xb00327c8,
    0xbf597fc7, 0xc6e00bf3, 0xd5a79147, 0x06ca6351, 0x14292967, 0x27b70a85, 0x2e1b2138, 0x4d2c6dfc, 0x53380d13,
    0x650a7354, 0x766a0abb, 0x81c2c92e, 0x92722c85, 0xa2bfe8a1, 0xa81a664b, 0xc24b8b70, 0xc76c51a3, 0xd192e819,
    0xd6990624, 0xf40e3585, 0x106aa070, 0x19a4c116, 0x1e376c08, 0x2748774c, 0x34b0bcb5, 0x391c0cb3, 0x4ed8aa4a,
    0x5b9cca4f, 0x682e6ff3, 0x748f82ee, 0x78a5636f, 0x84c87814, 0x8cc70208, 0x90befffa, 0xa4506ceb, 0xbef9a3f7,
    0xc67178f2,
];

/// SHA-256 of `data` as 64 lower-case hex digits.
pub fn sha256_hex(data: &[u8]) -> String {
    let mut h: [u32; 8] = [
        0x6a09e667, 0xbb67ae85, 0x3c6ef372, 0xa54ff53a, 0x510e527f, 0x9b05688c, 0x1f83d9ab, 0x5be0cd19,
    ];
    let bitlen = (data.len() as u64).wrapping_mul(8);
    let mut msg = data.to_vec();
    msg.push(0x80);
    while msg.len() % 64 != 56 {
        msg.push(0);
    }
    msg.extend_from_slice(&bitlen.to_be_bytes());
    for block in msg.chunks_exact(64) {
        let mut w = [0u32; 64];
        for i in 0..16 {
            w[i] = u32::from_be_bytes([block[i * 4], block[i * 4 + 1], block[i * 4 + 2], block[i * 4 + 3]]);
        }
        for i in 16..64 {
            let s0 = w[i - 15].rotate_right(7) ^ w[i - 15].rotate_right(18) ^ (w[i - 15] >> 3);
            let s1 = w[i - 2].rotate_right(17) ^ w[i - 2].rotate_right(19) ^ (w[i - 2] >> 10);
            w[i] = w[i - 16].wrapping_add(s0).wrapping_add(w[i - 7]).wrapping_add(s1);
        }
        let (mut a, mut b, mut c, mut d, mut e, mut f, mut g, mut hh) =
            (h[0], h[1], h[2], h[3], h[4], h[5], h[6], h[7]);
        for i in 0..64 {
            let s1 = e.rotate_right(6) ^ e.rotate_right(11) ^ e.rotate_right(25);
            let ch = (e & f) ^ (!e & g);
            let t1 = hh
                .wrapping_add(s1)
                .wrapping_add(ch)
                .wrapping_add(SHA_K[i])
                .wrapping_add(w[i]);
            let s0 = a.rotate_right(2) ^ a.rotate_right(13) ^ a.rotate_right(22);
            let maj = (a & b) ^ (a & c) ^ (b & c);
            let t2 = s0.wrapping_add(maj);
            hh = g;
            g = f;
            f = e;
            e = d.wrapping_add(t1);
            d = c;
            c = b;
            b = a;
            a = t1.wrapping_add(t2);
        }
        h[0] = h[0].wrapping_add(a);
        h[1] = h[1].wrapping_add(b);
        h[2] = h[2].wrapping_add(c);
        h[3] = h[3].wrapping_add(d);
        h[4] = h[4].wrapping_add(e);
        h[5] = h[5].wrapping_add(f);
        h[6] = h[6].wrapping_add(g);
        h[7] = h[7].wrapping_add(hh);
    }
    h.iter().map(|v| format!("{v:08x}")).collect()
}

/// A file's SHA-256 (64 hex digits; empty when it cannot be read).
pub fn hash_file(path: &str) -> String {
    match std::fs::read(path) {
        Ok(bytes) => sha256_hex(&bytes),
        Err(_) => String::new(),
    }
}

/// The media id of a file's bytes: "sha256-<hex>".
pub fn media_id(data: &[u8]) -> String {
    format!("sha256-{}", sha256_hex(data))
}

// --- the PluginHost boundary ----------------------------------------------------------------------

/// A plugin this PC has, as the host found it by a received package's identity.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FoundPlugin {
    /// This PC's identifier string (the other PC's holds another file path).
    pub id: String,
    pub name: String,
    pub version: String,
    pub format: String,
    /// The same format as the received identity (another format: its state may not carry over).
    pub same_format: bool,
}

/// What SessionPack needs from the plugin host (C++ `PluginHost`): installed here? its portable identity?
/// its FL wrapper record? the plugin of a received identity? The real host (scanning JUCE formats) is the app's.
pub trait PluginHost {
    fn is_installed(&self, reference: &PluginRef) -> bool;
    /// A plugin as another computer can find it (format, unique ids, name, vendor, version, file name).
    fn portable_identity(&self, reference: &PluginRef, instrument: bool) -> Option<PluginIdentity>;
    /// The plugin of `identity` on this PC (same format and unique id, else same name and vendor in the role).
    fn find_by_identity(&self, identity: &PluginIdentity) -> Option<FoundPlugin>;
    /// FL's Fruity Wrapper record of this PC's plugin (the FL export's lookups).
    fn fl_wrapper_record(&self, reference: &PluginRef, instrument: bool) -> Option<ForeignPlugin>;
}

fn add_ref(out: &mut Vec<PluginRef>, r: &PluginRef) {
    if !r.id.is_empty() && !out.iter().any(|x| x.id == r.id) {
        out.push(r.clone());
    }
}

fn slot_plugins(slot: &lynx_core::song::mixer::EffectSlot, out: &mut Vec<PluginRef>) {
    if slot.kind == EffectKind::Plugin && !slot.plugin.id.is_empty() {
        add_ref(out, &slot.plugin);
    }
    for b in &slot.branches {
        for s in &b.chain {
            slot_plugins(s, out);
        }
    }
    doc_plugins(&slot.patcher, out);
}

fn doc_plugins(doc: &PatcherDoc, out: &mut Vec<PluginRef>) {
    for n in doc.nodes.iter() {
        if n.generator {
            channel_plugins(&n.channel, out);
        } else {
            slot_plugins(&n.effect, out);
        }
    }
}

fn channel_plugins(c: &ChannelDef, out: &mut Vec<PluginRef>) {
    if c.instrument == InstrumentKind::Plugin {
        add_ref(out, &c.plugin);
    }
    if c.instrument == InstrumentKind::Patcher {
        doc_plugins(&c.patcher, out);
    }
}

/// The third-party plugins a slot uses (directly, in a parallel container, or inside a Patcher), each once by id.
pub fn slot_plugins_of(slot: &lynx_core::song::mixer::EffectSlot) -> Vec<PluginRef> {
    let mut out = Vec::new();
    slot_plugins(slot, &mut out);
    out
}

/// The third-party plugins a channel uses, each once by id.
pub fn channel_plugins_of(c: &ChannelDef) -> Vec<PluginRef> {
    let mut out = Vec::new();
    channel_plugins(c, &mut out);
    out
}

/// The third-party plugins an insert uses, each once by id.
pub fn insert_plugins_of(t: &MixerTrack) -> Vec<PluginRef> {
    let mut out = Vec::new();
    for s in t.effects.iter() {
        slot_plugins(s, &mut out);
    }
    out
}

fn doc_uses_plugin(doc: &PatcherDoc) -> bool {
    doc.nodes.iter().any(|n| {
        if n.generator {
            channel_uses_plugin(&n.channel)
        } else {
            slot_uses_plugin(&n.effect)
        }
    })
}

/// Whether a slot uses a third-party plugin (LYNX's own engines are never stand-ins).
pub fn slot_uses_plugin(slot: &lynx_core::song::mixer::EffectSlot) -> bool {
    (slot.kind == EffectKind::Plugin && !slot.plugin.id.is_empty())
        || slot.branches.iter().any(|b| b.chain.iter().any(slot_uses_plugin))
        || doc_uses_plugin(&slot.patcher)
}

pub fn channel_uses_plugin(c: &ChannelDef) -> bool {
    if c.instrument == InstrumentKind::Plugin {
        return !c.plugin.id.is_empty();
    }
    c.instrument == InstrumentKind::Patcher && doc_uses_plugin(&c.patcher)
}

pub fn insert_uses_plugin(t: &MixerTrack) -> bool {
    t.effects.iter().any(slot_uses_plugin)
}

fn plugin_names(refs: &[PluginRef]) -> String {
    refs.iter().map(|r| r.name.as_str()).collect::<Vec<_>>().join(", ")
}

fn all_installed(refs: &[PluginRef], host: &dyn PluginHost) -> bool {
    !refs.is_empty() && refs.iter().all(|r| host.is_installed(r))
}

/// Whether any clip (every arrangement, then the Playlist) plays automation `a`.
fn has_clips(song: &Song, a: i32) -> bool {
    let mut found = song.playlist.iter().any(|c| c.kind == ClipKind::Automation && c.automation == a);
    if !found {
        for arr in &song.arrangements {
            if arr.clips.iter().any(|c| c.kind == ClipKind::Automation && c.automation == a) {
                found = true;
                break;
            }
        }
    }
    found
}

/// A channel whose plugin follows song-level automation (its parameters, or the tempo) needs a timeline stem.
pub fn needs_timeline(song: &Song, channel: i32) -> bool {
    song.automations.iter().enumerate().any(|(ai, a)| {
        let t = &a.target;
        (t.kind == AutomationTargetKind::Tempo
            || (t.kind == AutomationTargetKind::ChannelParam && t.index == channel))
            && has_clips(song, ai as i32)
    })
}

// --- stand-in renders: planning -------------------------------------------------------------------

/// One stand-in render a package needs (planRenders).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RenderItem {
    pub insert: bool,
    /// Channel / insert index.
    pub index: i32,
    /// A whole-song stem (else pattern stems).
    pub timeline: bool,
    pub name: String,
    pub plugins: String,
}

/// The stand-ins a package needs: channels and inserts with a third-party plugin installed here — of
/// participant `only_tag`'s area, or of everyone's (0). A part whose plugin is not installed here is ours
/// not to render (whoever has it did; its stand-ins stay).
pub fn plan_renders(song: &Song, host: &dyn PluginHost, only_tag: u32) -> Vec<RenderItem> {
    let who = if only_tag != 0 { song.session.find(only_tag) } else { None };
    let mut items = Vec::new();
    for (c, ch) in song.channels.iter().enumerate() {
        if !channel_uses_plugin(ch) {
            continue;
        }
        if only_tag != 0 && tag_of(ch.uid) != only_tag {
            continue;
        }
        let refs = channel_plugins_of(ch);
        if !all_installed(&refs, host) {
            continue;
        }
        items.push(RenderItem {
            insert: false,
            index: c as i32,
            timeline: needs_timeline(song, c as i32),
            name: ch.name.clone(),
            plugins: plugin_names(&refs),
        });
    }
    for t in 1..song.mixer.size() as i32 {
        let track = &song.mixer[t as usize];
        if !insert_uses_plugin(track) {
            continue;
        }
        if only_tag != 0 && who.map_or(true, |w| !w.owns_insert(t)) {
            continue;
        }
        let refs = insert_plugins_of(track);
        if !all_installed(&refs, host) {
            continue;
        }
        items.push(RenderItem {
            insert: true,
            index: t,
            timeline: true,
            name: if track.name.is_empty() { format!("Insert {t}") } else { track.name.clone() },
            plugins: plugin_names(&refs),
        });
    }
    items
}

/// The plugins a song uses that are not LYNX's own, as portable identities (the manifest's list): each distinct
/// reference once, in first-use order (channels, then inserts, Patcher interiors included).
pub fn song_plugin_identities(song: &Song, host: &dyn PluginHost) -> Vec<PluginIdentity> {
    let mut out: Vec<PluginIdentity> = Vec::new();
    let mut seen: Vec<String> = Vec::new();
    let mut take = |refs: &[PluginRef], instrument: bool, out: &mut Vec<PluginIdentity>| {
        for r in refs {
            if seen.contains(&r.id) {
                continue;
            }
            seen.push(r.id.clone());
            if let Some(id) = host.portable_identity(r, instrument) {
                out.push(id);
            }
        }
    };
    for c in song.channels.iter() {
        take(&channel_plugins_of(c), true, &mut out);
    }
    for t in song.mixer.iter() {
        take(&insert_plugins_of(t), false, &mut out);
    }
    out
}

/// What a render of a stand-in source depends on (the mini song's JSON + what kind/index/pattern/rate):
/// a stand-in with another hash is out of date. `to_json` is the caller's project serializer (the C++ `ProjectFile::toJson`).
/// pattern = −1: a timeline stem.
pub fn source_hash(
    song: &Song,
    insert: bool,
    index: i32,
    pattern: i32,
    sample_rate: f64,
    to_json: &dyn Fn(&Song) -> String,
) -> String {
    let mini = if !insert && pattern >= 0 && index >= 0 && (index as usize) < song.channels.size() && (pattern as usize) < song.patterns.len() {
        // a pattern stem: the channel (without what applies live), its notes, the tempo and swing
        let mut mini = Song::default();
        mini.bpm = song.bpm;
        mini.beats_per_bar = song.beats_per_bar;
        mini.beat_unit = song.beat_unit;
        mini.swing = song.swing;
        mini.master_pitch = song.master_pitch;
        let mut c = song.channels[index as usize].clone();
        c.uid = 0;
        c.stand_ins.clear();
        c.name.clear();
        c.colour = 0;
        c.volume = 1.0;
        c.pan = 0.0;
        c.mixer_track = 0;
        c.muted = false;
        c.group = -1;
        mini.channels = lynx_core::cowvector::CowVector::from_vec(vec![c]);
        let src = &song.patterns[pattern as usize];
        let mut p = lynx_core::song::pattern::Pattern::default();
        p.length_ticks = src.effective_length(song.meter());
        p.loop_on = src.loop_on;
        p.loop_mode = src.loop_mode;
        for n in src.notes.iter() {
            if n.channel == index {
                let mut n = n.clone();
                n.channel = 0;
                p.notes.push(n);
            }
        }
        for l in &src.channel_loops {
            if l.channel == index {
                p.channel_loops.push(lynx_core::song::pattern::ChannelLoop { channel: 0, ..*l });
            }
        }
        for lane in &src.events {
            if lane.target.kind == AutomationTargetKind::ChannelParam && lane.target.index == index {
                let mut lane = lane.clone();
                lane.target.index = 0;
                p.events.push(lane);
            }
        }
        mini.patterns = vec![p];
        mini.mixer = Song::default_mixer(0).into();
        mini
    } else {
        // a timeline stem depends on the whole song
        let mut mini = song.clone();
        for c in mini.channels.edit().iter_mut() {
            c.stand_ins.clear();
            c.name.clear();
            c.colour = 0;
        }
        for t in mini.mixer.edit().iter_mut() {
            t.stand_ins.clear();
            t.colour = 0;
        }
        mini.session = Default::default();
        mini.info = Default::default();
        mini.project_id.clear();
        mini.next_uid = 0;
        mini.current_pattern = 0;
        mini.mode = PlayMode::Song;
        mini
    };
    let json = format!(
        "{}|{} {}|{}|{:.1}",
        to_json(&mini),
        if insert { "insert" } else { "channel " },
        index,
        pattern,
        sample_rate
    );
    sha256_hex(json.as_bytes())
}

/// The longest tail a pattern stem keeps (4 bars).
pub fn tail_ticks(song: &Song) -> i64 {
    4 * song.bar_ticks()
}

fn ticks_to_seconds(song: &Song, ticks: i64) -> f64 {
    ticks as f64 * 60.0 / (song.bpm.max(1.0) * lynx_core::song::meter::PPQ as f64)
}

fn targets_track(t: &AutomationTarget, track: i32) -> bool {
    matches!(t.kind, AutomationTargetKind::MixerVolume | AutomationTargetKind::MixerPan | AutomationTargetKind::EffectParam | AutomationTargetKind::EffectMix | AutomationTargetKind::MixerSend | AutomationTargetKind::VcaLevel)
        && t.index == track
}

fn plays_automation(s: &Song) -> bool {
    s.automations.iter().any(|a| a.target.kind != AutomationTargetKind::None)
        || s.patterns.iter().any(|p| p.events.iter().any(|l| l.target.kind != AutomationTargetKind::None))
}

/// A stem render hears only what the stem is of (StandIns::neutralise).
pub fn neutralise_stem_song(s: &mut Song) {
    s.automation_chunks = s.automation_chunks || plays_automation(s);
    s.mode = PlayMode::Song;
    s.loop_start = 0;
    s.loop_end = 0;
    s.performance_mode = false;
    for a in &mut s.arrangements {
        a.loop_start = 0;
        a.loop_end = 0;
    }
    for m in s.markers() {
        if !m.is_signature() {
            m.action = lynx_core::song::marker::Marker::NONE;
        }
    }
    for c in s.channels.edit().iter_mut() {
        c.stand_ins.clear();
        c.freeze = FreezeState::default();
    }
    for t in s.mixer.edit().iter_mut() {
        t.solo = false;
        t.stand_ins.clear();
    }
    if !s.mixer.is_empty() {
        let m = &mut s.mixer.edit()[0];
        m.effects.clear();
        m.volume = lynx_core::song::meter::UNITY_FADER;
        m.pan = 0.0;
        m.muted = false;
        m.stereo = 0.0;
        m.invert_phase = false;
        m.swap_channels = false;
        m.eq = Default::default();
    }
    for a in s.automations.edit().iter_mut() {
        if targets_track(&a.target, 0) {
            a.target = AutomationTarget::default();
        }
    }
    s.initial_values.retain(|v| !targets_track(&v.target, 0));
}

/// Only `channel` heard, raw (volume/pan at unity and centre: they apply live), straight to the Master.
pub fn solo_channel_raw(song: &Song, channel: i32, keep_levels: bool) -> Song {
    let mut s = song.clone();
    if channel < 0 || channel >= s.channels.size() as i32 {
        return s;
    }
    for (j, c) in s.channels.edit().iter_mut().enumerate() {
        c.muted = j as i32 != channel;
    }
    {
        let c = &mut s.channels.edit()[channel as usize];
        c.mixer_track = 0;
        if !keep_levels {
            c.volume = 1.0;
            c.pan = 0.0;
            c.misc.levels.pan = 0.0;
            c.misc.levels.volume = 1.0;
            let own = |t: &AutomationTarget| {
                (t.kind == AutomationTargetKind::ChannelVolume
                    || t.kind == AutomationTargetKind::ChannelPan
                    || (t.kind == AutomationTargetKind::ChannelAdjust
                        && (t.param == lynx_core::song::automation::leveladjust::PAN
                            || t.param == lynx_core::song::automation::leveladjust::VOLUME)))
                    && t.index == channel
            };
            for a in s.automations.edit().iter_mut() {
                if own(&a.target) {
                    a.target = AutomationTarget::default();
                }
            }
            for p in &mut s.patterns {
                p.events.retain(|l| !own(&l.target));
            }
            s.initial_values.retain(|v| !own(&v.target));
        }
    }
    neutralise_stem_song(&mut s);
    s
}

/// Only `channel` heard, through its insert (a track freeze's stem): the insert at unity with its effects,
/// its EQ/pan/sends left out (they apply live), straight to the Master.
pub fn solo_channel_through_insert(song: &Song, channel: i32) -> Song {
    let mut s = song.clone();
    if channel < 0 || channel >= s.channels.size() as i32 {
        return s;
    }
    for (j, c) in s.channels.edit().iter_mut().enumerate() {
        c.muted = j as i32 != channel;
    }
    let t = s.channels[channel as usize].mixer_track;
    neutralise_stem_song(&mut s);
    if t <= 0 || t >= s.mixer.size() as i32 {
        return s;
    }
    {
        let m = &mut s.mixer.edit()[t as usize];
        m.sends.clear();
        m.lost_sends.clear();
        m.to_master = true;
        m.master_level = 1.0;
        m.muted = false;
        m.solo = false;
        m.volume = lynx_core::song::meter::UNITY_FADER;
        m.pan = 0.0;
        m.stereo = 0.0;
        m.eq = Default::default();
        m.invert_phase = false;
        m.swap_channels = false;
    }
    for v in &mut s.vcas {
        v.members.retain(|x| *x != t);
    }
    let drives_mix = |x: &AutomationTarget| {
        matches!(x.kind, AutomationTargetKind::MixerVolume | AutomationTargetKind::MixerPan | AutomationTargetKind::MixerSend)
            && x.index == t
    };
    for a in s.automations.edit().iter_mut() {
        if drives_mix(&a.target) {
            a.target = AutomationTarget::default();
        }
    }
    s
}

/// The whole song with only `channel` heard, before its insert.
pub fn channel_timeline_render(song: &Song, channel: i32) -> Song {
    solo_channel_raw(song, channel, false)
}

/// The whole song with only insert `track`'s output heard, after its effects, before its fader/pan/EQ.
pub fn insert_timeline_render(song: &Song, track: i32) -> Song {
    let mut s = song.clone();
    if track <= 0 || track >= s.mixer.size() as i32 {
        return s;
    }
    neutralise_stem_song(&mut s);
    {
        let t = &mut s.mixer.edit()[track as usize];
        t.sends.clear();
        t.to_master = true;
        t.master_level = 1.0;
        t.muted = false;
        t.solo = true;
        t.volume = lynx_core::song::meter::UNITY_FADER;
        t.pan = 0.0;
        t.stereo = 0.0;
        t.eq = Default::default();
        t.invert_phase = false;
        t.swap_channels = false;
    }
    for a in s.automations.edit().iter_mut() {
        if matches!(a.target.kind, AutomationTargetKind::MixerVolume | AutomationTargetKind::MixerPan | AutomationTargetKind::MixerSend)
            && a.target.index == track
        {
            a.target = AutomationTarget::default();
        }
    }
    s
}

/// One pattern pass of a channel's pattern stems (StandIns::Segment).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PatternSegment {
    pub pattern: i32,
    pub pattern_uid: u64,
    pub length: i64,
    pub once: i64,
    pub loop_from: i64,
}

/// A channel's pattern stems from ONE render (StandIns::ChannelRender).
#[derive(Clone, Debug)]
pub struct ChannelPatternRender {
    pub song: Song,
    pub segments: Vec<PatternSegment>,
    pub tail: i64,
    pub end: i64,
}

fn plays_in_pattern(p: &lynx_core::song::pattern::Pattern, channel: i32) -> bool {
    p.notes.iter().any(|n| n.channel == channel && !n.muted)
}

/// Each pattern the channel plays in, played alone once (+ tail) and then, last of `runs` passes back to back,
/// looped (the second pass's tail sounds over its start, as when the pattern loops). Through an insert: four runs.
pub fn channel_pattern_render(song: &Song, channel: i32, with_insert: bool, keep_levels: bool) -> ChannelPatternRender {
    let mut r = ChannelPatternRender { song: song.clone(), segments: Vec::new(), tail: tail_ticks(song), end: 0 };
    if channel < 0 || channel >= song.channels.size() as i32 {
        return r;
    }
    let mut s = if with_insert {
        solo_channel_through_insert(song, channel)
    } else {
        solo_channel_raw(song, channel, keep_levels)
    };
    s.playlist = Default::default();
    let mut at = 0i64;
    for (pi, p) in song.patterns.iter().enumerate() {
        if !plays_in_pattern(p, channel) {
            continue;
        }
        let length = p.effective_length(song.meter());
        s.patterns[pi].length_ticks = length;
        let runs = if with_insert { 4 } else { 2 };
        let loop_run = at + length + r.tail;
        let loop_from = loop_run + (runs - 1) * length;
        let seg = PatternSegment { pattern: pi as i32, pattern_uid: p.uid, length, once: at, loop_from };
        let mut starts = vec![at];
        for k in 0..runs {
            starts.push(loop_run + k * length);
        }
        for start in starts {
            s.playlist.push(lynx_core::song::clip::Clip {
                pattern: pi as i32,
                track: 0,
                start,
                length,
                ..Default::default()
            });
        }
        r.segments.push(seg);
        at = loop_from + length + r.tail;
    }
    r.end = at;
    r.song = s;
    r
}

/// The stand-in of a channel / insert for pattern `pattern_uid` (0 = the timeline stem).
pub fn find_stem<'a>(list: &'a [StandIn], pattern_uid: u64, loop_pass: bool) -> Option<&'a StandIn> {
    list.iter().find(|s| s.pattern == pattern_uid && s.r#loop == loop_pass)
}

/// Whether any channel or insert has stand-ins, or a channel is frozen.
pub fn has_any_stem(song: &Song) -> bool {
    song.channels.iter().any(|c| !c.stand_ins.is_empty() || c.freeze.on())
        || song.mixer.iter().any(|t| !t.stand_ins.is_empty())
}

/// Stem render options (SessionPack::stemOptions): float WAV, playback quality, song range, tail left.
pub fn stem_options(sample_rate: f64, tail_seconds: f64) -> ExportOptions {
    let mut o = ExportOptions::default();
    o.format = FileFormat::Wav;
    o.wav_bits = 32;
    o.dither = DitherMode::None;
    o.sample_rate = sample_rate;
    o.range = Range::Song;
    o.tail = TailMode::Leave;
    o.max_tail_seconds = tail_seconds;
    o.hq_all_plugins = false;
    o.disable_max_polyphony = false;
    o.normalize = false;
    o.loop_markers = false;
    o.playlist_markers = false;
    o
}

fn existing_of<'a>(song: &'a Song, insert: bool, index: i32) -> &'a [StandIn] {
    if insert {
        if index > 0 && (index as usize) < song.mixer.size() {
            &song.mixer[index as usize].stand_ins
        } else {
            &[]
        }
    } else if index >= 0 && (index as usize) < song.channels.size() {
        &song.channels[index as usize].stand_ins
    } else {
        &[]
    }
}

fn file_exists(path: &str) -> bool {
    !path.is_empty() && std::path::Path::new(path).is_file()
}

/// One past the last sample of `audio[from..to]` above the noise floor, else `from`
/// (SessionPack.cpp's `soundEnd`).
pub fn sound_end(audio: &RenderedAudio, from: usize, to: usize) -> usize {
    let hi = to.min(audio.left.len());
    let mut i = hi;
    while i > from {
        i -= 1;
        if audio.left.get(i).is_some_and(|v| v.abs() > 1.0e-5)
            || audio.right.get(i).is_some_and(|v| v.abs() > 1.0e-5)
        {
            return i + 1;
        }
    }
    from
}

/// Renders made by the owner (sessionpack::Rendered).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Rendered {
    pub insert: bool,
    /// Channels: the channel's uid (the song may change while rendering).
    pub uid: u64,
    pub index: i32,
    pub stand_ins: Vec<StandIn>,
}

/// Render `items` into `folder` (paths are folder-joined names passed to `write`), keeping stand-ins whose
/// hash still matches and whose file exists. `render` is the engine boundary; `write(path, audio, rate)` writes
/// the WAV (the caller's writer). `Err` = cancelled or a render/write failed (the reason named).
pub fn render_stand_ins(
    song: &Song,
    items: &[RenderItem],
    sample_rate: f64,
    folder: &str,
    by: &str,
    to_json: &dyn Fn(&Song) -> String,
    renderer: &mut dyn OfflineRenderer,
    write: &dyn Fn(&str, &RenderedAudio, f64) -> Result<(), String>,
    progress: &mut dyn FnMut(f64, &str) -> bool,
) -> Result<Vec<Rendered>, String> {
    let mut out = Vec::new();
    if items.is_empty() {
        return Ok(out);
    }
    let tail = tail_ticks(song);
    let tail_seconds = ticks_to_seconds(song, tail);
    for (i, item) in items.iter().enumerate() {
        let base = i as f64 / items.len() as f64;
        let share = 1.0 / items.len() as f64;
        if !progress(base, &item.name) {
            return Err("cancelled".into());
        }
        let mut step = |p: f64| progress(base + share * p, &item.name);
        let existing = existing_of(song, item.insert, item.index);
        let mut r = Rendered { insert: item.insert, index: item.index, ..Default::default() };
        if !item.insert && item.index >= 0 && (item.index as usize) < song.channels.size() {
            r.uid = song.channels[item.index as usize].uid;
        }
        let stem = crate::export_options::legal_name(&format!(
            "{} {}",
            if item.insert { format!("insert {}", item.index) } else { format!("channel {}", item.index + 1) },
            item.name
        ));
        let stamp = sha256_hex(format!("{stem}{sample_rate}").as_bytes())[..8].to_owned();
        let up_to_date = |pattern_uid: u64, loop_pass: bool, hash: &str| -> Option<StandIn> {
            find_stem(existing, pattern_uid, loop_pass)
                .filter(|s| s.source_hash == hash && file_exists(&s.path))
                .cloned()
        };

        if item.timeline {
            let hash = source_hash(song, item.insert, item.index, -1, sample_rate, to_json);
            if let Some(kept) = up_to_date(0, false, &hash) {
                r.stand_ins.push(kept);
                out.push(r);
                continue;
            }
            let file = format!("{folder}{stem} {stamp}.wav");
            let render_song = if item.insert {
                insert_timeline_render(song, item.index)
            } else {
                channel_timeline_render(song, item.index)
            };
            let mut opts = stem_options(sample_rate, tail_seconds);
            opts.max_tail_seconds = tail_seconds;
            let mut job = ExportJob::new(render_song, opts, file.clone());
            let audio = job.run(renderer, &mut step)?;
            write(&file, &RenderedAudio { left: audio.left.clone(), right: audio.right.clone() }, sample_rate)?;
            r.stand_ins.push(StandIn {
                pattern: 0,
                r#loop: false,
                path: file,
                source_hash: hash,
                length_ticks: song.song_length() + tail,
                plugin: item.plugins.clone(),
                by: by.to_owned(),
            });
            out.push(r);
            continue;
        }

        let plan = channel_pattern_render(song, item.index, false, false);
        if plan.segments.is_empty() {
            out.push(r); // plays in no pattern: nothing to render (its old stand-ins go)
            continue;
        }
        let hashes: Vec<String> = plan
            .segments
            .iter()
            .map(|seg| source_hash(song, false, item.index, seg.pattern, sample_rate, to_json))
            .collect();
        let all_kept = plan
            .segments
            .iter()
            .zip(&hashes)
            .all(|(seg, h)| up_to_date(seg.pattern_uid, false, h).is_some() && up_to_date(seg.pattern_uid, true, h).is_some());
        if all_kept {
            for (seg, h) in plan.segments.iter().zip(&hashes) {
                r.stand_ins.push(up_to_date(seg.pattern_uid, false, h).unwrap());
                r.stand_ins.push(up_to_date(seg.pattern_uid, true, h).unwrap());
            }
            out.push(r);
            continue;
        }
        let whole_file = format!("{folder}{stem} {stamp} (render).wav");
        let mut job = ExportJob::new(plan.song.clone(), stem_options(sample_rate, tail_seconds), whole_file.clone());
        let audio = job.run(renderer, &mut step)?;
        let samples_of = |ticks: i64| (ticks_to_seconds(song, ticks) * sample_rate).round() as usize;
        let slice = |audio: &RenderedAudio, from: usize, end: usize| -> RenderedAudio {
            let end = end.min(audio.left.len());
            RenderedAudio {
                left: audio.left.get(from..end).unwrap_or(&[]).to_vec(),
                right: audio.right.get(from..end).unwrap_or(&[]).to_vec(),
            }
        };
        let whole = RenderedAudio { left: audio.left.clone(), right: audio.right.clone() };
        for (k, seg) in plan.segments.iter().enumerate() {
            let pat_name = song.patterns[seg.pattern as usize].name.clone();
            let label = crate::export_options::legal_name(&format!(
                "{stem} - {}",
                if pat_name.is_empty() { format!("Pattern {}", seg.pattern + 1) } else { pat_name }
            ));
            let from = samples_of(seg.once);
            let pattern_end = samples_of(seg.once + seg.length);
            let end = pattern_end.max(sound_end(&whole, from, samples_of(seg.once + seg.length + plan.tail)));
            let once_file = format!("{folder}{label} {stamp}.wav");
            let loop_file = format!("{folder}{label} {stamp} (loop).wav");
            write(&once_file, &slice(&whole, from, end), sample_rate)?;
            write(&loop_file, &slice(&whole, samples_of(seg.loop_from), samples_of(seg.loop_from + seg.length)), sample_rate)?;
            let once_len = seg.length
                + (((end as i64 - pattern_end as i64) as f64 / sample_rate) * song.bpm * lynx_core::song::meter::PPQ as f64 / 60.0).round() as i64;
            let mut once = StandIn {
                pattern: seg.pattern_uid,
                r#loop: false,
                path: once_file,
                source_hash: hashes[k].clone(),
                length_ticks: once_len,
                plugin: item.plugins.clone(),
                by: by.to_owned(),
            };
            let mut loop_stem = once.clone();
            loop_stem.r#loop = true;
            loop_stem.path = loop_file;
            loop_stem.length_ticks = seg.length;
            once.length_ticks = once_len;
            r.stand_ins.push(once);
            r.stand_ins.push(loop_stem);
        }
        out.push(r);
    }
    let _ = progress(1.0, "");
    Ok(out)
}

/// Puts the renders on the song (by uid for channels; an out-of-range insert is skipped).
pub fn apply_rendered(song: &mut Song, rendered: &[Rendered]) {
    for r in rendered {
        if r.insert {
            if r.index > 0 && (r.index as usize) < song.mixer.size() {
                song.mixer.edit()[r.index as usize].stand_ins = r.stand_ins.clone();
            }
            continue;
        }
        if r.uid != 0 {
            for c in song.channels.edit().iter_mut() {
                if c.uid == r.uid {
                    c.stand_ins = r.stand_ins.clone();
                }
            }
        }
    }
}

/// A frozen channel renders live when its audio is out of date, and every frozen channel does when the
/// export does not play the song's own timeline once (`timeline_kept` false). `freeze_source` / `rate_of`
/// are the caller's checks (the audio file's rate and what the freeze was made from); the project itself
/// is not touched. Returns the song to render and the channels that render live.
pub fn fresh_for_export(
    song: &Song,
    timeline_kept: bool,
    freeze_source: &dyn Fn(&Song, i32, f64) -> String,
    rate_of: &dyn Fn(&str) -> Option<f64>,
) -> (Song, Vec<i32>) {
    let mut stale: Vec<i32> = Vec::new();
    for (ci, c) in song.channels.iter().enumerate() {
        let f = &c.freeze;
        if !f.on() {
            continue;
        }
        if !timeline_kept {
            stale.push(ci as i32);
            continue;
        }
        let Some(whole) = find_stem(&f.stems, 0, false) else { continue };
        if !file_exists(&whole.path) {
            continue;
        }
        match rate_of(&whole.path) {
            Some(rate) if freeze_source(song, ci as i32, rate) == f.source => {}
            _ => stale.push(ci as i32),
        }
    }
    if stale.is_empty() {
        return (song.clone(), stale);
    }
    let mut copy = song.clone();
    for &ci in &stale {
        copy.channels.edit()[ci as usize].freeze = FreezeState::default();
    }
    (copy, stale)
}

// --- resolvePlugins --------------------------------------------------------------------------------

/// What resolving a received song's plugins did (resolvePlugins' report).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct PluginReport {
    pub found: Vec<String>,
    pub other_version: Vec<String>,
    pub missing: Vec<String>,
}

fn add_once(list: &mut Vec<String>, s: String) {
    if !list.contains(&s) {
        list.push(s);
    }
}

/// The plugins of a received song on this PC: a PluginRef whose plugin is found here by its identity (another
/// PC's id holds another file path) gets this PC's id — same version, or any version with `use_other_versions`;
/// the rest stay as they are and play their stand-ins.
pub fn resolve_plugins(song: &mut Song, manifest: &Manifest, host: &dyn PluginHost, use_other_versions: bool) -> PluginReport {
    let mut report = PluginReport::default();
    let mut rewrite: BTreeMap<String, String> = BTreeMap::new();
    for identity in &manifest.plugins {
        let mut probe = PluginRef::default();
        probe.id = identity.reference.clone();
        if host.is_installed(&probe) {
            add_once(&mut report.found, identity.name.clone());
            continue;
        }
        let Some(found) = host.find_by_identity(identity) else {
            add_once(&mut report.missing, identity.name.clone());
            continue;
        };
        if !found.same_format {
            add_once(&mut report.missing, format!("{} ({})", identity.name, found.format));
            continue;
        }
        if found.version != identity.version && !use_other_versions {
            add_once(&mut report.other_version, format!("{} {} / {}", identity.name, identity.version, found.version));
            continue;
        }
        rewrite.insert(identity.reference.clone(), found.id.clone());
        add_once(&mut report.found, identity.name.clone());
    }
    fn fix(r: &mut PluginRef, rewrite: &BTreeMap<String, String>) {
        if let Some(id) = rewrite.get(&r.id) {
            r.id = id.clone();
        }
    }
    fn fix_slot(s: &mut lynx_core::song::mixer::EffectSlot, rewrite: &BTreeMap<String, String>) {
        if s.kind == EffectKind::Plugin {
            fix(&mut s.plugin, rewrite);
        }
        for b in &mut s.branches {
            for child in &mut b.chain {
                fix_slot(child, rewrite);
            }
        }
        fix_doc(&mut s.patcher, rewrite);
    }
    fn fix_doc(d: &mut PatcherDoc, rewrite: &BTreeMap<String, String>) {
        for n in d.nodes.edit().iter_mut() {
            if n.generator {
                fix_channel(&mut n.channel, rewrite);
            } else {
                fix_slot(&mut n.effect, rewrite);
            }
        }
    }
    fn fix_channel(c: &mut ChannelDef, rewrite: &BTreeMap<String, String>) {
        if c.instrument == InstrumentKind::Plugin {
            fix(&mut c.plugin, rewrite);
        }
        fix_doc(&mut c.patcher, rewrite);
    }
    for c in song.channels.edit().iter_mut() {
        fix_channel(c, &rewrite);
    }
    for t in song.mixer.edit().iter_mut() {
        for s in t.effects.edit().iter_mut() {
            fix_slot(s, &rewrite);
        }
    }
    report
}

// --- ZIP: the JUCE layout ---------------------------------------------------------------------------

fn put16(out: &mut Vec<u8>, v: u32) {
    out.push(v as u8);
    out.push((v >> 8) as u8);
}
fn put32(out: &mut Vec<u8>, v: u32) {
    out.push(v as u8);
    out.push((v >> 8) as u8);
    out.push((v >> 16) as u8);
    out.push((v >> 24) as u8);
}

/// The package as JUCE's `ZipFile::Builder` writes it: media stored (method 0), then project.lynx and
/// manifest.json deflated (method 8, compression level 9 there; here zlib stored-blocks payloads, which every
/// deflate reader — including `lynx-formats`' — reads). `Err` when it would need ZIP64.
pub fn pack_archive_juce(project: &str, manifest: &Manifest, media: &[(String, Vec<u8>)]) -> Result<Vec<u8>, String> {
    struct E {
        name: String,
        method: u16,
        crc: u32,
        payload: Vec<u8>,
        size: u32,
    }
    let mut entries: Vec<E> = Vec::new();
    for (name, data) in media {
        entries.push(E {
            name: name.clone(),
            method: 0,
            crc: lynx_formats::gzip::crc32(data, 0),
            payload: data.clone(),
            size: data.len() as u32,
        });
    }
    for (name, data) in [(PROJECT_ENTRY, project.as_bytes()), (MANIFEST_ENTRY, manifest_to_json(manifest).as_bytes())] {
        // (level 9 in C++; the zlib stream carries stored deflate blocks: valid method-8 data)
        let payload = lynx_formats::inflate::zlib_stored(data);
        entries.push(E {
            name: name.to_owned(),
            method: 8,
            crc: lynx_formats::gzip::crc32(data, 0),
            payload,
            size: data.len() as u32,
        });
    }
    const DOS_TIME: u32 = 0;
    const DOS_DATE: u32 = (0 << 9) | (1 << 5) | 1;
    const UTF8_FLAG: u32 = 0x0800;
    let mut out: Vec<u8> = Vec::new();
    let mut dir: Vec<u8> = Vec::new();
    if entries.len() >= 0xFFFF {
        return Err("too many entries for a ZIP archive without ZIP64".into());
    }
    for e in &entries {
        if e.name.is_empty() || e.name.len() > 0xFFFF {
            return Err("bad entry name".into());
        }
        let offset = out.len() as u32;
        put32(&mut out, 0x0403_4b50);
        put16(&mut out, 20);
        put16(&mut out, UTF8_FLAG);
        put16(&mut out, e.method as u32);
        put16(&mut out, DOS_TIME);
        put16(&mut out, DOS_DATE);
        put32(&mut out, e.crc);
        put32(&mut out, e.payload.len() as u32);
        put32(&mut out, e.size);
        put16(&mut out, e.name.len() as u32);
        put16(&mut out, 0);
        out.extend_from_slice(e.name.as_bytes());
        out.extend_from_slice(&e.payload);

        put32(&mut dir, 0x0201_4b50);
        put16(&mut dir, 20);
        put16(&mut dir, 20);
        put16(&mut dir, UTF8_FLAG);
        put16(&mut dir, e.method as u32);
        put16(&mut dir, DOS_TIME);
        put16(&mut dir, DOS_DATE);
        put32(&mut dir, e.crc);
        put32(&mut dir, e.payload.len() as u32);
        put32(&mut dir, e.size);
        put16(&mut dir, e.name.len() as u32);
        put16(&mut dir, 0);
        put16(&mut dir, 0);
        put16(&mut dir, 0);
        put16(&mut dir, 0);
        put32(&mut dir, 0);
        put32(&mut dir, offset);
        dir.extend_from_slice(e.name.as_bytes());
    }
    let dir_offset = out.len() as u32;
    out.extend_from_slice(&dir);
    put32(&mut out, 0x0605_4b50);
    put16(&mut out, 0);
    put16(&mut out, 0);
    put16(&mut out, entries.len() as u32);
    put16(&mut out, entries.len() as u32);
    put32(&mut out, dir.len() as u32);
    put32(&mut out, dir_offset);
    put16(&mut out, 0);
    Ok(out)
}

/// What `write` stored (SessionPack::WriteResult).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct WriteResult {
    /// Files stored (after dedupe).
    pub media: usize,
    /// References that pointed at bytes already stored.
    pub duplicates: usize,
    pub bytes: i64,
    /// Media not on this PC (left out).
    pub missing: Vec<String>,
}

/// Dedupe `files` (path, bytes) by content hash into package entries: the same bytes twice are stored once.
/// Returns (entries in first-seen order, result). A file with no readable bytes (empty hash handled by the
/// caller passing only present files) — here emptiness is the caller's `missing` list.
pub fn dedupe_media(files: &[(String, Vec<u8>)]) -> (Vec<(String, Vec<u8>)>, WriteResult) {
    let mut by_hash: BTreeMap<String, String> = BTreeMap::new();
    let mut entries: Vec<(String, Vec<u8>)> = Vec::new();
    let mut result = WriteResult::default();
    for (path, data) in files {
        let hash = sha256_hex(data);
        if by_hash.contains_key(&hash) {
            result.duplicates += 1;
            continue;
        }
        let ext = match path.rfind('.') {
            Some(i) => &path[i..],
            None => "",
        };
        let entry = media_entry(&hash, ext);
        by_hash.insert(hash, entry.clone());
        result.bytes += data.len() as i64;
        entries.push((entry, data.clone()));
    }
    result.media = entries.len();
    (entries, result)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn manifest() -> Manifest {
        Manifest {
            part: false,
            lynx_version: "0.1.34".into(),
            project_name: "Night Drive".into(),
            project_id: "abc".into(),
            created: "2026-12-13T10:00:00Z".into(),
            from: SessionParticipant {
                tag: 1,
                name: "Ana".into(),
                colour: 0xFFAA3344,
                insert_first: 20,
                insert_count: 20,
                row_first: 4,
                row_count: 16,
                keep_full: true,
            },
            to: SessionParticipant { tag: 2, name: "Bo".into(), colour: 0xFF00FF00, ..Default::default() },
            media: vec![MediaEntry {
                id: "sha256-00ff".into(),
                name: "kick.wav".into(),
                size: 1234,
                entry: "media/00ff.wav".into(),
            }],
            plugins: vec![PluginIdentity { reference: "vst3:1".into(), name: "Synth".into(), instrument: true, unique_id: -5, ..Default::default() }],
            missing: vec!["D:/gone.wav".into()],
            stand_ins: 2,
        }
    }

    #[test]
    fn manifest_round_trip() {
        let m = manifest();
        let text = manifest_to_json(&m);
        assert!(!text.contains('\n'));
        assert_eq!(manifest_from_json(&text), Ok(m));
    }

    #[test]
    fn part_has_no_to() {
        let mut m = manifest();
        m.part = true;
        let text = manifest_to_json(&m);
        assert!(!text.contains("\"to\""));
        let back = manifest_from_json(&text).unwrap();
        assert!(back.part);
        assert_eq!(back.to, SessionParticipant::default());
    }

    #[test]
    fn bad_packages() {
        assert_eq!(manifest_from_json("nope"), Err("not a LYNX SHARE package".into()));
        assert_eq!(manifest_from_json("{\"format\":\"other\"}"), Err("not a LYNX SHARE package".into()));
        assert_eq!(
            manifest_from_json("{\"format\":\"lynxpack\",\"version\":9}"),
            Err("the package was made by a newer LYNX SHARE".into())
        );
    }

    #[test]
    fn sound_end_is_one_past_the_last_audible_sample() {
        let audio = RenderedAudio { left: vec![0.0, 0.5, 0.0, 0.0], right: vec![0.0, 0.0, 0.0, 0.2] };
        assert_eq!(sound_end(&audio, 0, 4), 4);
        assert_eq!(sound_end(&audio, 0, 2), 2);
        assert_eq!(sound_end(&audio, 2, 3), 2); // silent range: from
        assert_eq!(sound_end(&audio, 0, 99), 4); // to is clamped to the buffer
        let silent = RenderedAudio { left: vec![0.0; 3], right: vec![0.0; 3] };
        assert_eq!(sound_end(&silent, 1, 3), 1);
    }

    #[test]
    fn colours() {
        assert_eq!(colour_hex(0xFF12AB34), "12ab34");
        assert_eq!(colour_from(Some(&Json::String("12AB34".into()))), 0xFF12AB34);
        assert_eq!(colour_from(Some(&Json::String("not hex".into()))), 0xFF000000);
        assert_eq!(colour_from(None), 0xFF000000);
    }

    #[test]
    fn archive_round_trip() {
        let m = manifest();
        let media = vec![
            ("media/00ff.wav".to_owned(), vec![1u8, 2, 3, 4]),
            ("media/11aa.flac".to_owned(), vec![9u8, 8, 7]),
        ];
        let archive = pack_archive("{\"savedBy\":\"0.1.34\"}", &m, &media).unwrap();
        let back = unpack_archive(&archive).unwrap();
        assert_eq!(back.project, "{\"savedBy\":\"0.1.34\"}");
        assert_eq!(back.manifest, m);
        assert_eq!(media_entry("AB12", ".WAV"), "media/AB12.wav");
    }

    // The C++ writer (juce::ZipFile::Builder) adds the media with compression level 0 (stored), then project.lynx
    // and manifest.json with level 9 (deflated), in that order. lynx-formats' writer stores every entry, so the
    // names and order match and only the two JSON entries' compression differs.
    #[test]
    fn zip_layout_matches_the_cpp_writer() {
        let m = manifest();
        let media = vec![("media/00ff.wav".to_owned(), vec![1u8, 2, 3]), ("media/11aa.flac".to_owned(), vec![4u8, 5])];
        let archive = pack_archive("{}", &m, &media).unwrap();
        let reader = Reader::open(&archive).unwrap();
        let names: Vec<&str> = reader.entries().iter().map(|e| e.name.as_str()).collect();
        assert_eq!(names, ["media/00ff.wav", "media/11aa.flac", PROJECT_ENTRY, MANIFEST_ENTRY]);
        assert!(reader.entries().iter().all(|e| e.method == 0)); // all stored; the C++ deflates the last two
    }

    // A ZIP with the layout JUCE's ZipFile::Builder makes for a package (media stored, the two JSON entries
    // deflated). lynx-formats has an inflate reader but no deflate writer, so our writer stores every entry; this
    // fixture pins the names, the order and the methods, and reads the deflated project back.
    #[test]
    fn zip_fixture_matches_the_juce_layout() {
        const FIXTURE: &str = "504b0304140000000000000021001d80bc5503000000030000000e0000006d656469612f303066662e776176010203504b0304140000000000000021007423df5502000000020000000f0000006d656469612f313161612e666c61630405504b030414000000080000002100dccbb19516000000140000000c00000070726f6a6563742e6c796e78ab562a4e2c4b4d71aa54b25232d033d4333651aa0500504b03041400000008000000210076e72cdf23000000210000000d0000006d616e69666573742e6a736f6eab564acb2fca4d2c51b252caa9ccab28484cce56d2512a4b2d2acecccf53b232ac0500504b01021403140000000000000021001d80bc5503000000030000000e00000000000000000000008001000000006d656469612f303066662e776176504b01021403140000000000000021007423df5502000000020000000f000000000000000000000080012f0000006d656469612f313161612e666c6163504b0102140314000000080000002100dccbb19516000000140000000c000000000000000000000080015e00000070726f6a6563742e6c796e78504b010214031400000008000000210076e72cdf23000000210000000d000000000000000000000080019e0000006d616e69666573742e6a736f6e504b05060000000004000400ee000000ec0000000000";
        let bytes: Vec<u8> = (0..FIXTURE.len()).step_by(2).map(|i| u8::from_str_radix(&FIXTURE[i..i + 2], 16).unwrap()).collect();
        let reader = Reader::open(&bytes).unwrap();
        let names: Vec<&str> = reader.entries().iter().map(|e| e.name.as_str()).collect();
        assert_eq!(names, ["media/00ff.wav", "media/11aa.flac", PROJECT_ENTRY, MANIFEST_ENTRY]);
        assert_eq!(reader.entries().iter().map(|e| e.method).collect::<Vec<_>>(), [0, 0, 8, 8]);
        assert_eq!(reader.extract_name(PROJECT_ENTRY, 1 << 20).unwrap(), b"{\"savedBy\":\"0.1.34\"}");

        let media = vec![("media/00ff.wav".to_owned(), vec![1u8, 2, 3]), ("media/11aa.flac".to_owned(), vec![4u8, 5])];
        let ours = pack_archive("{\"savedBy\":\"0.1.34\"}", &manifest(), &media).unwrap();
        let ours = Reader::open(&ours).unwrap();
        assert_eq!(ours.entries().iter().map(|e| e.name.as_str()).collect::<Vec<_>>(), names);
        assert!(ours.entries().iter().all(|e| e.method == 0)); // stored: the only difference from JUCE's builder
    }

    #[test]
    fn archive_missing_media() {
        let m = manifest();
        let archive = pack_archive("{}", &m, &[]).unwrap();
        assert_eq!(unpack_archive(&archive), Err("the package is missing media/00ff.wav".into()));
        assert!(unpack_archive(b"not a zip").is_err());
    }
}
