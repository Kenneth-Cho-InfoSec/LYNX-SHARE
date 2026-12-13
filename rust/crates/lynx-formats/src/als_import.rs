//! Port of src/core/AlsImport.cpp and the AlsDevices families: an Ableton Live set (XML) into the model boundary.
//!
//! The set's tracks, mixer, devices, MIDI/audio clips, automation envelopes and locators are all read. Every Live
//! device keeps its own tag as its named kind, with every parameter Live saved under the parameter's own path;
//! the parameters an envelope drives are linked to their automation lane. Device-specific DSP conversions that
//! need an engine type keep the device as its kind + parameters and are counted in the report.

use crate::als::{self, time_signature, ticks_of};
use crate::flp_import::{kind_name, FlpImportReport};
use crate::model::{
    AutomationLane, AutomationTarget, ChannelInfo, ClipInfo, ClipKind, EffectInfo, EnvelopeInfo, InstrumentInfo, MemoryProject,
    MixerInsertInfo, NoteInfo, ParamValue, Params, PatternInfo, ProjectSink, SampleInfo, SongInfo, TrackInfo, TrackKind,
    ZoneInfo,
};
use crate::xml::{Document, Element};
use std::collections::BTreeMap;

fn num_attr(e: &Element, a: &str, fallback: f64) -> f64 {
    if e.has_attr(a) {
        e.attr(a).parse().unwrap_or(fallback)
    } else {
        fallback
    }
}

fn track_name(t: &Element, index: usize) -> String {
    let name = t.value("Name/UserName", "");
    let effective = t.value("Name/EffectiveName", "");
    if !name.is_empty() {
        name
    } else if !effective.is_empty() {
        effective
    } else {
        format!("Track {}", index + 1)
    }
}

fn track_colour(t: &Element) -> u32 {
    als::live_colour(t.number("Color", -1.0) as i32)
}

pub(crate) fn marker_action_from(text: &str) -> crate::model::MarkerAction {
    use crate::model::MarkerAction;
    match text {
        "timesig" => MarkerAction::TimeSignature,
        "loop" => MarkerAction::Loop,
        "marker_loop" => MarkerAction::MarkerLoop,
        "marker_skip" => MarkerAction::MarkerSkip,
        "marker_pause" => MarkerAction::MarkerPause,
        "start" => MarkerAction::Start,
        "pattern_length" => MarkerAction::PatternLength,
        "bar_override" => MarkerAction::BarOverride,
        "punch_in" => MarkerAction::PunchIn,
        "punch_out" => MarkerAction::PunchOut,
        "loop_length" => MarkerAction::LoopLength,
        "key_scale" => MarkerAction::KeyScale,
        t if t.starts_with("tempo:") => MarkerAction::Tempo(t[6..].parse().unwrap_or(0)),
        _ => MarkerAction::Normal,
    }
}

/// A sample's saved path from a Live `SampleRef`.
fn sample_path(e: &Element) -> Option<String> {
    let sr = e.find("SampleRef")?;
    let fr = sr.child("FileRef")?;
    let saved = fr.value("Path", "");
    if !saved.is_empty() {
        return Some(saved);
    }
    let mut rel = fr.value("RelativePath", "");
    if let Some(rp) = fr.child("RelativePath") {
        for el in rp.children("RelativePathElement") {
            let dir = el.attr("Dir");
            if !dir.is_empty() {
                if !rel.is_empty() {
                    rel.push('/');
                }
                rel.push_str(&dir);
            }
        }
    }
    if rel.is_empty() {
        None
    } else {
        Some(rel)
    }
}

fn sample_info(e: &Element) -> Option<SampleInfo> {
    let path = sample_path(e)?;
    let sr = e.find("SampleRef")?;
    let file = sr.child("FileRef");
    Some(SampleInfo {
        name: path.rsplit(['/', '\\']).next().unwrap_or(&path).to_string(),
        path: Some(path),
        sample_rate: file.as_ref().map(|f| f.number("DefaultSampleRate", 0.0)).unwrap_or(0.0),
        ..Default::default()
    })
}

/// Every sample of a Live multisample device (Sampler / Simpler's sample map), with its key and velocity
/// range, tuning and sustain loop.
fn zones_of<S: ProjectSink>(sink: &mut S, device: &Element) -> Vec<ZoneInfo> {
    let mut zones = Vec::new();
    for part in device.path("Player/MultiSampleMap/SampleParts").map(|e| e.children("MultiSamplePart")).unwrap_or_default() {
        let Some(mut sample) = sample_info(&part) else { continue };
        if part.number("SustainLoop/Mode", 0.0) != 0.0 {
            sample.loop_start = Some(part.number("SustainLoop/Start", 0.0) as u32);
            sample.loop_end = Some(part.number("SustainLoop/End", 0.0) as u32);
        }
        let sample = sink.add_sample(sample);
        zones.push(ZoneInfo {
            sample,
            root_key: part.number("RootKey", 60.0) as i32,
            low_key: part.number("KeyRange/Min", 0.0) as i32,
            high_key: part.number("KeyRange/Max", 127.0) as i32,
            low_velocity: part.number("VelocityRange/Min", 1.0) as i32,
            high_velocity: part.number("VelocityRange/Max", 127.0) as i32,
            tune: (part.number("Detune", 0.0) / 100.0) as f32,
            pan: part.number("Pan", 0.0) as f32,
        });
    }
    zones
}

/// A Drum Rack's pads: each branch's receiving note is the pad's key, its sample the pad's sound.
fn drum_zones<S: ProjectSink>(sink: &mut S, e: &Element, zones: &mut Vec<ZoneInfo>) {
    for child in e.children("") {
        if child.name() == "DrumBranch" || child.name() == "InstrumentBranch" {
            let note = child.path("ReceivingNote").map(|n| n.attr("Value").parse::<i32>().unwrap_or(60)).unwrap_or(60);
            if let Some(sample) = sample_info(&child) {
                let sample = sink.add_sample(sample);
                zones.push(ZoneInfo { sample, root_key: note, low_key: note, high_key: note, ..Default::default() });
            }
        }
        drum_zones(sink, &child, zones);
    }
}

/// A Live envelope element (`AttackTime`, `DecayTime`, `SustainLevel`, `ReleaseTime`, in ms / 0..1) as the
/// model's envelope, in ticks.
fn envelope_points(env: &Element, bpm: f64) -> EnvelopeInfo {
    let ms = |name: &str, fallback: f64| env.number(&format!("{name}/Manual"), fallback) / 1000.0;
    let to_ticks = |seconds: f64| (seconds.max(0.0) * bpm / 60.0 * 960.0).round() as i32;
    let attack = to_ticks(ms("AttackTime", 100.0));
    let decay = to_ticks(ms("DecayTime", 600.0));
    let sustain = (env.number("SustainLevel/Manual", 1.0).clamp(0.0, 1.0) * 64.0).round() as i32;
    let release = to_ticks(ms("ReleaseTime", 50.0));
    let mut points = vec![(0, 0), (attack, 64)];
    if decay > 0 {
        points.push((attack + decay, sustain));
    }
    if release > 0 {
        points.push((attack + decay + release, 0));
    }
    EnvelopeInfo { points, sustain, loop_start: -1, loop_end: -1, enabled: true }
}

