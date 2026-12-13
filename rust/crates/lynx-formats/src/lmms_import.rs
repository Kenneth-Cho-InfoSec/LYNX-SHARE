//! Port of src/core/LmmsImport.cpp: an LMMS project (.mmp XML, or .mmpz = length + zlib) into the model boundary.
//!
//! Song-Editor tracks (instrument / Beat+Bassline / sample / automation) become tracks and channels, their clips
//! become patterns, audio clips and automation lanes, and the FX mixer becomes mixer inserts. Each LMMS
//! instrument / effect keeps its own element tag as its named kind with every saved parameter. Sample files come
//! from the caller's `files` map (the boundary has no file system); a missing one is counted in the report.

use crate::flp_import::{kind_name, FlpImportReport};
use crate::model::{
    AutomationLane, AutomationTarget, ChannelInfo, ClipInfo, ClipKind, EffectInfo, InstrumentInfo, MemoryProject,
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
    if e.has_attr(name) {
        return None;
    }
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
                let mut effects = Vec::new();
                if let Some(chain) = c.child("fxchain") {
                    for effect in chain.children("effect") {
                        let tag = effect
                            .children("")
                            .iter()
                            .find(|e| !matches!(e.name(), "on" | "enabled"))
                            .map(|e| e.name().to_string())
                            .unwrap_or_else(|| "effect".into());
                        let mut p = Params::new();
                        let mut t = BTreeMap::new();
                        let mut counter = 0;
                        collect_params(&effect, "", &mut p, &mut t, AutomationTarget::EffectParam { insert: num as usize, slot: effects.len(), param: 0 }, &mut counter);
                        for (id, target) in t {
                            targets.insert(id, target);
                        }
                        effects.push(EffectInfo { name: tag.clone(), kind: kind_name(&tag), enabled: model(&effect, "on", 1.0) > 0.5, parameters: p, state: Vec::new() });
                    }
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
            channel = add_instrument_track(sink, &mut report, &inner, &it, &mut targets, highest as usize).0;
            let mut clips = inner.children("pattern");
            if clips.is_empty() {
                clips = inner.children("midiclip");
            }
            if let Some(clip) = clips.first() {
                length = length.max(ticks(num_attr(clip, "len", 0.0)));
                notes.extend(notes_of(clip, channel, length, 57));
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
                    let (channel, _insert) = add_instrument_track(sink, &mut report, t, &it, &mut targets, highest as usize);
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
                        let notes = notes_of(clip, channel, length, 57);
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
                if let Some(st) = t.child("sampletrack") {
                    for clip in t.children("sampletco").iter().chain(t.children("sampleclip").iter()) {
                        let pos = num_attr(clip, "pos", 0.0);
                        let len = ticks(num_attr(clip, "len", 0.0).max(0.0));
                        let src = clip.attr("src");
                        if pos < 0.0 || len <= 0 || src.is_empty() {
                            continue;
                        }
                        let Some(path) = resolved_sample(options, &src) else {
                            report.missing_samples += 1;
                            continue;
                        };
                        let sample = sink.add_sample(SampleInfo {
                            name: file_name(&src).to_string(),
                            path: Some(format!("{}/{}", options.folder.trim_end_matches('/'), path)),
                            ..Default::default()
                        });
                        let instrument = sink.add_instrument(InstrumentInfo {
                            name: file_name(&src).to_string(),
                            kind: "sampler".into(),
                            zones: vec![ZoneInfo { sample, ..Default::default() }],
                            ..Default::default()
                        });
                        let channel = sink.add_channel(ChannelInfo {
                            name: file_name(&src).to_string(),
                            instrument: Some(instrument),
                            mixer_track: model(&st, if st.has_attr("mixch") { "mixch" } else { "fxch" }, 0.0) as i32,
                            kind: "audio_clip".into(),
                            ..Default::default()
                        });
                        sink.add_clip(ClipInfo {
                            kind: ClipKind::Audio,
                            track: row,
                            channel: Some(channel),
                            start: ticks(pos),
                            length: len,
                            ..Default::default()
                        });
                        summary.clips += 1;
                    }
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
                    let mut raw: Vec<(f64, f64)> = clip
                        .children("time")
                        .iter()
                        .map(|p| (num_attr(p, "pos", 0.0).max(0.0), num_attr(p, "value", 0.0)))
                        .collect();
                    raw.sort_by(|a, b| a.0.partial_cmp(&b.0).unwrap_or(std::cmp::Ordering::Equal));
                    if raw.is_empty() {
                        continue;
                    }
                    for id in &objects {
                        let Some(&target) = targets.get(id) else {
                            report.not_reproduced("Automation of a control LYNX could not find", 1);
                            continue;
                        };
                        let channel = match target {
                            AutomationTarget::ChannelParam { channel, .. } => channel,
                            _ => 0,
                        };
                        let points: Vec<(i64, f32)> = raw
                            .iter()
                            .map(|(t, v)| (ticks(pos + t), *v as f32))
                            .collect();
                        sink.add_automation(AutomationLane {
                            channel,
                            name: if clip.attr("name").is_empty() { "Automation".into() } else { clip.attr("name") },
                            target,
                            muted: false,
                            points,
                        });
                        let _ = prog;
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

fn add_instrument_track<S: ProjectSink>(
    sink: &mut S,
    report: &mut FlpImportReport,
    track: &Element,
    it: &Element,
    targets: &mut BTreeMap<String, AutomationTarget>,
    _highest_insert: usize,
) -> (usize, i32) {
    let name = if track.attr("name").is_empty() { "Instrument".to_string() } else { track.attr("name") };
    let mix = model(it, if it.has_attr("mixch") || it.child("mixch").is_some() { "mixch" } else { "fxch" }, 0.0) as i32;
    let mut params: Params = Params::new();
    let mut local_targets: BTreeMap<String, AutomationTarget> = BTreeMap::new();
    let mut counter = 0u32;
    let device_kind;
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
        }
    } else {
        device_kind = "synth".into();
    }
    let volume = model(it, "vol", 100.0).max(0.0) / 100.0;
    let pan = (model(it, "pan", 0.0) / 100.0).clamp(-1.0, 1.0) as f32;
    let instrument = sink.add_instrument(InstrumentInfo {
        name: name.clone(),
        kind: device_kind.clone(),
        zones: Vec::new(),
        parameters: params,
        ..Default::default()
    });
    let channel = sink.add_channel(ChannelInfo {
        name: name.clone(),
        instrument: Some(instrument),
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
    (channel, mix)
}

fn notes_of(clip: &Element, channel: usize, clip_len: i64, base_note: i32) -> Vec<NoteInfo> {
    let mut out = Vec::new();
    for n in clip.children("note") {
        let start = ticks(num_attr(&n, "pos", 0.0).max(0.0));
        if clip_len > 0 && start >= clip_len {
            continue;
        }
        let len = num_attr(&n, "len", 48.0);
        let step = len <= 0.0 || n.attr("type") == "1";
        let length = if step { 240 } else { ticks(len).max(1) };
        let key = num_attr(&n, "key", 57.0) as i32 - base_note + 69;
        out.push(NoteInfo {
            start,
            length,
            key: key.clamp(0, 127),
            velocity: (num_attr(&n, "vol", 100.0).max(0.0) as f32 / 100.0).clamp(0.0, 1.0),
            pan: (num_attr(&n, "pan", 0.0) as f32 / 100.0).clamp(-1.0, 1.0),
            channel,
            ..Default::default()
        });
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
        assert_eq!(song.instruments[0].kind, "tripleosc");
        assert_eq!(song.instruments[0].parameters["osc1_vol"], ParamValue::Float(100.0));
        assert_eq!(song.instruments[0].parameters["osc2_vol"], ParamValue::Float(50.0));

        assert_eq!(song.patterns.len(), 1);
        assert_eq!(song.patterns[0].notes.len(), 2);
        assert_eq!(song.patterns[0].notes[0].key, 69); // 57 - 57 + 69
        assert_eq!(song.patterns[0].notes[1].key, 72);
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

    #[test]
    fn mmpz_zlib_path_reads_the_same_project() {
        let xml = MMP.as_bytes();
        let mut z = (xml.len() as u32).to_be_bytes().to_vec();
        z.extend_from_slice(&crate::inflate::zlib_stored(xml));
        let (song, _, _) = import_lmms(&z, &options()).unwrap();
        assert_eq!(song.tracks.len(), 3);
    }

    #[test]
    fn rejects_a_non_project() {
        assert!(import_lmms(b"<html/>", &options()).is_err());
        assert!(import_lmms(b"short", &options()).is_err());
    }
}
