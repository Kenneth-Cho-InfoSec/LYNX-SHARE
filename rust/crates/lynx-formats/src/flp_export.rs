//! Port of src/core/FlpExport.cpp: a project (`ProjectSource`) back to an FL Studio project (`flp::Project`),
//! written with `flp_write::write_project`.
//!
//! Every model object goes back to its FL counterpart: channels (with their saved generator state), samples,
//! patterns and notes, playlist clips (pattern / audio / automation), markers, arrangements, the mixer inserts
//! with their effect slots, and the automation clips with their links.

use crate::flp::{
    Arrangement, AutomationLink, AutomationPoint, Channel, ChannelType, ControlId, ControlValue, MixerInsert, MixerSlot,
    Note, Pattern, PlaylistItem, PlaylistItemKind, PlaylistTrackInfo, Project, TimeMarker,
};
use crate::flp_import::PPQ;
use crate::flp_write::{write_project, WriteOptions};
use crate::model::{
    AutomationLane, AutomationTarget, ChannelInfo, ClipKind, EffectInfo, MixerInsertInfo, ParamValue, ProjectSource,
};

fn get_param<'a>(p: &'a crate::model::Params, key: &str) -> Option<&'a ParamValue> {
    p.get(key)
}
fn get_int(p: &crate::model::Params, key: &str) -> Option<i64> {
    match get_param(p, key) {
        Some(ParamValue::Int(v)) => Some(*v),
        Some(ParamValue::Float(v)) => Some(*v as i64),
        Some(ParamValue::Bool(v)) => Some(*v as i64),
        _ => None,
    }
}
fn get_text<'a>(p: &'a crate::model::Params, key: &str) -> Option<&'a str> {
    match get_param(p, key) {
        Some(ParamValue::Text(v)) => Some(v),
        _ => None,
    }
}
fn get_bytes<'a>(p: &'a crate::model::Params, key: &str) -> Option<&'a [u8]> {
    match get_param(p, key) {
        Some(ParamValue::Bytes(v)) => Some(v),
        _ => None,
    }
}

fn control_id(target: AutomationTarget) -> ControlId {
    match target {
        AutomationTarget::ChannelParam { channel, param } => ControlId::new(((channel as u32) << 16) | (param & 0xFFFF)),
        AutomationTarget::EffectParam { insert, slot, param } => {
            ControlId::new(0x7000_0000 | ((insert as u32) << 22) | (((slot as u32) & 0x3F) << 16) | (param & 0xFFFF))
        }
        AutomationTarget::MixerVolume { insert } => {
            ControlId::new(0x7000_0000 | ((insert as u32) << 22) | ControlId::MIXER_VOLUME as u32)
        }
        AutomationTarget::MixerPan { insert } => {
            ControlId::new(0x7000_0000 | ((insert as u32) << 22) | ControlId::MIXER_PAN as u32)
        }
        AutomationTarget::Tempo => ControlId::new(ControlId::TEMPO),
    }
}

fn channel_type(kind: &str, plugin: &str) -> ChannelType {
    match kind {
        "sampler" => ChannelType::Sampler,
        "audio_clip" => ChannelType::AudioClip,
        "layer" => ChannelType::Layer,
        "instrument" => ChannelType::Instrument,
        "native" => ChannelType::Native,
        _ if plugin.is_empty() => ChannelType::Sampler,
        _ => ChannelType::Instrument,
    }
}

fn note_extra(n: &crate::model::NoteInfo) -> u8 {
    let mut extra = 0u8;
    if n.muted {
        extra |= 0x20;
    }
    if n.porta {
        extra |= 0x10;
    }
    extra
}

fn note_flags(n: &crate::model::NoteInfo) -> u16 {
    if n.slide {
        8
    } else {
        0
    }
}

