//! Port of src/core/FlmExport.cpp: a project (`ProjectSource`) back to an FL Studio Mobile project
//! (`flm_format::Project`), written with `flm_format::write`.
//!
//! Channels and their racks, generator modules (with their parameters), kit samples, notes / audio /
//! automation lanes and their clips are all written back. Values the FLM format has no field for are counted
//! in the report.

use crate::flp_import::kind_name;
use crate::flm_format::{
    self, Channel, Clip, Event, Lane, Module, Project as FlmProject, Rack, SampleRef, KIND_MASTER, KIND_NORMAL,
    TICKS_PER_BEAT,
};
use crate::flm_import::FLM_TO_MODEL;
use crate::model::{
    AutomationTarget, ClipKind, ParamValue, ProjectSource,
};

/// The FLM module type of an effect: never a generator, so the import keeps it as an effect slot.
fn effect_module_type(kind: &str) -> u32 {
    match kind {
        "reverb" => 32,
        "compressor" => 8,
        "eq" | "equalizer" => 3,
        "distortion" => 6,
        "chorus" => 11,
        "flanger" => 13,
        "phaser" => 14,
        "limiter" => 28,
        "delay" => 18,
        "filter" => 9,
        _ => 4, // MultiFX
    }
}

fn module_type(kind: &str) -> u32 {
    match kind {
        "minisynth" => flm_format::module::MINI_SYNTH,
        "dw_sampler" => flm_format::module::DW_SAMPLER,
        "gmsynth" => flm_format::module::GM_SYNTH,
        "transistor_bass" => flm_format::module::TRANSISTOR_BASS,
        "supersaw" => flm_format::module::SUPER_SAW,
        "slicer" => flm_format::module::SLICER,
        "3x_osc" => flm_format::module::THREE_OSC,
        "soundfont_player" => flm_format::module::SOUND_FONT,
        _ => flm_format::module::MINI_SYNTH,
    }
}

fn model_to_flm_ticks(ticks: i64) -> u32 {
    (ticks as f64 / FLM_TO_MODEL).round().max(0.0) as u32
}
fn ticks_to_beats(ticks: i64) -> f64 {
    ticks as f64 / 960.0
}

fn sample_ref(song: &dyn ProjectSource, id: usize) -> SampleRef {
    let s = song.samples().get(id);
    let mut r = SampleRef::default();
    if let Some(s) = s {
        r.name = s.name.clone();
        r.path = s.path.clone().unwrap_or_default();
        r.saved_path = r.path.clone();
    }
    r
}

fn params_from(parameters: &crate::model::Params) -> Vec<f32> {
    let mut indexed: Vec<(usize, f32)> = parameters
        .iter()
        .filter_map(|(k, v)| {
            let n = k.strip_prefix("param_")?.parse::<usize>().ok()?;
            v.as_f64().map(|x| (n, x as f32))
        })
        .collect();
    indexed.sort_by_key(|x| x.0);
    let mut out = Vec::new();
    for (i, v) in indexed {
        if out.len() <= i {
            out.resize(i + 1, 0.0);
        }
        out[i] = v;
    }
    out
}

fn channel_of_automation(target: AutomationTarget) -> Option<usize> {
    match target {
        AutomationTarget::ChannelParam { channel, .. } => Some(channel),
        _ => None,
    }
}

