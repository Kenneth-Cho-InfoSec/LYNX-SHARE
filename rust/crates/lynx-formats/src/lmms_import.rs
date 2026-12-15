//! Port of src/core/LmmsImport.cpp: an LMMS project (.mmp XML, or .mmpz = length + zlib) into the model boundary.
//!
//! Song-Editor tracks (instrument / Beat+Bassline / sample / automation) become tracks and channels, their clips
//! become patterns, audio clips and automation lanes, and the FX mixer becomes mixer inserts. Each LMMS
//! instrument / effect keeps its own element tag as its named kind with every saved parameter. Sample files come
//! from the caller's `files` map (the boundary has no file system); a missing one is counted in the report.

use crate::flp_import::{kind_name, FlpImportReport};
use crate::model::{
    AutomationLane, AutomationTarget, ChannelInfo, ClipInfo, ClipKind, EffectInfo, EnvelopeInfo, InstrumentInfo, MemoryProject,
    MixerInsertInfo, NoteInfo, ParamValue, Params, PatternInfo, ProjectSink, SampleInfo, SongInfo, TrackInfo, TrackKind,
    ZoneInfo,
};
use crate::xml::{Document, Element};
use std::collections::BTreeMap;

pub const TICKS_PER_QUARTER: i64 = 48;
pub const TICK_SCALE: i64 = 960 / TICKS_PER_QUARTER;

#[derive(Clone, Debug, Default)]
pub struct LmmsImportOptions {
    pub folder: String,
    /// The files next to the project: relative path → bytes.
    pub files: BTreeMap<String, Vec<u8>>,
}

#[derive(Clone, Debug, Default)]
pub struct LmmsImportSummary {
    pub creator_version: String,
    pub file_version: i32,
    pub tracks: i32,
    pub instrument_tracks: i32,
    pub sample_tracks: i32,
    pub automation_tracks: i32,
    pub pattern_tracks: i32,
    pub channels: i32,
    pub patterns: i32,
    pub clips: i32,
    pub notes: i32,
    pub automations: i32,
    pub inserts: i32,
}

fn number(s: &str, fallback: f64) -> f64 {
    s.trim().parse().unwrap_or(fallback)
}
fn num_attr(e: &Element, name: &str, fallback: f64) -> f64 {
    if e.has_attr(name) {
        number(&e.attr(name), fallback)
    } else {
        fallback
    }
}

/// A LMMS model: the attribute, or the child element of that name with its `value`.
fn model(e: &Element, name: &str, fallback: f64) -> f64 {
    if e.has_attr(name) {
        return number(&e.attr(name), fallback);
    }
    if let Some(c) = e.child(name) {
        if c.has_attr("value") {
            return number(&c.attr("value"), fallback);
        }
    }
    fallback
}
fn model_id(e: &Element, name: &str) -> Option<String> {
    // The child model can carry an id even when the attribute holds the value (the head's bpm does).
    e.child(name).filter(|c| c.has_attr("id")).map(|c| c.attr("id"))
}

fn ticks(lmms_ticks: f64) -> i64 {
    (lmms_ticks * TICK_SCALE as f64).round() as i64
}

fn plain_text(html: &str) -> String {
    let mut out = String::new();
    let mut in_tag = false;
    for c in html.chars() {
        match c {
            '<' => in_tag = true,
            '>' => in_tag = false,
            _ if !in_tag => out.push(c),
            _ => {}
        }
    }
    out.replace("&lt;", "<")
        .replace("&gt;", ">")
        .replace("&amp;", "&")
        .replace("&quot;", "\"")
        .replace("&apos;", "'")
        .trim()
        .to_string()
}

fn file_name(path: &str) -> &str {
    path.rsplit(['/', '\\']).next().unwrap_or(path)
}

/// The XML text of a .mmp / .mmpz.
pub fn project_xml(bytes: &[u8]) -> Result<String, String> {
    if bytes.len() < 8 {
        return Err("not an LMMS project (too short)".into());
    }
    let mut i = 0;
    if bytes.starts_with(&[0xEF, 0xBB, 0xBF]) {
        i = 3;
    }
    while i < bytes.len() && matches!(bytes[i], b' ' | b'\t' | b'\r' | b'\n') {
        i += 1;
    }
    if i < bytes.len() && bytes[i] == b'<' {
        return String::from_utf8(bytes.to_vec()).map_err(|_| "the LMMS project is not UTF-8".to_string());
    }
    if bytes.len() < 8 || bytes[4] != 0x78 {
        return Err("not an LMMS project".into());
    }
    let expected = u32::from_be_bytes([bytes[0], bytes[1], bytes[2], bytes[3]]) as usize;
    if expected > (256 << 20) {
        return Err("the project is larger than 256 MB".into());
    }
    let inflated = crate::inflate::inflate_zlib(&bytes[4..], false, expected.max(1) + 16)
        .ok_or_else(|| "a damaged LMMS project (its compressed data does not unpack)".to_string())?;
    let text = String::from_utf8(inflated).map_err(|_| "the LMMS project is not UTF-8".to_string())?;
    if !text.contains('<') {
        return Err("not an LMMS project".into());
    }
    Ok(text)
}

pub fn is_lmms_file_name(name: &str) -> bool {
    let n = name.to_ascii_lowercase();
    n.ends_with(".mmp") || n.ends_with(".mmpz")
}

pub fn lmms_extensions() -> &'static str {
    "mmp;mmpz"
}

pub fn lmms_wildcards() -> &'static str {
    "*.mmp;*.mmpz"
}

/// The LMMS version that saved the project ("1.2.2"); "" when the bytes are not an LMMS project.
pub fn creator_version(bytes: &[u8]) -> String {
    let Ok(text) = project_xml(bytes) else { return String::new() };
    for root in ["<lmms-project", "<multimedia-project"] {
        let Some(at) = text.find(root) else { continue };
        let end = text[at..].find('>').map(|i| at + i).unwrap_or(text.len());
        let head = &text[at..end];
        let Some(v) = head.find("creatorversion=\"") else { return "LMMS".to_string() };
        let rest = &head[v + 16..];
        let Some(close) = rest.find('"') else { return "LMMS".to_string() };
        return rest[..close].to_string();
    }
    String::new()
}

/// A parameter walk: every element with an id + value under `e` becomes a named parameter and its automation id.
fn collect_params(
    e: &Element,
    prefix: &str,
    params: &mut Params,
    targets: &mut BTreeMap<String, AutomationTarget>,
    base: AutomationTarget,
    counter: &mut u32,
) {
    for child in e.children("") {
        let name = child.name();
        let key = if prefix.is_empty() { name.to_string() } else { format!("{prefix}_{name}") };
        for (an, av) in child.attributes() {
            if an == "id" || an == "value" {
                continue;
            }
            let entry = params.entry(format!("{key}_{an}")).or_insert_with(|| {
                av.parse::<f64>().map(ParamValue::Float).unwrap_or_else(|_| ParamValue::Text(av.clone()))
            });
            let _ = entry;
        }
        if child.has_attr("value") {
            let raw = child.attr("value");
            let value = raw.parse::<f64>().map(ParamValue::Float).unwrap_or(ParamValue::Text(raw));
            params.insert(key.clone(), value);
            if child.has_attr("id") {
                let index = *counter;
                *counter += 1;
                let target = match base {
                    AutomationTarget::ChannelParam { channel, .. } => AutomationTarget::ChannelParam { channel, param: index },
                    AutomationTarget::EffectParam { insert, slot, .. } => AutomationTarget::EffectParam { insert, slot, param: index },
                    other => other,
                };
                targets.insert(child.attr("id"), target);
            }
        }
        collect_params(&child, &key, params, targets, base, counter);
    }
}

fn resolved_sample(options: &LmmsImportOptions, saved: &str) -> Option<String> {
    if saved.is_empty() {
        return None;
    }
    let mut rel = saved.to_string();
    for p in ["factorysample:", "factorysamples:"] {
        if let Some(r) = rel.strip_prefix(p) {
            rel = r.to_string();
        }
    }
    for p in ["usersample:", "usersamples:", "userprojects:", "userpresets:"] {
        if let Some(r) = rel.strip_prefix(p) {
            rel = r.to_string();
        }
    }
    let rel = rel.replace('\\', "/");
    if options.files.contains_key(&rel) {
        return Some(rel);
    }
    let name = file_name(&rel);
    options.files.keys().find(|k| file_name(k) == name).cloned()
}

/// The title LMMS shows for an effect: its key's plugin and file for a LADSPA / LV2 effect.
fn effect_title(effect: &Element) -> String {
    let n = effect.attr("name");
    if n == "ladspaeffect" || n == "lv2effect" {
        let mut file = String::new();
        let mut plugin = String::new();
        let mut uri = String::new();
        if let Some(key) = effect.child("key") {
            for a in key.children("attribute") {
                match a.attr("name").as_str() {
                    "file" => file = a.attr("value"),
                    "plugin" => plugin = a.attr("value"),
                    "uri" => uri = a.attr("value"),
                    _ => {}
                }
            }
        }
        for ext in [".so", ".dll"] {
            if let Some(stem) = file.strip_suffix(ext) {
                file = stem.to_string();
            }
        }
        if n == "lv2effect" {
            return format!("LV2 {}", if uri.is_empty() { "effect".to_string() } else { uri });
        }
        let mut title = format!("LADSPA {}", if plugin.is_empty() { "effect".to_string() } else { plugin });
        if !file.is_empty() {
            title.push_str(&format!(" ({file})"));
        }
        return title;
    }
    tag_of(effect)
}