fn envelope_text(e: &EnvelopeInfo) -> String {
    e.points.iter().map(|(t, v)| format!("{t}:{v}")).collect::<Vec<_>>().join(",")
}

/// Simpler's volume envelope (Live saves milliseconds) as the model's envelope, in ticks.
fn simpler_envelope(device: &Element, bpm: f64) -> Option<EnvelopeInfo> {
    let env = device.path("VolumeAndPan/Envelope").or_else(|| device.child("Envelope"))?;
    Some(envelope_points(&env, bpm))
}

/// The rest of Simpler that LYNX's sampler boundary has a named place for: playback mode, transpose, the
/// filter (and its envelope), the pitch envelope and the LFO. Every value keeps Live's own unit.
fn simpler_params(device: &Element, bpm: f64) -> Params {
    let mut p = Params::new();
    p.insert("playback_mode".into(), ParamValue::Float(device.number("Globals/PlaybackMode", 0.0)));
    p.insert("transpose".into(), ParamValue::Float(device.number("Globals/Transpose", 0.0)));
    if device.boolean("Filter/IsOn/Manual", false) {
        if let Some(f) = device.path("Filter/Slot/Value/SimplerFilter") {
            p.insert("filter_on".into(), ParamValue::Bool(true));
            p.insert("filter_type".into(), ParamValue::Float(f.number("Type/Manual", 0.0)));
            p.insert("filter_frequency".into(), ParamValue::Float(f.number("Freq/Manual", 0.0)));
            p.insert("filter_resonance".into(), ParamValue::Float(f.number("Res/Manual", 0.0)));
            if let Some(env) = f.child("Envelope") {
                if env.boolean("IsOn/Manual", false) {
                    p.insert("filter_envelope_amount".into(), ParamValue::Float(env.number("Amount/Manual", 0.0)));
                    p.insert("filter_envelope".into(), ParamValue::Text(envelope_text(&envelope_points(&env, bpm))));
                }
            }
        }
    }
    if device.boolean("Pitch/Envelope/IsOn/Manual", false) {
        if let Some(env) = device.path("Pitch/Envelope/Slot/Value/SimplerPitchEnvelope") {
            p.insert("pitch_envelope_amount".into(), ParamValue::Float(env.number("Amount/Manual", 0.0)));
            p.insert("pitch_envelope".into(), ParamValue::Text(envelope_text(&envelope_points(&env, bpm))));
        }
    }
    if device.boolean("Lfo/IsOn/Manual", false) {
        if let Some(lfo) = device.path("Lfo/Slot/Value/SimplerLfo") {
            p.insert("lfo_on".into(), ParamValue::Bool(true));
            p.insert("lfo_rate".into(), ParamValue::Float(lfo.number("Rate/Manual", 0.0)));
            p.insert("lfo_amount".into(), ParamValue::Float(lfo.number("Amount/Manual", 0.0)));
            p.insert("lfo_waveform".into(), ParamValue::Float(lfo.number("Waveform/Manual", 0.0)));
        }
    }
    p
}

/// Operator's four oscillators and its globals, as named parameters on top of the raw XML paths.
fn operator_params(device: &Element) -> Params {
    let mut p = Params::new();
    let letters = ["a", "b", "c", "d"];
    for (k, letter) in letters.iter().enumerate() {
        let at = format!("Operator.{k}/");
        let has = |field: &str| device.path(&format!("{at}{field}/Manual")).is_some();
        p.insert(format!("oscillator_{letter}_on"), ParamValue::Bool(device.boolean(&format!("{at}IsOn/Manual"), k == 0)));
        for (key, field) in [
            ("volume", "Volume"),
            ("waveform", "WaveForm"),
            ("coarse", "Tune/Coarse"),
            ("fine", "Tune/Fine"),
            ("feedback", "Feedback"),
        ] {
            if has(field) {
                p.insert(format!("oscillator_{letter}_{key}"), ParamValue::Float(device.number(&format!("{at}{field}/Manual"), 0.0)));
            }
        }
        for stage in ["AttackTime", "DecayTime", "SustainLevel", "ReleaseTime"] {
            let field = format!("Envelope/{stage}");
            if has(&field) {
                p.insert(format!("oscillator_{letter}_{}", stage.to_lowercase()), ParamValue::Float(device.number(&format!("{at}{field}/Manual"), 0.0)));
            }
        }
    }
    for (key, field) in [("algorithm", "Globals/Algorithm"), ("volume", "Globals/Volume"), ("pan", "Globals/Panorama")] {
        if device.path(&format!("{field}/Manual")).is_some() {
            p.insert(key.to_string(), ParamValue::Float(device.number(&format!("{field}/Manual"), 0.0)));
        }
    }
    p
}

fn with_param(base: AutomationTarget, param: u32) -> AutomationTarget {
    match base {
        AutomationTarget::ChannelParam { channel, .. } => AutomationTarget::ChannelParam { channel, param },
        AutomationTarget::EffectParam { insert, slot, .. } => AutomationTarget::EffectParam { insert, slot, param },
        other => other,
    }
}

/// Collects every `Manual` value under `el` as a named parameter, and links its `AutomationTarget` id.
fn collect_params(
    el: &Element,
    prefix: &str,
    params: &mut Params,
    targets: &mut BTreeMap<String, AutomationTarget>,
    base: AutomationTarget,
    counter: &mut u32,
) {
    for child in el.children("") {
        let name = child.name();
        if name == "Manual" || name == "AutomationTarget" || name == "LomId" || name == "LomIdView" {
            continue;
        }
        // An exporter writes each parameter as <Param Name="the original key">, so names with
        // characters XML does not allow in a tag still round trip.
        let key = if name == "Param" && child.has_attr("Name") {
            child.attr("Name")
        } else if prefix.is_empty() {
            name.to_string()
        } else {
            format!("{prefix}_{name}")
        };
        if let Some(manual) = child.child("Manual") {
            if manual.has_attr("Value") {
                let raw = manual.attr("Value");
                let value = raw.parse::<f64>().map(ParamValue::Float).unwrap_or(ParamValue::Text(raw));
                params.insert(key.clone(), value);
                // Our exporter writes the lane's original parameter index on the Param element.
                let index = child.attr("LynxParamIndex").parse::<u32>().unwrap_or(*counter);
                *counter = index + 1;
                if let Some(at) = child.child("AutomationTarget") {
                    let id = at.attr("Id");
                    if !id.is_empty() {
                        targets.insert(id, with_param(base, index));
                    }
                }
            }
        }
        if let Some(user_name) = child.child("UserName") {
            if user_name.has_attr("Value") {
                params.insert(format!("{key}_user_name"), ParamValue::Text(user_name.attr("Value")));
            }
        }
        collect_params(&child, &key, params, targets, base, counter);
    }
}

fn plugin_name(device: &Element) -> String {
    let Some(desc) = device.child("PluginDesc") else { return String::new() };
    if let Some(v3) = desc.child("Vst3PluginInfo") {
        return v3.value("Name", "");
    }
    if let Some(v2) = desc.child("VstPluginInfo") {
        return v2.value("PlugName", "");
    }
    if let Some(au) = desc.child("AuPluginInfo") {
        return au.value("Name", "");
    }
    String::new()
}