fn marker_fl(m: &crate::model::MarkerInfo) -> TimeMarker {
    TimeMarker {
        position: m.tick.clamp(0, u32::MAX as i64) as u32,
        marker_type: m.action.fl_code(),
        numerator: if m.numerator > 0 { m.numerator } else { 4 },
        denominator: if m.denominator > 0 { m.denominator } else { 4 },
        name: m.name.clone(),
        ..Default::default()
    }
}

fn channel_from(info: &ChannelInfo, index: i32, song: &dyn ProjectSource) -> (Channel, Option<i32>) {
    let mut c = Channel { index, name: info.name.clone(), ..Default::default() };
    c.channel_type = channel_type(&info.kind, "");
    c.sample_path = info.sample_path.clone();
    c.mixer_track = info.mixer_track;
    c.enabled = !info.muted;
    c.colour = info.colour & 0x00FF_FFFF;
    c.volume = (info.volume.clamp(0.0, 1.0) * 12800.0).round() as i32;
    c.pan = ((info.pan.clamp(-1.0, 1.0) * 6400.0) + 6400.0).round() as i32;
    c.solo_lock = info.solo;
    let mut root = None;
    if let Some(inst_id) = info.instrument {
        if let Some(inst) = song.instruments().get(inst_id) {
            if let Some(z) = inst.zones.first() {
                c.root_note = z.root_key;
                root = Some(z.root_key);
            }
            c.plugin_name = get_text(&inst.parameters, "fl_plugin").unwrap_or("").to_string();
            if let Some(state) = get_bytes(&inst.parameters, "fl_state") {
                c.plugin_state = state.to_vec();
            }
            if let Some(kind) = get_text(&inst.parameters, "fl_channel_type") {
                c.channel_type = channel_type(kind, &c.plugin_name);
            }
            for (key, slot) in [
                ("volume", &mut c.volume),
                ("pan", &mut c.pan),
                ("pitch_cents", &mut c.pitch_cents),
                ("fine_tune", &mut c.fine_tune),
                ("cut_group", &mut c.cut_group),
                ("cut_by", &mut c.cut_by),
                ("max_voices", &mut c.max_voices),
                ("slide_time", &mut c.slide_time),
                ("swing_mix", &mut c.swing_mix),
                ("key_region_low", &mut c.key_region_low),
                ("key_region_high", &mut c.key_region_high),
            ] {
                if let Some(v) = get_int(&inst.parameters, key) {
                    *slot = v as i32;
                }
            }
            if let Some(ParamValue::Bool(v)) = get_param(&inst.parameters, "mono") {
                c.mono_flag = *v;
            }
            if let Some(ParamValue::Bool(v)) = get_param(&inst.parameters, "porta") {
                c.porta_flag = *v;
            }
            if let Some(v) = get_int(&inst.parameters, "fl_wrapper_flags") {
                c.wrapper_flags = v as i32;
            }
            if let Some(v) = get_int(&inst.parameters, "layer_flags") {
                c.layer_flags = v as i32;
            }
            if let Some(v) = get_int(&inst.parameters, "layer_fade") {
                c.layer_fade = v as i32;
            }
            if let Some(v) = get_text(&inst.parameters, "layer_children") {
                c.layer_children = v.split(',').filter_map(|s| s.parse().ok()).collect();
            }
        }
    }
    if c.channel_type == ChannelType::Layer {
        c.layer_children = info.instrument.map(|_| Vec::new()).unwrap_or_default();
    }
    (c, root)
}