/// The LMMS element tag of an effect (its device element).
fn tag_of(effect: &Element) -> String {
    effect
        .children("")
        .iter()
        .find(|e| !matches!(e.name(), "on" | "enabled"))
        .map(|e| e.name().to_string())
        .unwrap_or_else(|| "effect".into())
}

/// One LADSPA control port: the attribute of that name, or the child's `data`.
fn ladspa_port(controls: Option<&Element>, tag: &str, fallback: f64) -> f64 {
    let Some(c) = controls else { return fallback };
    if c.has_attr(tag) {
        return number(&c.attr(tag), fallback);
    }
    c.child(tag).map(|p| number(&p.attr("data"), fallback)).unwrap_or(fallback)
}

/// The effects of an LMMS `fxchain` as named effects, with their parameter ids as automation targets.
fn chain_effects(chain: &Element, insert: usize, report: &mut FlpImportReport) -> (Vec<EffectInfo>, BTreeMap<String, AutomationTarget>) {
    let mut effects = Vec::new();
    let mut targets = BTreeMap::new();
    for effect in chain.children("effect") {
        let tag = tag_of(&effect);
        let mut p = Params::new();
        let mut t = BTreeMap::new();
        let mut counter = 0;
        collect_params(&effect, "", &mut p, &mut t, AutomationTarget::EffectParam { insert, slot: effects.len(), param: 0 }, &mut counter);
        targets.extend(t);
        let enabled = model(&effect, "on", 1.0) > 0.5;
        let title = effect_title(&effect);
        // Steve Harris's Fast Lookahead Limiter (LADSPA 1913, in LMMS's own bundle): port 0 input gain
        // (dB, ±20), port 1 limit (dB, −20…0), port 2 release (LMMS saves it in ms) → LYNX's Limiter
        // (gain 0…+24 dB, ceiling −12…0 dB, release 10…1000 ms); a cut of the input gain goes on a
        // Utility in front of it.
        if effect.attr("name") == "ladspaeffect" && title.contains("fastLookaheadLimiter") {
            let controls = effect.child("ladspacontrols");
            let gain = ladspa_port(controls.as_ref(), "port00", 0.0);
            let limit = ladspa_port(controls.as_ref(), "port01", 0.0);
            let release_ms = ladspa_port(controls.as_ref(), "port02", 507.0);
            if gain < -1.0e-6 {
                let mut pre = Params::new();
                pre.insert("gain".into(), ParamValue::Float(((gain.max(-24.0) + 24.0) / 48.0).clamp(1.0e-4, 1.0)));
                pre.insert("balance".into(), ParamValue::Float(0.5));
                pre.insert("matrix_ll".into(), ParamValue::Float(0.75));
                pre.insert("matrix_rl".into(), ParamValue::Float(0.5));
                pre.insert("matrix_lr".into(), ParamValue::Float(0.5));
                pre.insert("matrix_rr".into(), ParamValue::Float(0.75));
                effects.push(EffectInfo { name: "Input gain".into(), kind: "utility".into(), enabled, parameters: pre, state: Vec::new() });
            }
            let mut limiter = Params::new();
            limiter.insert("ceiling".into(), ParamValue::Float(((limit + 12.0) / 12.0).clamp(0.0, 1.0)));
            limiter.insert("gain".into(), ParamValue::Float((gain / 24.0).clamp(0.0, 1.0)));
            limiter.insert(
                "release".into(),
                ParamValue::Float((((release_ms.clamp(10.0, 1000.0)) / 10.0).ln() / 100f64.ln()).clamp(0.0, 1.0)),
            );
            effects.push(EffectInfo { name: "Limiter".into(), kind: "limiter".into(), enabled, parameters: limiter, state: Vec::new() });
            if limit < -12.0 || gain > 24.0 || gain < -24.0 {
                report.partial_effect("LADSPA fastLookaheadLimiter (a limit under -12 dB or a gain past 24 dB, cut to LYNX's Limiter range)", 1);
            } else {
                report.converted("LADSPA fastLookaheadLimiter (as LYNX's Limiter)", 1);
            }
            continue;
        }
        effects.push(EffectInfo { name: tag.clone(), kind: kind_name(&tag), enabled, parameters: p, state: Vec::new() });
    }
    (effects, targets)
}