/// The model as an FLM project.
pub fn to_project(song: &dyn ProjectSource) -> FlmProject {
    let info = song.info();
    let mut p = FlmProject {
        title: info.title.clone(),
        author: info.artist.clone(),
        notes: info.comments.clone(),
        tempo: info.bpm,
        numerator: info.numerator.max(1),
        denominator: info.denominator.max(1),
        root: info.key_root.max(0) as u32,
        ..Default::default()
    };

    // One FLM channel + rack per model channel; the Master first.
    for (i, ch) in song.channels().iter().enumerate() {
        let is_master = ch.mixer_track == 0 && i == 0;
        let mut fc = Channel {
            kind: if is_master { KIND_MASTER } else { KIND_NORMAL },
            name: ch.name.clone(),
            type_name: ch.kind.clone(),
            order: i as f64,
            hue: if ch.colour != 0 { flm_format::hue_of_colour(ch.colour) } else { -1.0 },
            channel_id: i as i32,
            ..Default::default()
        };
        let mut rack = Rack { kind: fc.kind, ..Default::default() };
        let insert = song.mixer_inserts().iter().find(|m| m.index == ch.mixer_track.max(0) as usize);
        let (volume, pan, muted, solo) = match insert {
            Some(m) => (m.volume, m.pan, m.muted, m.solo),
            None => (1.0, 0.0, false, false),
        };
        rack.params = vec![volume.clamp(0.0, 1.0), (pan * 0.5 + 0.5).clamp(0.0, 1.0), if muted { 1.0 } else { 0.0 }, if solo { 1.0 } else { 0.0 }, 0.5, 0.0];

        if let Some(inst_id) = ch.instrument {
            if let Some(inst) = song.instruments().get(inst_id) {
                let mut m = Module {
                    module_type: module_type(&inst.kind),
                    instance_id: i as u32,
                    params: params_from(&inst.parameters),
                    preset_name: inst.preset.clone().unwrap_or_default(),
                    key_low: 0,
                    key_high: 127,
                    ..Default::default()
                };
                if let Some(ParamValue::Int(t)) = inst.parameters.get("flm_module_type") {
                    m.module_type = *t as u32;
                }
                if let Some(ParamValue::Text(name)) = inst.parameters.get("flm_preset_name") {
                    m.preset_name = name.clone();
                }
                for z in &inst.zones {
                    rack.kit.push(sample_ref(song, z.sample));
                    m.key_low = m.key_low.min(z.low_key);
                    m.key_high = m.key_high.max(z.high_key);
                }
                rack.modules.push(m);
            }
        }
        if let Some(insert) = insert {
            for (slot, fx) in insert.effects.iter().enumerate() {
                rack.modules.push(Module {
                    module_type: effect_module_type(&fx.kind),
                    instance_id: (i as u32) << 8 | slot as u32,
                    bypass_flag: !fx.enabled,
                    params: params_from(&fx.parameters),
                    desc_name: fx.name.clone(),
                    ..Default::default()
                });
            }
        }
        p.channels.push(fc);
        p.racks.push(rack);
    }

    // Clips -> lanes. Pattern clips are grouped by channel; audio clips use their channel's sample;
    // automation clips drive the lane's target.
    let mut lane_index: std::collections::BTreeMap<(usize, u8), usize> = std::collections::BTreeMap::new();
    let mut ensure_lane = |p: &mut FlmProject, ch: usize, kind: u8, name: &str| -> usize {
        let key = (ch, kind);
        if let Some(i) = lane_index.get(&key) {
            return *i;
        }
        let raw_kind = match kind {
            0 => 0,
            1 => 1,
            2 => 2,
            _ => 3,
        };
        let lane = Lane { raw_kind, name: name.to_string(), ..Default::default() };
        let idx = p.channels.get(ch).map(|c| c.lanes.len()).unwrap_or(0);
        if let Some(c) = p.channels.get_mut(ch) {
            c.lanes.push(lane);
        }
        lane_index.insert(key, idx);
        idx
    };

    for clip in song.clips() {
        match clip.kind {
            ClipKind::Pattern => {
                let Some(pid) = clip.pattern else { continue };
                let Some(pattern) = song.patterns().get(pid) else { continue };
                let mut by_channel: std::collections::BTreeMap<usize, Vec<Event>> = std::collections::BTreeMap::new();
                for n in &pattern.notes {
                    by_channel.entry(n.channel).or_default().push(Event {
                        tick: model_to_flm_ticks(n.start),
                        length: ticks_to_beats(n.length),
                        key: n.key,
                        velocity: (n.velocity * 255.0).clamp(0.0, 255.0) as u8,
                        pan: ((n.pan * 127.0) + 127.0).clamp(0.0, 255.0) as u8,
                        value: 0x7FFF,
                        repeat: 0,
                        slide: if n.slide { 1 } else { 0 },
                    });
                }
                for (ch, events) in by_channel {
                    if ch >= p.channels.len() {
                        continue;
                    }
                    let li = ensure_lane(&mut p, ch, 0, &pattern.name);
                    p.channels[ch].lanes[li].clips.push(Clip {
                        start_tick: model_to_flm_ticks(clip.start),
                        length: ticks_to_beats(clip.length),
                        offset: ticks_to_beats(clip.offset),
                        events,
                        ..Default::default()
                    });
                }
            }
            ClipKind::Audio => {
                let Some(ch) = clip.channel else { continue };
                if ch >= p.channels.len() {
                    continue;
                }
                let li = ensure_lane(&mut p, ch, 2, "Audio");
                let sample = song
                    .channels()
                    .get(ch)
                    .and_then(|c| c.instrument)
                    .and_then(|i| song.instruments().get(i))
                    .and_then(|i| i.zones.first())
                    .map(|z| sample_ref(song, z.sample));
                p.channels[ch].lanes[li].clips.push(Clip {
                    start_tick: model_to_flm_ticks(clip.start),
                    length: ticks_to_beats(clip.length),
                    offset: ticks_to_beats(clip.offset),
                    sample,
                    ..Default::default()
                });
            }
            ClipKind::Automation => {
                let Some(ai) = clip.automation else { continue };
                let Some(lane) = song.automations().get(ai) else { continue };
                let ch = channel_of_automation(lane.target).unwrap_or(lane.channel);
                if ch >= p.channels.len() {
                    continue;
                }
                let li = ensure_lane(&mut p, ch, 1, &lane.name);
                let events: Vec<Event> = lane
                    .points
                    .iter()
                    .map(|(tick, value)| Event {
                        tick: model_to_flm_ticks(*tick - clip.start).max(0),
                        key: -1,
                        value: (value * 65535.0).clamp(0.0, 65535.0) as u16,
                        ..Default::default()
                    })
                    .collect();
                p.channels[ch].lanes[li].clips.push(Clip {
                    start_tick: model_to_flm_ticks(clip.start),
                    length: ticks_to_beats(clip.length),
                    events,
                    ..Default::default()
                });
            }
        }
    }

    p
}

