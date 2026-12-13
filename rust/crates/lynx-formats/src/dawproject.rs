//! Port of src/core/DawProject.cpp: the DAWproject exchange format (a ZIP holding `project.xml`,
//! `metadata.xml` and the referenced files) to and from the model boundary.
//!
//! Tracks and channels become tracks, mixer inserts and channels, devices keep their named kind and
//! parameters, and the arrangement's clips become patterns, audio clips and automation lanes. Everything the
//! reader does not convert is counted in the report.

use crate::flp_import::{kind_name, FlpImportReport};
use crate::model::{
    AutomationLane, AutomationTarget, ChannelInfo, ClipInfo, ClipKind, EffectInfo, InstrumentInfo, MemoryProject,
    MixerInsertInfo, NoteInfo, ParamValue, Params, PatternInfo, ProjectSink, SampleInfo, SongInfo, TrackInfo, TrackKind,
    ZoneInfo,
};
use crate::xml::{Document, Element};
use crate::zip;
use std::collections::BTreeMap;

/// True for a ZIP that holds a `project.xml` whose root is `<Project>`.
pub fn is_daw_project_data(bytes: &[u8]) -> bool {
    let Ok(reader) = zip::Reader::open(bytes) else { return false };
    let Ok(project) = reader.extract_name("project.xml", 512 << 20) else { return false };
    let Ok(text) = String::from_utf8(project) else { return false };
    let mut doc = Document::default();
    doc.parse(text).is_ok() && doc.root().map(|r| r.name() == "Project").unwrap_or(false)
}

fn num_attr(e: &Element, name: &str, fallback: f64) -> f64 {
    if e.has_attr(name) {
        e.attr(name).parse().unwrap_or(fallback)
    } else {
        fallback
    }
}

fn elem_value(e: &Element, fallback: f64) -> f64 {
    if e.has_attr("value") {
        e.attr("value").parse().unwrap_or(fallback)
    } else {
        fallback
    }
}

fn colour_of(text: &str) -> u32 {
    // DAWproject colours are #RRGGBB / #AARRGGBB.
    let t = text.trim().trim_start_matches('#');
    u32::from_str_radix(t, 16).map(|v| if t.len() <= 6 { 0xFF00_0000 | v } else { v }).unwrap_or(0)
}

/// A volume in DAWproject's unit as a linear gain.
pub fn gain_of_volume(value: f64, unit: &str, max: f64) -> f64 {
    match unit {
        "decibel" => 10f64.powf(value / 20.0),
        "normalized" => value * max,
        _ => value,
    }
}

struct Import<'a> {
    bpm: f64,
    /// track id → playlist row
    row_of: BTreeMap<String, usize>,
    /// track id → channel
    channel_of: BTreeMap<String, usize>,
    /// track id → insert
    insert_of: BTreeMap<String, usize>,
    /// channel id → insert
    insert_of_channel: BTreeMap<String, usize>,
    next_insert: usize,
    /// file path → sample id
    samples: BTreeMap<String, usize>,
    archive: &'a zip::Reader<'a>,
    patterns: BTreeMap<String, usize>,
}

impl<'a> Import<'a> {
    fn insert(&mut self, sink: &mut MemoryProject, name: &str, colour: u32) -> usize {
        if self.next_insert == 0 {
            self.next_insert = 1;
        }
        let index = self.next_insert;
        self.next_insert += 1;
        sink.set_mixer_insert(MixerInsertInfo { index, name: name.to_string(), colour, volume: 1.0, ..Default::default() });
        index
    }

    fn sample(&mut self, sink: &mut MemoryProject, path: &str) -> Option<usize> {
        if let Some(&id) = self.samples.get(path) {
            return Some(id);
        }
        let name = path.rsplit('/').next().unwrap_or(path);
        let data = self.archive.extract_name(path, 512 << 20).ok();
        let id = sink.add_sample(SampleInfo { name: name.to_string(), path: Some(path.to_string()), data, ..Default::default() });
        self.samples.insert(path.to_string(), id);
        Some(id)
    }

    fn device_params(&self, device: &Element, prefix: &str, params: &mut Params) {
        let key = if prefix.is_empty() { device.name().to_string() } else { format!("{}_{}", prefix, device.name()) };
        for (name, value) in device.attributes() {
            if name == "id" {
                continue;
            }
            let v = value.parse::<f64>().map(ParamValue::Float).unwrap_or(ParamValue::Text(value));
            params.insert(format!("{key}_{name}"), v);
        }
        if !device.has_attr("deviceName") {
            if let Some(n) = device.child("DeviceName") {
                params.insert(format!("{key}_name"), ParamValue::Text(n.text()));
            }
        }
        for child in device.children("") {
            self.device_params(&child, &key, params);
        }
    }