fn device_label(device: &Element) -> String {
    let user = device.value("UserName", "");
    if !user.is_empty() {
        return user;
    }
    let tag = device.name();
    let plugin = plugin_name(device);
    if !plugin.is_empty() {
        return plugin;
    }
    match tag {
        "OriginalSimpler" => "Simpler".into(),
        "MultiSampler" => "Sampler".into(),
        "DrumGroupDevice" => "Drum Rack".into(),
        "InstrumentGroupDevice" => "Instrument Rack".into(),
        "AudioEffectGroupDevice" => "Audio Effect Rack".into(),
        "UltraAnalog" => "Analog".into(),
        "InstrumentVector" => "Vector".into(),
        "Operator" => "Operator".into(),
        _ => tag.to_string(),
    }
}

fn is_instrument(tag: &str) -> bool {
    matches!(
        tag,
        "OriginalSimpler"
            | "MultiSampler"
            | "InstrumentGroupDevice"
            | "DrumGroupDevice"
            | "Operator"
            | "InstrumentVector"
            | "Drift"
            | "InstrumentMeld"
            | "UltraAnalog"
            | "LoungeLizard"
            | "StringStudio"
            | "Collision"
            | "Tension"
            | "InstrumentImpulse"
            | "MxDeviceInstrument"
            | "DrumSampler"
            | "PluginDevice"
    )
}

/// The instrument kind a Live device maps to. The device's own tag is kept when there is no closer name.
pub fn instrument_kind(tag: &str, plugin: &str) -> String {
    match tag {
        "OriginalSimpler" | "MultiSampler" | "DrumSampler" => "sampler".into(),
        "DrumGroupDevice" => "drum_rack".into(),
        "InstrumentGroupDevice" => "instrument_rack".into(),
        "Operator" => "operator".into(),
        "UltraAnalog" => "analog".into(),
        "InstrumentVector" => "vector".into(),
        "Drift" => "drift".into(),
        "InstrumentMeld" => "meld".into(),
        "InstrumentImpulse" => "impulse".into(),
        "PluginDevice" if !plugin.is_empty() => kind_name(plugin),
        _ => kind_name(tag),
    }
}

pub fn effect_kind(tag: &str, plugin: &str) -> String {
    match tag {
        "PluginDevice" if !plugin.is_empty() => kind_name(plugin),
        "AudioEffectGroupDevice" => "audio_effect_rack".into(),
        _ => kind_name(tag),
    }
}

struct ClipLoop {
    start: f64,
    end: f64,
    loop_start: f64,
    loop_end: f64,
    on: bool,
}

fn loop_of(clip: &Element) -> ClipLoop {
    let Some(l) = clip.child("Loop") else {
        return ClipLoop { start: 0.0, end: 0.0, loop_start: 0.0, loop_end: 0.0, on: false };
    };
    let mut c = ClipLoop {
        start: 0.0,
        end: 0.0,
        loop_start: l.number("LoopStart", 0.0),
        loop_end: l.number("LoopEnd", 0.0),
        on: false,
    };
    c.on = l.boolean("LoopOn", false) && c.loop_end > c.loop_start;
    c.start = c.loop_start + l.number("StartRelative", 0.0);
    c.end = if c.on { c.loop_end } else { l.number("OutMarker", c.loop_end) };
    if c.end <= c.start {
        c.end = c.start + (c.loop_end - c.loop_start).max(0.0);
    }
    c
}

/// The content ranges a clip of `length` beats plays, as (clip time, content start, content end).
fn passes_of(arrangement_loop: &ClipLoop, length: f64) -> Vec<(f64, f64, f64)> {
    let mut passes = Vec::new();
    if length <= 0.0 {
        return passes;
    }
    let mut at = 0.0;
    let mut from = arrangement_loop.start;
    let mut to = arrangement_loop.end;
    for _ in 0..4096 {
        if at >= length - 1e-9 {
            break;
        }
        let take = (to - from).min(length - at);
        if take <= 1e-9 {
            break;
        }
        passes.push((at, from, from + take));
        at += take;
        if !arrangement_loop.on {
            break;
        }
        from = arrangement_loop.loop_start;
        to = arrangement_loop.loop_end;
    }
    passes
}

