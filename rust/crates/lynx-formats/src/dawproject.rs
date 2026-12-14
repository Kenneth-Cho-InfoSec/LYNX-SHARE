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

/// DAWproject colour (#RRGGBB / #AARRGGBB) as 0xAARRGGBB (0 = none / invalid).
pub fn colour_of(text: &str) -> u32 {
    let t = text.trim().trim_start_matches('#');
    if !t.bytes().all(|b| b.is_ascii_hexdigit()) || (t.len() != 6 && t.len() != 8) {
        return 0;
    }
    u32::from_str_radix(t, 16).map(|v| if t.len() <= 6 { 0xFF00_0000 | v } else { v }).unwrap_or(0)
}

/// 0xAARRGGBB as a DAWproject #RRGGBB colour.
pub fn colour_text(argb: u32) -> String {
    format!("#{:06x}", argb & 0x00FF_FFFF)
}

/// A volume in DAWproject's unit as a linear gain.
pub fn gain_of_volume(value: f64, unit: &str, _max: f64) -> f64 {
    match unit {
        "decibel" => {
            if value <= -200.0 {
                0.0
            } else {
                10f64.powf(value / 20.0)
            }
        }
        "percent" => value / 100.0,
        _ => value.max(0.0), // linear (and normalized read as linear gain)
    }
}

/// A DAWproject pan value as -1..1.
pub fn pan_of_value(value: f64, unit: &str, min: f64, max: f64) -> f64 {
    let p = match unit {
        "percent" => {
            if min < 0.0 {
                value / 100.0
            } else {
                value / 50.0 - 1.0
            }
        }
        "normalized" => {
            if max > min && !(min == 0.0 && max == 1.0) {
                2.0 * (value - min) / (max - min) - 1.0
            } else {
                value * 2.0 - 1.0
            }
        }
        "" if min >= 0.0 => {
            if max > min && !(min == 0.0 && max == 1.0) {
                2.0 * (value - min) / (max - min) - 1.0
            } else {
                value * 2.0 - 1.0
            }
        }
        _ => value,
    };
    p.clamp(-1.0, 1.0)
}

/// A 16-byte COM VST3 class id as 32 uppercase hex digits (FUID order).
pub fn vst3_class_id_text(class_id: [u8; 16]) -> String {
    let f = crate::als::vst3_fields(class_id);
    format!("{:08X}{:08X}{:08X}{:08X}", f[0] as u32, f[1] as u32, f[2] as u32, f[3] as u32)
}

/// Parses a 32-hex-digit (braces/dashes allowed) VST3 class id into 16 COM bytes.
pub fn vst3_class_id_from_text(text: &str) -> Option<[u8; 16]> {
    let hex: String = text.chars().filter(|c| c.is_ascii_hexdigit()).collect();
    if hex.len() != 32 {
        return None;
    }
    let mut f = [0i32; 4];
    for k in 0..4 {
        let v = u32::from_str_radix(&hex[k * 8..(k + 1) * 8], 16).ok()?;
        f[k] = v as i32;
    }
    Some(crate::als::vst3_class_id(f))
}

/// Writes a Steinberg `.vstpreset` container (header + Comp + Cont + List).
pub fn write_vst_preset(class_id: [u8; 16], component: &[u8], controller: &[u8]) -> Vec<u8> {
    let mut out = Vec::with_capacity(48 + component.len() + controller.len() + 8 + 40);
    out.extend_from_slice(b"VST3");
    out.extend_from_slice(&1u32.to_le_bytes());
    out.extend_from_slice(vst3_class_id_text(class_id).as_bytes());
    let list_at = (48 + component.len() + controller.len()) as u64;
    out.extend_from_slice(&list_at.to_le_bytes());
    out.extend_from_slice(component);
    out.extend_from_slice(controller);
    out.extend_from_slice(b"List");
    out.extend_from_slice(&2u32.to_le_bytes());
    out.extend_from_slice(b"Comp");
    out.extend_from_slice(&48u64.to_le_bytes());
    out.extend_from_slice(&(component.len() as u64).to_le_bytes());
    out.extend_from_slice(b"Cont");
    out.extend_from_slice(&((48 + component.len()) as u64).to_le_bytes());
    out.extend_from_slice(&(controller.len() as u64).to_le_bytes());
    out
}

/// Reads a Steinberg `.vstpreset` container into `(class_id, component, controller)`.
pub fn read_vst_preset(f: &[u8]) -> Option<([u8; 16], Vec<u8>, Vec<u8>)> {
    if f.len() < 48 || &f[0..4] != b"VST3" {
        return None;
    }
    let class_id = std::str::from_utf8(&f[8..40]).ok().and_then(vst3_class_id_from_text).unwrap_or([0u8; 16]);
    let list_at = u64::from_le_bytes(f[40..48].try_into().ok()?) as usize;
    if list_at > f.len() || f.len() - list_at < 8 || &f[list_at..list_at + 4] != b"List" {
        return None;
    }
    let count = u32::from_le_bytes(f[list_at + 4..list_at + 8].try_into().ok()?);
    let mut component = Vec::new();
    let mut controller = Vec::new();
    let mut at = list_at + 8;
    for _ in 0..count {
        if at + 20 > f.len() {
            break;
        }
        let offset = u64::from_le_bytes(f[at + 4..at + 12].try_into().ok()?) as usize;
        let size = u64::from_le_bytes(f[at + 12..at + 20].try_into().ok()?) as usize;
        if offset > f.len() || size > f.len() - offset {
            return None;
        }
        let slice = &f[offset..offset + size];
        if &f[at..at + 4] == b"Comp" {
            component = slice.to_vec();
        } else if &f[at..at + 4] == b"Cont" {
            controller = slice.to_vec();
        }
        at += 20;
    }
    Some((class_id, component, controller))
}

