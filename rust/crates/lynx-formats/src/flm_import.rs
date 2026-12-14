//! Port of src/core/FlmImport.cpp: an FL Studio Mobile project (`flm_format::Project`) into the model boundary.
//!
//! FLM's channels and racks become mixer inserts, every rack module is kept as a named instrument or effect kind
//! with its parameters, kit samples become `SampleInfo` zones, and the lanes become patterns, clips and
//! automation lanes. What the boundary cannot hold (FLM's note effects, unread module settings, ...) is counted
//! in the report, never silently dropped.

use crate::flm_note_fx::{self, Chain as NoteChain, TimedNote};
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

/// One pass of a looped clip: (at, from, length) in beats (FlmImport.cpp passesOf).
fn passes_of(clip: &flm_format::Clip) -> Vec<(f64, f64, f64)> {
    let mut out = Vec::new();
    let total = clip.timeline_length();
    let lp = clip.loop_length;
    if total <= 1e-9 {
        return out;
    }
    if lp <= 1e-9 {
        out.push((0.0, clip.offset.max(0.0), total));
        return out;
    }
    let (mut at, mut from) = (0.0, clip.offset.max(0.0) % lp);
    for _ in 0..4096 {
        if at >= total - 1e-9 {
            break;
        }
        let take = (lp - from).min(total - at);
        if take <= 1e-9 {
            from = 0.0;
            continue;
        }
        out.push((at, from, take));
        at += take;
        from = 0.0;
    }
    out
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

/// FlmImport.cpp bakeTimeline (round 190de): a rack with an Arpeggiator or a Note Echo — its notes from every
/// note lane as the song plays them (each clip's loop passes), through the rack's note effects in order, as one
/// pattern over the song. Slide notes and note repeats are left out (listed). Returns (pattern, pattern length).
#[allow(clippy::too_many_arguments)]
fn bake_timeline<S: ProjectSink>(
    sink: &mut S,
    report: &mut FlpImportReport,
    ch: &flm_format::Channel,
    note_modules: &[(u32, Vec<f32>)],
    channel: usize,
    key_low: i32,
    key_high: i32,
    name: &str,
    bpm: f64,
    beats_per_bar: i32,
) -> Option<(usize, i64)> {
    let mut notes: Vec<TimedNote> = Vec::new();
    let mut skipped = 0;
    for lane in &ch.lanes {
        if lane.kind() != LaneKind::Notes {
            continue;
        }
        let mut content: Vec<(u32, &flm_format::Clip)> = Vec::new();
        for clip in &lane.clips {
            // (clips with one content id share the first one's events; each clip still plays its own passes)
            let source = match content.iter().find(|(id, _)| *id == clip.content_id) {
                Some((_, c)) => *c,
                None => {
                    content.push((clip.content_id, clip));
                    clip
                }
            };
            let start = clip.start_tick as f64 / TICKS_PER_BEAT as f64;
            for (at, from, len) in passes_of(source) {
                for e in &source.events {
                    if e.key < 0 {
                        continue;
                    }
                    if e.slide != 0 || e.repeat > 0 {
                        skipped += 1;
                    }
                    if e.slide != 0 {
                        continue;
                    }
                    let beat = e.tick as f64 / TICKS_PER_BEAT as f64;
                    if beat < from - 1e-9 || beat >= from + len - 1e-9 {
                        continue;
                    }
                    let at_beat = start + at + beat - from;
                    let end = (at_beat + e.length.max(1.0 / TICKS_PER_BEAT as f64)).min(start + at + len);
                    notes.push(TimedNote {
                        start: at_beat,
                        end,
                        key: e.key,
                        velocity: (e.velocity as f32 / 255.0).clamp(0.0, 1.0),
                        pan: if e.pan == 127 { 0.5 } else { e.pan as f32 / 255.0 },
                    });
                }
            }
        }
    }
    notes.sort_by(|a, b| a.start.partial_cmp(&b.start).unwrap_or(std::cmp::Ordering::Equal));
    if notes.is_empty() {
        return None;
    }
    let mut segment = NoteChain::default();
    let mut random = false;
    for (ty, params) in note_modules {
        if flm_note_fx::time_effect_active(*ty, params) {
            if !segment.empty() {
                random = random || segment.random();
                let mut kept = Vec::new();
                for mut n in notes {
                    let mut one = flm_note_fx::Note { key: n.key, velocity: n.velocity, pan: n.pan };
                    if !segment.apply(&mut one) {
                        continue;
                    }
                    n.key = one.key;
                    n.velocity = one.velocity;
                    n.pan = one.pan;
                    kept.push(n);
                }
                notes = kept;
                segment = NoteChain::default();
            }
            let mut drawn = false;
            notes = if *ty == flm_note_fx::ARPEGGIATOR {
                flm_note_fx::arpeggiate(params, &notes, bpm, beats_per_bar, &mut drawn)
            } else {
                flm_note_fx::echo(params, &notes, bpm, &mut drawn)
            };
            random = random || drawn;
        } else {
            segment.add(*ty, params);
        }
    }
    if !segment.empty() {
        random = random || segment.random();
        let mut kept = Vec::new();
        for mut n in notes {
            let mut one = flm_note_fx::Note { key: n.key, velocity: n.velocity, pan: n.pan };
            if !segment.apply(&mut one) {
                continue;
            }
            n.key = one.key;
            n.velocity = one.velocity;
            n.pan = one.pan;
            kept.push(n);
        }
        notes = kept;
    }
    let bar = beats_per_bar.max(1) as f64;
    let mut pattern = PatternInfo { name: format!("{name} (note effects)"), ..Default::default() };
    let mut last: f64 = 0.0;
    let mut outside = 0;
    for n in &notes {
        if n.key < key_low || n.key > key_high {
            outside += 1;
            continue;
        }
        last = last.max(n.end);
        pattern.notes.push(NoteInfo {
            start: beats_to_ticks(n.start),
            length: beats_to_ticks(n.end - n.start).max(1),
            key: n.key.clamp(0, 127),
            velocity: n.velocity,
            pan: (2.0 * n.pan - 1.0).clamp(-1.0, 1.0),
            channel,
            ..Default::default()
        });
    }
    pattern.length_ticks = beats_to_ticks(bar).max(beats_to_ticks((last / bar).ceil() * bar));
    pattern.sort_notes();
    let length_ticks = pattern.length_ticks;
    let id = sink.add_pattern(pattern);
    report.partial_effect("FL Studio Mobile: notes of a rack with an Arpeggiator or Note Echo (one pattern over the song)", 1);
    if random {
        report.partial_effect("FL Studio Mobile: random note effect (drawn once at import; FLM draws at every playback)", 1);
    }
    if skipped > 0 {
        report.partial_effect("FL Studio Mobile: slide notes or note repeats in a rack with an Arpeggiator or Note Echo (not played)", skipped);
    }
    if outside > 0 {
        report.converted("FL Studio Mobile: notes outside the instrument's key range (silent in FLM too)", outside);
    }
    Some((id, length_ticks))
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
            // A drum lane plays the kit: FLM gives every kit sample its own sampler channel (FlmImport.cpp kitIndex).
            let mut kit_channels: Vec<usize> = Vec::new();
            let plays_kit = ch.lanes.iter().any(|l| l.kind() == LaneKind::Drums);
            if plays_kit && !rack.kit.is_empty() {
                for (index, kit) in rack.kit.iter().enumerate() {
                    let sample = sink.add_sample(sample_info(kit));
                    let stem = kit.name.rsplit(['/', '\\']).next().unwrap_or(&kit.name);
                    let kit_name = if !kit.name.is_empty() {
                        kit.name.clone()
                    } else if !stem.is_empty() {
                        stem.to_string()
                    } else {
                        format!("{} {}", name, index + 1)
                    };
                    let instrument = sink.add_instrument(InstrumentInfo {
                        name: kit_name.clone(),
                        kind: "sampler".into(),
                        zones: vec![ZoneInfo { sample, root_key: 60, low_key: 0, high_key: 127, ..Default::default() }],
                        ..Default::default()
                    });
                    let channel = sink.add_channel(ChannelInfo {
                        name: kit_name,
                        instrument: Some(instrument),
                        mixer_track: insert_index as i32,
                        kind: "sampler".into(),
                        ..Default::default()
                    });
                    kit_channels.push(channel);
                }
            }
            // Note-effect modules are no effect slots: the Chain runs over the notes, an active Arpeggiator /
            // Note Echo bakes them over the song (FlmImport.cpp noteFx / bakeTimeline, core/FlmNoteFx.h).
            let mut note_modules: Vec<(u32, Vec<f32>)> = Vec::new();
            for m in &rack.modules {
                if flm_format::module_category(m.module_type) == flm_format::ModuleCategory::NoteEffect {
                    note_modules.push((m.module_type, m.params.clone()));
                    continue;
                }
                let label = flm_format::module_name(m.module_type)
                    .map(|s| s.to_string())
                    .unwrap_or_else(|| {
                        if m.desc_name.is_empty() { format!("Module {}", m.module_type) } else { m.desc_name.clone() }
                    });
                if flm_format::is_generator(m.module_type) {
                    let mut zones = Vec::new();
                    if kit_channels.is_empty() {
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
                    }
                    let mut parameters = if m.module_type == flm_format::module::MINI_SYNTH && m.params.len() >= 44 {
                        // FLM's parameters 1…43 are the desktop MiniSynth's 0…42 (FlmImport.cpp miniSynthState).
                        let mut mapped: Vec<f32> = m.params[1..44].to_vec();
                        // MW Dest has three FLM steps but two desktop ones; OSC Mod's wheel amount has no twin.
                        mapped[3] = if mapped[3] >= 0.5 && mapped[3] < 1.0 { 1.0 } else { 0.0 };
                        if m.params[4] >= 1.0 {
                            mapped[4] = 0.0;
                        }
                        params_of(&mapped)
                    } else {
                        params_of(&m.params)
                    };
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
            if channel_ids.is_empty() && kit_channels.is_empty() && !rack.kit.is_empty() {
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
            }
            if channel_ids.is_empty() && kit_channels.is_empty() {
                report.not_reproduced("FL Studio Mobile channel with no generator", 1);
            }

            // The rack's note effects (FlmImport.cpp, round 190bs/190de): a Chain over the notes, or — with an
            // active Arpeggiator / Note Echo — the rack's notes baked over the song as one pattern.
            let timeline = ch.kind == flm_format::KIND_NORMAL
                && note_modules.iter().any(|(t, p)| flm_note_fx::time_effect_active(*t, p));
            let mut note_chain = NoteChain::default();
            for (ty, params) in &note_modules {
                let label = flm_format::module_name(*ty).unwrap_or("Note effect");
                let on = params.is_empty() || params[0] >= 0.5;
                if timeline {
                    if flm_note_fx::time_effect_active(*ty, params) {
                        report.converted(&format!("FL Studio Mobile: {label} (note effect, baked over the song)"), 1);
                    } else if on && matches!(*ty, flm_note_fx::TRANSPOSE | flm_note_fx::SCALE | flm_note_fx::RANDOMIZER) {
                        report.converted(&format!("FL Studio Mobile: {label} (note effect)"), 1);
                    }
                } else if note_chain.add(*ty, params) {
                    report.converted(&format!("FL Studio Mobile: {label} (note effect)"), 1);
                } else if on {
                    report.dropped_effect(&format!("FL Studio Mobile: {label} (note effect, not converted)"), 1);
                }
            }
            let default_channel = channel_ids.first().copied().unwrap_or(0);
            // (pattern id, length ticks) of the baked timeline pattern, placed by the first note lane below
            let mut baked: Option<(usize, i64)> = None;
            if timeline {
                let generators: Vec<&flm_format::Module> = rack.modules.iter().filter(|m| flm_format::is_generator(m.module_type)).collect();
                let (key_low, key_high) = if generators.len() == 1 {
                    (generators[0].key_low, generators[0].key_high)
                } else {
                    (0, 127)
                };
                let bpm = if project.tempo > 0.0 { project.tempo } else { 120.0 };
                let beats_per_bar = project.numerator.max(1);
                if let Some(b) = bake_timeline(sink, &mut report, ch, &note_modules, default_channel, key_low, key_high, &name, bpm, beats_per_bar) {
                    baked = Some(b);
                }
            }
            let mut baked_placed = false;

            // Lanes: notes / drums -> patterns, audio -> audio clips, automation -> lanes.
            for lane in &ch.lanes {
                match lane.kind() {
                    LaneKind::Notes | LaneKind::Drums => {
                        let drums = lane.kind() == LaneKind::Drums;
                        if !drums {
                            if let Some((pattern_id, pattern_length)) = baked {
                                // (the rack's notes are in the baked pattern: its first note lane holds it, once, from the song's start)
                                if !baked_placed {
                                    let track = sink.add_track(crate::model::TrackInfo { name: if lane.name.is_empty() { name.clone() } else { lane.name.clone() }, ..Default::default() });
                                    sink.add_clip(ClipInfo {
                                        kind: ClipKind::Pattern,
                                        track,
                                        pattern: Some(pattern_id),
                                        start: 0,
                                        length: pattern_length,
                                        ..Default::default()
                                    });
                                    baked_placed = true;
                                }
                                continue;
                            }
                        }
                        for clip in &lane.clips {
                            if clip.events.is_empty() {
                                continue;
                            }
                            let length_beats = if clip.loop_length > 1e-9 { clip.loop_length } else { clip.timeline_length() };
                            let length = beats_to_ticks(length_beats).max(1);
                            let mut pattern = PatternInfo { name: name.clone(), length_ticks: length, ..Default::default() };
                            // FLM plays a slide only while a plain note is held at its start (FlmImport.cpp addPattern).
                            let held = |s: &flm_format::Event| {
                                clip.events.iter().any(|o| {
                                    o.slide == 0
                                        && o.key >= 0
                                        && o.length > 0.0
                                        && o.tick <= s.tick
                                        && (s.tick as f64) < o.tick as f64 + o.length * TICKS_PER_BEAT as f64
                                })
                            };
                            let mut held_back = 0;
                            for e in &clip.events {
                                if e.key < 0 && !drums {
                                    continue;
                                }
                                // The rack's note effects run over the note before its channel (drum lanes untouched).
                                let source_pan = if e.pan == 127 { 0.5f32 } else { e.pan as f32 / 255.0 };
                                let mut played = flm_note_fx::Note {
                                    key: e.key,
                                    velocity: (e.velocity as f32 / 255.0).clamp(0.0, 1.0),
                                    pan: source_pan,
                                };
                                let fx_applies = !drums && e.key >= 0 && !note_chain.empty();
                                if fx_applies && !note_chain.apply(&mut played) {
                                    held_back += 1;
                                    continue;
                                }
                                let (channel, mut key) = if drums {
                                    match kit_channels.get(e.key.max(0) as usize) {
                                        Some(&c) => (c, 60),
                                        None => {
                                            report.not_reproduced("FL Studio Mobile: drum notes without a kit sample (dropped)", 1);
                                            continue;
                                        }
                                    }
                                } else {
                                    (default_channel, if fx_applies { played.key } else { e.key })
                                };
                                let slide = !drums && e.slide != 0;
                                if slide && !held(e) {
                                    report.not_reproduced("FL Studio Mobile: slide note without a held note (FLM plays nothing)", 1);
                                    continue;
                                }
                                let mut start_beat = e.tick as f64 / TICKS_PER_BEAT as f64;
                                if drums {
                                    if let Some(kit) = rack.kit.get(e.key.max(0) as usize) {
                                        start_beat = (start_beat + kit.time_shift).max(0.0);
                                    }
                                }
                                let start = beats_to_ticks(start_beat);
                                if start >= length {
                                    continue;
                                }
                                let note_length = beats_to_ticks(e.length).clamp(1, length - start);
                                let pan = if fx_applies && played.pan != source_pan {
                                    (2.0 * played.pan - 1.0).clamp(-1.0, 1.0)
                                } else if e.pan == 127 {
                                    0.0
                                } else {
                                    ((2.0 * e.pan as f32 - 255.0) / 255.0).clamp(-1.0, 1.0)
                                };
                                let mut note = NoteInfo {
                                    start,
                                    length: note_length,
                                    key,
                                    velocity: if fx_applies { played.velocity } else { (e.velocity as f32 / 255.0).clamp(0.0, 1.0) },
                                    pan,
                                    channel,
                                    slide,
                                    ..Default::default()
                                };
                                if drums && e.value != 0x7FFF {
                                    // The pad's pitch: 2^(2p − 1) of its speed, p = u16 / 65534.
                                    let semitones = 12.0 * (2.0 * (e.value as f64 / 65534.0).min(1.0) - 1.0);
                                    let whole = semitones.round();
                                    note.key = (note.key + whole as i32).clamp(0, 127);
                                    note.fine_pitch = (100.0 * (semitones - whole)) as f32;
                                }
                                let end = note.start + note.length;
                                pattern.notes.push(note.clone());
                                if e.repeat > 0 && !slide {
                                    let odd = ((start_beat * 4.0) as i32) & 1 != 0;
                                    let step = if odd { 0.25 - lane.swing * 0.125 } else { 0.25 + lane.swing * 0.125 };
                                    for i in 1..=e.repeat {
                                        // FLM's own float arithmetic, then the tick truncated.
                                        let frac = (i as f32 / (e.repeat as f32 + 1.0)) * step as f32;
                                        let tick = ((frac as f64 * 128.0f32 as f64) + start_beat * 128.0) as i32;
                                        let hit_start = to_model_ticks(tick as i64);
                                        if hit_start <= note.start || hit_start >= length {
                                            continue;
                                        }
                                        let mut hit = note.clone();
                                        hit.start = hit_start;
                                        hit.length = if drums {
                                            note.length.clamp(1, length - hit_start)
                                        } else {
                                            (end - hit_start).max(1)
                                        };
                                        pattern.notes.push(hit);
                                    }
                                }
                            }
                            pattern.sort_notes();
                            if held_back > 0 {
                                report.converted("FL Studio Mobile: notes a note effect holds back (silent in FLM too)", held_back);
                            }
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

    // FlmImport182cTests.inc flm182c_imports_a_project: the audio clip and the automation lane.
    #[test]
    fn audio_and_automation_lanes_keep_their_values() {
        let mut p = project();
        let mut audio = flm_format::Lane { raw_kind: 2, name: "Audio".into(), ..Default::default() };
        let mut sample = flm_format::SampleRef::default();
        sample.name = "Vox".into();
        sample.root = "@L@".into();
        sample.path = "My Samples/Vocal.wav".into();
        sample.pitch = 2.0;
        let mut clip = flm_format::Clip { start_tick: 256, length: 4.0, offset: 0.5, sample: Some(sample), ..Default::default() };
        clip.events.push(flm_format::Event::default());
        audio.clips.push(clip);
        p.channels[0].lanes.push(audio);

        // module instance 7 is the rack's generator: its automation lands on the channel's parameter 0
        let mut auto = flm_format::Lane { raw_kind: 1, target_module: 7, target_param: 3, name: "Cutoff".into(), ..Default::default() };
        let mut ac = flm_format::Clip { start_tick: 128, ..Default::default() };
        ac.events.push(flm_format::Event { tick: 0, value: 32767, ..Default::default() });
        auto.clips.push(ac);
        p.channels[0].lanes.push(auto);

        let (song, _) = import_flm(&p);
        let audio_clip = song.clips.iter().find(|c| c.kind == crate::model::ClipKind::Audio).expect("audio clip");
        assert_eq!(audio_clip.start, 1920); // 256 FLM ticks = 2 beats
        assert_eq!(audio_clip.length, 3840); // 4 beats
        assert_eq!(audio_clip.offset, 480); // 0.5 beats
        let vox = song.channels.last().expect("the audio clip's channel");
        assert_eq!(vox.kind, "audio_clip");
        assert_eq!(vox.name, "Vox");
        assert_eq!(song.samples.last().unwrap().path.as_deref(), Some("My Samples/Vocal.wav"));

        assert_eq!(song.automations.len(), 1);
        let a = &song.automations[0];
        assert_eq!(a.name, "Cutoff");
        assert_eq!(a.target, crate::model::AutomationTarget::ChannelParam { channel: 0, param: 0 });
        assert_eq!(a.points, vec![(960, 32767.0 / 65535.0)]);
    }

    // FlmImport182cTests.inc flm182c_imports_a_project: a drum kit becomes one sampler channel per kit sample.
    #[test]
    fn drum_kit_splits_into_one_channel_per_sample() {
        let mut p = FlmProject { tempo: 120.0, ..Default::default() };
        let mut ch = Channel { kind: flm_format::KIND_NORMAL, name: "Drums".into(), order: 0.0, ..Default::default() };
        let mut lane = flm_format::Lane { raw_kind: 3, name: "Drums".into(), ..Default::default() };
        let mut clip = flm_format::Clip { start_tick: 0, length: 4.0, ..Default::default() };
        clip.events.push(flm_format::Event { tick: 0, length: 0.25, key: 0, ..Default::default() });
        clip.events.push(flm_format::Event { tick: 128, length: 0.25, key: 1, value: 0xFFFF, ..Default::default() });
        lane.clips.push(clip);
        ch.lanes.push(lane);
        p.channels.push(ch);
        let mut rack = Rack::default();
        rack.kit.push(flm_format::SampleRef { name: "Kick".into(), path: "Kick.wav".into(), time_shift: 0.5, ..Default::default() });
        rack.kit.push(flm_format::SampleRef { name: "Snare".into(), path: "Snare.wav".into(), ..Default::default() });
        p.racks.push(rack);

        let (song, report) = import_flm(&p);
        let kit: Vec<_> = song.channels.iter().filter(|c| c.kind == "sampler").collect();
        assert_eq!(kit.len(), 2);
        assert_eq!((kit[0].name.as_str(), kit[1].name.as_str()), ("Kick", "Snare"));
        assert_eq!(song.samples.len(), 2);
        assert_eq!(song.patterns[0].notes.len(), 2);
        // The kick starts half a beat late (the kit sample's time shift).
        assert_eq!(song.patterns[0].notes[0].start, 480);
        assert_eq!(song.patterns[0].notes[0].channel, 0);
        // The snare's velocity value 0xFFFF is one octave up: key 60 + 12.
        assert_eq!(song.patterns[0].notes[1].channel, 1);
        assert_eq!(song.patterns[0].notes[1].key, 72);
        assert_eq!(song.patterns[0].notes[1].fine_pitch, 0.0);
        assert!(report.not_reproduced.is_empty());
    }

    // FlmImport182cTests.inc: FLM's MiniSynth parameters 1…43 are the desktop plugin's 0…42.
    #[test]
    fn minisynth_params_shift_to_the_desktop_indices() {
        let mut p = FlmProject::default();
        p.channels.push(Channel { kind: flm_format::KIND_NORMAL, name: "Lead".into(), ..Default::default() });
        let mut rack = Rack::default();
        let mut params = vec![0.0f32; 44];
        for (i, v) in params.iter_mut().enumerate() {
            *v = i as f32 / 100.0;
        }
        params[0] = 1.0; // the module's Enable
        params[4] = 0.04; // MW Dest, FLM's first step
        params[5] = 0.7; // OSC Mod
        rack.modules.push(Module { module_type: flm_format::module::MINI_SYNTH, instance_id: 1, params: params.clone(), ..Default::default() });
        let mut osc_mod = params;
        osc_mod[4] = 1.0; // MW Dest on its OSC Mod step
        rack.modules.push(Module { module_type: flm_format::module::MINI_SYNTH, instance_id: 2, params: osc_mod, ..Default::default() });
        p.racks.push(rack);

        let (song, _) = import_flm(&p);
        let inst = &song.instruments[0];
        assert_eq!(inst.kind, "minisynth");
        let near = |v: Option<f64>, want: f64| (v.unwrap() - want).abs() < 1e-6;
        assert!(near(inst.parameters["param_0"].as_f64(), 0.01));
        assert!(near(inst.parameters["param_3"].as_f64(), 0.0)); // FLM's 0.04 is the first desktop step
        assert!(near(inst.parameters["param_4"].as_f64(), 0.7));
        assert!(near(inst.parameters["param_42"].as_f64(), 0.43));
        // OSC Mod's wheel amount has no desktop twin: 0.
        assert!(near(song.instruments[1].parameters["param_4"].as_f64(), 0.0));
    }

    // FlmImport190bsTests.inc flm190bs_note_effects_and_key_ranges_on_import (the key-range drop is the
    // Song model's, not this boundary's): Transpose + C-major Scale with Snap off over the rack's notes.
    #[test]
    fn note_effects_run_over_the_notes_on_import() {
        let mut p = FlmProject { tempo: 120.0, numerator: 4, denominator: 4, ..Default::default() };
        let mut ch = Channel { kind: flm_format::KIND_NORMAL, name: "Keys".into(), ..Default::default() };
        let mut lane = flm_format::Lane { raw_kind: 0, name: "Keys".into(), ..Default::default() };
        let mut clip = flm_format::Clip { start_tick: 0, length: 4.0, loop_length: 4.0, content_id: 1, ..Default::default() };
        for (beat, key) in [(0, 60), (1, 61), (2, 31), (3, 100)] {
            clip.events.push(flm_format::Event { tick: beat * 128, length: 1.0, key, velocity: 200, pan: 127, ..Default::default() });
        }
        lane.clips.push(clip);
        ch.lanes.push(lane);
        p.channels.push(ch);
        let mut rack = Rack::default();
        rack.modules.push(Module { module_type: flm_format::module::SUPER_SAW, instance_id: 2, params: vec![1.0, 0.5], ..Default::default() });
        rack.modules.push(Module { module_type: crate::flm_note_fx::TRANSPOSE, instance_id: 3, params: vec![1.0, 0.625, 0.5], ..Default::default() });
        let mut scale = vec![1.0f32, 0.0, 1.0 / 33.0, 0.0];
        for i in 0..12 {
            scale.push(if (0x0AB5u16 >> i) & 1 != 0 { 1.0 } else { 0.0 });
        }
        rack.modules.push(Module { module_type: crate::flm_note_fx::SCALE, instance_id: 4, params: scale, ..Default::default() });
        p.racks.push(rack);

        let (song, report) = import_flm(&p);
        assert_eq!(song.patterns.len(), 1);
        let keys: Vec<i32> = song.patterns[0].notes.iter().map(|n| n.key).collect();
        // 60 -> 72 plays; 61 -> 73 held back by the Scale; 31 -> 43 and 100 -> 112 play
        assert_eq!(keys, vec![72, 43, 112]);
        assert_eq!(song.patterns[0].notes[1].start, 2 * 960);
        assert_eq!(report.converted.get("FL Studio Mobile: Transpose (note effect)"), Some(&1));
        assert_eq!(report.converted.get("FL Studio Mobile: Scale (note effect)"), Some(&1));
        assert_eq!(report.converted.get("FL Studio Mobile: notes a note effect holds back (silent in FLM too)"), Some(&1));
        // note-effect modules are no effect slots
        assert!(song.mixer_inserts[0].effects.is_empty(), "{:?}", song.mixer_inserts[0].effects);
    }

    // FlmImport190deTests.inc flm190de_arpeggiator_and_note_echo (import half): an active Arpeggiator bakes the
    // rack's notes over the song as one pattern, both clips' passes included.
    #[test]
    fn arpeggiator_bakes_the_rack_notes_over_the_song() {
        let mut p = FlmProject { tempo: 120.0, numerator: 4, denominator: 4, ..Default::default() };
        let mut ch = Channel { kind: flm_format::KIND_NORMAL, name: "Arp".into(), ..Default::default() };
        let mut lane = flm_format::Lane { raw_kind: 0, name: "Arp".into(), ..Default::default() };
        let chord = |events: &mut Vec<flm_format::Event>| {
            for key in [60, 64, 67] {
                events.push(flm_format::Event { tick: 0, length: 4.0, key, velocity: 204, pan: 127, ..Default::default() });
            }
        };
        let mut clip1 = flm_format::Clip { start_tick: 0, length: 4.0, loop_length: 4.0, content_id: 1, ..Default::default() };
        chord(&mut clip1.events);
        let clip2 = flm_format::Clip { start_tick: 8 * 128, length: 4.0, loop_length: 4.0, content_id: 1, ..Default::default() };
        lane.clips.push(clip1);
        lane.clips.push(clip2);
        ch.lanes.push(lane);
        p.channels.push(ch);
        let mut arp = vec![0.0f32; 33];
        arp[0] = 1.0;
        arp[1] = 2.0 / 7.0;
        arp[2] = 4.0 / 19.0;
        arp[3] = 1.0;
        arp[7] = 0.5;
        arp[8] = 0.5;
        for base in [9usize, 20] {
            arp[base] = 0.4444444;
            arp[base + 3] = 0.5;
            arp[base + 4] = 0.5;
            arp[base + 6] = 0.5;
        }
        arp[31] = 6.0 / 14.0;
        arp[32] = 6.0 / 14.0;
        arp[10] = 2.0 / 23.0;
        arp[19] = 1.0;
        let mut rack = Rack::default();
        rack.modules.push(Module { module_type: flm_format::module::SUPER_SAW, instance_id: 2, params: vec![1.0, 0.5], key_low: 0, key_high: 127, ..Default::default() });
        rack.modules.push(Module { module_type: crate::flm_note_fx::ARPEGGIATOR, instance_id: 3, params: arp, ..Default::default() });
        p.racks.push(rack);

        let (song, report) = import_flm(&p);
        assert_eq!(song.patterns.len(), 1, "{:?}", song.patterns.iter().map(|x| x.name.clone()).collect::<Vec<_>>());
        let pat = &song.patterns[0];
        assert_eq!(pat.name, "Arp (note effects)");
        assert_eq!(pat.notes.len(), 16);
        assert_eq!((pat.notes[0].start, pat.notes[0].key), (0, 60));
        assert_eq!((pat.notes[1].start, pat.notes[1].key), (480, 64));
        assert_eq!((pat.notes[8].start, pat.notes[8].key), (8 * 960, 60));
        assert_eq!(song.clips.iter().filter(|c| c.kind == ClipKind::Pattern).count(), 1);
        assert_eq!(report.converted.get("FL Studio Mobile: Arpeggiator (note effect, baked over the song)"), Some(&1));
        assert!(report.dropped_effects.is_empty(), "{:?}", report.dropped_effects);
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