/// The model as an FL Studio project.
pub fn to_project(song: &dyn ProjectSource) -> Project {
    let info = song.info();
    let mut p = Project {
        header: crate::flp::Header { format: 0, channel_count: song.channels().len() as u16, ppq: PPQ as u16 },
        tempo: info.bpm,
        beats_per_bar: info.numerator.max(1),
        beat_unit: info.denominator.max(1),
        title: info.title.clone(),
        artist: info.artist.clone(),
        genre: info.genre.clone(),
        comments: info.comments.replace('\n', "\r"),
        url: info.url.clone(),
        current_pattern: 1,
        song_mode: if song.clips().is_empty() { 0 } else { 1 },
        current_arrangement: 0,
        ..Default::default()
    };

    for (i, ch) in song.channels().iter().enumerate() {
        let (c, root) = channel_from(ch, i as i32, song);
        if let Some(r) = root {
            p.channels.push(c);
        } else {
            p.channels.push(c);
        }
    }

    // Patterns: notes (same PPQ 960).
    for (i, pat) in song.patterns().iter().enumerate() {
        let mut fp = Pattern {
            index: (i + 1) as i32,
            name: pat.name.clone(),
            colour: pat.colour.map(|c| c & 0x00FF_FFFF),
            fixed_length: pat.length_ticks.clamp(0, u32::MAX as i64) as u32,
            ..Default::default()
        };
        for n in &pat.notes {
            fp.notes.push(Note {
                position: n.start.clamp(0, u32::MAX as i64) as u32,
                length: n.length.clamp(0, u32::MAX as i64) as u32,
                channel: n.channel as u16,
                key: n.key.clamp(0, 127) as u16,
                flags: note_flags(n),
                group: n.group,
                fine_pitch: (n.fine_pitch + 120.0).clamp(0.0, 240.0) as u8,
                release: (n.release * 128.0).clamp(0.0, 128.0) as u8,
                pan: ((n.pan * 64.0) + 64.0).clamp(0.0, 128.0) as u8,
                velocity: (n.velocity * 128.0).clamp(0.0, 128.0) as u8,
                mod_x: (n.mod_x * 256.0).clamp(0.0, 256.0) as u8,
                mod_y: (n.mod_y * 256.0).clamp(0.0, 256.0) as u8,
                extra: note_extra(n),
                repeats: 0,
            });
        }
        p.patterns.push(fp);
    }
    if p.patterns.is_empty() {
        p.patterns.push(Pattern { index: 1, ..Default::default() });
    }

    // Automation lanes become FL automation clip channels + links.
    let first_auto = song.channels().len();
    for (i, lane) in song.automations().iter().enumerate() {
        let index = (first_auto + i) as i32;
        let mut c = Channel { index, channel_type: ChannelType::AutomationClip, name: lane.name.clone(), ..Default::default() };
        c.enabled = !lane.muted;
        c.automation = lane
            .points
            .iter()
            .map(|(tick, value)| AutomationPoint::new(*tick as f64 / PPQ as f64, *value as f64, 0.0, 0))
            .collect();
        p.channels.push(c);
        p.automation_links.push(AutomationLink { channel: index, target: control_id(lane.target), ..Default::default() });
    }

    // Arrangements: group the clips by their arrangement tag.
    let max_arr = song
        .clips()
        .iter()
        .map(|c| c.arrangement)
        .chain(song.markers().iter().map(|m| m.arrangement))
        .chain(song.tracks().iter().map(|t| t.arrangement))
        .max()
        .unwrap_or(0);
    for a in 0..=max_arr {
        let mut arr = Arrangement::new();
        arr.index = a as i32;
        arr.name = format!("Arrangement {}", a + 1);
        for clip in song.clips().iter().filter(|c| c.arrangement == a) {
            let mut item = PlaylistItem {
                position: clip.start.clamp(0, u32::MAX as i64) as u32,
                length: clip.length.clamp(0, u32::MAX as i64) as u32,
                track: clip.track as i32,
                ..Default::default()
            };
            match clip.kind {
                ClipKind::Pattern => {
                    item.kind = PlaylistItemKind::Pattern;
                    item.index = clip.pattern.map(|p| p as i32 + 1).unwrap_or(1);
                    item.pattern_start_tick = clip.offset as i32;
                }
                ClipKind::Audio => {
                    item.kind = PlaylistItemKind::ChannelClip;
                    item.index = clip.channel.unwrap_or(0) as i32;
                    item.start_offset = (clip.offset as f64 + clip.offset_fraction as f64) as f32 / PPQ as f32;
                    item.gain = clip.gain;
                    item.pitch = clip.pitch;
                    item.reversed = clip.reversed;
                    item.stretch = clip.stretch;
                    item.fade_in_ms = clip.fade_in as f32 / PPQ as f32 * 60.0 / info.bpm as f32 * 1000.0;
                    item.fade_out_ms = clip.fade_out as f32 / PPQ as f32 * 60.0 / info.bpm as f32 * 1000.0;
                    item.fade_in_tension = clip.fade_in_tension;
                    item.fade_out_tension = clip.fade_out_tension;
                }
                ClipKind::Automation => {
                    item.kind = PlaylistItemKind::ChannelClip;
                    item.index = first_auto as i32 + clip.automation.unwrap_or(0) as i32;
                    if clip.offset > 0 {
                        item.start_offset = clip.offset as f32 / PPQ as f32;
                    }
                }
            }
            if clip.muted {
                item.flags |= PlaylistItem::MUTED_FLAG;
            }
            arr.items.push(item);
        }
        for m in song.markers().iter().filter(|m| m.arrangement == a) {
            arr.markers.push(marker_fl(m));
        }
        for t in song.tracks().iter().filter(|t| t.arrangement == a) {
            arr.tracks.push(PlaylistTrackInfo {
                index: 0,
                name: t.name.clone(),
                enabled: !t.muted,
                mode: if t.audio {
                    1
                } else if t.kind == crate::model::TrackKind::Instrument {
                    3
                } else {
                    0
                },
                ..Default::default()
            });
        }
        // Track indices are the position in this arrangement's list.
        for (i, t) in arr.tracks.iter_mut().enumerate() {
            t.index = i as i32;
        }
        p.arrangements.push(arr);
    }
    if p.arrangements.is_empty() {
        p.arrangements.push(Arrangement::new());
    }

    // Mixer inserts and their effect slots.
    for m in song.mixer_inserts() {
        p.mixer.push(mixer_insert_from(m));
    }
    for mv in song.mixer() {
        p.controls.push(ControlValue { id: ControlId::new(0x7000_0000 | ((mv.channel as u32) << 22) | ControlId::MIXER_VOLUME as u32), value: (mv.volume * 16000.0) as i32 });
        p.controls.push(ControlValue { id: ControlId::new(0x7000_0000 | ((mv.channel as u32) << 22) | ControlId::MIXER_PAN as u32), value: (mv.pan * 6400.0) as i32 });
    }
    p
}