/// Builds FL's VST3 wrapper state record (version 1 + 64-byte head + Comp + Cont).
pub fn fl_vst3_state(component: &[u8], controller: &[u8]) -> Vec<u8> {
    let mut out = Vec::new();
    out.extend_from_slice(&1u32.to_le_bytes());
    let push_record = |out: &mut Vec<u8>, id: u32, bytes: &[u8]| {
        out.extend_from_slice(&id.to_le_bytes());
        out.extend_from_slice(&(bytes.len() as u64).to_le_bytes());
        out.extend_from_slice(bytes);
    };
    let mut head = [0u8; 64];
    head[0] = 1;
    push_record(&mut out, 1, &head);
    push_record(&mut out, 3, component);
    push_record(&mut out, 2, controller);
    out
}

/// A clip's pass over its content (`at`: clip-relative start, `[from, to)` in content beats).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Pass {
    pub at: f64,
    pub from: f64,
    pub to: f64,
}

/// Unrolls a clip's loop passes over `[play_start, ...)` for `duration` beats.
pub fn passes_of(duration: f64, play_start: f64, loop_enabled: bool, loop_start: f64, loop_end: f64) -> Vec<Pass> {
    let mut out = Vec::new();
    if !(duration > 1e-12) {
        return out;
    }
    if !loop_enabled || loop_end <= loop_start + 1e-9 || play_start >= loop_end - 1e-12 {
        out.push(Pass { at: 0.0, from: play_start, to: play_start + duration });
        return out;
    }
    let mut at = 0.0;
    let mut from = play_start;
    while at < duration - 1e-9 && out.len() < 4096 {
        let to = loop_end.min(from + (duration - at));
        out.push(Pass { at, from, to });
        at += to - from;
        from = loop_start;
    }
    out
}

/// Format of a foreign plugin referenced in a DAWproject.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ForeignPluginFormat {
    Vst2,
    Vst3,
    Clap,
}

/// A foreign plugin entry extracted from a DAWproject XML.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ForeignPluginUse {
    pub format: ForeignPluginFormat,
    pub name: String,
    pub has_class_id: bool,
    pub class_id: [u8; 16],
    pub vst2_id: u32,
    pub clap_id: String,
    pub instrument: bool,
}

fn collect_foreign_plugins(e: &Element, out: &mut Vec<ForeignPluginUse>) {
    for c in e.children("") {
        let n = c.name();
        if n == "Vst2Plugin" || n == "Vst3Plugin" || n == "ClapPlugin" {
            let name = c.attr("deviceName");
            let id = c.attr("deviceID");
            let instrument = c.attr("deviceRole") == "instrument";
            let entry = match n {
                "Vst3Plugin" => {
                    let parsed = vst3_class_id_from_text(&id);
                    ForeignPluginUse {
                        format: ForeignPluginFormat::Vst3,
                        name,
                        has_class_id: parsed.is_some(),
                        class_id: parsed.unwrap_or([0u8; 16]),
                        vst2_id: 0,
                        clap_id: String::new(),
                        instrument,
                    }
                }
                "Vst2Plugin" => ForeignPluginUse {
                    format: ForeignPluginFormat::Vst2,
                    name,
                    has_class_id: false,
                    class_id: [0u8; 16],
                    vst2_id: id.parse::<i64>().unwrap_or(0) as u32,
                    clap_id: String::new(),
                    instrument,
                },
                _ => ForeignPluginUse {
                    format: ForeignPluginFormat::Clap,
                    name,
                    has_class_id: false,
                    class_id: [0u8; 16],
                    vst2_id: 0,
                    clap_id: id,
                    instrument,
                },
            };
            out.push(entry);
            continue;
        }
        collect_foreign_plugins(&c, out);
    }
}