/// Imports an LMMS project into `sink`.
pub fn import_lmms_into<S: ProjectSink>(
    bytes: &[u8],
    options: &LmmsImportOptions,
    sink: &mut S,
    summary: &mut LmmsImportSummary,
) -> Result<FlpImportReport, String> {
    let text = project_xml(bytes)?;
    let mut doc = Document::default();
    doc.parse(text).map_err(|why| format!("a damaged LMMS project ({why})"))?;
    let root = doc.root().ok_or_else(|| "empty LMMS project".to_string())?;
    let root_name = root.name();
    if root_name != "lmms-project" && root_name != "multimedia-project" {
        return Err("not an LMMS project".into());
    }
    let file_type = root.attr("type");
    if !file_type.is_empty() && file_type != "song" {
        return Err(format!("an LMMS {file_type} file, not a project"));
    }
    let song_el = root.child("song").ok_or_else(|| "an LMMS project without a song".to_string())?;
    let version = root.attr("version");
    let v13 = !version.is_empty() && !version.contains('.');
    let file_version = if v13 { number(&version, 0.0) as i32 } else { 0 };
    summary.creator_version = root.attr("creatorversion");
    summary.file_version = file_version;

    let mut report = FlpImportReport::default();
    let head = root.child("head");
    let (bpm, numerator, denominator) = match &head {
        Some(h) => (
            model(h, "bpm", 140.0).clamp(10.0, 522.0),
            model(h, "timesig_numerator", 4.0).clamp(1.0, 32.0) as i32,
            model(h, "timesig_denominator", 4.0) as i32,
        ),
        None => (140.0, 4, 4),
    };
    sink.set_info(SongInfo { bpm, numerator, denominator: if matches!(denominator, 2 | 4 | 8 | 16) { denominator } else { 4 }, ..Default::default() });
    if let Some(notes) = song_el.child("projectnotes") {
        let plain = plain_text(&notes.text());
        if !plain.is_empty() && plain != "Put down your project notes here." {
            let mut info = SongInfo::default();
            info.comments = plain;
            // The sink's set_info replaces the info, so keep the head's values.
            let mut current = SongInfo { bpm, numerator, denominator, ..Default::default() };
            current.comments = info.comments;
            sink.set_info(current);
        }
    }

    let mut targets: BTreeMap<String, AutomationTarget> = BTreeMap::new();
    // The head's tempo is automatable like any model: its automation becomes a tempo lane.
    if let Some(id) = head.as_ref().and_then(|h| model_id(h, "bpm")) {
        targets.insert(id, AutomationTarget::Tempo);
    }

    // The FX mixer.
    let mixer = song_el.child("mixer").or_else(|| song_el.child("fxmixer"));
    let mut channels: Vec<Element> = Vec::new();
    if let Some(m) = &mixer {
        channels = m.children(if v13 { "mixerchannel" } else { "fxchannel" });
        if channels.is_empty() {
            channels = m.children(if v13 { "fxchannel" } else { "mixerchannel" });
        }
    }
    let mut by_num: BTreeMap<i32, Element> = BTreeMap::new();
    for c in &channels {
        by_num.insert(num_attr(c, "num", 0.0) as i32, *c);
    }
    let master_percent = head.as_ref().map(|h| model(h, "mastervol", 100.0)).unwrap_or(100.0);
    let highest = by_num.keys().copied().max().unwrap_or(0).max(0);
    for num in 0..=highest {
        let (name, volume, pan, muted, sends, effects) = match by_num.get(&num) {
            Some(c) => {
                let name = if c.attr("name").is_empty() { format!("Insert {num}") } else { c.attr("name") };
                let mut targets_here = BTreeMap::new();
                let mut params = Params::new();
                let mut counter = 0;
                collect_params(c, "", &mut params, &mut targets_here, AutomationTarget::MixerVolume { insert: num as usize }, &mut counter);
                for (id, t) in targets_here {
                    targets.entry(id).or_insert(t);
                }
                let (effects, effect_targets) = c
                    .child("fxchain")
                    .map(|chain| chain_effects(&chain, num as usize, &mut report))
                    .unwrap_or_default();
                for (id, target) in effect_targets {
                    targets.entry(id).or_insert(target);
                }
                let sends: Vec<(usize, f32)> = c
                    .children("send")
                    .iter()
                    .map(|s| (num_attr(s, "channel", 0.0) as usize, model(s, "amount", 1.0) as f32))
                    .collect();
                let volume = model(c, "volume", 1.0).clamp(0.0, 1.0) as f32 * if num == 0 { master_percent as f32 / 100.0 } else { 1.0 };
                (name, volume.clamp(0.0, 1.0), 0.0f32, model(c, "muted", 0.0) > 0.5, sends, effects)
            }
            None => (format!("Insert {num}"), if num == 0 { master_percent as f32 / 100.0 } else { 1.0 }, 0.0, false, Vec::new(), Vec::new()),
        };
        sink.set_mixer_insert(MixerInsertInfo { index: num as usize, name, volume, pan, muted, routes: sends, effects, ..Default::default() });
    }
    summary.inserts = highest as i32;
    // A sample track's own effect chain gets an insert after the mixer's.
    let mut next_insert = highest as usize + 1;

    // Song-Editor tracks.
    let container = song_el.child("trackcontainer");
    let tracks: Vec<Element> = container.map(|c| c.children("track")).unwrap_or_default();
    summary.tracks = tracks.len() as i32;

    // Beat/Bassline content, read before the main tracks.
    let mut bb_patterns: Vec<Option<usize>> = Vec::new();
    let mut bb_names: Vec<String> = Vec::new();
    for t in &tracks {
        if num_attr(t, "type", 0.0) as i32 == 1 {
            let name = if t.attr("name").is_empty() { format!("Beat/Bassline {}", bb_names.len()) } else { t.attr("name") };
            bb_names.push(name);
        }
    }
    for (bb_index, t) in tracks.iter().filter(|t| num_attr(t, "type", 0.0) as i32 == 1).enumerate() {
        let bb_container = t.child("bbtrack").and_then(|b| b.child("trackcontainer")).or_else(|| t.child("patterntrack").and_then(|b| b.child("trackcontainer")));
        let Some(bb_container) = bb_container else {
            bb_patterns.resize(bb_names.len(), None);
            continue;
        };
        let mut notes: Vec<NoteInfo> = Vec::new();
        let mut length = 4 * 48 * numerator as i64;
        let mut channel = 0usize;
        for inner in bb_container.children("track") {
            if num_attr(&inner, "type", 0.0) as i32 != 0 {
                continue;
            }
            let Some(it) = inner.child("instrumenttrack") else { continue };
            let track_notes = add_instrument_track(sink, &mut report, &inner, &it, &mut targets, highest as usize, options, bpm);
            channel = track_notes.channel;
            let mut clips = inner.children("pattern");
            if clips.is_empty() {
                clips = inner.children("midiclip");
            }
            if let Some(clip) = clips.first() {
                length = length.max(ticks(num_attr(clip, "len", 0.0)));
                notes.extend(notes_of(clip, channel, length, 57, track_notes.stack_octaves, track_notes.key_shift));
            }
        }
        bb_patterns.push(if notes.is_empty() {
            None
        } else {
            let mut p = PatternInfo { name: bb_names[bb_index].clone(), length_ticks: length, notes, ..Default::default() };
            p.sort_notes();
            Some(sink.add_pattern(p))
        });
    }

    for (row, t) in tracks.iter().enumerate() {
        let kind = num_attr(t, "type", 0.0) as i32;
        let name = t.attr("name");
        let muted = model(t, "muted", 0.0) > 0.5;
        let track_kind = match kind {
            2 => TrackKind::Audio,
            5 | 6 => TrackKind::Generic,
            _ => TrackKind::Instrument,
        };
        sink.add_track(TrackInfo { name: name.clone(), audio: kind == 2, muted, kind: track_kind, arrangement: 0 });
        match kind {
            0 => {
                if let Some(it) = t.child("instrumenttrack") {
                    summary.instrument_tracks += 1;
                    let track_notes = add_instrument_track(sink, &mut report, t, &it, &mut targets, highest as usize, options, bpm);
                    let channel = track_notes.channel;
                    for clip in t.children("pattern").iter().chain(t.children("midiclip").iter()) {
                        let pos = num_attr(clip, "pos", 0.0);
                        if pos < 0.0 {
                            continue;
                        }
                        let mut len = num_attr(clip, "len", 0.0);
                        if len <= 0.0 {
                            len = (48 * 4 * numerator) as f64;
                        }
                        let length = ticks(len);
                        let notes = notes_of(clip, channel, length, 57, track_notes.stack_octaves, track_notes.key_shift);
                        if notes.is_empty() && clip.children("note").is_empty() && model(clip, "muted", 0.0) < 0.5 {
                            continue;
                        }
                        let mut p = PatternInfo {
                            name: if clip.attr("name").is_empty() { name.clone() } else { clip.attr("name") },
                            length_ticks: length,
                            notes,
                            ..Default::default()
                        };
                        p.sort_notes();
                        let pattern = sink.add_pattern(p);
                        sink.add_clip(ClipInfo {
                            kind: ClipKind::Pattern,
                            track: row,
                            pattern: Some(pattern),
                            start: ticks(pos),
                            length,
                            muted: model(clip, "muted", 0.0) > 0.5,
                            ..Default::default()
                        });
                        summary.clips += 1;
                    }
                }
            }
            1 => {
                summary.pattern_tracks += 1;
                for clip in t.children("bbtco").iter().chain(t.children("patternclip").iter()) {
                    let pos = num_attr(clip, "pos", 0.0);
                    let len = ticks(num_attr(clip, "len", 0.0).max(0.0));
                    if pos < 0.0 || len <= 0 {
                        continue;
                    }
                    let bb = num_attr(clip, "prog", 0.0) as usize;
                    let Some(Some(pattern)) = bb_patterns.get(bb).copied() else { continue };
                    let pattern_length = pattern_length(sink, pattern);
                    let mut at = 0;
                    while at < len {
                        sink.add_clip(ClipInfo {
                            kind: ClipKind::Pattern,
                            track: row,
                            pattern: Some(pattern),
                            start: ticks(pos) + at,
                            length: pattern_length.min(len - at),
                            ..Default::default()
                        });
                        at += pattern_length.max(1);
                        summary.clips += 1;
                    }
                }
            }
            2 => {
                summary.sample_tracks += 1;
                let st = t.child("sampletrack");
                let mix_attr = if st.as_ref().is_some_and(|s| s.has_attr("mixch") || s.child("mixch").is_some()) { "mixch" } else { "fxch" };
                let mut mix = st.as_ref().map(|s| model(s, mix_attr, 0.0) as i32).unwrap_or(0);
                if mix < 0 || mix > highest {
                    mix = 0;
                }
                // The track's level and pan go on its audio clip channels (one per file). The C++ keeps the
                // channel at the audio clip unity and the track's gain on the Levels adjustment; the boundary
                // has no levels field, so the gain is the channel's volume, as for its instruments.
                let gain = st.as_ref().map(|s| model(s, "vol", 100.0).max(0.0) / 100.0).unwrap_or(1.0) as f32;
                let pan = st.as_ref().map(|s| (model(s, "pan", 0.0) / 100.0).clamp(-1.0, 1.0) as f32).unwrap_or(0.0);
                // Effects on the track get an insert of their own, in front of its mixer channel.
                let mut insert = mix.max(0) as usize;
                if let Some(chain) = st.as_ref().and_then(|s| s.child("fxchain")) {
                    if model(&chain, "enabled", 1.0) > 0.5 && !chain.children("effect").is_empty() && next_insert < 501 {
                        insert = next_insert;
                        next_insert += 1;
                        let (effects, _) = chain_effects(&chain, insert, &mut report);
                        let mut routes = Vec::new();
                        if mix > 0 {
                            routes.push((mix as usize, 1.0));
                        }
                        // shortcut: the C++ takes the insert off the Master when it sends to `mix`; the
                        // boundary's output field is not documented, so only the send route is kept.
                        sink.set_mixer_insert(MixerInsertInfo { index: insert, name: name.clone(), routes, effects, ..Default::default() });
                        summary.inserts = summary.inserts.max(insert as i32);
                    }
                }
                let mut audio_channels: BTreeMap<String, usize> = BTreeMap::new();
                for clip in t.children("sampletco").iter().chain(t.children("sampleclip").iter()) {
                    let pos = num_attr(clip, "pos", 0.0);
                    let len = ticks(num_attr(clip, "len", 0.0).max(0.0));
                    if pos < 0.0 || len <= 0 {
                        continue;
                    }
                    let src = clip.attr("src");
                    if src.is_empty() {
                        report.not_reproduced("Sample clip with its audio stored in the project (left out)", 1);
                        continue;
                    }
                    let resolved = resolved_sample(options, &src);
                    if resolved.is_none() {
                        report.missing_samples += 1;
                    }
                    let rel = resolved.unwrap_or_else(|| src.clone());
                    let path = format!("{}/{}", options.folder.trim_end_matches('/'), rel);
                    let key = format!("{src}|{insert}|{row}");
                    let channel = *audio_channels.entry(key).or_insert_with(|| {
                        let sample = sink.add_sample(SampleInfo {
                            name: file_name(&src).to_string(),
                            path: Some(path.clone()),
                            data: options.files.get(&rel).cloned(),
                            ..Default::default()
                        });
                        let instrument = sink.add_instrument(InstrumentInfo {
                            name: file_name(&src).to_string(),
                            kind: "sampler".into(),
                            zones: vec![ZoneInfo { sample, ..Default::default() }],
                            ..Default::default()
                        });
                        let stem = file_name(&src).rsplit_once('.').map(|(s, _)| s.to_string()).unwrap_or_else(|| file_name(&src).to_string());
                        sink.add_channel(ChannelInfo {
                            name: stem,
                            instrument: Some(instrument),
                            sample_path: path.clone(),
                            mixer_track: insert as i32,
                            muted,
                            volume: gain,
                            pan,
                            kind: "audio_clip".into(),
                            ..Default::default()
                        })
                    });
                    let mut start = ticks(pos);
                    let mut length = len;
                    let mut offset = 0i64;
                    // 1.3's "off": the clip's start in the sample (ticks, ≤ 0 = the sample began before the clip).
                    let off = num_attr(clip, "off", 0.0);
                    if off < 0.0 {
                        offset = ticks(-off);
                    } else if off > 0.0 {
                        start += ticks(off);
                        length = (length - ticks(off)).max(0);
                    }
                    if length <= 0 {
                        continue;
                    }
                    sink.add_clip(ClipInfo {
                        kind: ClipKind::Audio,
                        track: row,
                        channel: Some(channel),
                        start,
                        length,
                        offset,
                        muted: model(clip, "muted", 0.0) > 0.5,
                        reversed: model(clip, "reversed", 0.0) > 0.5,
                        ..Default::default()
                    });
                    summary.clips += 1;
                }
            }
            5 | 6 => {
                summary.automation_tracks += 1;
                for clip in t.children("automationpattern").iter().chain(t.children("automationclip").iter()) {
                    let pos = num_attr(clip, "pos", 0.0).max(0.0);
                    let prog = num_attr(clip, "prog", 0.0) as i32;
                    let objects: Vec<String> = clip.children("object").iter().map(|o| o.attr("id")).collect();
                    if objects.is_empty() {
                        continue;
                    }
                    // (t, in, out): LMMS ramps from `out` of one point to `in` of the next.
                    let mut raw: Vec<(f64, f64, f64)> = clip
                        .children("time")
                        .iter()
                        .map(|p| {
                            let value = num_attr(p, "value", 0.0);
                            (num_attr(p, "pos", 0.0).max(0.0), value, num_attr(p, "outValue", value))
                        })
                        .collect();
                    raw.sort_by(|a, b| a.0.partial_cmp(&b.0).unwrap_or(std::cmp::Ordering::Equal));
                    if raw.is_empty() {
                        continue;
                    }
                    let muted = num_attr(clip, "mute", 0.0) > 0.5 || num_attr(clip, "muted", 0.0) > 0.5;
                    for id in &objects {
                        let Some(&target) = targets.get(id) else {
                            report.not_reproduced("Automation of a control LYNX could not find", 1);
                            continue;
                        };
                        let channel = match target {
                            AutomationTarget::ChannelParam { channel, .. } => channel,
                            _ => 0,
                        };
                        // A tempo point's value is LYNX's 0..1 tempo (10..522 BPM), as FL's tempo automation.
                        let map = |v: f64| match target {
                            AutomationTarget::Tempo => (((v.clamp(10.0, 522.0) - 10.0) / 512.0) as f32).clamp(0.0, 1.0),
                            _ => v as f32,
                        };
                        let mut points: Vec<(i64, f32)> = Vec::with_capacity(raw.len() * 2);
                        for (t, value, out) in &raw {
                            points.push((ticks(pos + t), map(*value)));
                            if (out - value).abs() > 1.0e-9 {
                                points.push((ticks(pos + t), map(*out)));
                            }
                        }
                        sink.add_automation(AutomationLane {
                            channel,
                            name: if clip.attr("name").is_empty() { "Automation".into() } else { clip.attr("name") },
                            target,
                            muted,
                            points,
                        });
                        if prog == 2 {
                            report.approximated("Automation clips with cubic progression (LYNX's Smooth curve)", 1);
                        }
                        summary.automations += 1;
                    }
                }
            }
            _ => {
                report.not_reproduced("LMMS track of an unknown kind", 1);
            }
        }
    }

    // Timeline loop.
    if let Some(tl) = song_el.child("timeline") {
        if num_attr(&tl, "lpstate", 0.0) > 0.5 {
            let a = ticks(num_attr(&tl, "lp0pos", 0.0));
            let b = ticks(num_attr(&tl, "lp1pos", 0.0));
            if b > a {
                sink.add_section(crate::model::SectionInfo { start: a, length: b - a, name: "Loop".into() });
            }
        }
    }
    summary.channels = 0;
    Ok(report)
}