    fn read_devices(
        &mut self,
        sink: &mut MemoryProject,
        devices: &Element,
        insert: usize,
        notes: bool,
        channel_name: &str,
    ) -> Option<usize> {
        let mut instrument = None;
        let mut slot = 0usize;
        for device in devices.children("") {
            if matches!(device.name(), "Devices" | "Device") {
                continue;
            }
            let name = if device.has_attr("deviceName") {
                device.attr("deviceName")
            } else if !device.attr("name").is_empty() {
                device.attr("name")
            } else {
                device.name().to_string()
            };
            let mut params = Params::new();
            self.device_params(&device, "", &mut params);
            params.insert("daw_device".into(), ParamValue::Text(device.name().to_string()));
            let kind = kind_name(&name);
            if notes && instrument.is_none() {
                let id = sink.add_instrument(InstrumentInfo { name: name.clone(), kind: kind.clone(), parameters: params, ..Default::default() });
                instrument = Some(id);
            } else {
                let m = sink
                    .mixer_inserts_mut()
                    .iter_mut()
                    .find(|m| m.index == insert);
                // Live-style "Enabled/On-Off": absent means on.
                let enabled = device
                    .child("Enabled")
                    .map(|e| {
                        let v = e.attr("value");
                        v != "false" && v != "0"
                    })
                    .unwrap_or(true);
                let effect = EffectInfo { name: name.clone(), kind, enabled, parameters: params, state: Vec::new() };
                match m {
                    Some(m) => m.effects.push(effect),
                    None => sink.set_mixer_insert(MixerInsertInfo { index: insert, name: channel_name.into(), effects: vec![effect], ..Default::default() }),
                }
                slot += 1;
                let _ = slot;
            }
        }
        instrument
    }

    fn read_track(&mut self, sink: &mut MemoryProject, report: &mut FlpImportReport, t: &Element, depth: usize) {
        let id = t.attr("id");
        let content = t.attr("contentType");
        let name = if t.attr("name").is_empty() { "Track".to_string() } else { t.attr("name") };
        let colour = colour_of(&t.attr("color"));
        let sub_tracks = t.children("Track");
        let folder = content.contains("tracks") || !sub_tracks.is_empty();
        let channel = t.child("Channel");
        let role = channel.as_ref().map(|c| c.attr("role")).unwrap_or_default();

        let insert = if role == "master" {
            0
        } else if let Some(ch) = &channel {
            let index = self.insert(sink, &name, colour);
            self.insert_of_channel.insert(ch.attr("id"), index);
            index
        } else {
            0
        };
        self.insert_of.insert(id.clone(), insert);
        if role == "master" {
            sink.set_mixer_insert(MixerInsertInfo { index: 0, name: name.clone(), colour, ..Default::default() });
        }

        let notes = content.contains("notes");
        let audio = content.contains("audio");
        let row = sink.add_track(TrackInfo {
            name: name.clone(),
            audio,
            kind: if notes {
                TrackKind::Instrument
            } else if audio {
                TrackKind::Audio
            } else {
                TrackKind::Generic
            },
            arrangement: 0,
            ..Default::default()
        });
        self.row_of.insert(id.clone(), row);

        if let Some(ch) = &channel {
            let volume = ch.child("Volume").map(|v| gain_of_volume(elem_value(&v, 1.0), &v.attr("unit"), 2.0)).unwrap_or(1.0);
            let pan = ch.child("Pan").map(|v| elem_value(&v, 0.0)).unwrap_or(0.0);
            let muted = ch.child("Mute").map(|v| v.has_attr("value") && v.attr("value") == "true").unwrap_or(false);
            sink.set_mixer_insert(MixerInsertInfo {
                index: insert,
                name: name.clone(),
                colour,
                volume: volume.clamp(0.0, 1.0) as f32,
                pan: pan.clamp(-1.0, 1.0) as f32,
                muted,
                ..Default::default()
            });
        }
        if let Some(ch) = &channel {
            if let Some(devices) = ch.child("Devices") {
                let instrument = self.read_devices(sink, &devices, insert, notes, &name);
                if notes {
                    let channel = sink.add_channel(ChannelInfo {
                        name: name.clone(),
                        instrument,
                        mixer_track: insert as i32,
                        colour,
                        kind: "instrument".into(),
                        ..Default::default()
                    });
                    self.channel_of.insert(id.clone(), channel);
                }
            }
        }
        let _ = depth;
        for sub in sub_tracks {
            self.read_track(sink, report, &sub, depth + 1);
        }
    }