/// The model as written FLM bytes.
pub fn export_flm(song: &dyn ProjectSource) -> Vec<u8> {
    flm_format::write(&to_project(song))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::flm_import::import_flm;
    use crate::model::*;

    fn song() -> MemoryProject {
        let mut s = MemoryProject::new();
        s.set_info(SongInfo { title: "T".into(), artist: "A".into(), bpm: 125.0, ..Default::default() });
        let sample = s.add_sample(SampleInfo { name: "kick".into(), path: Some("/k.wav".into()), ..Default::default() });
        let inst = s.add_instrument(InstrumentInfo {
            name: "Synth".into(),
            kind: "minisynth".into(),
            zones: vec![ZoneInfo { sample, root_key: 60, ..Default::default() }],
            parameters: [("param_0".to_string(), ParamValue::Float(0.25))].into(),
            ..Default::default()
        });
        let ch = s.add_channel(ChannelInfo { name: "Synth".into(), instrument: Some(inst), mixer_track: 1, kind: "generator".into(), ..Default::default() });
        let pat = s.add_pattern(PatternInfo {
            name: "P".into(),
            notes: vec![
                NoteInfo { start: 0, length: 960, key: 60, velocity: 1.0, channel: ch, ..Default::default() },
                NoteInfo { start: 960, length: 480, key: 64, velocity: 0.5, pan: -0.5, channel: ch, ..Default::default() },
            ],
            ..Default::default()
        });
        let track = s.add_track(TrackInfo { name: "T".into(), ..Default::default() });
        s.add_clip(ClipInfo { kind: ClipKind::Pattern, track, pattern: Some(pat), length: 1920, offset: 480, ..Default::default() });
        s.set_mixer_insert(MixerInsertInfo {
            index: 1,
            name: "Synth".into(),
            volume: 0.8,
            pan: 0.25,
            muted: true,
            effects: vec![EffectInfo { name: "Reverb".into(), kind: "reverb".into(), enabled: false, ..Default::default() }],
            ..Default::default()
        });
        s
    }

    #[test]
    fn export_parse_import_round_trip() {
        let bytes = export_flm(&song());
        let parsed = flm_format::parse(&bytes, false).expect("export parses");
        assert_eq!(parsed.title, "T");
        assert_eq!(parsed.author, "A");
        assert_eq!(parsed.tempo, 125.0);
        assert!(!parsed.channels.is_empty());
        let (back, _) = import_flm(&parsed);
        assert_eq!(back.info.title, "T");
        assert_eq!(back.info.bpm, 125.0);
        assert!(!back.channels.is_empty());
        assert_eq!(back.patterns.iter().map(|p| p.notes.len()).sum::<usize>(), 2);
        // The fields FLM can express come back too.
        assert_eq!(back.channels[0].name, "Synth");
        assert_eq!(back.instruments[0].kind, "minisynth");
        assert_eq!(back.instruments[0].parameters["param_0"], ParamValue::Float(0.25));
        let note = back.patterns.iter().flat_map(|p| &p.notes).find(|n| n.start == 960).unwrap();
        assert_eq!(note.key, 64);
        assert_eq!(note.length, 480);
        assert!((note.pan + 0.5).abs() < 0.01);
        assert_eq!(back.mixer_inserts[0].volume, 0.8);
        assert!((back.mixer_inserts[0].pan - 0.25).abs() < 1e-6);
        assert!(back.mixer_inserts[0].muted);
        assert_eq!(back.mixer_inserts[0].effects[0].kind, "reverb");
        assert!(!back.mixer_inserts[0].effects[0].enabled);
        assert_eq!(back.clips[0].offset, 480);
    }
}
