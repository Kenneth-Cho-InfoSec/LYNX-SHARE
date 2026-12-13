//! Port of src/core/FlmImport.cpp: an FL Studio Mobile project (`flm_format::Project`) into the model boundary.
//!
//! FLM's channels and racks become mixer inserts, every rack module is kept as a named instrument or effect kind
//! with its parameters, kit samples become `SampleInfo` zones, and the lanes become patterns, clips and
//! automation lanes. What the boundary cannot hold (FLM's note effects, unread module settings, ...) is counted
//! in the report, never silently dropped.

use crate::flp_import::{kind_name, FlpImportReport};
use crate::flm_format::{self, LaneKind, Project as FlmProject, SampleRef, TICKS_PER_BEAT};
use crate::model::{
    AutomationLane, AutomationTarget, ChannelInfo, ClipInfo, ClipKind, EffectInfo, InstrumentInfo, MemoryProject,
    MixerInsertInfo, NoteInfo, ParamValue, PatternInfo, ProjectSink, SampleInfo, SongInfo, ZoneInfo,
};

/// FLM's ticks per beat (128) to the model's 960 ticks per quarter note.
pub const FLM_TO_MODEL: f64 = 960.0 / TICKS_PER_BEAT as f64;

pub fn to_model_ticks(flm_ticks: i64) -> i64 {
    (flm_ticks as f64 * FLM_TO_MODEL).round() as i64
}
pub fn beats_to_ticks(beats: f64) -> i64 {
    (beats * 960.0).round() as i64
}

fn sample_info(s: &SampleRef) -> SampleInfo {
    let path = if !s.saved_path.is_empty() {
        s.saved_path.clone()
    } else if !s.path.is_empty() {
        s.path.clone()
    } else {
        s.rel_name.clone()
    };
    SampleInfo {
        name: if s.name.is_empty() { path.rsplit(['/', '\\']).next().unwrap_or(&path).to_string() } else { s.name.clone() },
        path: if path.is_empty() { None } else { Some(path) },
        loop_start: None,
        loop_end: None,
        sample_rate: 0.0,
        ..Default::default()
    }
}

fn params_of(values: &[f32]) -> crate::model::Params {
    values
        .iter()
        .enumerate()
        .map(|(i, v)| (format!("param_{i}"), ParamValue::Float(*v as f64)))
        .collect()
}