    fn read_timeline(&mut self, sink: &mut MemoryProject, report: &mut FlpImportReport, e: &Element, track_id: &str) {
        let track = if e.has_attr("track") { e.attr("track") } else { track_id.to_string() };
        match e.name() {
            "Lanes" | "Lane" | "Clips" | "Clip" | "Warps" | "Points" | "Markers" | "Audio" | "Notes" => {}
            _ => {}
        }
        if e.name() == "Lanes" || e.name() == "Lane" {
            for c in e.children("") {
                self.read_timeline(sink, report, &c, &track);
            }
            return;
        }
        if e.name() == "Clips" {
            for c in e.children("Clip") {
                self.read_timeline(sink, report, &c, &track);
            }
            return;
        }
        if e.name() == "Clip" {
            let time = num_attr(e, "time", 0.0);
            let mut duration = num_attr(e, "duration", -1.0);
            if duration < 0.0 {
                duration = num_attr(e, "playStop", 0.0) - num_attr(e, "playStart", 0.0);
            }
            let content = e.children("").into_iter().next();
            let Some(content) = content else { return };
            // The clip fields the content element does not carry.
            let clip_extra = |c: &mut ClipInfo| {
                c.offset = (num_attr(e, "playStart", 0.0) * 960.0).round() as i64;
                c.muted = e.attr("enable") == "false";
                c.gain = num_attr(e, "gain", 1.0) as f32;
                c.fade_in = (num_attr(e, "fadeInTime", 0.0) * 960.0) as i64;
                c.fade_out = (num_attr(e, "fadeOutTime", 0.0) * 960.0) as i64;
                c.pitch = num_attr(e, "pitch", 0.0) as f32;
                c.stretch = num_attr(e, "stretch", 1.0);
                c.reversed = e.attr("reversed") == "true";
                c.offset_fraction = num_attr(e, "offFrac", 0.0) as f32;
                c.fade_in_tension = num_attr(e, "fadeInTension", 0.0) as f32;
                c.fade_out_tension = num_attr(e, "fadeOutTension", 0.0) as f32;
            };
            let row = self.row_of.get(&track).copied().unwrap_or(0);
            let channel = self.channel_of.get(&track).copied();
            match content.name() {
                "Notes" => {
                    let saved_length: i64 = e.attr("patLength").parse().unwrap_or(0);
                    let mut pattern = PatternInfo {
                        name: if e.attr("name").is_empty() { "Notes".into() } else { e.attr("name") },
                        length_ticks: if saved_length > 0 { saved_length } else { (duration * 960.0).round() as i64 },
                        ..Default::default()
                    };
                    if let Some(ch) = channel {
                        for n in content.children("Note") {
                            pattern.notes.push(NoteInfo {
                                start: (num_attr(&n, "time", 0.0) * 960.0).round() as i64,
                                length: ((num_attr(&n, "duration", 0.0) * 960.0).round() as i64).max(1),
                                key: num_attr(&n, "key", 60.0) as i32,
                                velocity: num_attr(&n, "vel", 100.0 / 127.0) as f32,
                                release: num_attr(&n, "rel", 0.5) as f32,
                                pan: num_attr(&n, "pan", 0.0) as f32,
                                fine_pitch: num_attr(&n, "pitch", 0.0) as f32,
                                sample_offset: num_attr(&n, "offset", 0.0) as i64,
                                mod_x: num_attr(&n, "modx", 0.0) as f32,
                                mod_y: num_attr(&n, "mody", 0.0) as f32,
                                group: num_attr(&n, "group", 0.0) as u16,
                                muted: n.attr("muted") == "true",
                                slide: n.attr("slide") == "true",
                                porta: n.attr("porta") == "true",
                                channel: ch,
                                ..Default::default()
                            });
                        }
                        pattern.sort_notes();
                        let pid = sink.add_pattern(pattern);
                        let mut clip = ClipInfo {
                            kind: ClipKind::Pattern,
                            track: row,
                            pattern: Some(pid),
                            start: (time * 960.0).round() as i64,
                            length: (duration * 960.0).round() as i64,
                            ..Default::default()
                        };
                        clip_extra(&mut clip);
                        sink.add_clip(clip);
                    } else {
                        report.not_reproduced("Notes on a track without an instrument", 1);
                    }
                }
                "Audio" => {
                    let path = content.child("File").map(|f| f.attr("path")).unwrap_or_default();
                    if path.is_empty() {
                        report.missing_samples += 1;
                        return;
                    }
                    let sample = self.sample(sink, &path);
                    let instrument = sample.map(|sample| {
                        sink.add_instrument(InstrumentInfo { name: path.rsplit('/').next().unwrap_or(&path).to_string(), kind: "sampler".into(), zones: vec![ZoneInfo { sample, ..Default::default() }], ..Default::default() })
                    });
                    let ch = sink.add_channel(ChannelInfo {
                        name: path.rsplit('/').next().unwrap_or(&path).to_string(),
                        instrument,
                        mixer_track: self.insert_of.get(&track).copied().unwrap_or(0) as i32,
                        kind: "audio_clip".into(),
                        ..Default::default()
                    });
                    let mut clip = ClipInfo {
                        kind: ClipKind::Audio,
                        track: row,
                        channel: Some(ch),
                        start: (time * 960.0).round() as i64,
                        length: (duration * 960.0).round() as i64,
                        ..Default::default()
                    };
                    clip_extra(&mut clip);
                    sink.add_clip(clip);
                }
                "Points" => {
                    let target = content.child("Target");
                    let parameter = target.as_ref().map(|t| t.attr("parameter")).unwrap_or_default();
                    let insert = self.insert_of.get(&track).copied().unwrap_or(0);
                    let channel = channel.unwrap_or(0);
                    let target = match parameter.as_str() {
                        "volume" => AutomationTarget::MixerVolume { insert },
                        "pan" => AutomationTarget::MixerPan { insert },
                        _ => AutomationTarget::ChannelParam { channel, param: 0 },
                    };
                    let mut points: Vec<(i64, f32)> = content
                        .children("")
                        .iter()
                        .filter(|p| p.name() != "Target" && p.has_attr("time"))
                        .map(|p| (((time + num_attr(p, "time", 0.0)) * 960.0).round() as i64, num_attr(p, "value", 0.0) as f32))
                        .collect();
                    points.sort_by_key(|p| p.0);
                    if !points.is_empty() {
                        sink.add_automation(AutomationLane { channel, name: parameter, target, muted: false, points });
                    }
                }
                "Markers" => {
                    for m in content.children("Marker") {
                        sink.add_marker(crate::model::MarkerInfo {
                            tick: (num_attr(&m, "time", 0.0) * 960.0).round() as i64,
                            name: m.attr("name"),
                            ..Default::default()
                        });
                    }
                }
                _ => {
                    report.not_reproduced(&format!("DAWproject content {}", content.name()), 1);
                }
            }
            return;
        }
        if e.name() == "Markers" {
            for m in e.children("Marker") {
                sink.add_marker(crate::model::MarkerInfo {
                    tick: (num_attr(&m, "time", 0.0) * 960.0).round() as i64,
                    name: m.attr("name"),
                    ..Default::default()
                });
            }
        }
    }
}