fn mixer_insert_from(m: &MixerInsertInfo) -> MixerInsert {
    let mut flags = 0x4C;
    if !m.muted {
        flags |= 0x08;
    }
    if m.solo {
        flags |= 0x1000;
    }
    if m.invert_phase {
        flags |= 0x01;
    }
    if m.swap_channels {
        flags |= 0x02;
    }
    if m.effects_on {
        flags |= 0x04;
    }
    MixerInsert {
        index: m.index as i32,
        name: m.name.clone(),
        flags,
        colour: m.colour & 0x00FF_FFFF,
        routes: m.routes.iter().map(|(t, _)| *t as i32).collect(),
        has_routes: !m.routes.is_empty(),
        output: m.output,
        ..Default::default()
    }
    .with_slots(m.effects.iter().enumerate().map(|(i, e)| MixerSlot {
        index: i as i32,
        plugin: e.name.clone(),
        state: e.state.clone(),
        wrapper_flags: get_int(&e.parameters, "wrapper_flags").unwrap_or(-1) as i32,
        name: e.name.clone(),
    }))
}

trait WithSlots {
    fn with_slots(self, slots: impl Iterator<Item = MixerSlot>) -> Self;
}
impl WithSlots for MixerInsert {
    fn with_slots(mut self, slots: impl Iterator<Item = MixerSlot>) -> Self {
        self.slots = slots.collect();
        self
    }
}