/// Imports a Live set into `sink`.
pub fn import_als_into<S: ProjectSink>(doc: &Document, sink: &mut S) -> Result<FlpImportReport, String> {
    let root = doc.root().ok_or_else(|| "empty document".to_string())?;
    if root.name() != "Ableton" {
        return Err("not a Live set".into());
    }
    let set = root.child("LiveSet").ok_or_else(|| "not a Live set".to_string())?;
    if root.attr("MajorVersion").parse::<i32>().unwrap_or(0) < 4 {
        return Err("this Live set version is not supported".into());
    }
    let mut report = FlpImportReport::default();

    let main = set.child("MainTrack").or_else(|| set.child("MasterTrack"));
    let main_mixer = main.as_ref().and_then(|m| m.path("DeviceChain/Mixer"));
    let bpm = main_mixer.as_ref().map(|m| m.number("Tempo/Manual", 120.0)).unwrap_or(120.0).clamp(10.0, 522.0);
    let (mut numerator, mut denominator) = (4, 4);
    if let Some(code) = main_mixer.as_ref().map(|m| m.number("TimeSignature/Manual", 201.0) as i32) {
        if let Some((n, d)) = time_signature(code) {
            numerator = n;
            denominator = d;
        }
    }
    // Fields Live has no element for, kept by our exporter on one element.
    let lynx_info = set.child("LynxSongInfo");
    let lynx_text = |k: &str| lynx_info.as_ref().map(|e| e.attr(k)).unwrap_or_default();
    sink.set_info(SongInfo {
        title: set.value("Name/UserName", ""),
        artist: set.value("Creator", ""),
        genre: lynx_text("Genre"),
        comments: set.value("Description", ""),
        url: lynx_text("Url"),
        bpm,
        numerator,
        denominator,
        key_root: lynx_text("KeyRoot").parse().unwrap_or(-1),
        key_minor: lynx_text("KeyMinor") == "true",
        ..Default::default()
    });

    let mut targets: BTreeMap<String, AutomationTarget> = BTreeMap::new();

    // Master insert.
    let mut master = MixerInsertInfo { index: 0, name: "Main".into(), volume: 1.0, ..Default::default() };
    if let Some(mixer) = &main_mixer {
        master.volume = mixer.number("Volume/Manual", 1.0).clamp(0.0, 1.0) as f32;
        master.pan = mixer.number("Pan/Manual", 0.0).clamp(-1.0, 1.0) as f32;
        master.muted = !mixer.boolean("Speaker/Manual", true);
        master.invert_phase = mixer.attr("LynxInvertPhase") == "true";
        master.swap_channels = mixer.attr("LynxSwapChannels") == "true";
        master.effects_on = mixer.attr("LynxEffectsOn") != "false";
        for (param, target) in [("Volume", AutomationTarget::MixerVolume { insert: 0 }), ("Pan", AutomationTarget::MixerPan { insert: 0 })] {
            if let Some(id) = mixer.child(param).and_then(|e| e.child("AutomationTarget")).map(|e| e.attr("Id")) {
                if !id.is_empty() {
                    targets.insert(id, target);
                }
            }
        }
    }
    let mut master_slot = 0usize;
    if let Some(main) = &main {
        for device in main.path("DeviceChain/DeviceChain/Devices").map(|d| d.children("")).unwrap_or_default() {
            if device.name() == "Param" {
                // The exporter's loose automation carrier on a device-less return: register its target, no effect.
                if let Some(id) = device.child("AutomationTarget").map(|a| a.attr("Id")) {
                    if !id.is_empty() {
                        let param = device.attr("LynxParamIndex").parse().unwrap_or(0);
                        targets.insert(id, AutomationTarget::EffectParam { insert: 0, slot: master_slot, param });
                    }
                }
                continue;
            }
            let label = device_label(&device);
            let base = AutomationTarget::EffectParam { insert: 0, slot: master_slot, param: 0 };
            let mut params = Params::new();
            let mut counter = 0;
            collect_params(&device, "", &mut params, &mut targets, base, &mut counter);
            master.effects.push(EffectInfo {
                name: label.clone(),
                kind: effect_kind(device.name(), &plugin_name(&device)),
                enabled: device.boolean("On/Manual", true),
                parameters: params,
                state: Vec::new(),
            });
            master_slot += 1;
            report.converted(&label, 1);
        }
    }
    sink.set_mixer_insert(master);

    let tracks = set.child("Tracks").map(|t| t.children("")).unwrap_or_default();
    // The mixer insert each track owns. The exporter writes its index, so gaps and return ordering survive;
    // otherwise it is the track's position.
    let inserts: Vec<usize> = tracks
        .iter()
        .enumerate()
        .map(|(i, t)| t.attr("LynxInsert").parse::<usize>().ok().filter(|n| *n > 0).unwrap_or(i + 1))
        .collect();
    // Return-track inserts (the send destinations) first.
    let mut returns: Vec<usize> = Vec::new();
    for (i, t) in tracks.iter().enumerate() {
        if t.name() == "ReturnTrack" {
            returns.push(inserts[i]);
        }
    }
    // Group-track inserts, by Live's TrackGroupId (a member's output routing points at its group).
    let mut group_insert: BTreeMap<String, usize> = BTreeMap::new();
    for (i, t) in tracks.iter().enumerate() {
        if t.name() == "GroupTrack" {
            let id = t.attr("Id");
            if !id.is_empty() {
                group_insert.insert(id.to_string(), inserts[i]);
            }
        }
    }

    let mut channel_of_track: Vec<Option<usize>> = vec![None; tracks.len()];
    let mut row_of_track: Vec<Option<usize>> = vec![None; tracks.len()];
    let mut path_channels: BTreeMap<String, usize> = BTreeMap::new();

    for (i, t) in tracks.iter().enumerate() {
        let kind = t.name();
        let insert = inserts[i];
        let name = track_name(t, i);
        let mixer = t.path("DeviceChain/Mixer");
        let mut insert_info = MixerInsertInfo {
            index: insert,
            name: name.clone(),
            colour: track_colour(t),
            volume: mixer.as_ref().map(|m| m.number("Volume/Manual", 1.0).clamp(0.0, 1.0) as f32).unwrap_or(1.0),
            pan: mixer.as_ref().map(|m| m.number("Pan/Manual", 0.0).clamp(-1.0, 1.0) as f32).unwrap_or(0.0),
            muted: mixer.as_ref().map(|m| !m.boolean("Speaker/Manual", true)).unwrap_or(false),
            solo: mixer.as_ref().map(|m| m.boolean("SoloSink", false)).unwrap_or(false),
            ..Default::default()
        };
        if let Some(m) = &mixer {
            insert_info.invert_phase = m.attr("LynxInvertPhase") == "true";
            insert_info.swap_channels = m.attr("LynxSwapChannels") == "true";
            insert_info.effects_on = m.attr("LynxEffectsOn") != "false";
            for (k, send) in m.path("Sends").map(|x| x.children("TrackSendHolder")).unwrap_or_default().iter().enumerate() {
                if let Some(&target) = returns.get(k) {
                    let level = send.number("Send/Manual", 0.0);
                    insert_info.routes.push((target, level.clamp(0.0, 1.0) as f32));
                }
            }
            // The mixer's own volume / pan automation targets.
            for (param, target) in [("Volume", AutomationTarget::MixerVolume { insert }), ("Pan", AutomationTarget::MixerPan { insert })] {
                if let Some(id) = m.child(param).and_then(|e| e.child("AutomationTarget")).map(|e| e.attr("Id")) {
                    if !id.is_empty() {
                        targets.insert(id, target);
                    }
                }
            }
        }
        // Output routing: a group member plays into its group (the model's `output`), none means no
        // output, anything else goes to the master.
        let output = t.value("DeviceChain/AudioOutputRouting/Target", "AudioOut/Main");
        let group = t.value("TrackGroupId", "-1");
        insert_info.output = if output == "AudioOut/GroupTrack" {
            group_insert.get(&group).map(|&g| g as i32).unwrap_or(0)
        } else if output == "AudioOut/None" {
            -1
        } else {
            0
        };

        if kind != "ReturnTrack" {
            // The exporter writes the model's kind and arrangement; Live's own files fall back to the tag.
            let track_kind = match t.attr("LynxKind").as_str() {
                "generic" => TrackKind::Generic,
                "instrument" => TrackKind::Instrument,
                "sampler" => TrackKind::Sampler,
                "drums" => TrackKind::Drums,
                "audio" => TrackKind::Audio,
                "group" => TrackKind::Group,
                _ => {
                    if kind == "MidiTrack" {
                        TrackKind::Instrument
                    } else if kind == "AudioTrack" {
                        TrackKind::Audio
                    } else if kind == "GroupTrack" {
                        TrackKind::Group
                    } else {
                        TrackKind::Generic
                    }
                }
            };
            let row = sink.add_track(TrackInfo {
                name: name.clone(),
                audio: kind == "AudioTrack" || track_kind == TrackKind::Audio,
                muted: insert_info.muted,
                kind: track_kind,
                arrangement: t.attr("LynxArrangement").parse().unwrap_or(0),
            });
            row_of_track[i] = Some(row);
        }

        let devices = t.path("DeviceChain/DeviceChain/Devices").map(|d| d.children("")).unwrap_or_default();
        let mut effect_from = 0usize;
        let mut slot = 0usize;
        if kind == "MidiTrack" {
            let mut first_effect = 0;
            for (d, device) in devices.iter().enumerate() {
                let tag = device.name();
                if is_instrument(tag) {
                    let label = device_label(device);
                    let plugin = plugin_name(device);
                    let mut params = Params::new();
                    let mut device_targets: BTreeMap<String, AutomationTarget> = BTreeMap::new();
                    let mut counter = 0;
                    // The channel does not exist yet: its parameter targets are fixed up afterwards.
                    let base = AutomationTarget::ChannelParam { channel: 0, param: 0 };
                    collect_params(device, "", &mut params, &mut device_targets, base, &mut counter);
                    if tag == "OriginalSimpler" {
                        params.extend(simpler_params(device, bpm));
                    } else if tag == "Operator" {
                        params.extend(operator_params(device));
                    }
                    params.insert("live_device".into(), ParamValue::Text(tag.to_string()));
                    if !plugin.is_empty() {
                        params.insert("plugin_name".into(), ParamValue::Text(plugin.clone()));
                    }
                    let mut zones = zones_of(sink, device);
                    if zones.is_empty() {
                        if let Some(sample) = sample_info(device) {
                            let sample = sink.add_sample(sample);
                            zones.push(ZoneInfo { sample, ..Default::default() });
                        }
                    }
                    drum_zones(sink, device, &mut zones);
                    let volume_envelope = simpler_envelope(device, bpm);
                    let instrument = sink.add_instrument(InstrumentInfo {
                        name: label.clone(),
                        kind: instrument_kind(tag, &plugin),
                        zones,
                        volume_envelope,
                        parameters: params,
                        ..Default::default()
                    });
                    let channel = sink.add_channel(ChannelInfo {
                        name: name.clone(),
                        instrument: Some(instrument),
                        mixer_track: insert as i32,
                        colour: insert_info.colour,
                        kind: "instrument".into(),
                        ..Default::default()
                    });
                    // Several instrument devices on one track become several channels of it.
                    if channel_of_track[i].is_none() {
                        channel_of_track[i] = Some(channel);
                    }
                    // Fix this device's automation targets now that its channel is known.
                    for target in device_targets.values_mut() {
                        if let AutomationTarget::ChannelParam { channel: c, .. } = target {
                            if *c == 0 {
                                *c = channel;
                            }
                        }
                    }
                    targets.extend(device_targets);
                    first_effect = d + 1;
                    report.converted(&label, 1);
                }
                if tag.starts_with("Midi") {
                    first_effect = d + 1;
                }
            }
            effect_from = first_effect;
        }

        for device in devices.iter().skip(effect_from) {
            if device.name() == "Param" {
                if let Some(id) = device.child("AutomationTarget").map(|a| a.attr("Id")) {
                    if !id.is_empty() {
                        let param = device.attr("LynxParamIndex").parse().unwrap_or(0);
                        targets.insert(id, AutomationTarget::EffectParam { insert, slot, param });
                    }
                }
                continue;
            }
            let label = device_label(device);
            let base = AutomationTarget::EffectParam { insert, slot, param: 0 };
            let mut params = Params::new();
            let mut counter = 0;
            collect_params(device, "", &mut params, &mut targets, base, &mut counter);
            params.insert("live_device".into(), ParamValue::Text(device.name().to_string()));
            insert_info.effects.push(EffectInfo {
                name: label.clone(),
                kind: effect_kind(device.name(), &plugin_name(device)),
                enabled: device.boolean("On/Manual", true),
                parameters: params,
                state: Vec::new(),
            });
            slot += 1;
            report.converted(&label, 1);
        }

        // Arrangement clips.
        if let Some(row) = row_of_track[i] {
            if kind == "MidiTrack" {
                let channel = channel_of_track[i].unwrap_or(0);
                for clip in t.path("DeviceChain/MainSequencer/ClipTimeable/ArrangerAutomation/Events").map(|e| e.children("MidiClip")).unwrap_or_default() {
                    add_midi_clip(sink, &mut report, &clip, row, channel);
                }
            } else if kind == "AudioTrack" {
                for clip in t.path("DeviceChain/MainSequencer/Sample/ArrangerAutomation/Events").map(|e| e.children("AudioClip")).unwrap_or_default() {
                    add_audio_clip(sink, &mut report, &clip, row, insert, &mut path_channels);
                }
            }
        }

        // Automation envelopes of the track (and its devices).
        for env in t.path("AutomationEnvelopes/Envelopes").map(|e| e.children("AutomationEnvelope")).unwrap_or_default() {
            add_envelope(sink, &mut report, &env, &targets, &name);
        }
        sink.set_mixer_insert(insert_info);
    }

    // Main track envelopes.
    if let Some(main) = &main {
        for env in main.path("AutomationEnvelopes/Envelopes").map(|e| e.children("AutomationEnvelope")).unwrap_or_default() {
            add_envelope(sink, &mut report, &env, &targets, "Main");
        }
    }

    // Locators and the arrangement loop.
    for loc in set.path("Locators/Locators").map(|l| l.children("Locator")).unwrap_or_default() {
        sink.add_marker(crate::model::MarkerInfo {
            tick: ticks_of(loc.number("Time", 0.0).max(0.0)),
            name: loc.value("Name", ""),
            numerator: loc.attr("LynxNumerator").parse().unwrap_or(0),
            denominator: loc.attr("LynxDenominator").parse().unwrap_or(0),
            action: marker_action_from(&loc.attr("LynxAction")),
            arrangement: loc.attr("LynxArrangement").parse().unwrap_or(0),
        });
    }
    if let Some(sections) = set.child("LynxSections") {
        for s in sections.children("LynxSection") {
            sink.add_section(crate::model::SectionInfo {
                start: s.attr("Start").parse().unwrap_or(0),
                length: s.attr("Length").parse().unwrap_or(0),
                name: s.attr("Name"),
            });
        }
    }
    if let Some(tr) = set.child("Transport") {
        if tr.number("LoopLength", 0.0) > 0.0 {
            let start = ticks_of(tr.number("LoopStart", 0.0).max(0.0));
            let length = ticks_of(tr.number("LoopLength", 0.0));
            sink.add_section(crate::model::SectionInfo { start, length, name: "Loop".into() });
        }
    }

    Ok(report)
}