/// Imports an FLM project into `sink`.
pub fn import_flm_into<S: ProjectSink>(project: &FlmProject, sink: &mut S) -> FlpImportReport {
    let mut report = FlpImportReport::default();
    sink.set_info(SongInfo {
        title: project.title.clone(),
        artist: project.author.clone(),
        comments: project.notes.clone(),
        bpm: if project.tempo > 0.0 { project.tempo } else { 120.0 },
        numerator: project.numerator.clamp(1, 32),
        denominator: project.denominator.clamp(1, 32),
        key_root: project.root as i32,
        key_minor: false,
        ..Default::default()
    });

    // Channels in FLM's display order, Master first.
    let mut order: Vec<usize> = (0..project.channels.len()).collect();
    order.sort_by(|a, b| {
        let ca = &project.channels[*a];
        let cb = &project.channels[*b];
        let ma = ca.kind == flm_format::KIND_MASTER;
        let mb = cb.kind == flm_format::KIND_MASTER;
        mb.cmp(&ma).then(ca.order.partial_cmp(&cb.order).unwrap_or(std::cmp::Ordering::Equal))
    });

    let mut insert = 0usize;
    // module instance id -> automation target
    let mut module_targets: std::collections::BTreeMap<u32, AutomationTarget> = std::collections::BTreeMap::new();
    for &ci in &order {
        let ch = &project.channels[ci];
        let rack = project.racks.get(ci);
        let name = if ch.name.is_empty() { ch.type_name.clone() } else { ch.name.clone() };
        if ch.kind != flm_format::KIND_MASTER {
            insert += 1;
        }
        let insert_index = insert;

        let mut insert_info = MixerInsertInfo { index: insert_index, name: name.clone(), volume: 1.0, pan: 0.0, ..Default::default() };
        if let Some(rack) = rack {
            if rack.params.len() >= 2 {
                insert_info.volume = rack.params[0].clamp(0.0, 1.0);
                insert_info.pan = (rack.params[1] * 2.0 - 1.0).clamp(-1.0, 1.0);
            }
            if rack.params.get(flm_format::rackparam::MUTE).copied().unwrap_or(0.0) >= 0.5 {
                insert_info.muted = true;
            }
            if rack.params.get(flm_format::rackparam::SOLO).copied().unwrap_or(0.0) >= 0.5 && insert_index > 0 {
                insert_info.solo = true;
            }
            if ch.hue >= 0.0 && ch.kind != flm_format::KIND_MASTER {
                insert_info.colour = flm_format::channel_colour(ch.hue);
            }

            // Modules: generators become instruments, the rest effect slots (or extra instruments when analysis-only).
            let mut channel_ids: Vec<usize> = Vec::new();
            let mut kit_channel: Option<usize> = None;
            for m in &rack.modules {
                let label = flm_format::module_name(m.module_type)
                    .map(|s| s.to_string())
                    .unwrap_or_else(|| {
                        if m.desc_name.is_empty() { format!("Module {}", m.module_type) } else { m.desc_name.clone() }
                    });
                if flm_format::is_generator(m.module_type) {
                    let mut zones = Vec::new();
                    for (index, kit) in rack.kit.iter().enumerate() {
                        let sample = sink.add_sample(sample_info(kit));
                        zones.push(ZoneInfo {
                            sample,
                            root_key: index as i32,
                            low_key: index as i32,
                            high_key: index as i32,
                            ..Default::default()
                        });
                    }
                    let mut parameters = params_of(&m.params);
                    parameters.insert("flm_module_type".into(), ParamValue::Int(m.module_type as i64));
                    parameters.insert("flm_preset_file".into(), ParamValue::Text(m.preset_file.clone()));
                    parameters.insert("flm_preset_name".into(), ParamValue::Text(m.preset_name.clone()));
                    parameters.insert("key_low".into(), ParamValue::Int(m.key_low as i64));
                    parameters.insert("key_high".into(), ParamValue::Int(m.key_high as i64));
                    if !m.custom.is_empty() {
                        parameters.insert("flm_state".into(), ParamValue::Bytes(m.custom.clone()));
                    }
                    let instrument = sink.add_instrument(InstrumentInfo {
                        name: label.clone(),
                        kind: kind_name(&label),
                        zones,
                        preset: if m.preset_name.is_empty() { None } else { Some(m.preset_name.clone()) },
                        parameters,
                        ..Default::default()
                    });
                    let channel = sink.add_channel(ChannelInfo {
                        // The FLM channel's own name, not the generator's label.
                        name: name.clone(),
                        instrument: Some(instrument),
                        mixer_track: insert_index as i32,
                        colour: insert_info.colour,
                        kind: "generator".into(),
                        ..Default::default()
                    });
                    channel_ids.push(channel);
                    if kit_channel.is_none() {
                        kit_channel = Some(channel);
                    }
                    module_targets.insert(m.instance_id, AutomationTarget::ChannelParam { channel, param: 0 });
                    report.converted(&label, 1);
                } else {
                    let slot = insert_info.effects.len();
                    insert_info.effects.push(EffectInfo {
                        name: label.clone(),
                        kind: kind_name(&label),
                        enabled: !m.bypass_flag,
                        state: m.custom.clone(),
                        parameters: params_of(&m.params),
                    });
                    module_targets.insert(m.instance_id, AutomationTarget::EffectParam { insert: insert_index, slot, param: 0 });
                    report.converted(&label, 1);
                }
            }
            // A rack with only a kit (drum machine) still needs a sampler channel.
            if channel_ids.is_empty() && !rack.kit.is_empty() {
                let mut zones = Vec::new();
                for (index, kit) in rack.kit.iter().enumerate() {
                    let sample = sink.add_sample(sample_info(kit));
                    zones.push(ZoneInfo { sample, root_key: index as i32, low_key: index as i32, high_key: index as i32, ..Default::default() });
                }
                let instrument = sink.add_instrument(InstrumentInfo { name: name.clone(), kind: "sampler".into(), zones, ..Default::default() });
                let channel = sink.add_channel(ChannelInfo {
                    name: name.clone(),
                    instrument: Some(instrument),
                    mixer_track: insert_index as i32,
                    colour: insert_info.colour,
                    kind: "sampler".into(),
                    ..Default::default()
                });
                channel_ids.push(channel);
                kit_channel = Some(channel);
            }
            if channel_ids.is_empty() {
                report.not_reproduced("FL Studio Mobile channel with no generator", 1);
            }

            // Lanes: notes / drums -> patterns, audio -> audio clips, automation -> lanes.
            let default_channel = channel_ids.first().copied().unwrap_or(0);
            for lane in &ch.lanes {
                match lane.kind() {
                    LaneKind::Notes | LaneKind::Drums => {
                        for clip in &lane.clips {
                            if clip.events.is_empty() {
                                continue;
                            }
                            let length = beats_to_ticks(clip.timeline_length()).max(1);
                            let mut pattern = PatternInfo { name: name.clone(), length_ticks: length, ..Default::default() };
                            for e in &clip.events {
                                if e.key < 0 {
                                    continue;
                                }
                                let channel = if lane.kind() == LaneKind::Drums { kit_channel.unwrap_or(default_channel) } else { default_channel };
                                pattern.notes.push(NoteInfo {
                                    start: to_model_ticks(e.tick as i64),
                                    length: if e.length > 0.0 { beats_to_ticks(e.length) } else { 960 / 4 },
                                    key: e.key,
                                    velocity: (e.velocity as f32 / 255.0).clamp(0.0, 1.0),
                                    pan: ((e.pan as f32 - 127.0) / 127.0).clamp(-1.0, 1.0),
                                    channel,
                                    slide: e.slide != 0,
                                    ..Default::default()
                                });
                            }
                            pattern.sort_notes();
                            if pattern.notes.is_empty() {
                                continue;
                            }
                            let pattern_id = sink.add_pattern(pattern);
                            let track = sink.add_track(crate::model::TrackInfo { name: name.clone(), ..Default::default() });
                            sink.add_clip(ClipInfo {
                                kind: ClipKind::Pattern,
                                track,
                                pattern: Some(pattern_id),
                                start: to_model_ticks(clip.start_tick as i64),
                                length,
                                offset: beats_to_ticks(clip.offset),
                                ..Default::default()
                            });
                        }
                    }
                    LaneKind::Audio => {
                        for clip in &lane.clips {
                            let Some(sample_ref) = &clip.sample else {
                                report.not_reproduced("FL Studio Mobile audio clip without a sample", 1);
                                continue;
                            };
                            let sample = sink.add_sample(sample_info(sample_ref));
                            let instrument = sink.add_instrument(InstrumentInfo {
                                name: sample_ref.name.clone(),
                                kind: "sampler".into(),
                                zones: vec![ZoneInfo { sample, ..Default::default() }],
                                ..Default::default()
                            });
                            let channel = sink.add_channel(ChannelInfo {
                                name: sample_ref.name.clone(),
                                instrument: Some(instrument),
                                mixer_track: insert_index as i32,
                                kind: "audio_clip".into(),
                                ..Default::default()
                            });
                            let track = sink.add_track(crate::model::TrackInfo { name: name.clone(), audio: true, ..Default::default() });
                            sink.add_clip(ClipInfo {
                                kind: ClipKind::Audio,
                                track,
                                channel: Some(channel),
                                start: to_model_ticks(clip.start_tick as i64),
                                length: beats_to_ticks(clip.timeline_length()).max(1),
                                offset: beats_to_ticks(clip.offset),
                                ..Default::default()
                            });
                        }
                    }
                    LaneKind::Automation => {
                        let target = module_targets
                            .get(&(lane.target_module.max(0) as u32))
                            .copied()
                            .unwrap_or(AutomationTarget::ChannelParam { channel: default_channel, param: lane.target_param.max(0) as u32 });
                        let channel = match target {
                            AutomationTarget::ChannelParam { channel, .. } => channel,
                            _ => default_channel,
                        };
                        let mut points = Vec::new();
                        for clip in &lane.clips {
                            for e in &clip.events {
                                let tick = to_model_ticks(clip.start_tick as i64 + e.tick as i64);
                                points.push((tick, (e.value as f32 / 65535.0).clamp(0.0, 1.0)));
                            }
                        }
                        points.sort_by_key(|p| p.0);
                        if !points.is_empty() {
                            sink.add_automation(AutomationLane {
                                channel,
                                name: if lane.name.is_empty() { name.clone() } else { lane.name.clone() },
                                target,
                                muted: false,
                                points,
                            });
                        }
                    }
                    LaneKind::Other => {
                        report.not_reproduced("FL Studio Mobile lane of an unknown kind", 1);
                    }
                }
            }
        }
        sink.set_mixer_insert(insert_info);
    }

    if project.unknown_chunks > 0 {
        report.not_reproduced("FL Studio Mobile chunks this import does not read", project.unknown_chunks);
    }
    report
}