/// The model as a written `.flp`.
pub fn export_flp(song: &dyn ProjectSource, options: &WriteOptions) -> Vec<u8> {
    let p = to_project(song);
    write_project(&p, options)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::flp::parse_project;
    use crate::flp_import::{import_flp, FlpImportOptions};
    use crate::model::{MemoryProject, *};

    fn song() -> MemoryProject {
        let mut s = MemoryProject::new();
        s.set_info(SongInfo { title: "T".into(), artist: "A".into(), bpm: 140.0, numerator: 5, denominator: 4, ..Default::default() });
        let sample = s.add_sample(SampleInfo { name: "kick".into(), path: Some("/k.wav".into()), ..Default::default() });
        let inst = s.add_instrument(InstrumentInfo { name: "Kick".into(), kind: "sampler".into(), zones: vec![ZoneInfo { sample, root_key: 60, ..Default::default() }], ..Default::default() });
        let ch = s.add_channel(ChannelInfo { name: "Kick".into(), instrument: Some(inst), sample_path: "/k.wav".into(), mixer_track: 2, kind: "sampler".into(), ..Default::default() });
        let pat = s.add_pattern(PatternInfo {
            name: "P".into(),
            length_ticks: 960,
            notes: vec![NoteInfo { start: 0, length: 960, key: 36, velocity: 1.0, channel: ch, ..Default::default() }],
            ..Default::default()
        });
        let track = s.add_track(TrackInfo { name: "T1".into(), ..Default::default() });
        s.add_clip(ClipInfo { kind: ClipKind::Pattern, track, pattern: Some(pat), length: 960, ..Default::default() });
        s.add_marker(MarkerInfo { tick: 0, action: MarkerAction::TimeSignature, numerator: 5, denominator: 4, ..Default::default() });
        s.set_mixer_insert(MixerInsertInfo { index: 2, name: "Insert".into(), effects: vec![EffectInfo { name: "Fruity Reverb 2".into(), kind: "fruity_reverb_2".into(), ..Default::default() }], ..Default::default() });
        s.add_automation(AutomationLane {
            channel: ch,
            name: "Cutoff".into(),
            target: AutomationTarget::ChannelParam { channel: ch, param: 2 },
            points: vec![(0, 0.5), (960, 1.0)],
            ..Default::default()
        });
        s
    }

    #[test]
    fn export_parse_import_round_trip() {
        let s = song();
        let bytes = export_flp(&s, &WriteOptions::default());
        let parsed = parse_project(&bytes, false).expect("export parses");
        assert_eq!(parsed.title, "T");
        assert_eq!(parsed.artist, "A");
        assert_eq!(parsed.tempo, 140.0);
        assert_eq!(parsed.beats_per_bar, 5);
        assert_eq!(parsed.channels.len(), 2); // the sampler and the automation clip's channel
        assert!(parsed.channels.iter().any(|c| c.sample_path == "/k.wav"));
        assert_eq!(parsed.patterns[0].notes.len(), 1);
        assert_eq!(parsed.arrangements[0].items.len(), 1);
        assert_eq!(parsed.mixer.iter().find(|m| m.index == 2).unwrap().slots[0].plugin, "Fruity Reverb 2");

        let (back, _) = import_flp(&parsed, &FlpImportOptions::default());
        assert_eq!(back.info.title, "T");
        assert_eq!(back.info.bpm, 140.0);
        assert_eq!(back.channels.len(), 1);
        assert_eq!(back.patterns[0].notes[0].key, 36);
        assert_eq!(back.clips.len(), 1);
        // the automation lane survives as an FL automation clip and its link
        assert_eq!(back.automations.len(), 1);
        assert_eq!(back.automations[0].points, vec![(0, 0.5), (960, 1.0)]);
        assert!(matches!(back.automations[0].target, AutomationTarget::ChannelParam { .. }));
    }
}