/// The clip fields kept on the exporter's `LynxClip` element.
#[derive(Default)]
struct LynxClip {
    offset: Option<i64>,
    offset_fraction: f32,
    muted: bool,
    pitch: f32,
    stretch: f64,
    reversed: bool,
    fade_in_tension: f32,
    fade_out_tension: f32,
}

fn lynx_clip(e: &Element) -> LynxClip {
    let Some(x) = e.child("LynxClip") else {
        return LynxClip { stretch: 1.0, ..Default::default() };
    };
    let n = |k: &str, d: f64| x.attr(k).parse::<f64>().unwrap_or(d);
    LynxClip {
        offset: x.has_attr("Offset").then(|| n("Offset", 0.0) as i64),
        offset_fraction: n("OffsetFraction", 0.0) as f32,
        muted: x.attr("Muted") == "true",
        pitch: n("Pitch", 0.0) as f32,
        stretch: n("Stretch", 1.0),
        reversed: x.attr("Reversed") == "true",
        fade_in_tension: n("FadeInTension", 0.0) as f32,
        fade_out_tension: n("FadeOutTension", 0.0) as f32,
    }
}

fn add_midi_clip<S: ProjectSink>(sink: &mut S, report: &mut FlpImportReport, clip: &Element, row: usize, channel: usize) {
    let start = clip.number("CurrentStart", num_attr(clip, "Time", 0.0));
    let end = clip.number("CurrentEnd", start);
    let length = end - start;
    if length <= 0.0 {
        return;
    }
    let clip_loop = loop_of(clip);
    let passes = passes_of(&clip_loop, length);
    let mut pattern = PatternInfo {
        name: clip.value("Name", ""),
        colour: Some(als::live_colour(clip.number("Color", -1.0) as i32)).filter(|c| *c != 0),
        length_ticks: ticks_of(length),
        ..Default::default()
    };
    for key_track in clip.path("Notes/KeyTracks").map(|k| k.children("KeyTrack")).unwrap_or_default() {
        let key = key_track.number("MidiKey", 60.0) as i32;
        for n in key_track.path("Notes").map(|n| n.children("MidiNoteEvent")).unwrap_or_default() {
            let t = num_attr(&n, "Time", 0.0);
            let d = num_attr(&n, "Duration", 0.25);
            for (at, from, to) in &passes {
                if t < *from - 1e-6 || t >= *to - 1e-6 {
                    continue;
                }
                let note_start = ticks_of(at + t - from).max(0);
                pattern.notes.push(NoteInfo {
                    start: note_start,
                    length: ticks_of(d).max(1).min((ticks_of(length) - note_start).max(1)),
                    key: key.clamp(0, 127),
                    velocity: (num_attr(&n, "Velocity", 100.0) / 127.0).clamp(0.0, 1.0) as f32,
                    release: (num_attr(&n, "OffVelocity", 64.0) / 127.0).clamp(0.0, 1.0) as f32,
                    muted: n.has_attr("IsEnabled") && n.attr("IsEnabled") == "false",
                    channel: num_attr(&n, "LynxChannel", channel as f64) as usize,
                    pan: num_attr(&n, "LynxPan", 0.0) as f32,
                    fine_pitch: num_attr(&n, "LynxFinePitch", 0.0) as f32,
                    sample_offset: num_attr(&n, "LynxSampleOffset", 0.0) as i64,
                    mod_x: num_attr(&n, "LynxModX", 0.0) as f32,
                    mod_y: num_attr(&n, "LynxModY", 0.0) as f32,
                    group: num_attr(&n, "LynxGroup", 0.0) as u16,
                    slide: n.attr("LynxSlide") == "true",
                    porta: n.attr("LynxPorta") == "true",
                    ..Default::default()
                });
            }
        }
    }
    pattern.sort_notes();
    if pattern.notes.is_empty() {
        report.not_reproduced("MIDI clip with no playing note", 1);
        return;
    }
    let pattern_id = sink.add_pattern(pattern);
    let extras = lynx_clip(clip);
    sink.add_clip(ClipInfo {
        kind: ClipKind::Pattern,
        track: row,
        pattern: Some(pattern_id),
        start: ticks_of(start),
        length: ticks_of(length),
        offset: extras.offset.unwrap_or_else(|| passes.first().map(|p| ticks_of(p.1)).unwrap_or(0)),
        offset_fraction: extras.offset_fraction,
        muted: extras.muted,
        pitch: extras.pitch,
        stretch: extras.stretch,
        reversed: extras.reversed,
        fade_in_tension: extras.fade_in_tension,
        fade_out_tension: extras.fade_out_tension,
        fade_in: ticks_of(clip.number("Fades/FadeInLength", 0.0)),
        fade_out: ticks_of(clip.number("Fades/FadeOutLength", 0.0)),
        ..Default::default()
    });
}

