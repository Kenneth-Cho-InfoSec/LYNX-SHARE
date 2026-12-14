//! Port of src/core/FlpImport.cpp: an FL Studio project (`flp::Project`) into the model boundary.
//!
//! The engine's `Song` is replaced by `ProjectSink`, so every FL object the C++ importer builds is
//! represented here: channels become `ChannelInfo` + `InstrumentInfo` (a named kind and every parameter
//! read from FL), samples become `SampleInfo`, patterns and their notes are rescaled from FL's PPQ to the
//! model's 960, playlist items become `ClipInfo`, automation clips and pattern control events become
//! `AutomationLane`s, and the mixer inserts keep their names, levels, routes and effect slots.
//!
//! What cannot be represented exactly is counted in `FlpImportReport` (the C++ report's categories),
//! never silently dropped.

use crate::flp::{self, ChannelType, ControlId, PlaylistItemKind};
use crate::model::{
    AutomationLane, AutomationTarget, ChannelInfo, ClipInfo, ClipKind, EffectInfo, EnvelopeInfo, InstrumentInfo,
    MarkerAction, MarkerInfo, MemoryProject, MixerInsertInfo, NoteInfo, ParamValue, PatternInfo, ProjectSink,
    SampleInfo, SongInfo, TrackInfo, TrackKind, ZoneInfo,
};
use std::collections::BTreeMap;

/// The model's ticks per quarter note (core/Song.h).
pub const PPQ: i64 = 960;

#[derive(Clone, Debug)]
pub struct FlpImportOptions {
    /// Ticks per quarter note of the target (960, the engine's).
    pub target_ppq: i64,
}

impl Default for FlpImportOptions {
    fn default() -> Self {
        Self { target_ppq: PPQ }
    }
}

/// The C++ `FlpImportReport`, kept with the same category names.
#[derive(Clone, Debug, Default)]
pub struct FlpImportReport {
    pub converted: BTreeMap<String, i32>,
    pub approximated: BTreeMap<String, i32>,
    pub unsupported: BTreeMap<String, i32>,
    pub not_reproduced: BTreeMap<String, i32>,
    pub dropped_effects: BTreeMap<String, i32>,
    pub partial_effects: BTreeMap<String, i32>,
    pub missing_samples: i32,
    pub relocated_samples: i32,
}

impl FlpImportReport {
    fn count(map: &mut BTreeMap<String, i32>, name: &str, n: i32) {
        *map.entry(name.to_string()).or_insert(0) += n;
    }
    pub fn converted(&mut self, name: &str, n: i32) {
        Self::count(&mut self.converted, name, n);
    }
    pub fn approximated(&mut self, name: &str, n: i32) {
        Self::count(&mut self.approximated, name, n);
    }
    pub fn not_reproduced(&mut self, name: &str, n: i32) {
        Self::count(&mut self.not_reproduced, name, n);
    }
    pub fn unsupported(&mut self, name: &str, n: i32) {
        Self::count(&mut self.unsupported, name, n);
    }
    pub fn dropped_effect(&mut self, name: &str, n: i32) {
        Self::count(&mut self.dropped_effects, name, n);
    }
    pub fn partial_effect(&mut self, name: &str, n: i32) {
        Self::count(&mut self.partial_effects, name, n);
    }
}

fn lowercase(s: &str) -> String {
    s.to_lowercase()
}

/// A source name as a stable engine-style identifier ("3x Osc" -> "3x_osc").
pub fn kind_name(name: &str) -> String {
    let mut out = String::new();
    let mut last_sep = false;
    for c in name.chars() {
        if c.is_ascii_alphanumeric() {
            out.push(c.to_ascii_lowercase());
            last_sep = false;
        } else if !last_sep && !out.is_empty() {
            out.push('_');
            last_sep = true;
        }
    }
    while out.ends_with('_') {
        out.pop();
    }
    out
}

fn contains(haystack: &str, needle: &str) -> bool {
    haystack.contains(needle)
}