// MixerInsertInfo is reached through the sink; MemoryProject keeps the inserts.
trait MixerInsertsMut {
    fn mixer_inserts_mut(&mut self) -> &mut Vec<MixerInsertInfo>;
}
impl MixerInsertsMut for MemoryProject {
    fn mixer_inserts_mut(&mut self) -> &mut Vec<MixerInsertInfo> {
        &mut self.mixer_inserts
    }
}

/// Imports a DAWproject into `sink`.
pub fn import_daw_project_into<S: ProjectSink>(
    bytes: &[u8],
    sink: &mut S,
) -> Result<FlpImportReport, String> {
    let reader = zip::Reader::open(bytes).map_err(|e| format!("not a DAWproject file: {e}"))?;
    let project = reader.extract_name("project.xml", 512 << 20).map_err(|e| format!("not a DAWproject file: {e}"))?;
    let text = String::from_utf8(project).map_err(|_| "project.xml is not UTF-8".to_string())?;
    let mut doc = Document::default();
    doc.parse(text).map_err(|e| format!("project.xml is not valid XML: {e}"))?;
    let root = doc.root().ok_or_else(|| "project.xml is not a DAWproject project".to_string())?;
    if root.name() != "Project" {
        return Err("project.xml is not a DAWproject project".into());
    }
    let metadata = reader.extract_name("metadata.xml", 16 << 20).ok();

    let mut report = FlpImportReport::default();
    let mut info = SongInfo::default();
    if let Some(meta) = &metadata {
        if let Ok(mtext) = String::from_utf8(meta.clone()) {
            let mut mdoc = Document::default();
            if mdoc.parse(mtext).is_ok() {
                if let Some(r) = mdoc.root() {
                    if r.name() == "MetaData" {
                        info.title = r.child("Title").map(|e| e.text()).unwrap_or_default();
                        info.artist = r.child("Artist").map(|e| e.text()).unwrap_or_default();
                        info.genre = r.child("Genre").map(|e| e.text()).unwrap_or_default();
                        info.url = r.child("Website").map(|e| e.text()).unwrap_or_default();
                        info.comments = r.child("Comment").map(|e| e.text()).unwrap_or_default();
                    }
                }
            }
        }
    }
    let transport = root.child("Transport");
    if let Some(t) = transport.as_ref().and_then(|t| t.child("Tempo")) {
        info.bpm = num_attr(&t, "value", 120.0).clamp(10.0, 522.0);
    }
    if let Some(ts) = transport.as_ref().and_then(|t| t.child("TimeSignature")) {
        info.numerator = num_attr(&ts, "numerator", 4.0) as i32;
        info.denominator = num_attr(&ts, "denominator", 4.0) as i32;
    }
    sink.set_info(info);

    // The MemoryProject-only helpers of the importer (effects on inserts) need the concrete sink; the
    // generic path keeps the same data through set_mixer_insert.
    let mut memory = MemoryProject::new();
    let mut imp = Import {
        bpm: 120.0,
        row_of: BTreeMap::new(),
        channel_of: BTreeMap::new(),
        insert_of: BTreeMap::new(),
        insert_of_channel: BTreeMap::new(),
        next_insert: 0,
        samples: BTreeMap::new(),
        archive: &reader,
        patterns: BTreeMap::new(),
    };
    imp.bpm = 120.0;
    if let Some(master) = root.child("Structure").and_then(|s| s.children("").into_iter().find(|c| c.name() == "Channel" && c.attr("role") == "master")) {
        imp.insert_of_channel.insert(master.attr("id"), 0);
    }
    if let Some(structure) = root.child("Structure") {
        for c in structure.children("") {
            if c.name() == "Track" {
                imp.read_track(&mut memory, &mut report, &c, 0);
            } else if c.name() == "Channel" {
                let index = if c.attr("role") == "master" { 0 } else { imp.insert(&mut memory, &c.attr("name"), colour_of(&c.attr("color"))) };
                imp.insert_of_channel.insert(c.attr("id"), index);
                if let Some(devices) = c.child("Devices") {
                    imp.read_devices(&mut memory, &devices, index, false, &c.attr("name"));
                }
            }
        }
    }
    if let Some(arrangement) = root.child("Arrangement") {
        if let Some(lanes) = arrangement.child("Lanes") {
            imp.read_timeline(&mut memory, &mut report, &lanes, "");
        }
        if let Some(markers) = arrangement.child("Markers") {
            imp.read_timeline(&mut memory, &mut report, &markers, "");
        }
    }
    // Hand everything the MemoryProject collected to the caller's sink.
    for insert in &memory.mixer_inserts {
        sink.set_mixer_insert(insert.clone());
    }
    for track in &memory.tracks {
        sink.add_track(track.clone());
    }
    for sample in &memory.samples {
        sink.add_sample(sample.clone());
    }
    for instrument in &memory.instruments {
        sink.add_instrument(instrument.clone());
    }
    for channel in &memory.channels {
        sink.add_channel(channel.clone());
    }
    for pattern in &memory.patterns {
        sink.add_pattern(pattern.clone());
    }
    for clip in &memory.clips {
        sink.add_clip(clip.clone());
    }
    for lane in &memory.automations {
        sink.add_automation(lane.clone());
    }
    for marker in &memory.markers {
        sink.add_marker(marker.clone());
    }
    for section in &memory.sections {
        sink.add_section(section.clone());
    }
    Ok(report)
}