fn pattern_length<S: ProjectSink>(_sink: &S, pattern: usize) -> i64 {
    // The pattern lengths are kept by the sink's own patterns; callers pass lengths when they know them.
    let _ = pattern;
    4 * 48 * TICK_SCALE
}

/// LMMS's envelope knob law (`lmms::envelopeSeconds`): 5·|k|·k seconds.
fn envelope_seconds(knob: f64) -> f64 {
    5.0 * knob.abs() * knob
}

/// LMMS's track shaping (the `eldata` volume / cutoff envelopes and filter) as the model's envelope
/// and named filter parameters. The sustain level is squared, as LMMS plays it.
fn shaping(it: &Element, bpm: f64, params: &mut Params) -> Option<EnvelopeInfo> {
    let el = it.child("eldata")?;
    let seconds_to_ticks = |s: f64| (s.max(0.0) * bpm / 60.0 * 960.0).round() as i32;
    let sustain_of = |e: &Element| {
        if e.has_attr("sustain") || e.child("sustain").is_some() {
            model(e, "sustain", 0.5)
        } else {
            1.0 - model(e, "sus", 0.5) // before 0.4 the sustain knob was reversed
        }
    };
    let env_of = |e: &Element, square_sustain: bool| -> EnvelopeInfo {
        let sus = sustain_of(e);
        let level = if square_sustain { sus * sus } else { sus };
        let t = |n: &str, d: f64| seconds_to_ticks(envelope_seconds(model(e, n, d)));
        let pdel = t("pdel", 0.0);
        let att = t("att", 0.0);
        let hold = t("hold", 0.5);
        let dec = seconds_to_ticks(envelope_seconds(model(e, "dec", 0.5) * (1.0 - sus)));
        let rel = t("rel", 0.1);
        let sustain = (level.clamp(0.0, 1.0) * 64.0).round() as i32;
        EnvelopeInfo {
            points: vec![(0, 0), (pdel, 0), (pdel + att, 64), (pdel + att + hold, 64), (pdel + att + hold + dec, sustain), (pdel + att + hold + dec + rel, 0)],
            sustain,
            loop_start: -1,
            loop_end: -1,
            enabled: true,
        }
    };
    let mut volume_envelope = None;
    if let Some(v) = el.child("elvol") {
        if (model(&v, "amt", 0.0) * 1000.0).floor() != 0.0 {
            volume_envelope = Some(env_of(&v, true));
        }
        if model(&v, "lamt", 0.0).abs() > 1e-6 {
            params.insert("envelope_lfo_amount".into(), ParamValue::Float(model(&v, "lamt", 0.0)));
        }
    }
    if model(&el, "fwet", 0.0) > 0.5 {
        // LMMS's filter types to FL's channel filter (1 low-pass, 2 band-pass, 3 high-pass, 4 band-stop).
        let ftype = model(&el, "ftype", 0.0) as i32;
        let mapped = match ftype {
            0 | 6 | 7 | 8 | 11 | 15 | 16 | 21 => 1,
            2 | 3 | 9 | 12 | 17 => 2,
            1 | 10 | 13 | 18 => 3,
            4 | 19 => 4,
            _ => 0,
        };
        if mapped > 0 {
            let fcut = model(&el, "fcut", 14000.0);
            params.insert("filter_type".into(), ParamValue::Float(mapped as f64));
            params.insert("filter_frequency".into(), ParamValue::Float(fcut));
            params.insert("filter_resonance".into(), ParamValue::Float(model(&el, "fres", 0.5)));
            if let Some(c) = el.child("elcut") {
                if model(&c, "amt", 0.0).abs() > 1e-6 {
                    let amt = model(&c, "amt", 0.0);
                    let peak = (fcut + 6000.0 * amt * amt.abs()).clamp(20.0, 20000.0);
                    params.insert("filter_envelope_amount".into(), ParamValue::Float((peak / fcut.clamp(20.0, 20000.0)).log2()));
                    let env = env_of(&c, false);
                    params.insert(
                        "filter_envelope".into(),
                        ParamValue::Text(env.points.iter().map(|(t, v)| format!("{t}:{v}")).collect::<Vec<_>>().join(",")),
                    );
                }
            }
        }
    }
    volume_envelope
}

/// The most-used raw LMMS key under `track`'s clips (for Kicker's "from note" frequencies).
fn most_used_key(track: &Element) -> Option<i32> {
    fn walk(e: &Element, counts: &mut BTreeMap<i32, i32>) {
        if e.name() == "note" && e.has_attr("key") {
            *counts.entry(num_attr(e, "key", 57.0) as i32).or_insert(0) += 1;
        }
        for c in e.children("") {
            walk(&c, counts);
        }
    }
    let mut counts = BTreeMap::new();
    walk(track, &mut counts);
    counts.into_iter().max_by_key(|(_, n)| *n).map(|(k, _)| k)
}

/// What `add_instrument_track` hands the note reader: the channel and the track's note rules.
struct InstrumentTrackNotes {
    channel: usize,
    stack_octaves: i32,
    key_shift: i32,
}