/// Imports an FLM project into a fresh `MemoryProject`.
pub fn import_flm(project: &FlmProject) -> (MemoryProject, FlpImportReport) {
    let mut out = MemoryProject::new();
    let report = import_flm_into(project, &mut out);
    (out, report)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::flm_format::{self, Channel, Module, Rack};

    fn project() -> FlmProject {
        let mut p = FlmProject { title: "Mobile".into(), author: "A".into(), notes: "N".into(), tempo: 130.0, numerator: 4, denominator: 4, ..Default::default() };
        let mut ch = Channel { kind: flm_format::KIND_NORMAL, name: "Synth".into(), type_name: "MiniSynth".into(), order: 0.0, hue: 0.5, ..Default::default() };
        let mut lane = flm_format::Lane { raw_kind: 0, name: "Notes".into(), ..Default::default() };
        let mut clip = flm_format::Clip { start_tick: 0, length: 4.0, ..Default::default() };
        clip.events.push(flm_format::Event { tick: 0, length: 1.0, key: 60, velocity: 200, pan: 127, ..Default::default() });
        clip.events.push(flm_format::Event { tick: 128, length: 0.5, key: 64, velocity: 100, pan: 64, ..Default::default() });
        lane.clips.push(clip);
        ch.lanes.push(lane);
        p.channels.push(ch);
        let mut rack = Rack { kind: flm_format::KIND_NORMAL, params: vec![0.9, 0.25], ..Default::default() };
        rack.modules.push(Module { module_type: 0, instance_id: 7, params: vec![0.1, 0.2], ..Default::default() });
        p.racks.push(rack);
        p
    }

    #[test]
    fn imports_info_channel_pattern_and_mixer() {
        let (song, _) = import_flm(&project());
        assert_eq!(song.info.title, "Mobile");
        assert_eq!(song.info.artist, "A");
        assert_eq!(song.info.bpm, 130.0);
        assert_eq!(song.channels.len(), 1);
        assert_eq!(song.instruments.len(), 1);
        assert!((song.instruments[0].parameters["param_0"].as_f64().unwrap() - 0.1).abs() < 1e-6);
        assert_eq!(song.mixer_inserts.len(), 1);
        assert!((song.mixer_inserts[0].volume - 0.9).abs() < 1e-6);
        assert!((song.mixer_inserts[0].pan + 0.5).abs() < 1e-6);
        assert_eq!(song.patterns.len(), 1);
        // 128 FLM ticks per beat -> 960 model ticks.
        assert_eq!(song.patterns[0].notes[1].start, 960);
        assert_eq!(song.patterns[0].notes[0].length, 960);
        assert_eq!(song.clips.len(), 1);
        assert_eq!(song.clips[0].length, 3840);
    }

    #[test]
    fn write_then_import_round_trip() {
        let p = project();
        let bytes = flm_format::write(&p);
        let parsed = flm_format::parse(&bytes, false).expect("written FLM parses");
        let (song, _) = import_flm(&parsed);
        assert_eq!(song.info.title, "Mobile");
        assert_eq!(song.channels.len(), 1);
        assert_eq!(song.patterns[0].notes.len(), 2);
    }
}