/// Lists every VST2 / VST3 / CLAP plugin referenced by a DAWproject archive.
pub fn daw_project_foreign_plugins(bytes: &[u8]) -> Vec<ForeignPluginUse> {
    let mut out = Vec::new();
    let Ok(reader) = zip::Reader::open(bytes) else { return out };
    let Ok(project) = reader.extract_name("project.xml", 512 << 20) else { return out };
    let Ok(text) = String::from_utf8(project) else { return out };
    let mut doc = Document::default();
    if doc.parse(text).is_ok() {
        if let Some(root) = doc.root() {
            collect_foreign_plugins(&root, &mut out);
        }
    }
    out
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
            if device.name() == "Devices" {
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
            if let Some(lp) = device.child("LynxParams") {
                // Our exporter's exact parameter spelling.
                for p in lp.children("Param") {
                    let raw = p.attr("value");
                    let value = match p.attr("type").as_str() {
                        "int" => ParamValue::Int(raw.parse().unwrap_or(0)),
                        "bool" => ParamValue::Bool(raw == "true"),
                        "bytes" => ParamValue::Bytes(crate::als::hex_decode(&raw)),
                        "text" => ParamValue::Text(raw),
                        _ => raw.parse::<f64>().map(ParamValue::Float).unwrap_or(ParamValue::Text(raw)),
                    };
                    params.insert(p.attr("name"), value);
                }
            } else {
                self.device_params(&device, "", &mut params);
            }
            params.insert("daw_device".into(), ParamValue::Text(device.name().to_string()));
            let kind = if device.has_attr("LynxKind") && !device.attr("LynxKind").is_empty() {
                device.attr("LynxKind")
            } else {
                kind_name(&name)
            };
            // A device's role says what it is; without one, a notes channel's first device is its instrument.
            let role = device.attr("deviceRole");
            let as_instrument = role == "instrument" || (notes && role != "audioFX" && instrument.is_none());
            if as_instrument && instrument.is_none() {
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
        let track_muted = channel
            .as_ref()
            .and_then(|ch| ch.child("Mute"))
            .map(|v| v.has_attr("value") && v.attr("value") == "true")
            .unwrap_or(false);
        let row = sink.add_track(TrackInfo {
            name: name.clone(),
            audio,
            muted: track_muted,
            kind: if folder {
                TrackKind::Group
            } else if notes {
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
            // The model's volume is FL's fader position, as DawProject.cpp's faderPosition (gain).
            let volume = ch
                .child("Volume")
                .map(|v| crate::band_import::fader_position(gain_of_volume(elem_value(&v, 1.0), &v.attr("unit"), 2.0).min(crate::band_import::MAX_FADER_GAIN as f64) as f32))
                .unwrap_or(1.0);
            let pan = ch
                .child("Pan")
                .map(|v| {
                    pan_of_value(
                        elem_value(&v, 0.0),
                        &v.attr("unit"),
                        num_attr(&v, "min", -1.0),
                        num_attr(&v, "max", 1.0),
                    )
                })
                .unwrap_or(0.0);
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
                    if instrument.is_none() {
                        report.unsupported("Notes track without an instrument", 1);
                    }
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

    fn read_timeline(&mut self, sink: &mut MemoryProject, report: &mut FlpImportReport, e: &Element, track_id: &str, time_unit: &str) {
        let track = if e.has_attr("track") { e.attr("track") } else { track_id.to_string() };
        if e.name() == "Lanes" || e.name() == "Lane" {
            let unit = if e.has_attr("timeUnit") { e.attr("timeUnit") } else { time_unit.to_string() };
            for c in e.children("") {
                self.read_timeline(sink, report, &c, &track, &unit);
            }
            return;
        }
        if e.name() == "Clips" {
            for c in e.children("Clip") {
                self.read_timeline(sink, report, &c, &track, time_unit);
            }
            return;
        }
        if e.name() == "Clip" {
            // A lane's time unit applies to the clip's times (DAWproject's Lanes timeUnit="seconds").
            let to_beats = |v: f64| if time_unit == "seconds" { v * self.bpm / 60.0 } else { v };
            let time = to_beats(num_attr(e, "time", 0.0));
            let mut duration = num_attr(e, "duration", -1.0);
            if duration < 0.0 {
                duration = num_attr(e, "playStop", 0.0) - num_attr(e, "playStart", 0.0);
            }
            duration = to_beats(duration);
            let play_start_beats = to_beats(num_attr(e, "playStart", 0.0));
            let fade_unit = if e.has_attr("fadeTimeUnit") { e.attr("fadeTimeUnit") } else { time_unit.to_string() };
            let bpm = self.bpm;
            let to_beats_fade = |v: f64| if fade_unit == "seconds" { v * bpm / 60.0 } else { v };
            let content = e.children("").into_iter().next();
            let Some(content) = content else { return };
            // The clip fields the content element does not carry.
            let clip_extra = |c: &mut ClipInfo| {
                c.offset = (play_start_beats * 960.0).round() as i64;
                c.muted = e.attr("enable") == "false";
                c.gain = num_attr(e, "gain", 1.0) as f32;
                c.fade_in = (to_beats_fade(num_attr(e, "fadeInTime", 0.0)) * 960.0) as i64;
                c.fade_out = (to_beats_fade(num_attr(e, "fadeOutTime", 0.0)) * 960.0) as i64;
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
                        colour: e.has_attr("colour").then(|| colour_of(&e.attr("colour"))).filter(|c| *c != 0),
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
                        let has_loop = e.has_attr("loopStart") && e.has_attr("loopEnd");
                        let passes = passes_of(
                            duration,
                            play_start_beats,
                            has_loop,
                            to_beats(num_attr(e, "loopStart", 0.0)),
                            to_beats(num_attr(e, "loopEnd", 0.0)),
                        );
                        for pass in passes {
                            let mut clip = ClipInfo {
                                kind: ClipKind::Pattern,
                                track: row,
                                pattern: Some(pid),
                                start: ((time + pass.at) * 960.0).round() as i64,
                                length: ((pass.to - pass.from) * 960.0).round() as i64,
                                ..Default::default()
                            };
                            clip_extra(&mut clip);
                            clip.offset = (pass.from * 960.0).round() as i64;
                            sink.add_clip(clip);
                        }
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
                            action: crate::als_import::marker_action_from(&m.attr("LynxAction")),
                            numerator: m.attr("LynxNumerator").parse().unwrap_or(0),
                            denominator: m.attr("LynxDenominator").parse().unwrap_or(0),
                            arrangement: m.attr("LynxArrangement").parse().unwrap_or(0),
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
                    action: crate::als_import::marker_action_from(&m.attr("LynxAction")),
                    numerator: m.attr("LynxNumerator").parse().unwrap_or(0),
                    denominator: m.attr("LynxDenominator").parse().unwrap_or(0),
                    arrangement: m.attr("LynxArrangement").parse().unwrap_or(0),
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
    if let Some(t) = transport.as_ref() {
        info.key_root = t.attr("LynxKeyRoot").parse().unwrap_or(-1);
        info.key_minor = t.attr("LynxKeyMinor") == "true";
    }
    let bpm = info.bpm;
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
    imp.bpm = bpm;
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
            imp.read_timeline(&mut memory, &mut report, &lanes, "", "");
        }
        if let Some(markers) = arrangement.child("Markers") {
            imp.read_timeline(&mut memory, &mut report, &markers, "", "");
        }
        // Tempo automation is LYNX's tempo lane; meter changes are time-signature markers.
        if let Some(tempo) = arrangement.child("TempoAutomation") {
            let mut points: Vec<(i64, f32)> = tempo
                .children("RealPoint")
                .iter()
                .map(|p| {
                    let bpm = num_attr(p, "value", 120.0).clamp(10.0, 522.0);
                    (((num_attr(p, "time", 0.0)) * 960.0).round() as i64, ((bpm - 10.0) / 512.0) as f32)
                })
                .collect();
            points.sort_by_key(|p| p.0);
            if !points.is_empty() {
                memory.add_automation(AutomationLane { channel: 0, name: "Tempo".into(), target: AutomationTarget::Tempo, muted: false, points });
            }
        }
        if let Some(meter) = arrangement.child("TimeSignatureAutomation") {
            for p in meter.children("TimeSignaturePoint") {
                memory.add_marker(crate::model::MarkerInfo {
                    tick: (num_attr(&p, "time", 0.0) * 960.0).round() as i64,
                    name: String::new(),
                    action: crate::model::MarkerAction::TimeSignature,
                    numerator: num_attr(&p, "numerator", 4.0) as i32,
                    denominator: num_attr(&p, "denominator", 4.0) as i32,
                    arrangement: 0,
                });
            }
        }
        if let Some(sections) = arrangement.child("Sections") {
            for s in sections.children("Section") {
                memory.sections.push(crate::model::SectionInfo {
                    start: s.attr("start").parse().unwrap_or(0),
                    length: s.attr("length").parse().unwrap_or(0),
                    name: s.attr("name"),
                });
            }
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

/// One device in the `<Devices>` list, in the shape the C++ exporter writes (`<Device>` with a
/// `deviceRole` and an `Enabled` child); the parameters ride on `LynxParams` so their names and
/// types survive a round trip through this crate's reader.
fn device_element(name: &str, kind: &str, instrument: bool, enabled: Option<bool>, params: &Params) -> String {
    let mut out = format!(
        "<Device name=\"{}\" deviceName=\"{}\" deviceRole=\"{}\" LynxKind=\"{}\"><Enabled value=\"{}\"/><LynxParams>",
        xml_escape(name),
        xml_escape(name),
        if instrument { "instrument" } else { "audioFX" },
        xml_escape(kind),
        enabled.unwrap_or(true)
    );
    for (k, v) in params {
        let (ty, raw) = match v {
            ParamValue::Float(x) => ("float", x.to_string()),
            ParamValue::Int(x) => ("int", x.to_string()),
            ParamValue::Bool(x) => ("bool", x.to_string()),
            ParamValue::Text(x) => ("text", x.clone()),
            ParamValue::Bytes(x) => ("bytes", crate::als::hex_encode(x, usize::MAX)),
        };
        out.push_str(&format!("<Param name=\"{}\" type=\"{ty}\" value=\"{}\"/>", xml_escape(k), xml_escape(&raw)));
    }
    out.push_str("</LynxParams></Device>\n");
    out
}

/// The model as DAWproject `project.xml` + `metadata.xml`.
pub fn to_xml(song: &dyn crate::model::ProjectSource) -> (String, String) {
    let info = song.info();
    let mut p = String::new();
    p.push_str("<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n<Project version=\"1.0\">\n");
    p.push_str(&format!(
        "<Transport LynxKeyRoot=\"{}\" LynxKeyMinor=\"{}\"><Tempo value=\"{}\"/><TimeSignature numerator=\"{}\" denominator=\"{}\"/></Transport>\n",
        info.key_root, info.key_minor, info.bpm, info.numerator, info.denominator
    ));
    p.push_str("<Structure>\n");
    for (i, track) in song.tracks().iter().enumerate() {
        let content = if track.kind == crate::model::TrackKind::Group {
            "tracks"
        } else if track.audio {
            "audio"
        } else {
            "notes"
        };
        // The track's channels (by mixer track, as the ALS exporter finds them) and its insert.
        let row_channels: Vec<usize> = song
            .channels()
            .iter()
            .enumerate()
            .filter(|(_, c)| (c.mixer_track.max(1) - 1) as usize == i)
            .map(|(ci, _)| ci)
            .collect();
        let insert_index = row_channels
            .first()
            .and_then(|&ci| song.channels().get(ci))
            .map(|c| c.mixer_track.max(0) as usize)
            .unwrap_or(i + 1);
        let insert = song.mixer_inserts().iter().find(|m| m.index == insert_index);
        let colour = insert.map(|m| m.colour).filter(|c| *c != 0).map(|c| format!(" color=\"#{:06x}\"", c & 0xFF_FFFF)).unwrap_or_default();
        p.push_str(&format!("<Track id=\"t{i}\" name=\"{}\" contentType=\"{}\"{colour}>\n", xml_escape(&track.name), content));
        p.push_str(&format!("<Channel id=\"c{i}\" name=\"{}\" role=\"regular\">\n", xml_escape(&track.name)));
        // DAWproject carries a linear gain and a normalized pan; the model a fader position and -1..1.
        p.push_str(&format!(
            "<Volume value=\"{}\" unit=\"linear\" min=\"0\" max=\"2\"/><Pan value=\"{}\" unit=\"normalized\" min=\"0\" max=\"1\"/><Mute value=\"{}\"/>\n",
            crate::band_import::fader_gain(insert.map(|m| m.volume).unwrap_or(1.0)),
            (insert.map(|m| m.pan).unwrap_or(0.0) + 1.0) * 0.5,
            insert.map(|m| m.muted).unwrap_or(false)
        ));
        p.push_str("<Devices>\n");
        for &ci in &row_channels {
            if let Some(inst) = song.channels()[ci].instrument.and_then(|id| song.instruments().get(id)) {
                p.push_str(&device_element(&inst.name, &inst.kind, true, None, &inst.parameters));
            }
        }
        if let Some(insert) = insert {
            for fx in &insert.effects {
                p.push_str(&device_element(&fx.name, &fx.kind, false, Some(fx.enabled), &fx.parameters));
            }
        }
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
            let pat_colour = source_pattern
                .and_then(|p| p.colour)
                .filter(|c| *c != 0)
                .map(|c| format!(" colour=\"#{:06x}\"", c & 0xFF_FFFF))
                .unwrap_or_default();
            p.push_str(&format!(
                "<Clip time=\"{}\" duration=\"{}\" name=\"{}\" patLength=\"{}\"{} playStart=\"{}\" enable=\"{}\" gain=\"{}\" fadeInTime=\"{}\" fadeOutTime=\"{}\" pitch=\"{}\" stretch=\"{}\" reversed=\"{}\" offFrac=\"{}\" fadeInTension=\"{}\" fadeOutTension=\"{}\">\n",
                clip.start as f64 / 960.0,
                clip.length as f64 / 960.0,
                xml_escape(&clip_name),
                pat_length,
                pat_colour,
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
                            // The reader adds the clip's start to each point, so write clip-relative times.
                            p.push_str(&format!("<RealPoint time=\"{}\" value=\"{}\"/>\n", (*tick - clip.start) as f64 / 960.0, value));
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
        p.push_str(&format!(
            "<Marker time=\"{}\" name=\"{}\" LynxAction=\"{}\" LynxNumerator=\"{}\" LynxDenominator=\"{}\" LynxArrangement=\"{}\"/>\n",
            m.tick as f64 / 960.0,
            xml_escape(&m.name),
            crate::als_export::marker_action_text(&m.action),
            m.numerator,
            m.denominator,
            m.arrangement
        ));
    }
    p.push_str("</Markers>\n");
    if !song.sections().is_empty() {
        p.push_str("<Sections>\n");
        for s in song.sections() {
            p.push_str(&format!("<Section start=\"{}\" length=\"{}\" name=\"{}\"/>\n", s.start, s.length, xml_escape(&s.name)));
        }
        p.push_str("</Sections>\n");
    }
    p.push_str("</Arrangement>\n</Project>\n");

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

    fn zip_files(files: &[(&str, &[u8])]) -> Vec<u8> {
        let entries: Vec<zip::NewEntry> = files.iter().map(|(n, d)| zip::NewEntry { name: n.to_string(), data: d.to_vec() }).collect();
        zip::write(&entries).unwrap()
    }

    // DawProject190jfTests.inc dawproject190jf_robustness
    #[test]
    fn broken_projects_fail_cleanly() {
        let fails = |bytes: &[u8]| {
            let e = import_daw_project(bytes).unwrap_err();
            !e.is_empty()
        };
        assert!(fails(&[]));
        assert!(fails(b"this is not a zip file at all, just text"));
        assert!(fails(&zip_files(&[("metadata.xml", b"<MetaData/>")]))); // no project.xml
        assert!(fails(&zip_files(&[("project.xml", b"<Project><Structure></Project>")]))); // malformed
        assert!(fails(&zip_files(&[("project.xml", b"<Ableton/>")]))); // not a project
        let good = zip_files(&[("project.xml", project_xml().as_bytes())]);
        assert!(import_daw_project(&good).is_ok());
        assert!(fails(&good[..good.len() / 2])); // truncated
        assert!(!is_daw_project_data(&good[..good.len() / 2]));
        assert!(!is_daw_project_data(&[]));
        // every seventh byte flipped: an error or a song, never a crash
        let (mut songs, mut errors) = (0, 0);
        for i in (0..good.len()).step_by(7) {
            let mut bad = good.clone();
            bad[i] ^= 0x5A;
            match import_daw_project(&bad) {
                Ok(_) => songs += 1,
                Err(_) => errors += 1,
            }
        }
        assert!(songs + errors > 100 && errors > 0);
    }

    #[test]
    fn colour_and_pan_helpers() {
        assert_eq!(colour_of("#ff8040"), 0xFFFF8040);
        assert_eq!(colour_of("#80FF8040"), 0x80FF8040);
        assert_eq!(colour_of("bad"), 0);
        assert_eq!(colour_text(0x80FF8040), "#ff8040");

        assert!((gain_of_volume(-6.0, "decibel", 1.0) - 0.501187).abs() < 1e-4);
        assert_eq!(gain_of_volume(50.0, "percent", 1.0), 0.5);
        assert_eq!(gain_of_volume(0.5, "normalized", 2.0), 0.5);
        assert!((pan_of_value(0.25, "linear", -1.0, 1.0) - 0.25).abs() < 1e-9);
        assert!((pan_of_value(75.0, "percent", 0.0, 100.0) - 0.5).abs() < 1e-9);
        assert!((pan_of_value(0.0, "normalized", 0.0, 1.0) + 1.0).abs() < 1e-9);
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

    // DawProject190jfTests.inc dawproject190jf_xml_escaping
    #[test]
    fn exported_text_is_escaped_and_read_back() {
        let mut song = MemoryProject::new();
        song.set_info(SongInfo {
            title: "Night <Drive> & \"Co\"".into(),
            comments: "line one\nline two".into(),
            ..Default::default()
        });
        let bytes = export_daw_project(&song);
        let z = zip::Reader::open(&bytes).unwrap();
        let meta = String::from_utf8(z.extract_name("metadata.xml", usize::MAX).unwrap()).unwrap();
        assert!(meta.contains("<Title>Night &lt;Drive&gt; &amp; &quot;Co&quot;</Title>"), "{meta}");
        assert!(meta.contains("line one&#10;line two"), "{meta}");
        let (back, _) = import_daw_project(&bytes).unwrap();
        assert_eq!(back.info.title, "Night <Drive> & \"Co\"");
        assert_eq!(back.info.comments, "line one\nline two");
    }

    #[test]
    fn devices_mixer_automation_and_markers_round_trip() {
        use crate::model::{AutomationLane, AutomationTarget, EffectInfo, MixerInsertInfo, ParamValue, SectionInfo, TrackKind};
        let mut song = MemoryProject::new();
        song.set_info(SongInfo { bpm: 120.0, key_root: 6, key_minor: true, ..Default::default() });
        let mut inst_params = crate::model::Params::new();
        inst_params.insert("cutoff".into(), ParamValue::Float(800.0));
        let inst = song.add_instrument(InstrumentInfo { name: "Keys".into(), kind: "synth".into(), parameters: inst_params, ..Default::default() });
        let ch = song.add_channel(ChannelInfo { name: "Keys".into(), instrument: Some(inst), mixer_track: 1, kind: "instrument".into(), ..Default::default() });
        let track = song.add_track(TrackInfo { name: "Keys".into(), kind: TrackKind::Instrument, ..Default::default() });
        let mut fx_params = crate::model::Params::new();
        fx_params.insert("threshold".into(), ParamValue::Float(-12.0));
        song.set_mixer_insert(MixerInsertInfo {
            index: 1,
            name: "Keys".into(),
            volume: 0.6,
            pan: -0.25,
            muted: true,
            effects: vec![EffectInfo { name: "Comp".into(), kind: "compressor".into(), enabled: false, parameters: fx_params, ..Default::default() }],
            ..Default::default()
        });
        song.add_automation(AutomationLane {
            channel: ch,
            name: "volume".into(),
            target: AutomationTarget::MixerVolume { insert: 1 },
            points: vec![(960, 0.25), (2880, 1.0)],
            ..Default::default()
        });
        let lane = song.automations.len() - 1;
        song.add_clip(ClipInfo { kind: ClipKind::Automation, track, automation: Some(lane), start: 960, length: 1920, ..Default::default() });
        song.add_marker(MarkerInfo {
            tick: 1920,
            name: "Sig".into(),
            action: crate::model::MarkerAction::TimeSignature,
            numerator: 7,
            denominator: 8,
            arrangement: 1,
        });
        song.add_section(SectionInfo { start: 0, length: 3840, name: "Intro".into() });

        let (back, _) = import_daw_project(&export_daw_project(&song)).unwrap();
        assert_eq!((back.info.key_root, back.info.key_minor), (6, true));
        assert_eq!(back.instruments[0].kind, "synth");
        assert_eq!(back.instruments[0].parameters["cutoff"], ParamValue::Float(800.0));
        let insert = back.mixer_inserts.iter().find(|m| m.index == 1).expect("insert 1");
        assert_eq!(insert.volume, 0.6f32);
        assert_eq!(insert.pan, -0.25f32);
        assert!(insert.muted);
        assert!(back.tracks[0].muted);
        let fx = &insert.effects[0];
        assert_eq!((fx.name.as_str(), fx.kind.as_str()), ("Comp", "compressor"));
        assert!(!fx.enabled);
        assert_eq!(fx.parameters["threshold"], ParamValue::Float(-12.0));
        // Automation points are clip-relative on disk, absolute again after import.
        let lane = back.automations.iter().find(|a| matches!(a.target, AutomationTarget::MixerVolume { insert: 1 })).expect("volume lane");
        assert_eq!(lane.points, vec![(960, 0.25), (2880, 1.0)]);
        assert_eq!(back.markers[0].action, crate::model::MarkerAction::TimeSignature);
        assert_eq!((back.markers[0].numerator, back.markers[0].denominator, back.markers[0].arrangement), (7, 8, 1));
        assert_eq!(back.sections[0].name, "Intro");
        assert_eq!((back.sections[0].start, back.sections[0].length), (0, 3840));
    }

    #[test]
    fn foreign_device_elements_import_by_role() {
        // The shape the C++ exporter writes: <Device deviceRole="instrument"> with RealParameters.
        let xml = project_xml().replace(
            r#"<Vst3Plugin deviceName="Serum" pluginName="Serum"/>"#,
            r#"<Device deviceName="Serum" deviceRole="instrument"><Parameters><RealParameter parameterID="7" value="0.5"/></Parameters></Device>"#,
        );
        let bytes = zip::write(&[
            zip::NewEntry { name: "project.xml".into(), data: xml.into_bytes() },
            zip::NewEntry { name: "metadata.xml".into(), data: "<MetaData/>".into() },
        ])
        .unwrap();
        let (song, _) = import_daw_project(&bytes).unwrap();
        assert_eq!(song.instruments[0].kind, "serum");
        assert_eq!(song.instruments[0].parameters["Device_Parameters_RealParameter_parameterID"], ParamValue::Float(7.0));
    }

    #[test]
    fn vst_preset_and_fl_vst3_state_round_trip() {
        let cls = crate::als::vst3_class_id([0x12345678, 0x9ABCDEF0u32 as i32, 0x0F1E2D3C, 0x4B5A6978]);
        assert_eq!(vst3_class_id_text(cls), "123456789ABCDEF00F1E2D3C4B5A6978");
        assert_eq!(vst3_class_id_from_text("{12345678-9ABC-DEF0-0F1E-2D3C4B5A6978}"), Some(cls));
        assert_eq!(vst3_class_id_from_text("1234"), None);

        let comp = [1u8, 2, 3, 4, 5];
        let cont = [6u8, 7];
        let preset = write_vst_preset(cls, &comp, &cont);
        assert_eq!(preset.len(), 48 + 5 + 2 + 8 + 2 * 20);
        assert_eq!(&preset[0..4], b"VST3");
        let (read_cls, c2, k2) = read_vst_preset(&preset).expect("valid vstpreset");
        assert_eq!(read_cls, cls);
        assert_eq!(c2, comp);
        assert_eq!(k2, cont);
        assert!(read_vst_preset(b"VST").is_none());

        let fl = fl_vst3_state(&comp, &cont);
        assert_eq!(u32::from_le_bytes(fl[0..4].try_into().unwrap()), 1);
        assert_eq!(u32::from_le_bytes(fl[4..8].try_into().unwrap()), 1);
        assert_eq!(u64::from_le_bytes(fl[8..16].try_into().unwrap()), 64);
        assert_eq!(fl[16], 1);
        let rec3 = 4 + 12 + 64;
        assert_eq!(u32::from_le_bytes(fl[rec3..rec3 + 4].try_into().unwrap()), 3);
        assert_eq!(&fl[rec3 + 12..rec3 + 12 + comp.len()], &comp);
        let rec2 = rec3 + 12 + comp.len();
        assert_eq!(u32::from_le_bytes(fl[rec2..rec2 + 4].try_into().unwrap()), 2);
        assert_eq!(&fl[rec2 + 12..rec2 + 12 + cont.len()], &cont);
    }

    #[test]
    fn passes_of_and_looped_clips_unroll() {
        assert!(passes_of(0.0, 0.0, false, 0.0, 4.0).is_empty());
        assert_eq!(
            passes_of(4.0, 1.0, false, 0.0, 2.0),
            vec![Pass { at: 0.0, from: 1.0, to: 5.0 }]
        );
        assert_eq!(
            passes_of(5.0, 1.0, true, 0.0, 2.0),
            vec![
                Pass { at: 0.0, from: 1.0, to: 2.0 },
                Pass { at: 1.0, from: 0.0, to: 2.0 },
                Pass { at: 3.0, from: 0.0, to: 2.0 },
            ]
        );

        let xml = project_xml().replace(
            r#"<Clip time="0" duration="4" name="Clip">"#,
            r#"<Clip time="0" duration="6" playStart="1" loopStart="0" loopEnd="2" name="LoopClip">"#,
        );
        let bytes = zip::write(&[
            zip::NewEntry { name: "project.xml".into(), data: xml.into_bytes() },
            zip::NewEntry { name: "metadata.xml".into(), data: "<MetaData/>".into() },
        ])
        .unwrap();
        let (song, _) = import_daw_project(&bytes).unwrap();
        let pat_clips: Vec<_> = song.clips.iter().filter(|c| c.kind == ClipKind::Pattern).collect();
        assert_eq!(pat_clips.len(), 4);
        assert_eq!((pat_clips[0].start, pat_clips[0].length, pat_clips[0].offset), (0, 960, 960));
        assert_eq!((pat_clips[1].start, pat_clips[1].length, pat_clips[1].offset), (960, 1920, 0));
        assert_eq!((pat_clips[2].start, pat_clips[2].length, pat_clips[2].offset), (2880, 1920, 0));
        assert_eq!((pat_clips[3].start, pat_clips[3].length, pat_clips[3].offset), (4800, 960, 0));
    }

    // DawProject190jfTests.inc dawproject190jf_handmade_features: seconds lanes, a normalized pan, the tempo map and
    // a meter change.
    #[test]
    fn handmade_project_reads_seconds_pan_tempo_and_meter() {
        let xml = r#"<?xml version="1.0" encoding="UTF-8"?>
<Project version="1.0">
 <Transport><Tempo value="120"/><TimeSignature numerator="7" denominator="8"/></Transport>
 <Structure>
  <Track id="gtr" name="Guitar" contentType="audio">
   <Channel id="gtrCh" role="regular">
    <Devices><Equalizer deviceName="EQ" deviceRole="audioFX"/></Devices>
    <Pan unit="normalized" min="0" max="1" value="0.25"/>
    <Volume unit="linear" value="0.5"/>
   </Channel>
  </Track>
 </Structure>
 <Arrangement>
  <Lanes>
   <Lanes track="gtr" timeUnit="seconds">
    <Clips>
     <Clip time="1" duration="2" playStart="0.5" fadeTimeUnit="seconds" fadeInTime="0.25">
      <Audio><File path="takes/gtr.wav"/></Audio>
     </Clip>
    </Clips>
   </Lanes>
  </Lanes>
  <TempoAutomation unit="bpm"><RealPoint time="0" value="120"/><RealPoint time="8" value="180"/></TempoAutomation>
  <TimeSignatureAutomation><TimeSignaturePoint time="14" numerator="4" denominator="4"/></TimeSignatureAutomation>
 </Arrangement>
</Project>"#;
        let bytes = zip::write(&[zip::NewEntry { name: "project.xml".into(), data: xml.as_bytes().to_vec() }]).unwrap();
        let (song, _) = import_daw_project(&bytes).unwrap();
        assert_eq!(song.info.numerator, 7);
        // A normalized pan 0.25 over 0..1 is -0.5; the volume is FL's fader position of the linear gain.
        assert!((song.mixer_inserts[0].pan + 0.5).abs() < 1e-6);
        assert!((song.mixer_inserts[0].volume - crate::band_import::fader_position(0.5)).abs() < 1e-6);
        // The guitar's seconds lane at 120 BPM: 1 s = beat 2, 2 s = 4 beats, 0.5 s offset, 0.25 s fade.
        let clip = song.clips.iter().find(|c| c.kind == ClipKind::Audio).unwrap();
        assert_eq!((clip.start, clip.length, clip.offset, clip.fade_in), (1920, 3840, 960, 480));
        let tempo = song.automations.iter().find(|a| a.target == crate::model::AutomationTarget::Tempo).unwrap();
        assert_eq!(tempo.points.len(), 2);
        assert_eq!(tempo.points[1].0, 7680);
        assert!((tempo.points[1].1 - (180.0f32 - 10.0) / 512.0).abs() < 1e-6);
        assert!(song.markers.iter().any(|m| m.tick == 13440
            && m.action == crate::model::MarkerAction::TimeSignature
            && (m.numerator, m.denominator) == (4, 4)));
    }

    // DawProject190jfTests.inc dawproject190jf_what_does_not_map: what the reader leaves out is counted, not dropped.
    #[test]
    fn what_does_not_map_is_reported() {
        let xml = r#"<Project version="1.0"><Structure>
 <Track id="t" name="Synth" contentType="notes"><Channel id="c" role="regular"><Devices/></Channel></Track>
</Structure><Arrangement><Lanes><Lanes track="t"><Clips>
 <Clip time="0" duration="1"><Video/></Clip>
</Clips></Lanes></Lanes></Arrangement></Project>"#;
        let bytes = zip::write(&[zip::NewEntry { name: "project.xml".into(), data: xml.as_bytes().to_vec() }]).unwrap();
        let (_song, report) = import_daw_project(&bytes).unwrap();
        assert!(report.unsupported.contains_key("Notes track without an instrument"));
        assert!(report.not_reproduced.keys().any(|k| k.contains("Video")));
    }

    #[test]
    fn foreign_plugins_are_collected() {
        let xml = project_xml().replace(
            r#"<Vst3Plugin deviceName="Serum" pluginName="Serum"/>"#,
            r#"<Vst3Plugin deviceName="Serum" deviceRole="instrument" deviceID="123456789ABCDEF00F1E2D3C4B5A6978"/><Vst2Plugin deviceName="OTT" deviceRole="audioFX" deviceID="1330926624"/><ClapPlugin deviceName="Surge XT" deviceRole="instrument" deviceID="org.surge-synth-team.surge-xt"/>"#,
        );
        let bytes = zip::write(&[
            zip::NewEntry { name: "project.xml".into(), data: xml.into_bytes() },
            zip::NewEntry { name: "metadata.xml".into(), data: "<MetaData/>".into() },
        ])
        .unwrap();
        let plugins = daw_project_foreign_plugins(&bytes);
        assert_eq!(plugins.len(), 3);
        assert_eq!((plugins[0].format, plugins[0].name.as_str(), plugins[0].has_class_id, plugins[0].instrument), (ForeignPluginFormat::Vst3, "Serum", true, true));
        assert_eq!((plugins[1].format, plugins[1].name.as_str(), plugins[1].vst2_id, plugins[1].instrument), (ForeignPluginFormat::Vst2, "OTT", 1330926624, false));
        assert_eq!((plugins[2].format, plugins[2].name.as_str(), plugins[2].clap_id.as_str(), plugins[2].instrument), (ForeignPluginFormat::Clap, "Surge XT", "org.surge-synth-team.surge-xt", true));
    }
}