/// The C++ `guessInstrument`, as the drum family it picks (else "synth").
pub fn guess_instrument(name: &str, channel_type: ChannelType) -> &'static str {
    let name = lowercase(name);
    if matches!(channel_type, ChannelType::Sampler | ChannelType::Unknown) {
        if contains(&name, "kick") || contains(&name, "bd") || contains(&name, "808") {
            return "kick";
        }
        if contains(&name, "snare") || contains(&name, "snr") || contains(&name, "rim") {
            return "snare";
        }
        if contains(&name, "clap") || contains(&name, "snap") {
            return "clap";
        }
        if contains(&name, "hat")
            || contains(&name, "hh")
            || contains(&name, "ride")
            || contains(&name, "cym")
            || contains(&name, "crash")
            || contains(&name, "shaker")
            || contains(&name, "perc")
            || contains(&name, "tamb")
        {
            return "hat";
        }
    }
    "synth"
}

fn stem(path: &str) -> String {
    let file = path.rsplit(['/', '\\']).next().unwrap_or(path);
    match file.rfind('.') {
        Some(i) if i > 0 => file[..i].to_string(),
        _ => file.to_string(),
    }
}

fn env_info(env: &flp::Envelope) -> EnvelopeInfo {
    if !env.present {
        return EnvelopeInfo::default();
    }
    // FL's envelope is a time knob per stage plus sustain; the model's points are (tick, 0..64).
    let attack = env.attack.max(0);
    let decay = env.decay.max(0);
    let release = env.release.max(0);
    let sustain = env.sustain.clamp(0, 64);
    let amount = env.amount.clamp(-64, 64);
    let mut points = vec![(0, 0), (attack, amount.max(0))];
    if decay > 0 {
        points.push((attack + decay, sustain));
    }
    if release > 0 {
        points.push((attack + decay + release, 0));
    }
    EnvelopeInfo {
        points,
        sustain,
        loop_start: if env.flags & 1 != 0 { 0 } else { -1 },
        loop_end: -1,
        enabled: env.enabled,
    }
}

fn marker_from(m: &flp::TimeMarker, arrangement: usize, file_ppq: i64, ppq: i64) -> MarkerInfo {
    let mut name = m.name.trim().to_string();
    if name.is_empty() {
        name = String::new();
    }
    let action = if m.marker_type == 8 {
        MarkerAction::TimeSignature
    } else {
        MarkerAction::from_fl_code(m.marker_type)
    };
    let (numerator, denominator) = if m.marker_type == 8 && (1..=32).contains(&m.numerator) && (1..=32).contains(&m.denominator) {
        (m.numerator, m.denominator)
    } else {
        (0, 4)
    };
    MarkerInfo {
        tick: (m.position as i64) * ppq / file_ppq,
        name,
        numerator,
        denominator,
        action,
        arrangement,
    }
}

fn automation_target(
    id: ControlId,
    channel_map: &BTreeMap<i32, usize>,
    mixer_tracks: usize,
) -> AutomationTarget {
    if id.is_tempo() {
        return AutomationTarget::Tempo;
    }
    if id.is_mixer() {
        let track = id.track().max(0) as usize;
        let param = id.param();
        return match param {
            p if p == ControlId::MIXER_VOLUME => AutomationTarget::MixerVolume { insert: track.min(mixer_tracks.saturating_sub(1)) },
            p if p == ControlId::MIXER_PAN => AutomationTarget::MixerPan { insert: track.min(mixer_tracks.saturating_sub(1)) },
            p if p >= ControlId::PLUGIN_PARAM_BASE => AutomationTarget::EffectParam {
                insert: track,
                slot: id.slot().max(0) as usize,
                param: (p - ControlId::PLUGIN_PARAM_BASE) as u32,
            },
            _ => AutomationTarget::MixerVolume { insert: track },
        };
    }
    if id.is_channel() {
        let fl_channel = id.channel();
        let channel = channel_map.get(&fl_channel).copied().unwrap_or(0);
        return AutomationTarget::ChannelParam { channel, param: id.param().max(0) as u32 };
    }
    AutomationTarget::ChannelParam { channel: 0, param: id.param().max(0) as u32 }
}