fn add_instrument_track<S: ProjectSink>(
    sink: &mut S,
    report: &mut FlpImportReport,
    track: &Element,
    it: &Element,
    targets: &mut BTreeMap<String, AutomationTarget>,
    _highest_insert: usize,
    options: &LmmsImportOptions,
    bpm: f64,
) -> InstrumentTrackNotes {
    let name = if track.attr("name").is_empty() { "Instrument".to_string() } else { track.attr("name") };
    let mix = model(it, if it.has_attr("mixch") || it.child("mixch").is_some() { "mixch" } else { "fxch" }, 0.0) as i32;
    let mut params: Params = Params::new();
    let mut local_targets: BTreeMap<String, AutomationTarget> = BTreeMap::new();
    let mut counter = 0u32;
    let mut device_kind: String;
    let mut zones: Vec<ZoneInfo> = Vec::new();
    let mut sample_path = String::new();
    let mut volume_envelope = shaping(it, bpm, &mut params);
    if let Some(instrument) = it.child("instrument") {
        let device = instrument.children("").first().cloned();
        device_kind = device.as_ref().map(|d| kind_name(d.name())).unwrap_or_else(|| "synth".into());
        if let Some(d) = &device {
            for (an, av) in d.attributes() {
                if an == "id" || an == "value" {
                    continue;
                }
                params.insert(an, av.parse::<f64>().map(ParamValue::Float).unwrap_or(ParamValue::Text(av)));
            }
            collect_params(d, "", &mut params, &mut local_targets, AutomationTarget::ChannelParam { channel: 0, param: 0 }, &mut counter);
            params.insert("lmms_device".into(), ParamValue::Text(d.name().to_string()));
            let tag = d.name().to_ascii_lowercase();
            // The device conversions the boundary can express (the C++ builds engine state for the rest).
            match tag.as_str() {
                "tripleoscillator" | "tripleosc" => {
                    device_kind = "3x_osc".into();
                    let osc = |names: &[String]| -> f64 {
                        names.iter().find_map(|n| d.has_attr(n).then(|| number(&d.attr(n), 0.0))).unwrap_or(0.0)
                    };
                    const SHAPES: [i32; 8] = [0, 1, 3, 2, 3, 4, 5, 6];
                    let letters = ["a", "b", "c"];
                    for k in 0..3 {
                        let vol = osc(&[format!("vol{k}"), format!("osc{}_vol", k + 1)]);
                        let wave = osc(&[format!("wavetype{k}"), format!("osc{}_wave", k + 1)]).clamp(0.0, 7.0) as usize;
                        let pre = format!("oscillator_{}", letters[k]);
                        params.insert(format!("{pre}_volume"), ParamValue::Float(vol / 100.0));
                        params.insert(format!("{pre}_waveform").clone(), ParamValue::Float(SHAPES[wave] as f64));
                        params.insert(format!("{pre}_waveform_raw"), ParamValue::Float(wave as f64));
                        params.insert(format!("{pre}_coarse"), ParamValue::Float(osc(&[format!("coarse{k}")]).round()));
                        params.insert(format!("{pre}_fine_left"), ParamValue::Float(osc(&[format!("finel{k}")]).round()));
                        params.insert(format!("{pre}_fine_right"), ParamValue::Float(osc(&[format!("finer{k}")]).round()));
                        params.insert(format!("{pre}_pan"), ParamValue::Float(osc(&[format!("pan{k}")]) / 100.0));
                        params.insert(format!("{pre}_stereo_phase"), ParamValue::Float(osc(&[format!("stphdetun{k}")])));
                        if wave == 7 && sample_path.is_empty() {
                            if let Some(p) = resolved_sample(options, &d.attr(&format!("userwavefile{k}"))) {
                                sample_path = p;
                            }
                        }
                    }
                    params.insert("modulation_algorithm_1".into(), ParamValue::Float(osc(&["modalgo1".into()])));
                    params.insert("modulation_algorithm_2".into(), ParamValue::Float(osc(&["modalgo2".into()])));
                }
                "audiofileprocessor" => {
                    device_kind = "sampler".into();
                    let src = d.attr("src");
                    if src.to_ascii_lowercase().ends_with(".ds") {
                        report.not_reproduced("LMMS AudioFileProcessor DrumSynth (.ds) patch (not rendered)", 1);
                    } else if !src.is_empty() {
                        let resolved = resolved_sample(options, &src);
                        let path = resolved.clone().unwrap_or_else(|| src.clone());
                        let sample = sink.add_sample(SampleInfo {
                            name: file_name(&src).to_string(),
                            path: Some(path.clone()),
                            data: resolved.as_ref().and_then(|p| options.files.get(p).cloned()),
                            ..Default::default()
                        });
                        // AFP plays at its own pitch on the track's base note: the sampler root is 9 semitones down.
                        zones.push(ZoneInfo { sample, tune: -900.0, ..Default::default() });
                        sample_path = path;
                        let amp = model(d, "amp", 100.0).max(0.0) / 100.0;
                        if amp > 0.0 {
                            params.insert("gain_db".into(), ParamValue::Float((20.0 * amp.log10()).clamp(-24.0, 24.0)));
                        }
                        if model(d, "looped", 0.0) > 0.0 {
                            report.not_reproduced("LMMS AudioFileProcessor loop (the sample's length is not known)", 1);
                        }
                        if model(d, "stutter", 0.0) > 0.5 {
                            report.not_reproduced("LMMS AudioFileProcessor: continue the sample across notes (stutter)", 1);
                        }
                    }
                }
                "kicker" => {
                    device_kind = "kick".into();
                    let base = model(it, "basenote", 57.0);
                    let note_hz = most_used_key(track).map(|k| 440.0 * 2f64.powf((k as f64 - base) / 12.0)).unwrap_or(440.0);
                    let start = if model(d, "startnote", 0.0) > 0.5 { note_hz } else { model(d, "startfreq", 150.0) };
                    let end = if model(d, "endnote", 0.0) > 0.5 { note_hz } else { model(d, "endfreq", 40.0) };
                    let decay = model(d, "decay", 440.0);
                    let env = model(d, "env", 0.163).max(0.01);
                    let slope = model(d, "slope", 0.06).max(0.001);
                    // LMMS's sweep/level fall 20 dB at decay·0.9^(1/slope|env); LYNX's Kick falls 60 dB in its decay.
                    let sweep20 = decay * 0.9f64.powf(1.0 / slope);
                    let amp20 = decay * 0.9f64.powf(1.0 / env);
                    params.insert("max_freq".into(), ParamValue::Float(start.max(end)));
                    params.insert("min_freq".into(), ParamValue::Float(start.min(end)));
                    params.insert("pitch_decay".into(), ParamValue::Float((3.0 * sweep20).clamp(1.0, 5000.0)));
                    params.insert("amp_decay".into(), ParamValue::Float((3.0 * amp20).min(decay).clamp(5.0, 5000.0)));
                    params.insert("level".into(), ParamValue::Float(70.0));
                    if model(d, "dist", 0.8) > 1.0 || model(d, "distend", 0.8) > 1.0 || model(d, "noise", 0.0) > 0.0 || model(d, "click", 0.4) > 0.0 {
                        report.approximated("LMMS Kicker: distortion, noise and click (LYNX's Kick: a clean sweep)", 1);
                    }
                }
                "sf2player" => {
                    device_kind = "soundfont".into();
                    if let Some(p) = resolved_sample(options, &d.attr("src")) {
                        sample_path = p;
                    }
                }
                "vestige" => {
                    let plugin = d.attr("plugin");
                    if !plugin.is_empty() {
                        let stem = file_name(&plugin).rsplit('.').last().unwrap_or(&plugin).to_string();
                        let stem = if plugin.contains('.') { file_name(&plugin).rsplit_once('.').map(|(s, _)| s.to_string()).unwrap_or(stem) } else { stem };
                        device_kind = kind_name(&stem);
                        params.insert("plugin_name".into(), ParamValue::Text(stem));
                    }
                }
                "zynaddsubfx" => {
                    device_kind = "sampler".into();
                    report.not_reproduced("LMMS ZynAddSubFX (no equivalent: an empty Sampler)", 1);
                }
                _ => {}
            }
        }
    } else {
        device_kind = "synth".into();
    }
    // 3x Osc sounds key k an octave above MIDI's k (its C5 = MIDI 60 plays 523 Hz): shift the notes down.
    let key_shift = if device_kind == "3x_osc" { -12 } else { 0 };
    let _ = &mut volume_envelope;
    // The arpeggiator: direction (up, down, up and down, down and up, random), range in octaves, step time
    // (ms at the song's tempo) and gate. The boundary's ChannelInfo has no arp field (the C++
    // ChannelDef::arp), so the settings are named instrument parameters for the engine's channel adapter.
    if let Some(arp) = it.child("arpeggiator") {
        if model(&arp, "arp-enabled", 0.0) > 0.5 {
            const DIRECTIONS: [i32; 5] = [1, 2, 3, 3, 4];
            let dir = (model(&arp, "arpdir", 0.0) as i32).clamp(0, 4);
            let range = model(&arp, "arprange", 1.0) as i32;
            params.insert("arp_direction".into(), ParamValue::Float(DIRECTIONS[dir as usize] as f64));
            params.insert("arp_range".into(), ParamValue::Float(range.clamp(1, 4) as f64));
            params.insert("arp_step_beats".into(), ParamValue::Float((model(&arp, "arptime", 200.0) / 1000.0 * bpm / 60.0).clamp(1.0 / 192.0, 4.0)));
            params.insert("arp_gate".into(), ParamValue::Float((model(&arp, "arpgate", 100.0) / 100.0).clamp(0.05, 128.0 / 48.0)));
            report.converted("LMMS arpeggiator (the channel's arpeggiator)", 1);
            if dir == 3 || range > 4 || model(&arp, "arp", 0.0) as i32 != 0 || model(&arp, "arpmode", 0.0) as i32 != 0 || model(&arp, "syncmode", 0.0) > 0.5 {
                report.approximated("LMMS arpeggiator: down-and-up, a range past 4 octaves, a chord, free / sync mode or tempo-synced time", 1);
            }
        }
    }
    // Chord stacking: LMMS's "octave" chord repeats each note on the octaves above.
    let mut stack_octaves = 1;
    if let Some(chord) = it.child("chordcreator") {
        if model(&chord, "chord-enabled", 0.0) > 0.5 {
            if model(&chord, "chord", 0.0) as i32 == 0 {
                stack_octaves = (model(&chord, "chordrange", 1.0) as i32).clamp(1, 9);
            } else {
                report.not_reproduced("LMMS chord stacking with a chord (only its octave stacking is converted)", 1);
            }
        }
    }
    let volume = model(it, "vol", 100.0).max(0.0) / 100.0;
    let pan = (model(it, "pan", 0.0) / 100.0).clamp(-1.0, 1.0) as f32;
    let instrument = sink.add_instrument(InstrumentInfo {
        name: name.clone(),
        kind: device_kind.clone(),
        zones,
        parameters: params,
        volume_envelope: volume_envelope.take(),
        ..Default::default()
    });
    let channel = sink.add_channel(ChannelInfo {
        name: name.clone(),
        instrument: Some(instrument),
        sample_path,
        mixer_track: mix,
        volume: volume as f32,
        pan,
        kind: "instrument".into(),
        ..Default::default()
    });
    for (id, target) in local_targets {
        let fixed = match target {
            AutomationTarget::ChannelParam { param, .. } => AutomationTarget::ChannelParam { channel, param },
            other => other,
        };
        targets.insert(id, fixed);
    }
    if let Some(id) = model_id(it, "vol") {
        targets.insert(id, AutomationTarget::MixerVolume { insert: mix.max(0) as usize });
    }
    if let Some(id) = model_id(it, "pan") {
        targets.insert(id, AutomationTarget::MixerPan { insert: mix.max(0) as usize });
    }
    // The channel's own mixer insert carries its level.
    sink.set_mixer(crate::model::MixerValue { channel: mix.max(0) as usize, volume: volume as f32, pan });
    report.converted(&device_kind, 1);
    InstrumentTrackNotes { channel, stack_octaves, key_shift }
}