/// Imports a DAWproject into a fresh `MemoryProject`.
pub fn import_daw_project(bytes: &[u8]) -> Result<(MemoryProject, FlpImportReport), String> {
    let mut out = MemoryProject::new();
    let report = import_daw_project_into(bytes, &mut out)?;
    Ok((out, report))
}

// ---------------------------------------------------------------------------
// export

fn xml_escape(s: &str) -> String {
    crate::xml::escape(s)
}

/// The model as DAWproject `project.xml` + `metadata.xml`.
pub fn to_xml(song: &dyn crate::model::ProjectSource) -> (String, String) {
    let info = song.info();
    let mut p = String::new();
    p.push_str("<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n<Project version=\"1.0\">\n");
    p.push_str(&format!(
        "<Transport><Tempo value=\"{}\"/><TimeSignature numerator=\"{}\" denominator=\"{}\"/></Transport>\n",
        info.bpm, info.numerator, info.denominator
    ));
    p.push_str("<Structure>\n");
    for (i, track) in song.tracks().iter().enumerate() {
        let content = if track.audio { "audio" } else { "notes" };
        p.push_str(&format!("<Track id=\"t{i}\" name=\"{}\" contentType=\"{}\">\n", xml_escape(&track.name), content));
        p.push_str(&format!("<Channel id=\"c{i}\" name=\"{}\" role=\"regular\">\n", xml_escape(&track.name)));
        p.push_str("<Devices>\n");
        p.push_str("</Devices>\n</Channel>\n</Track>\n");
    }
    p.push_str("</Structure>\n");
    p.push_str("<Arrangement>\n<Lanes>\n");
    for (i, track) in song.tracks().iter().enumerate() {
        p.push_str(&format!("<Lane track=\"t{i}\">\n<Clips>\n"));
        for clip in song.clips().iter().filter(|c| c.track == i) {
            let source_pattern = clip.pattern.and_then(|id| song.patterns().get(id));
            let clip_name = source_pattern.map(|p| p.name.clone()).filter(|n| !n.is_empty()).unwrap_or_else(|| "Clip".into());
            let pat_length = source_pattern.map(|p| p.length_ticks).unwrap_or(0);
            p.push_str(&format!(
                "<Clip time=\"{}\" duration=\"{}\" name=\"{}\" patLength=\"{}\" playStart=\"{}\" enable=\"{}\" gain=\"{}\" fadeInTime=\"{}\" fadeOutTime=\"{}\" pitch=\"{}\" stretch=\"{}\" reversed=\"{}\" offFrac=\"{}\" fadeInTension=\"{}\" fadeOutTension=\"{}\">\n",
                clip.start as f64 / 960.0,
                clip.length as f64 / 960.0,
                xml_escape(&clip_name),
                pat_length,
                clip.offset as f64 / 960.0,
                if clip.muted { "false" } else { "true" },
                clip.gain,
                clip.fade_in as f64 / 960.0,
                clip.fade_out as f64 / 960.0,
                clip.pitch,
                clip.stretch,
                clip.reversed,
                clip.offset_fraction,
                clip.fade_in_tension,
                clip.fade_out_tension
            ));
            match clip.kind {
                ClipKind::Pattern => {
                    if let Some(pat) = clip.pattern.and_then(|id| song.patterns().get(id)) {
                        p.push_str("<Notes>\n");
                        for n in &pat.notes {
                            p.push_str(&format!(
                                "<Note time=\"{}\" duration=\"{}\" key=\"{}\" vel=\"{}\" rel=\"{}\" pan=\"{}\" pitch=\"{}\" offset=\"{}\" modx=\"{}\" mody=\"{}\" group=\"{}\" muted=\"{}\" slide=\"{}\" porta=\"{}\"/>\n",
                                n.start as f64 / 960.0,
                                n.length as f64 / 960.0,
                                n.key,
                                n.velocity,
                                n.release,
                                n.pan,
                                n.fine_pitch,
                                n.sample_offset,
                                n.mod_x,
                                n.mod_y,
                                n.group,
                                n.muted,
                                n.slide,
                                n.porta
                            ));
                        }
                        p.push_str("</Notes>\n");
                    }
                }
                ClipKind::Audio => {
                    let path = clip.channel.and_then(|c| song.channels().get(c)).and_then(|c| c.instrument).and_then(|i| song.instruments().get(i)).and_then(|i| i.zones.first()).and_then(|z| song.samples().get(z.sample)).and_then(|s| s.path.clone()).unwrap_or_default();
                    p.push_str(&format!("<Audio><File path=\"{}\"/></Audio>\n", xml_escape(&path)));
                }
                ClipKind::Automation => {
                    if let Some(lane) = clip.automation.and_then(|a| song.automations().get(a)) {
                        let parameter = match lane.target {
                            AutomationTarget::MixerVolume { .. } => "volume",
                            AutomationTarget::MixerPan { .. } => "pan",
                            _ => "parameter",
                        };
                        p.push_str(&format!("<Points><Target parameter=\"{}\"/>\n", parameter));
                        for (tick, value) in &lane.points {
                            p.push_str(&format!("<RealPoint time=\"{}\" value=\"{}\"/>\n", *tick as f64 / 960.0, value));
                        }
                        p.push_str("</Points>\n");
                    }
                }
            }
            p.push_str("</Clip>\n");
        }
        p.push_str("</Clips>\n</Lane>\n");
    }
    p.push_str("</Lanes>\n");
    p.push_str("<Markers>\n");
    for m in song.markers() {
        p.push_str(&format!("<Marker time=\"{}\" name=\"{}\"/>\n", m.tick as f64 / 960.0, xml_escape(&m.name)));
    }
    p.push_str("</Markers>\n</Arrangement>\n</Project>\n");

    let meta = format!(
        "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n<MetaData><Title>{}</Title><Artist>{}</Artist><Genre>{}</Genre><Website>{}</Website><Comment>{}</Comment></MetaData>\n",
        xml_escape(&info.title),
        xml_escape(&info.artist),
        xml_escape(&info.genre),
        xml_escape(&info.url),
        xml_escape(&info.comments)
    );
    (p, meta)
}