/// Imports an FL Studio project into `sink`, returning the report.
pub fn import_flp_into<S: ProjectSink>(
    project: &flp::Project,
    options: &FlpImportOptions,
    sink: &mut S,
) -> FlpImportReport {
    let mut report = FlpImportReport::default();
    let ppq = options.target_ppq.max(1);
    let file_ppq = if project.header.ppq > 0 { project.header.ppq as i64 } else { 96 };
    let rescale = |ticks: i64| ticks * ppq / file_ppq;

    // Song info (FlpImport.cpp: bpm, meter, title/artist/genre/url/comments, key).
    sink.set_info(SongInfo {
        title: project.title.clone(),
        artist: project.artist.clone(),
        genre: project.genre.clone(),
        comments: project.comments.replace('\r', "\n"),
        url: project.url.clone(),
        bpm: if project.tempo > 0.0 { project.tempo } else { 140.0 },
        numerator: project.beats_per_bar.clamp(1, 32),
        denominator: if project.beat_unit > 0 { project.beat_unit } else { 4 },
        key_root: if project.has_scale_highlight { project.scale_root } else { -1 },
        key_minor: false,
    });

    // Channels: automation clips become automations, not channels (FlpImport.cpp).
    let mut channel_map: BTreeMap<i32, usize> = BTreeMap::new();
    for c in &project.channels {
        if c.channel_type == ChannelType::AutomationClip {
            continue;
        }
        let name = if c.name.is_empty() { format!("Channel {}", c.index + 1) } else { c.name.clone() };
        let channel_kind = match c.channel_type {
            ChannelType::Sampler => "sampler",
            ChannelType::Native => "native",
            ChannelType::Instrument => "instrument",
            ChannelType::Layer => "layer",
            ChannelType::AudioClip => "audio_clip",
            ChannelType::AutomationClip => "automation_clip",
            ChannelType::Unknown => "unknown",
        };

        let mut parameters: BTreeMap<String, ParamValue> = BTreeMap::new();
        parameters.insert("fl_channel_index".into(), ParamValue::Int(c.index as i64));
        parameters.insert("fl_channel_type".into(), ParamValue::Text(channel_kind.into()));
        parameters.insert("fl_plugin".into(), ParamValue::Text(c.plugin_name.clone()));
        if !c.plugin_state.is_empty() {
            parameters.insert("fl_state".into(), ParamValue::Bytes(c.plugin_state.clone()));
        }
        parameters.insert("fl_wrapper_flags".into(), ParamValue::Int(c.wrapper_flags as i64));
        parameters.insert("volume".into(), ParamValue::Float(c.volume as f64 / 12800.0));
        parameters.insert("pan".into(), ParamValue::Float((c.pan as f64 - 6400.0) / 6400.0));
        parameters.insert("pitch_cents".into(), ParamValue::Int(c.pitch_cents as i64));
        parameters.insert("root_note".into(), ParamValue::Int(c.root_note as i64));
        parameters.insert("fine_tune".into(), ParamValue::Int(c.fine_tune as i64));
        parameters.insert("cut_group".into(), ParamValue::Int(c.cut_group as i64));
        parameters.insert("cut_by".into(), ParamValue::Int(c.cut_by as i64));
        parameters.insert("max_voices".into(), ParamValue::Int(c.max_voices as i64));
        parameters.insert("slide_time".into(), ParamValue::Int(c.slide_time as i64));
        parameters.insert("mono".into(), ParamValue::Bool(c.mono_flag));
        parameters.insert("porta".into(), ParamValue::Bool(c.porta_flag));
        parameters.insert("swing_mix".into(), ParamValue::Int(c.swing_mix as i64));
        parameters.insert("key_region_low".into(), ParamValue::Int(c.key_region_low as i64));
        parameters.insert("key_region_high".into(), ParamValue::Int(c.key_region_high as i64));
        if c.channel_type == ChannelType::Layer {
            parameters.insert("layer_children".into(), ParamValue::Text(
                c.layer_children.iter().map(|v| v.to_string()).collect::<Vec<_>>().join(","),
            ));
            parameters.insert("layer_flags".into(), ParamValue::Int(c.layer_flags as i64));
            parameters.insert("layer_fade".into(), ParamValue::Int(c.layer_fade as i64));
        }

        let mut zones = Vec::new();
        let mut sample_path = String::new();
        let volume_envelope = Some(env_info(&c.envelopes[1])).filter(|e| e.enabled);
        let panning_envelope = Some(env_info(&c.envelopes[2])).filter(|e| e.enabled);

        let instrument_kind: String;
        if matches!(c.channel_type, ChannelType::Sampler | ChannelType::AudioClip) && !c.sample_path.is_empty() {
            let sample = sink.add_sample(SampleInfo {
                name: stem(&c.sample_path),
                path: Some(c.sample_path.clone()),
                ..Default::default()
            });
            zones.push(ZoneInfo { sample, root_key: if c.root_note >= 0 { c.root_note } else { 60 }, ..Default::default() });
            sample_path = c.sample_path.clone();
            instrument_kind = if c.channel_type == ChannelType::AudioClip { "audio_clip".to_string() } else { "sampler".to_string() };
            report.converted(&instrument_kind, 1);
        } else if c.channel_type == ChannelType::Layer {
            instrument_kind = "layer".to_string();
            report.converted("Layer", 1);
        } else if !c.plugin_name.is_empty() {
            instrument_kind = kind_name(&c.plugin_name);
            report.converted(&c.plugin_name, 1);
        } else {
            instrument_kind = guess_instrument(&name, c.channel_type).to_string();
            report.unsupported(&name, 1);
        }

        let instrument = sink.add_instrument(InstrumentInfo {
            name: name.clone(),
            kind: instrument_kind,
            zones,
            preset: None,
            volume_envelope,
            panning_envelope,
            parameters,
        });

        let channel = sink.add_channel(ChannelInfo {
            name,
            instrument: Some(instrument),
            sample_path,
            mixer_track: c.mixer_track,
            colour: if c.colour != 0 { 0xFF00_0000 | c.colour } else { 0 },
            muted: !c.enabled,
            solo: c.solo_lock,
            volume: (c.volume as f32 / 12800.0).clamp(0.0, 1.0),
            pan: ((c.pan as f32 - 6400.0) / 6400.0).clamp(-1.0, 1.0),
            kind: channel_kind.to_string(),
        });
        channel_map.insert(c.index, channel);
    }

    // Mixer inserts: names, flags, routes, effects and the control values (volume / pan).
    let mixer_count = project.mixer.len();
    for insert in &project.mixer {
        if insert.index < 0 {
            continue;
        }
        let mut info = MixerInsertInfo {
            index: insert.index as usize,
            name: insert.name.clone(),
            colour: if insert.colour != 0 && insert.colour != 0x485156 && insert.colour_set != 0 {
                0xFF00_0000 | insert.colour
            } else {
                0
            },
            muted: (insert.flags & 0x08) == 0,
            solo: insert.index > 0 && (insert.flags & 0x1000) != 0,
            invert_phase: (insert.flags & 0x01) != 0,
            swap_channels: (insert.flags & 0x02) != 0,
            effects_on: (insert.flags & 0x04) != 0,
            output: insert.output,
            routes: insert.routes.iter().filter(|t| **t >= 0).map(|t| (*t as usize, 1.0)).collect(),
            volume: 1.0,
            pan: 0.0,
            effects: Vec::new(),
        };
        for slot in &insert.slots {
            let kind = kind_name(&slot.plugin);
            info.effects.push(EffectInfo {
                name: slot.plugin.clone(),
                kind,
                enabled: true,
                state: slot.state.clone(),
                parameters: BTreeMap::from([
                    ("wrapper_flags".to_string(), ParamValue::Int(slot.wrapper_flags as i64)),
                    ("slot_index".to_string(), ParamValue::Int(slot.index as i64)),
                ]),
            });
            report.converted(&slot.plugin, 1);
        }
        sink.set_mixer_insert(info);
    }
    for control in &project.controls {
        if !control.id.is_mixer() {
            continue;
        }
        let track = control.id.track().max(0) as usize;
        if track >= mixer_count.max(1) {
            continue;
        }
        let p = control.id.param();
        if p == ControlId::MIXER_VOLUME {
            sink.set_mixer(crate::model::MixerValue {
                channel: track,
                volume: (control.value as f32 / 16000.0).clamp(0.0, 1.0),
                pan: 0.0,
            });
        } else if p == ControlId::MIXER_PAN {
            sink.set_mixer(crate::model::MixerValue {
                channel: track,
                volume: 1.0,
                pan: (control.value as f32 / 6400.0).clamp(-1.0, 1.0),
            });
        }
    }

    // Patterns: notes, markers and FL's pattern length.
    let mut pattern_map: BTreeMap<i32, usize> = BTreeMap::new();
    let ticks_per_step = ppq / 4;
    for src in &project.patterns {
        let mut p = PatternInfo {
            name: if src.name.is_empty() { format!("Pattern {}", src.index) } else { src.name.clone() },
            colour: src.colour.filter(|c| *c != 0x485156).map(|c| 0xFF00_0000 | c),
            length_ticks: if src.fixed_length > 0 { rescale(src.fixed_length as i64) } else { 0 },
            notes: Vec::new(),
        };
        for n in &src.notes {
            let Some(&channel) = channel_map.get(&(n.channel as i32)) else {
                report.not_reproduced("Steps and notes that start automation clips", 1);
                continue;
            };
            let length = if n.length > 0 { rescale(n.length as i64) } else { ticks_per_step };
            p.notes.push(NoteInfo {
                start: rescale(n.position as i64),
                length,
                key: n.key as i32,
                velocity: (n.velocity as f32 / 128.0).clamp(0.0, 1.0),
                pan: ((n.pan as f32 - 64.0) / 64.0).clamp(-1.0, 1.0),
                channel,
                fine_pitch: (n.fine_pitch as f32 - 120.0).clamp(-120.0, 120.0),
                sample_offset: 0,
                release: (n.release as f32 / 128.0).clamp(0.0, 1.0),
                mod_x: (n.mod_x as f32 / 256.0).clamp(0.0, 1.0),
                mod_y: (n.mod_y as f32 / 256.0).clamp(0.0, 1.0),
                group: n.group,
                muted: n.muted(),
                slide: n.slide(),
                porta: n.porta(),
            });
        }
        p.sort_notes();
        if !p.notes.is_empty() || !src.markers.is_empty() || !src.control_events.is_empty() {
            pattern_map.insert(src.index, sink.add_pattern(p));
        }
    }
    if pattern_map.is_empty() {
        sink.add_pattern(PatternInfo { name: "Pattern 1".into(), ..Default::default() });
    }

    // Pattern control events (event 0xDF): FL drives a parameter from the pattern; they become automation lanes.
    for src in &project.patterns {
        for ev in &src.control_events {
            let target = automation_target(ev.id, &channel_map, mixer_count);
            let channel = match target {
                AutomationTarget::ChannelParam { channel, .. } => channel,
                _ => 0,
            };
            sink.add_automation(AutomationLane {
                channel,
                name: format!("Pattern {}", src.index),
                target,
                muted: false,
                points: vec![(rescale(ev.tick as i64), ev.value as f32 / 65535.0)],
            });
        }
    }

    // Automation clips (FlpImport.cpp: one Automation per FL automation channel, target from the 0xE3 link).
    let mut automation_map: BTreeMap<i32, usize> = BTreeMap::new();
    let mut automation_count = 0usize;
    for c in &project.channels {
        if c.channel_type != ChannelType::AutomationClip {
            continue;
        }
        let link = project.automation_links.iter().find(|l| l.channel == c.index);
        let target = link
            .map(|l| automation_target(l.target, &channel_map, mixer_count))
            .unwrap_or(AutomationTarget::ChannelParam { channel: 0, param: 0 });
        let channel = match target {
            AutomationTarget::ChannelParam { channel, .. } => channel,
            _ => 0,
        };
        let points = c
            .automation
            .iter()
            .map(|p| ((p.position * ppq as f64).round() as i64, (p.value as f32).clamp(0.0, 1.0)))
            .collect();
        automation_map.insert(c.index, automation_count);
        automation_count += 1;
        sink.add_automation(AutomationLane {
            channel,
            name: if c.name.is_empty() { format!("Automation {}", c.index + 1) } else { c.name.clone() },
            target,
            muted: !c.enabled,
            points,
        });
        report.converted("Automation clip", 1);
    }

    // Arrangements: markers, playlist tracks and clips. Every arrangement is kept, tagged by index.
    for (arr_idx, arrangement) in project.arrangements.iter().enumerate() {
        for m in &arrangement.markers {
            sink.add_marker(marker_from(m, arr_idx, file_ppq, ppq));
        }

        let mut max_track = 0i32;
        for item in &arrangement.items {
            max_track = max_track.max(item.track);
        }
        for t in &arrangement.tracks {
            if t.index >= 0 {
                max_track = max_track.max(t.index);
            }
        }
        for t in 0..=max_track.max(0) {
            let info = arrangement.tracks.iter().find(|x| x.index == t);
            sink.add_track(TrackInfo {
                name: info.map(|x| x.name.clone()).unwrap_or_default(),
                audio: info.map(|x| x.mode == 1).unwrap_or(false),
                muted: info.map(|x| !x.enabled).unwrap_or(false),
                kind: match info.map(|x| x.mode) {
                    Some(1) => TrackKind::Audio,
                    Some(3) => TrackKind::Instrument,
                    _ => TrackKind::Generic,
                },
                arrangement: arr_idx,
            });
        }
        let track_base = if arr_idx == 0 {
            0usize
        } else {
            // TrackId is global: the tracks of the previous arrangements come first.
            let mut n = 0usize;
            for prev in project.arrangements.iter().take(arr_idx) {
                let mut m = 0i32;
                for item in &prev.items {
                    m = m.max(item.track);
                }
                for t in &prev.tracks {
                    m = m.max(t.index);
                }
                n += (m.max(0) + 1) as usize;
            }
            n
        };

        for item in &arrangement.items {
            if item.length == 0 {
                continue;
            }
            let track = track_base + item.track.max(0) as usize;
            let mut clip = ClipInfo {
                track,
                start: rescale(item.position as i64),
                length: rescale(item.length as i64),
                muted: item.muted(),
                arrangement: arr_idx,
                ..Default::default()
            };
            match item.kind {
                PlaylistItemKind::ChannelClip => {
                    if let Some(&automation) = automation_map.get(&item.index) {
                        clip.kind = ClipKind::Automation;
                        clip.automation = Some(automation);
                        if item.start_offset > 0.0 && item.start_offset.is_finite() {
                            clip.offset = (item.start_offset as f64 * ppq as f64).round() as i64;
                        }
                        sink.add_clip(clip);
                    } else if let Some(&channel) = channel_map.get(&item.index) {
                        clip.kind = ClipKind::Audio;
                        clip.channel = Some(channel);
                        if item.start_offset > 0.0 && item.start_offset.is_finite() {
                            let ticks = item.start_offset as f64 * ppq as f64;
                            clip.offset = ticks.round() as i64;
                            clip.offset_fraction = (ticks - clip.offset as f64) as f32;
                        }
                        clip.gain = item.gain;
                        clip.pitch = item.pitch;
                        clip.reversed = item.reversed;
                        clip.stretch = item.stretch;
                        if clip.stretch != 1.0 {
                            clip.length = ((clip.length as f64) * clip.stretch).round() as i64;
                        }
                        let ms_to_ticks = |ms: f32| {
                            ((ms as f64 / 1000.0 * project.tempo / 60.0 * ppq as f64).round() as i64)
                                .clamp(0, clip.length)
                        };
                        clip.fade_in = ms_to_ticks(item.fade_in_ms);
                        clip.fade_out = ms_to_ticks(item.fade_out_ms);
                        clip.fade_in_tension = item.fade_in_tension;
                        clip.fade_out_tension = item.fade_out_tension;
                        sink.add_clip(clip);
                    } else {
                        report.not_reproduced("Playlist channel clip with no imported channel", 1);
                    }
                }
                PlaylistItemKind::Pattern => {
                    let Some(&pattern) = pattern_map.get(&item.index) else {
                        report.not_reproduced("Playlist pattern clip of an empty pattern", 1);
                        continue;
                    };
                    clip.kind = ClipKind::Pattern;
                    clip.pattern = Some(pattern);
                    clip.offset = if item.pattern_start_tick > 0 { rescale(item.pattern_start_tick as i64) } else { 0 };
                    sink.add_clip(clip);
                }
            }
        }
    }

    if project.arrangements.len() > 1 {
        report.not_reproduced("Multiple arrangements (all kept, tagged by arrangement)", 0);
    }
    if !project.controller_links.is_empty() {
        report.not_reproduced("Controller links", project.controller_links.len() as i32);
    }
    report
}