fn notes_of(clip: &Element, channel: usize, clip_len: i64, base_note: i32, stack_octaves: i32, key_shift: i32) -> Vec<NoteInfo> {
    let mut out = Vec::new();
    for n in clip.children("note") {
        let start = ticks(num_attr(&n, "pos", 0.0).max(0.0));
        if clip_len > 0 && start >= clip_len {
            continue;
        }
        let len = num_attr(&n, "len", 48.0);
        let step = len <= 0.0 || n.attr("type") == "1";
        let length = if step { 240 } else { ticks(len).max(1) };
        let key = (num_attr(&n, "key", 57.0) as i32 - base_note + 69 + key_shift).clamp(0, 127);
        let note = NoteInfo {
            start,
            length,
            key,
            // FL's velocity law: (11^(1.28·v) − 1)/10 = the LMMS percentage gain
            velocity: {
                let g = num_attr(&n, "vol", 100.0).max(0.0) / 100.0;
                if g <= 0.0 { 0.0 } else { ((10.0 * g + 1.0).ln() / (1.28 * 11f64.ln())).clamp(0.0, 1.0) as f32 }
            },
            pan: (num_attr(&n, "pan", 0.0) as f32 / 100.0).clamp(-1.0, 1.0),
            channel,
            ..Default::default()
        };
        out.push(note.clone());
        // LMMS's octave chord stacking: the same note on the octaves above, up to its range.
        for o in 1..stack_octaves.max(1) {
            if note.key + 12 * o > 127 {
                break;
            }
            let mut up = note.clone();
            up.key += 12 * o;
            out.push(up);
        }
    }
    out
}

/// Imports an LMMS project into a fresh `MemoryProject`.
pub fn import_lmms(bytes: &[u8], options: &LmmsImportOptions) -> Result<(MemoryProject, FlpImportReport, LmmsImportSummary), String> {
    let mut out = MemoryProject::new();
    let mut summary = LmmsImportSummary::default();
    let report = import_lmms_into(bytes, options, &mut out, &mut summary)?;
    summary.patterns = out.patterns.len() as i32;
    summary.notes = out.patterns.iter().map(|p| p.notes.len() as i32).sum();
    summary.channels = out.channels.len() as i32;
    Ok((out, report, summary))
}

#[cfg(test)]
mod tests {
    use super::*;

    const MMP: &str = r#"<?xml version="1.0"?>
<!DOCTYPE lmms-project>
<lmms-project version="1.2.2" type="song" creatorversion="LMMS 1.2.2">
 <head bpm="140" timesig_numerator="4" timesig_denominator="4" mastervol="80" masterpitch="0"/>
 <song>
  <trackcontainer>
   <track type="0" name="Lead">
    <instrumenttrack vol="70" pan="-25" fxch="1">
     <instrument><tripleosc osc1_vol="100" osc1_wave="2"><osc2_vol value="50" id="m1"/></tripleosc></instrument>
    </instrumenttrack>
    <pattern pos="0" len="192" name="P1">
     <note pos="0" len="24" key="57" vol="80" pan="10"/>
     <note pos="48" len="0" key="60" vol="100" pan="0" type="1"/>
    </pattern>
   </track>
   <track type="2" name="Audio">
    <sampletrack vol="90" pan="10" fxch="1"/>
    <sampletco pos="0" len="96" src="snare.wav"/>
   </track>
   <track type="5" name="Auto">
    <automationpattern pos="0" len="192" prog="1">
     <time pos="0" value="0"/>
     <time pos="96" value="1"/>
     <object id="m1"/>
    </automationpattern>
   </track>
  </trackcontainer>
  <mixer>
   <fxchannel num="0" name="Master" volume="0.9" muted="0"/>
   <fxchannel num="1" name="Insert 1" volume="0.5" muted="1">
    <fxchain><effect><on value="0"/><eq><band0 value="0.5" id="e1"/></eq></effect></fxchain>
    <send channel="0" amount="0.25"/>
   </fxchannel>
  </mixer>
  <projectnotes>Hello &lt;b&gt;world&lt;/b&gt;</projectnotes>
  <timeline lpstate="1" lp0pos="0" lp1pos="192"/>
 </song>
</lmms-project>"#;

    fn options() -> LmmsImportOptions {
        let mut o = LmmsImportOptions { folder: "/m".into(), ..Default::default() };
        o.files.insert("snare.wav".into(), vec![1, 2, 3]);
        o
    }

    #[test]
    fn imports_tracks_patterns_samples_automation_and_mixer() {
        let (song, _report, summary) = import_lmms(MMP.as_bytes(), &options()).unwrap();
        assert_eq!(song.info.bpm, 140.0);
        assert_eq!(song.info.comments, "Hello world");
        assert_eq!(song.tracks.len(), 3);
        assert_eq!(song.channels.len(), 2);
        assert_eq!(song.instruments[0].kind, "3x_osc");
        assert_eq!(song.instruments[0].parameters["osc1_vol"], ParamValue::Float(100.0));
        assert_eq!(song.instruments[0].parameters["osc2_vol"], ParamValue::Float(50.0));

        assert_eq!(song.patterns.len(), 1);
        assert_eq!(song.patterns[0].notes.len(), 2);
        // 57 - 57 + 69, then 3x Osc's octave (it sounds a key an octave above MIDI's)
        assert_eq!(song.patterns[0].notes[0].key, 57);
        assert_eq!(song.patterns[0].notes[1].key, 60);
        assert_eq!(song.patterns[0].notes[1].length, 240); // a step note

        assert_eq!(song.samples.len(), 1);
        assert!(song.clips.iter().any(|c| c.kind == ClipKind::Audio));

        assert_eq!(song.automations.len(), 1);
        assert_eq!(song.automations[0].points, vec![(0, 0.0), (1920, 1.0)]);

        assert_eq!(song.mixer_inserts.len(), 2);
        assert_eq!(song.mixer_inserts[1].name, "Insert 1");
        assert!(song.mixer_inserts[1].muted);
        assert_eq!(song.mixer_inserts[1].effects[0].kind, "eq");
        assert!(!song.mixer_inserts[1].effects[0].enabled); // its <on value="0"/>
        assert_eq!(song.mixer_inserts[1].routes, vec![(0, 0.25)]);

        assert_eq!(song.sections[0].name, "Loop");
        assert_eq!(summary.instrument_tracks, 1);
        assert_eq!(summary.sample_tracks, 1);
        assert_eq!(summary.automation_tracks, 1);
    }