fn add_audio_clip<S: ProjectSink>(
    sink: &mut S,
    report: &mut FlpImportReport,
    clip: &Element,
    row: usize,
    insert: usize,
    path_channels: &mut BTreeMap<String, usize>,
) {
    let start = clip.number("CurrentStart", num_attr(clip, "Time", 0.0));
    let end = clip.number("CurrentEnd", start);
    let length = end - start;
    if length <= 0.0 {
        return;
    }
    let Some(sample) = sample_info(clip) else {
        report.not_reproduced("Audio clip with no file", 1);
        return;
    };
    let path = sample.path.clone().unwrap_or_default();
    let channel = *path_channels.entry(path).or_insert_with(|| {
        let sample_id = sink.add_sample(sample);
        let instrument = sink.add_instrument(InstrumentInfo {
            name: "Audio".into(),
            kind: "sampler".into(),
            zones: vec![ZoneInfo { sample: sample_id, ..Default::default() }],
            ..Default::default()
        });
        sink.add_channel(ChannelInfo { name: "Audio".into(), instrument: Some(instrument), mixer_track: insert as i32, kind: "audio_clip".into(), ..Default::default() })
    });
    let extras = lynx_clip(clip);
    sink.add_clip(ClipInfo {
        kind: ClipKind::Audio,
        track: row,
        channel: Some(channel),
        start: ticks_of(start),
        length: ticks_of(length),
        offset: extras.offset.unwrap_or(0),
        offset_fraction: extras.offset_fraction,
        muted: extras.muted,
        pitch: extras.pitch,
        stretch: extras.stretch,
        reversed: extras.reversed,
        fade_in_tension: extras.fade_in_tension,
        fade_out_tension: extras.fade_out_tension,
        gain: clip.number("SampleVolume", 1.0) as f32,
        fade_in: ticks_of(clip.number("Fades/FadeInLength", 0.0)),
        fade_out: ticks_of(clip.number("Fades/FadeOutLength", 0.0)),
        ..Default::default()
    });
}

fn add_envelope<S: ProjectSink>(
    sink: &mut S,
    report: &mut FlpImportReport,
    env: &Element,
    targets: &BTreeMap<String, AutomationTarget>,
    owner: &str,
) {
    let id = env.path("EnvelopeTarget/PointeeId").map(|p| p.attr("Value")).unwrap_or_default();
    let Some(&target) = targets.get(&id) else {
        report.not_reproduced("Automation envelope with no mapped target", 1);
        return;
    };
    let mut points: Vec<(i64, f32)> = Vec::new();
    for e in env.path("Automation/Events").map(|e| e.children("")).unwrap_or_default() {
        let time = num_attr(&e, "Time", f64::NAN);
        if time.is_nan() {
            continue;
        }
        let value = num_attr(&e, "Value", 0.0) as f32;
        points.push((ticks_of(time.max(0.0)), value));
    }
    points.sort_by_key(|p| p.0);
    if points.is_empty() {
        return;
    }
    let channel = match target {
        AutomationTarget::ChannelParam { channel, .. } => channel,
        _ => 0,
    };
    let exported_name = env.child("LynxName").map(|e| e.attr("Value")).unwrap_or_default();
    sink.add_automation(AutomationLane {
        channel,
        name: if exported_name.is_empty() {
            format!("{owner}: {}", env.value("EnvelopeTarget/PointeeId", ""))
        } else {
            exported_name
        },
        target,
        muted: env.attr("LynxMuted") == "true",
        points,
    });
}