/// Imports an FL Studio project into a fresh `MemoryProject`.
pub fn import_flp(project: &flp::Project, options: &FlpImportOptions) -> (MemoryProject, FlpImportReport) {
    let mut out = MemoryProject::new();
    let report = import_flp_into(project, options, &mut out);
    (out, report)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::flp::{Channel, Note, Pattern, PlaylistItem, Project};
    use crate::flp_write::{write_project, WriteOptions};

    fn sample_channel(index: i32, name: &str, sample: &str) -> Channel {
        Channel {
            index,
            channel_type: ChannelType::Sampler,
            name: name.into(),
            sample_path: sample.into(),
            mixer_track: 1,
            enabled: true,
            colour: 0x11_2233,
            root_note: 60,
            volume: 12800,
            pan: 6400,
            ..Default::default()
        }
    }

    fn project() -> Project {
        let mut p = Project {
            tempo: 128.0,
            beats_per_bar: 3,
            beat_unit: 4,
            title: "Song".into(),
            artist: "Me".into(),
            genre: "Test".into(),
            comments: "a\rb".into(),
            url: "http://example".into(),
            header: flp::Header { format: 0, channel_count: 2, ppq: 96 },
            ..Default::default()
        };
        p.channels.push(sample_channel(0, "Kick", "C:\\samples\\kick.wav"));
        p.channels.push(sample_channel(1, "Bass", "C:\\samples\\bass.wav"));
        p.patterns.push(Pattern {
            index: 1,
            name: "Beat".into(),
            notes: vec![
                Note { position: 0, length: 96, channel: 0, key: 36, velocity: 100, pan: 64, ..Default::default() },
                Note { position: 96, length: 48, channel: 1, key: 40, velocity: 80, pan: 32, ..Default::default() },
            ],
            ..Default::default()
        });
        let mut arr = flp::Arrangement::new();
        arr.index = 0;
        arr.name = "Arrangement".into();
        arr.markers.push(flp::TimeMarker { position: 0, marker_type: 8, numerator: 3, denominator: 4, ..Default::default() });
        arr.items.push(PlaylistItem {
            position: 0,
            length: 384,
            track: 0,
            kind: PlaylistItemKind::Pattern,
            index: 1,
            ..Default::default()
        });
        p.arrangements.push(arr);
        p
    }

    #[test]
    fn imports_info_channels_patterns_clips_and_markers() {
        let (song, report) = import_flp(&project(), &FlpImportOptions::default());
        assert_eq!(song.info.title, "Song");
        assert_eq!(song.info.artist, "Me");
        assert_eq!(song.info.genre, "Test");
        assert_eq!(song.info.comments, "a\nb");
        assert_eq!(song.info.bpm, 128.0);
        assert_eq!(song.info.numerator, 3);

        assert_eq!(song.channels.len(), 2);
        assert_eq!(song.samples.len(), 2);
        assert_eq!(song.samples[0].name, "kick");
        assert_eq!(song.channels[0].sample_path, "C:\\samples\\kick.wav");
        assert_eq!(song.channels[0].instrument, Some(0));
        assert_eq!(song.instruments[0].kind, "sampler");
        assert_eq!(song.instruments[0].zones[0].sample, 0);
        assert_eq!(song.channels[0].colour, 0xFF11_2233);
        assert_eq!(song.channels[0].mixer_track, 1);

        assert_eq!(song.patterns.len(), 1);
        // 96 PPQ -> 960: one beat is 960 ticks.
        assert_eq!(song.patterns[0].notes[0].start, 0);
        assert_eq!(song.patterns[0].notes[0].length, 960);
        assert_eq!(song.patterns[0].notes[1].start, 960);
        assert_eq!(song.patterns[0].notes[1].key, 40);
        assert!((song.patterns[0].notes[1].velocity - 80.0 / 128.0).abs() < 1e-6);

        assert_eq!(song.clips.len(), 1);
        assert_eq!(song.clips[0].pattern, Some(0));
        assert_eq!(song.clips[0].length, 3840);
        assert_eq!(song.markers.len(), 1);
        assert_eq!(song.markers[0].action, MarkerAction::TimeSignature);
        assert_eq!(song.markers[0].numerator, 3);
        assert!(report.converted.get("sampler").copied().unwrap_or(0) >= 2);
    }

    #[test]
    fn automation_clip_becomes_a_lane() {
        let mut p = project();
        let mut auto = sample_channel(2, "Auto", "");
        auto.channel_type = ChannelType::AutomationClip;
        auto.automation = vec![
            flp::AutomationPoint::new(0.0, 0.0, 0.0, 0),
            flp::AutomationPoint::new(1.0, 0.5, 0.0, 0),
            flp::AutomationPoint::new(2.0, 1.0, 0.0, 0),
        ];
        p.channels.push(auto);
        p.automation_links.push(flp::AutomationLink {
            channel: 2,
            target: ControlId::new(0x0000_0010),
            ..Default::default()
        });
        let (song, _) = import_flp(&p, &FlpImportOptions::default());
        assert_eq!(song.automations.len(), 1);
        let a = &song.automations[0];
        assert_eq!(a.points, vec![(0, 0.0), (960, 0.5), (1920, 1.0)]);
        assert!(matches!(a.target, AutomationTarget::ChannelParam { param: 0x10, .. }));
        assert_eq!(song.channels.len(), 2); // the automation channel is not a channel
    }

    // FlpMute182eTests.inc: FL's clip mute reaches every clip kind, not only pattern clips.
    #[test]
    fn clip_mute_reaches_pattern_audio_and_automation_clips() {
        let mut p = project();
        let mut audio = sample_channel(2, "Vox", "C:\\samples\\vox.wav");
        audio.channel_type = ChannelType::AudioClip;
        p.channels.push(audio);
        let mut auto = sample_channel(3, "Auto", "");
        auto.channel_type = ChannelType::AutomationClip;
        auto.automation = vec![flp::AutomationPoint::new(0.0, 0.5, 0.0, 0)];
        p.channels.push(auto);
        p.automation_links.push(flp::AutomationLink { channel: 3, target: ControlId::new(0x0000_0010), ..Default::default() });
        let arr = &mut p.arrangements[0];
        arr.items[0].flags |= PlaylistItem::MUTED_FLAG; // pattern clip
        arr.items.push(PlaylistItem {
            position: 384,
            length: 384,
            track: 1,
            kind: PlaylistItemKind::ChannelClip,
            index: 2,
            flags: PlaylistItem::MUTED_FLAG,
            ..Default::default()
        });
        arr.items.push(PlaylistItem {
            position: 768,
            length: 384,
            track: 2,
            kind: PlaylistItemKind::ChannelClip,
            index: 3,
            flags: PlaylistItem::MUTED_FLAG,
            ..Default::default()
        });
        let (song, _) = import_flp(&p, &FlpImportOptions::default());
        let pattern = song.clips.iter().find(|c| c.kind == ClipKind::Pattern).unwrap();
        let audio = song.clips.iter().find(|c| c.kind == ClipKind::Audio).unwrap();
        let automation = song.clips.iter().find(|c| c.kind == ClipKind::Automation).unwrap();
        assert!(pattern.muted && audio.muted && automation.muted);
    }

    #[test]
    fn write_then_import_round_trip() {
        let p = project();
        let bytes = write_project(&p, &WriteOptions::default());
        let parsed = flp::parse_project(&bytes, false).expect("written project parses");
        let (song, _) = import_flp(&parsed, &FlpImportOptions::default());
        assert_eq!(song.info.title, "Song");
        assert_eq!(song.channels.len(), 2);
        assert!(!song.patterns.is_empty());
        assert!(!song.clips.is_empty());
    }
}