    // Lmms190txTests.inc lmms190tx_automation_tempo: the head's tempo automation becomes a tempo lane, in LYNX's
    // 0..1 tempo value (10..522 BPM), with LMMS's out values as the ramp's second point.
    #[test]
    fn tempo_automation_maps_to_a_tempo_lane() {
        let xml = r#"<?xml version="1.0"?>
<lmms-project version="1.0" type="song" creatorversion="LMMS 1.2.2">
 <head bpm="120" mastervol="100"><bpm value="120" id="tempo"/></head>
 <song><trackcontainer>
  <track type="5" name="Tempo" muted="0">
   <automationpattern pos="0" len="192" prog="1" name="Tempo">
    <time pos="0" value="120"/>
    <time pos="96" value="120" outValue="180"/>
    <time pos="192" value="180"/>
    <object id="tempo"/>
   </automationpattern>
  </track>
 </trackcontainer><mixer><fxchannel num="0" name="Master" volume="1"/></mixer></song>
</lmms-project>"#;
        let (song, _report, _summary) = import_lmms(xml.as_bytes(), &LmmsImportOptions::default()).unwrap();
        assert_eq!(song.automations.len(), 1);
        let lane = &song.automations[0];
        assert_eq!(lane.target, AutomationTarget::Tempo);
        assert_eq!(lane.points.len(), 4);
        assert_eq!(lane.points[0].0, 0);
        assert!((lane.points[0].1 - (120.0 - 10.0) / 512.0).abs() < 1e-6);
        assert_eq!(lane.points[1].0, 1920);
        assert!((lane.points[1].1 - (120.0 - 10.0) / 512.0).abs() < 1e-6);
        assert_eq!(lane.points[2].0, 1920);
        assert!((lane.points[2].1 - (180.0 - 10.0) / 512.0).abs() < 1e-6);
        assert_eq!(lane.points[3].0, 3840);
        assert!((lane.points[3].1 - (180.0 - 10.0) / 512.0).abs() < 1e-6);
    }

    #[test]
    fn mmpz_zlib_path_reads_the_same_project() {
        let xml = MMP.as_bytes();
        let mut z = (xml.len() as u32).to_be_bytes().to_vec();
        z.extend_from_slice(&crate::inflate::zlib_stored(xml));
        let (song, _, _) = import_lmms(&z, &options()).unwrap();
        assert_eq!(song.tracks.len(), 3);
    }

    // Translated from Lmms190txTests.inc (round 190tx): the device conversions and note laws.
    fn project_with(track_body: &str, files: &[(&str, Vec<u8>)]) -> (MemoryProject, FlpImportReport) {
        let xml = format!(
            r#"<?xml version="1.0"?><lmms-project version="1.0" type="song" creatorversion="LMMS 1.2.2"><head bpm="120" mastervol="100"/><song><trackcontainer><track type="0" name="T" muted="0">{track_body}</track></trackcontainer><mixer><fxchannel num="0" name="Master" volume="1"/></mixer></song></lmms-project>"#
        );
        let mut o = LmmsImportOptions { folder: "/proj".into(), ..Default::default() };
        for (k, v) in files {
            o.files.insert(k.to_string(), v.clone());
        }
        let (song, report, _) = import_lmms(xml.as_bytes(), &o).unwrap();
        (song, report)
    }

    #[test]
    fn tripleoscillator_becomes_3x_osc_params_and_shaping_envelope() {
        let body = r#"<instrumenttrack vol="100" pan="0" fxch="0" basenote="57">
          <instrument name="tripleoscillator"><tripleoscillator vol0="50" vol1="25" vol2="25" pan0="0" pan1="0" pan2="-100" coarse0="0" coarse1="-12" coarse2="12" finel0="0" finer0="10" finel1="0" finer1="0" finel2="0" finer2="0" stphdetun0="90" stphdetun1="0" stphdetun2="0" wavetype0="2" wavetype1="3" wavetype2="0" modalgo1="2" modalgo2="2"/></instrument>
          <eldata fres="2" ftype="1" fcut="1500" fwet="1"><elvol pdel="0" att="0.2" hold="0.1" dec="0.4" sustain="0.6" rel="0.3" amt="1"/><elcut amt="0"/><elres amt="0"/></eldata>
         </instrumenttrack>
         <pattern pos="0" len="192"><note pos="0" len="48" key="57" vol="100" pan="0"/></pattern>"#;
        let (song, _) = project_with(body, &[]);
        let inst = &song.instruments[0];
        assert_eq!(inst.kind, "3x_osc");
        assert_eq!(inst.parameters["oscillator_a_waveform"], ParamValue::Float(3.0)); // LMMS saw -> 3
        assert_eq!(inst.parameters["oscillator_b_waveform"], ParamValue::Float(2.0)); // LMMS square -> 2
        assert_eq!(inst.parameters["oscillator_c_waveform"], ParamValue::Float(0.0));
        assert_eq!(inst.parameters["oscillator_b_coarse"], ParamValue::Float(-12.0));
        assert_eq!(inst.parameters["oscillator_a_fine_right"], ParamValue::Float(10.0));
        assert_eq!(inst.parameters["oscillator_c_pan"], ParamValue::Float(-1.0));
        assert_eq!(inst.parameters["oscillator_a_stereo_phase"], ParamValue::Float(90.0));
        assert_eq!(inst.parameters["filter_type"], ParamValue::Float(3.0)); // LMMS HiPass -> FL high-pass
        assert_eq!(inst.parameters["filter_frequency"], ParamValue::Float(1500.0));
        let env = inst.volume_envelope.as_ref().expect("volume envelope");
        // 120 BPM: attack 5·0.2²=0.2 s = 384 ticks; sustain 0.6² → 23 of 64
        assert_eq!(env.points[2], (384, 64));
        assert_eq!(env.sustain, 23);
    }

    #[test]
    fn audiofileprocessor_and_kicker_conversions() {
        let afp = r#"<instrumenttrack vol="100" pan="0" fxch="0"><instrument name="audiofileprocessor"><audiofileprocessor src="loops/a.wav" sframe="0.25" eframe="0.75" lframe="0.5" looped="1" amp="400" reversed="1" stutter="0"/></instrument></instrumenttrack>"#;
        let (song, report) = project_with(afp, &[("loops/a.wav", vec![1, 2, 3])]);
        let inst = &song.instruments[0];
        assert_eq!(inst.kind, "sampler");
        assert_eq!(inst.zones.len(), 1);
        assert_eq!(song.samples[inst.zones[0].sample].path.as_deref(), Some("loops/a.wav"));
        assert_eq!(inst.zones[0].tune, -900.0);
        let gain_db = inst.parameters["gain_db"].as_f64().unwrap();
        assert!((gain_db - 12.0412).abs() < 1e-3, "{gain_db}");
        assert!(report.not_reproduced.keys().any(|k| k.contains("loop")), "{:?}", report.not_reproduced);

        let kick = r#"<instrumenttrack vol="100" pan="0" fxch="0"><instrument name="kicker"><kicker startfreq="200" endfreq="50" decay="300" dist="0.8" distend="0.8" env="0.2" noise="0" click="0" slope="0.1" startnote="0" endnote="0"/></instrument></instrumenttrack>"#;
        let (song, _) = project_with(kick, &[]);
        let inst = &song.instruments[0];
        assert_eq!(inst.kind, "kick");
        assert_eq!(inst.parameters["max_freq"], ParamValue::Float(200.0));
        assert_eq!(inst.parameters["min_freq"], ParamValue::Float(50.0));
        assert!(inst.parameters["amp_decay"].as_f64().unwrap() <= 300.0);
        assert_eq!(inst.parameters["level"], ParamValue::Float(70.0));
    }

    #[test]
    fn note_velocity_uses_the_fl_law() {
        let body = r#"<instrumenttrack vol="100" pan="0" fxch="0"><instrument name="tripleoscillator"><tripleoscillator vol0="50"/></instrument></instrumenttrack>
         <pattern pos="0" len="192"><note pos="0" len="48" key="57" vol="100" pan="0"/><note pos="48" len="48" key="69" vol="200" pan="-50"/></pattern>"#;
        let (song, _) = project_with(body, &[]);
        let notes = &song.patterns[0].notes;
        assert!((notes[0].velocity - 0.78125).abs() < 1e-4, "{}", notes[0].velocity);
        let v = notes[1].velocity as f64;
        assert!(((11f64.powf(1.28 * v) - 1.0) / 10.0 - 2.0).abs() < 1e-4);
        assert!((notes[1].pan + 0.5).abs() < 1e-6);
    }