/// Imports an ALS file into a fresh `MemoryProject`.
pub fn import_als(bytes: &[u8]) -> Result<(MemoryProject, FlpImportReport), String> {
    let doc = als::parse_document(bytes)?;
    let mut out = MemoryProject::new();
    let report = import_als_into(&doc, &mut out)?;
    Ok((out, report))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn set_xml() -> String {
        r#"<?xml version="1.0" encoding="UTF-8"?>
<Ableton MajorVersion="5" MinorVersion="12">
 <LiveSet>
  <Name><UserName Value="My Set"/></Name>
  <MainTrack>
   <DeviceChain><Mixer>
    <Tempo><Manual Value="132"/><AutomationTarget Id="100"/></Tempo>
    <TimeSignature><Manual Value="201"/></TimeSignature>
    <Volume><Manual Value="0.8"/></Volume>
    <Pan><Manual Value="-0.25"/></Pan>
   </Mixer></DeviceChain>
  </MainTrack>
  <Tracks>
   <MidiTrack Id="1">
    <Name><UserName Value="Synth"/></Name>
    <Color Value="8"/>
    <DeviceChain>
     <DeviceChain><Devices>
      <Operator>
       <UserName Value="Bass"/>
       <Oscillator1><Frequency><Manual Value="0.5"/><AutomationTarget Id="200"/></Frequency></Oscillator1>
      </Operator>
     </Devices></DeviceChain>
     <Mixer><Volume><Manual Value="0.6"/></Volume><Pan><Manual Value="0.5"/></Pan><Speaker><Manual Value="true"/></Speaker></Mixer>
     <MainSequencer><ClipTimeable><ArrangerAutomation><Events>
      <MidiClip>
       <Name Value="Clip"/>
       <CurrentStart Value="0"/><CurrentEnd Value="4"/>
       <Loop><LoopStart Value="0"/><LoopEnd Value="4"/><LoopOn Value="true"/><OutMarker Value="4"/></Loop>
       <Notes><KeyTracks>
        <KeyTrack><MidiKey Value="36"/><Notes>
         <MidiNoteEvent Time="0" Duration="1" Velocity="100" OffVelocity="64"/>
         <MidiNoteEvent Time="1.5" Duration="0.5" Velocity="80" OffVelocity="32"/>
        </Notes></KeyTrack>
       </KeyTracks></Notes>
      </MidiClip>
     </Events></ArrangerAutomation></ClipTimeable></MainSequencer>
    </DeviceChain>
   </MidiTrack>
   <AudioTrack Id="2">
    <Name><UserName Value="Audio"/></Name>
    <DeviceChain>
     <DeviceChain><Devices/></DeviceChain>
     <Mixer><Volume><Manual Value="1"/></Volume><Pan><Manual Value="0"/></Pan></Mixer>
     <MainSequencer><Sample><ArrangerAutomation><Events>
      <AudioClip>
       <CurrentStart Value="4"/><CurrentEnd Value="8"/>
       <SampleRef><FileRef><Path Value="/tmp/x.wav"/><DefaultSampleRate Value="44100"/></FileRef></SampleRef>
      </AudioClip>
     </Events></ArrangerAutomation></Sample></MainSequencer>
    </DeviceChain>
   </AudioTrack>
  </Tracks>
  <Locators><Locators><Locator><Time Value="8"/><Name Value="Chorus"/></Locator></Locators></Locators>
  <Transport><LoopStart Value="0"/><LoopLength Value="8"/><LoopOn Value="true"/></Transport>
 </LiveSet>
</Ableton>"#
            .to_string()
    }

    fn parse(text: &str) -> Document {
        let mut doc = Document::default();
        doc.parse(text.to_string()).unwrap();
        doc
    }

    #[test]
    fn imports_set_tracks_devices_clips_and_locators() {
        let doc = parse(&set_xml());
        let mut song = MemoryProject::new();
        let report = import_als_into(&doc, &mut song).unwrap();
        assert_eq!(song.info.title, "My Set");
        assert_eq!(song.info.bpm, 132.0);
        assert_eq!(song.info.numerator, 4);

        assert_eq!(song.tracks.len(), 2);
        assert_eq!(song.tracks[0].name, "Synth");
        assert_eq!(song.tracks[1].audio, true);

        assert_eq!(song.channels.len(), 2); // the instrument and the audio clip channel
        assert_eq!(song.instruments[0].kind, "operator");
        assert_eq!(song.instruments[0].parameters["Oscillator1_Frequency"], ParamValue::Float(0.5));

        assert_eq!(song.patterns.len(), 1);
        assert_eq!(song.patterns[0].notes.len(), 2);
        assert_eq!(song.patterns[0].notes[1].start, 1440);
        assert_eq!(song.clips.len(), 2);
        assert!(song.clips.iter().any(|c| c.kind == ClipKind::Audio));
        assert_eq!(song.samples.len(), 1);
        assert_eq!(song.markers.len(), 1);
        assert_eq!(song.markers[0].name, "Chorus");
        assert_eq!(song.sections[0].name, "Loop");
        assert_eq!(song.mixer_inserts.len(), 3);
        assert_eq!(song.mixer_inserts[0].volume, 0.8);
        assert!(report.converted.contains_key("Bass"));
    }

    #[test]
    fn simpler_zones_ranges_loop_and_envelope_are_mapped() {
        let text = r#"<?xml version="1.0"?>
<Ableton MajorVersion="5"><LiveSet><MainTrack><DeviceChain><Mixer><Tempo><Manual Value="120"/></Tempo><TimeSignature><Manual Value="201"/></TimeSignature></Mixer></DeviceChain></MainTrack>
<Tracks><MidiTrack Id="1"><Name><UserName Value="Sampler"/></Name><DeviceChain><DeviceChain><Devices>
<OriginalSimpler><UserName Value="Simpler"/>
 <Player><MultiSampleMap><SampleParts>
  <MultiSamplePart><SampleRef><FileRef><Path Value="/a.wav"/></FileRef></SampleRef>
   <RootKey Value="62"/><KeyRange><Min Value="10"/><Max Value="50"/></KeyRange>
   <VelocityRange><Min Value="5"/><Max Value="100"/></VelocityRange>
   <Detune Value="50"/><SustainLoop><Mode Value="1"/><Start Value="10"/><End Value="20"/></SustainLoop></MultiSamplePart>
 </SampleParts></MultiSampleMap></Player>
 <VolumeAndPan><Envelope><AttackTime><Manual Value="100"/></AttackTime><DecayTime><Manual Value="200"/></DecayTime>
  <SustainLevel><Manual Value="0.5"/></SustainLevel><ReleaseTime><Manual Value="50"/></ReleaseTime></Envelope></VolumeAndPan>
</OriginalSimpler>
</Devices></DeviceChain><Mixer/></DeviceChain></MidiTrack></Tracks></LiveSet></Ableton>"#;
        let doc = parse(text);
        let mut song = MemoryProject::new();
        import_als_into(&doc, &mut song).unwrap();
        let inst = &song.instruments[0];
        assert_eq!(inst.zones.len(), 1);
        let z = &inst.zones[0];
        assert_eq!((z.root_key, z.low_key, z.high_key), (62, 10, 50));
        assert_eq!((z.low_velocity, z.high_velocity), (5, 100));
        assert_eq!(song.samples[z.sample].loop_start, Some(10));
        assert_eq!(song.samples[z.sample].loop_end, Some(20));
        let env = inst.volume_envelope.as_ref().expect("envelope");
        // 120 BPM: 100 ms = 192 ticks, 200 ms = 384, 50 ms = 96
        assert_eq!(env.points[1], (192, 64));
        assert_eq!(env.points[2], (192 + 384, 32));
        assert_eq!(env.points[3], (192 + 384 + 96, 0));
    }

    #[test]
    fn operator_oscillators_simpler_extras_and_device_on_state_are_mapped() {
        let text = r#"<?xml version="1.0"?>
<Ableton MajorVersion="5"><LiveSet><MainTrack><DeviceChain><Mixer><Tempo><Manual Value="120"/></Tempo><TimeSignature><Manual Value="201"/></TimeSignature></Mixer></DeviceChain></MainTrack>
<Tracks>
<MidiTrack Id="1"><Name><UserName Value="Synth"/></Name><DeviceChain><DeviceChain><Devices>
 <Operator><UserName Value="Op"/>
  <Operator.0><IsOn><Manual Value="true"/></IsOn><Volume><Manual Value="0.8"/></Volume><WaveForm><Manual Value="3"/></WaveForm>
   <Tune><Coarse><Manual Value="2"/></Coarse><Fine><Manual Value="10"/></Fine></Tune>
   <Envelope><AttackTime><Manual Value="5"/></AttackTime></Envelope></Operator.0>
  <Operator.1><IsOn><Manual Value="false"/></IsOn><Volume><Manual Value="0.2"/></Volume></Operator.1>
  <Globals><Algorithm><Manual Value="7"/></Algorithm><Volume><Manual Value="0.9"/></Volume></Globals>
 </Operator>
 <Compressor><UserName Value="Comp"/><On><Manual Value="false"/></On></Compressor>
</Devices></DeviceChain><Mixer/></DeviceChain></MidiTrack>
<MidiTrack Id="2"><Name><UserName Value="Sampler"/></Name><DeviceChain><DeviceChain><Devices>
 <OriginalSimpler><UserName Value="Simp"/>
  <Player><MultiSampleMap><SampleParts><MultiSamplePart><SampleRef><FileRef><Path Value="/a.wav"/></FileRef></SampleRef></MultiSamplePart></SampleParts></MultiSampleMap></Player>
  <Filter><IsOn><Manual Value="true"/></IsOn><Slot><Value><SimplerFilter><Type><Manual Value="1"/></Type><Freq><Manual Value="800"/></Freq><Res><Manual Value="0.3"/></Res>
   <Envelope><IsOn><Manual Value="true"/></IsOn><Amount><Manual Value="0.5"/></Amount><AttackTime><Manual Value="10"/></AttackTime>
    <DecayTime><Manual Value="20"/></DecayTime><SustainLevel><Manual Value="0.5"/></SustainLevel><ReleaseTime><Manual Value="30"/></ReleaseTime></Envelope>
  </SimplerFilter></Value></Slot></Filter>
  <Pitch><Envelope><IsOn><Manual Value="true"/></IsOn><Slot><Value><SimplerPitchEnvelope><Amount><Manual Value="0.4"/></Amount>
   <AttackTime><Manual Value="1"/></AttackTime></SimplerPitchEnvelope></Value></Slot></Envelope></Pitch>
  <Lfo><IsOn><Manual Value="true"/></IsOn><Slot><Value><SimplerLfo><Rate><Manual Value="2"/></Rate><Amount><Manual Value="0.6"/></Amount>
   <Waveform><Manual Value="1"/></Waveform></SimplerLfo></Value></Slot></Lfo>
 </OriginalSimpler>
</Devices></DeviceChain><Mixer/></DeviceChain></MidiTrack>
</Tracks></LiveSet></Ableton>"#;
        let doc = parse(text);
        let mut song = MemoryProject::new();
        import_als_into(&doc, &mut song).unwrap();

        let op = song.instruments.iter().find(|i| i.kind == "operator").expect("operator");
        assert_eq!(op.parameters["oscillator_a_on"], ParamValue::Bool(true));
        assert_eq!(op.parameters["oscillator_b_on"], ParamValue::Bool(false));
        assert_eq!(op.parameters["oscillator_a_waveform"], ParamValue::Float(3.0));
        assert_eq!(op.parameters["oscillator_a_coarse"], ParamValue::Float(2.0));
        assert_eq!(op.parameters["oscillator_a_attacktime"], ParamValue::Float(5.0));
        assert_eq!(op.parameters["algorithm"], ParamValue::Float(7.0));

        let sp = song.instruments.iter().find(|i| i.kind == "sampler").expect("simpler");
        assert_eq!(sp.parameters["filter_on"], ParamValue::Bool(true));
        assert_eq!(sp.parameters["filter_frequency"], ParamValue::Float(800.0));
        assert_eq!(sp.parameters["filter_resonance"], ParamValue::Float(0.3));
        assert!(matches!(sp.parameters["filter_envelope"], ParamValue::Text(_)));
        assert_eq!(sp.parameters["pitch_envelope_amount"], ParamValue::Float(0.4));
        assert_eq!(sp.parameters["lfo_on"], ParamValue::Bool(true));
        assert_eq!(sp.parameters["lfo_amount"], ParamValue::Float(0.6));

        let insert = song.mixer_inserts.iter().find(|m| m.index == 1).expect("insert");
        let comp = insert.effects.iter().find(|e| e.name == "Comp").expect("compressor");
        assert!(!comp.enabled);
    }

    #[test]
    fn automation_envelope_targets_the_device_parameter() {
        let mut text = set_xml();
        text = text.replace(
            "   </MidiTrack>",
            "    <AutomationEnvelopes><Envelopes><AutomationEnvelope><EnvelopeTarget><PointeeId Value=\"200\"/></EnvelopeTarget><Automation><Events><FloatEvent Time=\"0\" Value=\"0.25\"/><FloatEvent Time=\"2\" Value=\"0.75\"/></Events></Automation></AutomationEnvelope></Envelopes></AutomationEnvelopes>\n   </MidiTrack>",
        );
        let doc = parse(&text);
        let mut song = MemoryProject::new();
        import_als_into(&doc, &mut song).unwrap();
        assert_eq!(song.automations.len(), 1);
        let a = &song.automations[0];
        assert!(matches!(a.target, AutomationTarget::ChannelParam { param: 0, .. }));
        assert_eq!(a.points, vec![(0, 0.25), (1920, 0.75)]);
    }

    #[test]
    fn mutated_als_bytes_do_not_panic() {
        // Deterministic truncations and byte flips of a small set: an error or a partial import, never a panic.
        let base = set_xml().into_bytes();
        let mut rng = 0x0bad_c0de_f00d_1234u64;
        let mut next = || {
            rng = rng.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
            rng >> 33
        };
        for _ in 0..300 {
            let mut bytes = base.clone();
            let cut = (next() as usize) % (bytes.len() + 1);
            bytes.truncate(cut);
            for _ in 0..4 {
                if bytes.is_empty() {
                    break;
                }
                let at = (next() as usize) % bytes.len();
                bytes[at] ^= (next() as u8) | 1;
            }
            let _ = import_als(&bytes);
        }
    }
}