/// The model as a written `.dawproject` (ZIP of project.xml + metadata.xml).
pub fn export_daw_project(song: &dyn crate::model::ProjectSource) -> Vec<u8> {
    let (project, metadata) = to_xml(song);
    zip::write(&[
        zip::NewEntry { name: "project.xml".into(), data: project.into_bytes() },
        zip::NewEntry { name: "metadata.xml".into(), data: metadata.into_bytes() },
    ])
    .unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::{ClipKind, MarkerInfo, PatternInfo, SongInfo};

    fn project_xml() -> &'static str {
        r#"<?xml version="1.0" encoding="UTF-8"?>
<Project version="1.0">
 <Transport><Tempo value="128"/><TimeSignature numerator="3" denominator="4"/></Transport>
 <Structure>
  <Channel id="master" name="Master" role="master">
   <Devices><Limiter deviceName="Apex Limiter"/></Devices>
  </Channel>
  <Track id="t1" name="Synth" contentType="notes">
   <Channel id="c1" name="Synth" role="regular">
    <Volume value="0.5" unit="linear"/><Pan value="-0.25"/>
    <Devices><Vst3Plugin deviceName="Serum" pluginName="Serum"/><Equalizer deviceName="Equalizer"><Enabled value="false"/></Equalizer></Devices>
   </Channel>
  </Track>
  <Track id="t2" name="Audio" contentType="audio">
   <Channel id="c2" name="Audio" role="regular"/>
  </Track>
 </Structure>
 <Arrangement>
  <Lanes>
   <Lane track="t1">
    <Clips>
     <Clip time="0" duration="4" name="Clip">
      <Notes>
       <Note time="0" duration="1" key="60" vel="1" rel="0.5"/>
       <Note time="2" duration="0.5" key="64" vel="0.5" rel="0.25"/>
      </Notes>
     </Clip>
    </Clips>
   </Lane>
   <Lane track="t2">
    <Clips>
     <Clip time="4" duration="4">
      <Audio><File path="audio/kick.wav"/></Audio>
     </Clip>
    </Clips>
   </Lane>
   <Lane track="t1">
    <Clips>
     <Clip time="0" duration="4">
      <Points><Target parameter="volume"/><RealPoint time="0" value="0.25"/><RealPoint time="2" value="1"/></Points>
     </Clip>
    </Clips>
   </Lane>
  </Lanes>
  <Markers><Marker time="8" name="End"/></Markers>
 </Arrangement>
</Project>"#
    }

    fn zip_bytes() -> Vec<u8> {
        let meta = "<MetaData><Title>Song</Title><Artist>Me</Artist></MetaData>";
        zip::write(&[
            zip::NewEntry { name: "project.xml".into(), data: project_xml().as_bytes().to_vec() },
            zip::NewEntry { name: "metadata.xml".into(), data: meta.as_bytes().to_vec() },
            zip::NewEntry { name: "audio/kick.wav".into(), data: vec![1, 2, 3] },
        ])
        .unwrap()
    }

    #[test]
    fn imports_a_project() {
        let bytes = zip_bytes();
        assert!(is_daw_project_data(&bytes));
        let (song, _) = import_daw_project(&bytes).unwrap();
        assert_eq!(song.info.title, "Song");
        assert_eq!(song.info.artist, "Me");
        assert_eq!(song.info.bpm, 128.0);
        assert_eq!(song.info.numerator, 3);
        assert_eq!(song.tracks.len(), 2);
        assert_eq!(song.channels.len(), 2); // the notes channel and the audio clip channel
        assert_eq!(song.instruments[0].kind, "serum");
        assert_eq!(song.patterns.len(), 1);
        assert_eq!(song.patterns[0].notes.len(), 2);
        assert_eq!(song.patterns[0].notes[1].start, 1920);
        assert!(song.clips.iter().any(|c| c.kind == ClipKind::Audio));
        assert_eq!(song.samples[0].data.as_deref(), Some(&[1, 2, 3][..]));
        assert_eq!(song.automations.len(), 1);
        assert_eq!(song.automations[0].points, vec![(0, 0.25), (1920, 1.0)]);
        assert_eq!(song.markers[0].name, "End");
        assert!(song.mixer_inserts.iter().any(|m| m.index == 0));
        // A device's Enabled/On-Off is its effect's enabled flag.
        let equalizer = song
            .mixer_inserts
            .iter()
            .flat_map(|m| &m.effects)
            .find(|e| e.name == "Equalizer")
            .expect("equalizer");
        assert!(!equalizer.enabled);
        let serum = song
            .mixer_inserts
            .iter()
            .flat_map(|m| &m.effects)
            .find(|e| e.name == "Serum");
        assert!(serum.map(|e| e.enabled).unwrap_or(true));
    }

    #[test]
    fn export_parse_import_round_trip() {
        let mut song = MemoryProject::new();
        song.set_info(SongInfo { title: "T".into(), artist: "A".into(), bpm: 120.0, ..Default::default() });
        let sample = song.add_sample(SampleInfo { name: "s".into(), path: Some("audio/s.wav".into()), ..Default::default() });
        let inst = song.add_instrument(InstrumentInfo { name: "Synth".into(), kind: "synth".into(), zones: vec![ZoneInfo { sample, ..Default::default() }], ..Default::default() });
        let ch = song.add_channel(ChannelInfo { name: "Synth".into(), instrument: Some(inst), ..Default::default() });
        let pat = song.add_pattern(PatternInfo {
            name: "P".into(),
            length_ticks: 1920,
            notes: vec![NoteInfo {
                start: 0,
                length: 960,
                key: 60,
                velocity: 1.0,
                pan: -0.5,
                fine_pitch: 12.0,
                sample_offset: 256,
                mod_x: 0.25,
                mod_y: 0.75,
                group: 3,
                muted: true,
                slide: true,
                porta: true,
                release: 0.5,
                channel: ch,
                ..Default::default()
            }],
            ..Default::default()
        });
        let track = song.add_track(TrackInfo { name: "T1".into(), ..Default::default() });
        song.add_clip(ClipInfo {
            kind: ClipKind::Pattern,
            track,
            pattern: Some(pat),
            length: 960,
            offset: 120,
            offset_fraction: 0.5,
            muted: true,
            gain: 0.75,
            pitch: 3.0,
            stretch: 1.5,
            reversed: true,
            fade_in: 48,
            fade_out: 96,
            fade_in_tension: 0.25,
            fade_out_tension: -0.25,
            ..Default::default()
        });
        song.add_marker(MarkerInfo { tick: 960, name: "M".into(), ..Default::default() });

        let bytes = export_daw_project(&song);
        assert!(is_daw_project_data(&bytes));
        let (back, _) = import_daw_project(&bytes).unwrap();
        assert_eq!(back.info.title, "T");
        assert_eq!(back.info.artist, "A");
        assert_eq!(back.patterns[0].notes.len(), 1);
        assert_eq!(back.patterns[0].name, "P");
        assert_eq!(back.patterns[0].length_ticks, 1920);
        let n = &back.patterns[0].notes[0];
        assert_eq!(n.key, 60);
        assert_eq!(n.pan, -0.5);
        assert_eq!(n.fine_pitch, 12.0);
        assert_eq!(n.sample_offset, 256);
        assert_eq!(n.mod_x, 0.25);
        assert_eq!(n.mod_y, 0.75);
        assert_eq!(n.group, 3);
        assert!(n.muted && n.slide && n.porta);
        assert_eq!(n.release, 0.5);
        let clip = &back.clips[0];
        assert_eq!(clip.offset, 120);
        assert_eq!(clip.offset_fraction, 0.5);
        assert!(clip.muted);
        assert_eq!(clip.gain, 0.75);
        assert_eq!(clip.pitch, 3.0);
        assert_eq!(clip.stretch, 1.5);
        assert!(clip.reversed);
        assert_eq!(clip.fade_in, 48);
        assert_eq!(clip.fade_out, 96);
        assert_eq!(clip.fade_in_tension, 0.25);
        assert_eq!(clip.fade_out_tension, -0.25);
        assert_eq!(back.markers[0].name, "M");
    }
}