    // Translated from Lmms190txTests.inc (lmms190tx_sample_tracks): one audio channel per file, the track's
    // level / pan / mute, the clip's offset / reverse / mute, and a clip whose audio is stored in the project.
    #[test]
    fn sample_tracks_share_a_channel_per_file_and_keep_clip_extras() {
        let xml = r#"<?xml version="1.0"?>
<lmms-project version="1.0" type="song" creatorversion="LMMS 1.2.2">
 <head bpm="120" mastervol="100"/>
 <song><trackcontainer>
  <track type="2" name="Vocals" muted="0">
   <sampletrack vol="200" pan="50"><fxchain enabled="0" numofeffects="0"/></sampletrack>
   <sampletco pos="192" len="384" muted="0" src="vox.wav"/>
   <sampletco pos="768" len="192" muted="1" src="vox.wav"/>
   <sampletco pos="0" len="96" src="" data="AAAA"/>
  </track>
  <track type="2" name="FX" muted="1">
   <sampletrack vol="100" pan="0" mixch="1"/>
   <sampleclip pos="0" len="192" off="-48" src="hit.wav" reversed="1"/>
  </track>
 </trackcontainer>
 <mixer><fxchannel num="0" name="Master" volume="1"/><fxchannel num="1" name="FX" volume="1"><send channel="0" amount="1"/></fxchannel></mixer></song>
</lmms-project>"#;
        let mut o = LmmsImportOptions { folder: "/proj".into(), ..Default::default() };
        o.files.insert("vox.wav".into(), vec![1]);
        o.files.insert("hit.wav".into(), vec![2]);
        let (song, report, _) = import_lmms(xml.as_bytes(), &o).unwrap();
        assert_eq!(song.channels.len(), 2); // one per file, not per clip
        assert_eq!(song.channels[0].kind, "audio_clip");
        assert!(song.channels[0].sample_path.ends_with("vox.wav"));
        assert_eq!(song.channels[0].volume, 2.0);
        assert_eq!(song.channels[0].pan, 0.5);
        assert!(!song.channels[0].muted);
        assert_eq!(song.channels[1].mixer_track, 1);
        assert!(song.channels[1].muted); // its track's mute
        assert!(song.tracks[1].muted);
        assert_eq!(song.tracks[0].kind, TrackKind::Audio);
        let audio: Vec<&ClipInfo> = song.clips.iter().filter(|c| c.kind == ClipKind::Audio).collect();
        assert_eq!(audio.len(), 3); // the embedded-audio clip is left out
        let hit = audio.iter().find(|c| c.start == 0).expect("the offset clip");
        assert_eq!(hit.offset, 48 * 20);
        assert!(hit.reversed);
        assert_eq!(hit.channel, Some(1));
        let vox = audio.iter().find(|c| c.start == 192 * 20).expect("the first vox clip");
        assert_eq!(vox.length, 384 * 20);
        assert!(!vox.muted);
        assert_eq!(vox.channel, Some(0));
        let muted_vox = audio.iter().find(|c| c.start == 768 * 20).expect("the muted vox clip");
        assert!(muted_vox.muted);
        assert_eq!(muted_vox.channel, Some(0)); // the same file shares the channel
        assert!(report.not_reproduced.keys().any(|k| k.contains("stored in the project")), "{:?}", report.not_reproduced);
    }

    // Translated from Lmms190txTests.inc (lmms190tx_chord_stacking_and_arpeggiator): the octave chord stacks each
    // note on the octaves above, another chord is reported, and the arpeggiator's settings are read.
    #[test]
    fn chord_stacking_and_arpeggiator() {
        let xml = r#"<?xml version="1.0"?>
<lmms-project version="1.0" type="song" creatorversion="LMMS 1.2.2">
 <head bpm="120" mastervol="100"/>
 <song><trackcontainer>
  <track type="0" name="Stack" muted="0">
   <instrumenttrack vol="100" pan="0" fxch="0" basenote="57">
    <instrument name="tripleoscillator"><tripleoscillator/></instrument>
    <chordcreator chord="0" chordrange="3" chord-enabled="1"/>
    <arpeggiator arp-enabled="1" arp="0" arprange="2" arptime="250" arpgate="50" arpdir="1" arpmode="0" syncmode="0"/>
   </instrumenttrack>
   <pattern pos="0" len="192"><note pos="0" len="48" key="57" vol="100" pan="0"/></pattern>
  </track>
  <track type="0" name="Minor" muted="0">
   <instrumenttrack vol="100" pan="0" fxch="0" basenote="57">
    <instrument name="tripleoscillator"><tripleoscillator/></instrument>
    <chordcreator chord="5" chordrange="1" chord-enabled="1"/>
   </instrumenttrack>
   <pattern pos="0" len="192"><note pos="0" len="48" key="57" vol="100" pan="0"/></pattern>
  </track>
 </trackcontainer>
 <mixer><fxchannel num="0" name="Master" volume="1"/></mixer></song>
</lmms-project>"#;
        let (song, report, _) = import_lmms(xml.as_bytes(), &LmmsImportOptions::default()).unwrap();
        let keys = |pattern: usize| {
            let mut k: Vec<i32> = song.patterns[pattern].notes.iter().map(|n| n.key).collect();
            k.sort();
            k
        };
        assert_eq!(keys(0), vec![57, 69, 81]); // the octave chord over 3 octaves
        assert_eq!(keys(1), vec![57]); // another chord: not converted
        let p = &song.instruments[0].parameters;
        // down, 2 octaves, 250 ms at 120 BPM = half a beat, gate 50 % (the C++ ChannelDef::arp as named parameters)
        assert_eq!(p["arp_direction"], ParamValue::Float(2.0));
        assert_eq!(p["arp_range"], ParamValue::Float(2.0));
        assert!((p["arp_step_beats"].as_f64().unwrap() - 0.5).abs() < 1e-6);
        assert!((p["arp_gate"].as_f64().unwrap() - 0.5).abs() < 1e-6);
        assert!(!song.instruments[1].parameters.contains_key("arp_direction"));
        assert!(report.not_reproduced.keys().any(|k| k.contains("chord stacking with a chord")), "{:?}", report.not_reproduced);
        assert!(report.converted.keys().any(|k| k.contains("arpeggiator")), "{:?}", report.converted);
    }

    // Translated from Lmms190txTests.inc (lmms190tx_lookahead_limiter_and_cutoff_envelope): the master's Fast
    // Lookahead Limiter (LADSPA 1913) becomes a Limiter, with the input-gain cut on a Utility in front, and a
    // cutoff envelope of amount 0.5 on a 1 kHz low-pass reaches 1000 + 0.25 · 6000 = 2500 Hz.
    #[test]
    fn fast_lookahead_limiter_and_cutoff_envelope() {
        let xml = r#"<?xml version="1.0"?>
<lmms-project version="1.0" type="song" creatorversion="LMMS 1.2.2">
 <head bpm="120" mastervol="100"/>
 <song><trackcontainer>
  <track type="0" name="Osc" muted="0">
   <instrumenttrack vol="100" pan="0" fxch="0" basenote="57">
    <instrument name="tripleoscillator"><tripleoscillator/></instrument>
    <eldata fres="0.5" ftype="0" fcut="1000" fwet="1"><elvol amt="0"/><elcut amt="0.5" att="0" hold="0" dec="0.2" sustain="0" rel="0.1"/><elres amt="0"/></eldata>
   </instrumenttrack>
  </track>
 </trackcontainer>
 <mixer><fxchannel num="0" name="Master" volume="1"><fxchain enabled="1" numofeffects="1">
  <effect name="ladspaeffect" on="1" wet="1"><ladspacontrols ports="3"><port00 data="-12.8"/><port01 data="-3"/><port02 data="100"/></ladspacontrols>
  <key><attribute name="file" value="fast_lookahead_limiter_1913"/><attribute name="plugin" value="fastLookaheadLimiter"/></key></effect></fxchain></fxchannel></mixer></song>
</lmms-project>"#;
        let (song, report, _) = import_lmms(xml.as_bytes(), &LmmsImportOptions::default()).unwrap();
        let fx = &song.mixer_inserts[0].effects;
        assert_eq!(fx.len(), 2, "{fx:?}");
        assert_eq!(fx[0].kind, "utility");
        assert_eq!(fx[1].kind, "limiter");
        let pre = fx[0].parameters["gain"].as_f64().unwrap();
        assert!((pre * 48.0 - 24.0 + 12.8).abs() < 1e-3, "{pre}");
        let ceiling = fx[1].parameters["ceiling"].as_f64().unwrap();
        assert!((ceiling * 12.0 - 12.0 + 3.0).abs() < 1e-4, "{ceiling}");
        assert_eq!(fx[1].parameters["gain"], ParamValue::Float(0.0));
        assert!((fx[1].parameters["release"].as_f64().unwrap() - 0.5).abs() < 1e-4);
        assert!(report.converted.keys().any(|k| k.contains("fastLookaheadLimiter")), "{:?}", report.converted);
        let p = &song.instruments[0].parameters;
        assert_eq!(p["filter_frequency"], ParamValue::Float(1000.0));
        assert!((p["filter_envelope_amount"].as_f64().unwrap() - 2.5f64.log2()).abs() < 1e-5);
    }

    #[test]
    fn rejects_a_non_project() {
        assert!(import_lmms(b"<html/>", &options()).is_err());
        assert!(import_lmms(b"short", &options()).is_err());
    }

    #[test]
    fn file_name_helpers_and_creator_version() {
        assert!(is_lmms_file_name("song.mmp"));
        assert!(is_lmms_file_name("SONG.MMPZ"));
        assert!(!is_lmms_file_name("song.flp"));
        assert_eq!(lmms_extensions(), "mmp;mmpz");
        assert_eq!(lmms_wildcards(), "*.mmp;*.mmpz");

        assert_eq!(creator_version(MMP.as_bytes()), "LMMS 1.2.2");
        assert_eq!(creator_version(b"not a project"), "");

        let mut z = (MMP.len() as u32).to_be_bytes().to_vec();
        z.extend_from_slice(&crate::inflate::zlib_stored(MMP.as_bytes()));
        assert_eq!(creator_version(&z), "LMMS 1.2.2");
    }
}
