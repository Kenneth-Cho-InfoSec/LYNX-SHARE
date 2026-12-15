//! Port of src/core/AlsImport.cpp and the AlsDevices families: an Ableton Live set (XML) into the model boundary.
//!
//! The set's tracks, mixer, devices, MIDI/audio clips, automation envelopes and locators are all read. Every Live
//! device keeps its own tag as its named kind, with every parameter Live saved under the parameter's own path;
//! the parameters an envelope drives are linked to their automation lane. Device-specific DSP conversions that
//! need an engine type keep the device as its kind + parameters and are counted in the report.

use crate::als::{self, time_signature, ticks_of};
use crate::als_devices::{
    braid_live_name, corpus_plan, drum_buss_plan, eq_three_plan, erosion2_plan, erosion_legacy_plan, hybrid_plan, looper_plan,
    meld_plan, spectral_resonator_plan, spectral_time_delay_seconds, spectral_time_plan, vinyl_plan, CorpusInput, DrumBussInput,
    FacetPlanShape, HybridInput, HybridRouting, LooperKind, SpectralResonatorInput, SpectralTimeInput, VinylInput,
    BRAID_PARAM_COUNT, BRAID_SOURCE_COUNT,
};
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
        "InstrumentMeld" => "braid".into(),
        "InstrumentImpulse" => "impulse".into(),
        "PluginDevice" if !plugin.is_empty() => kind_name(plugin),
        _ => kind_name(tag),
    }
}

pub fn effect_kind(tag: &str, plugin: &str) -> String {
    match tag {
        "PluginDevice" if !plugin.is_empty() => kind_name(plugin),
        "AudioEffectGroupDevice" => "audio_effect_rack".into(),
        "DrumBuss" => "drum_buss".into(),
        "Erosion" | "Erosion2" => "corrode".into(),
        "Vinyl" => "platter".into(),
        "Corpus" => "soundboard".into(),
        "Spectral" => "timeprism".into(),
        "Transmute" => "harmonia".into(),
        "FilterEQ3" => "prism_multiband".into(),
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

/// Drum Buss -> the fitted rack stages as named parameters (the lot-3 plan; the C++ writes them
/// into Ember/Facet/Crest/Shell slots of a rack, the model boundary keeps them by name).
/// None when the device lacks DriveAmount/TransientShaping/BoomAmount (the C++ gate).
fn drum_buss_params(device: &Element) -> Option<Params> {
    let manual = |name: &str, fb: f64| device.number(&format!("{name}/Manual"), fb);
    let has = |name: &str| device.path(&format!("{name}/Manual")).is_some();
    if !has("DriveAmount") || !has("TransientShaping") || !has("BoomAmount") {
        return None;
    }
    let input = DrumBussInput {
        drive_amount: manual("DriveAmount", 0.2),
        drive_type: manual("DriveType", 0.0) as i32,
        damping_hz: manual("DampingFrequency", 20000.0),
        input_trim_gain: manual("InputTrim", 1.0),
        crunch: manual("CrunchAmount", 0.0),
        boom_amount: manual("BoomAmount", 0.0),
        boom_hz: manual("BoomFrequency", 50.0),
        boom_decay: manual("BoomDecay", 0.5),
        transient_shaping: manual("TransientShaping", 0.0),
        output_gain: manual("OutputGain", 1.0),
        dry_wet: manual("DryWet", 1.0),
        enable_compression: device.boolean("EnableCompression/Manual", device.boolean("EnableCompression", false)),
        dry_wet_moves: device.number("DryWet/KeyMidi/Channel", -1.0) == 16.0,
    };
    let plan = drum_buss_plan(&input);
    let mut p = Params::new();
    let f = |p: &mut Params, k: &str, v: f64| {
        p.insert(format!("drumbuss_{k}"), ParamValue::Float(v));
    };
    f(&mut p, "drive_type", input.drive_type as f64);
    f(&mut p, "stage_voice", plan.stage.voice as f64);
    f(&mut p, "stage_drive_db", plan.stage.drive_db);
    f(&mut p, "stage_output_db", plan.stage.output_db);
    f(&mut p, "stage_eq_db", plan.stage.eq_db);
    f(&mut p, "ember_drive", plan.ember_drive_value as f64);
    f(&mut p, "ember_output", plan.ember_output_value as f64);
    f(&mut p, "ember_input", plan.ember_input_value as f64);
    f(&mut p, "ember_high_cut", plan.ember_high_cut_value as f64);
    f(&mut p, "crunch_db", plan.crunch_db);
    f(&mut p, "colour_output", plan.colour_output_value as f64);
    for band in &plan.colour_bands {
        let shape = match band.shape {
            FacetPlanShape::Bell => "bell",
            FacetPlanShape::LowShelf => "low_shelf",
            FacetPlanShape::HighShelf => "high_shelf",
            FacetPlanShape::LowCut => "low_cut",
            FacetPlanShape::HighCut => "high_cut",
            FacetPlanShape::Notch => "notch",
        };
        p.insert(format!("drumbuss_colour_band{}_shape", band.band), ParamValue::Text(shape.into()));
        f(&mut p, &format!("colour_band{}_hz", band.band), band.hz);
        f(&mut p, &format!("colour_band{}_db", band.band), band.db);
        f(&mut p, &format!("colour_band{}_q", band.band), band.q);
        f(&mut p, &format!("colour_band{}_hz_value", band.band), band.hz_value as f64);
        f(&mut p, &format!("colour_band{}_gain_value", band.band), band.gain_value as f64);
        f(&mut p, &format!("colour_band{}_q_value", band.band), band.q_value as f64);
    }
    p.insert("drumbuss_comp_on".into(), ParamValue::Bool(plan.comp_on));
    f(&mut p, "transient_amount", plan.transient_amount as f64);
    p.insert("drumbuss_transient_on".into(), ParamValue::Bool(plan.transient_on));
    p.insert("drumbuss_transient_invert".into(), ParamValue::Bool(plan.transient_invert));
    f(&mut p, "shell_output", plan.shell_output_value as f64);
    p.insert("drumbuss_has_dry_chain".into(), ParamValue::Bool(plan.has_dry_chain));
    f(&mut p, "wet_volume", plan.wet_volume);
    f(&mut p, "dry_volume", plan.dry_volume);
    p.insert("drumbuss_shown_macros".into(), ParamValue::Int(plan.shown_macros as i64));
    for (name, place) in [
        ("macro_drive", plan.macro_places[0]),
        ("macro_crunch", plan.macro_places[1]),
        ("macro_damping", plan.macro_places[2]),
        ("macro_transients", plan.macro_places[3]),
        ("macro_boom", plan.macro_places[4]),
        ("macro_boom_freq", plan.macro_places[5]),
        ("macro_trim", plan.macro_places[6]),
        ("macro_output", plan.macro_places[7]),
    ] {
        f(&mut p, name, place);
    }
    for (name, line) in [
        ("line_drive_drive", plan.line_drive_drive),
        ("line_drive_output", plan.line_drive_output),
        ("line_drive_eq_gain", plan.line_drive_eq_gain),
        ("line_crunch_low_gain", plan.line_crunch_low_gain),
        ("line_crunch_high_gain", plan.line_crunch_high_gain),
        ("line_crunch_output", plan.line_crunch_output),
        ("line_boom_bell_gain", plan.line_boom_bell_gain),
        ("line_boom_cut_hz", plan.line_boom_cut_hz),
        ("line_boom_freq_hz", plan.line_boom_freq_hz),
    ] {
        f(&mut p, &format!("{name}_min"), line.0 as f64);
        f(&mut p, &format!("{name}_max"), line.1 as f64);
    }
    Some(p)
}

/// Hybrid Reverb -> the lot-4 plan as named parameters (the C++ builds an Atrium/Halo + Facet EQ +
/// Utility rack; the model boundary keeps the same values by name). None when the device lacks
/// Algorithm_Decay/Routing (the C++ gate) or has no impulse for a convolution-only routing.
fn hybrid_params(device: &Element, bpm: f64) -> Option<Params> {
    let manual = |name: &str, fb: f64| device.number(&format!("{name}/Manual"), fb);
    let has = |name: &str| device.path(&format!("{name}/Manual")).is_some();
    if !has("Algorithm_Decay") || !has("Routing") {
        return None;
    }
    let flag = |name: &str, fb: bool| device.boolean(&format!("{name}/Manual"), fb);
    // The C++ resolves the impulse file on disk; the model has no file finder, so a saved SampleRef
    // counts as the impulse being available.
    let has_impulse = device.path("ImpulseResponseHandler/SampleSlot/Value/SampleRef").is_some()
        || device.path("ImpulseResponseHandler/SampleSlotTrueStereo/Value/SampleRef").is_some();
    let input = HybridInput {
        routing: manual("Routing", 0.0) as i32,
        algorithm: manual("Algorithm_Type", 0.0) as i32,
        dry_wet: manual("DryWet", 1.0),
        blend: manual("ConvoAlgoBlend", 0.5),
        predelay_synced: flag("PreDelay_Sync", false),
        predelay_seconds: manual("PreDelay_Time", 0.01),
        predelay_sixteenths: manual("PreDelay_Sixteenth", 2.0),
        has_impulse,
        decay: manual("Algorithm_Decay", 3.5),
        size: manual("Algorithm_Size", 0.5),
        damping: manual("Algorithm_Damping", 0.5),
        diffusion: manual("Algorithm_Diffusion", 1.0),
        modulation: manual("Algorithm_Modulation", 0.5),
        pitch_shift: manual("Algorithm_PitchShift", 12.0),
        shimmer: manual("Algorithm_Shimmer", 0.5),
        bass_multiplier: manual("Algorithm_BassMultiplier", 1.0),
        bass_crossover: manual("Algorithm_BassCrossover", 440.0),
        prism_low_multiplier: manual("Algorithm_Prism_LowMultiplier", 1.0),
        prism_high_multiplier: manual("Algorithm_Prism_HighMultiplier", 1.0),
        prism_crossover: manual("Algorithm_Prism_CrossoverFrequency", 800.0),
        eq_on: flag("Eq_On", true),
        eq_pre_algo: flag("Eq_PreAlgo", false),
        eq_low_type: manual("Eq_LowBandType", 0.0) as i32,
        eq_low_hz: manual("Eq_LowBandFrequency", 80.0),
        eq_low_gain: manual("Eq_LowBandGain", 1.0),
        eq_low_slope: manual("Eq_LowBandSlope", 4.0) as i32,
        eq_high_type: manual("Eq_HighBandType", 0.0) as i32,
        eq_high_hz: manual("Eq_HighBandFrequency", 12000.0),
        eq_high_gain: manual("Eq_HighBandGain", 1.0),
        eq_high_slope: manual("Eq_HighBandSlope", 4.0) as i32,
        eq_peak1_gain: manual("Eq_Peak1Gain", 1.0),
        eq_peak1_hz: manual("Eq_Peak1Frequency", 700.0),
        eq_peak1_q: manual("Eq_Peak1Q", 0.7071),
        eq_peak2_gain: manual("Eq_Peak2Gain", 1.0),
        eq_peak2_hz: manual("Eq_Peak2Frequency", 1500.0),
        eq_peak2_q: manual("Eq_Peak2Q", 0.7071),
        stereo_width: manual("StereoWidth", 1.0),
        width_macro_on: (manual("StereoWidth/KeyMidi/Channel", -1.0) as i32) == 16,
        send: manual("Send", 1.0),
    };
    let plan = hybrid_plan(&input, bpm)?;
    let mut p = Params::new();
    let f = |p: &mut Params, k: &str, v: f64| {
        p.insert(format!("hybrid_{k}"), ParamValue::Float(v));
    };
    let b = |p: &mut Params, k: &str, v: bool| {
        p.insert(format!("hybrid_{k}"), ParamValue::Bool(v));
    };
    let routing = match plan.routing {
        HybridRouting::Serial => 0,
        HybridRouting::Parallel => 1,
        HybridRouting::Algorithm => 2,
        HybridRouting::Convolution => 3,
    };
    f(&mut p, "routing", routing as f64);
    f(&mut p, "algorithm", input.algorithm.clamp(0, 4) as f64);
    p.insert("hybrid_algorithm_name".into(), ParamValue::Text(plan.algorithm_name.into()));
    b(&mut p, "use_algo", plan.use_algo);
    b(&mut p, "use_convo", plan.use_convo);
    f(&mut p, "predelay_ms", plan.predelay_ms);
    b(&mut p, "predelay_clamped", plan.predelay_clamped);
    f(&mut p, "dry_wet", plan.dry_wet);
    f(&mut p, "blend", plan.blend);
    f(&mut p, "send", plan.send);
    f(&mut p, "decay_macro_place", plan.decay_macro_place);
    f(&mut p, "width", plan.width);
    b(&mut p, "width_on", plan.width_on);
    f(&mut p, "width_ll", plan.width_matrix.0);
    f(&mut p, "width_rl", plan.width_matrix.1);
    f(&mut p, "width_lr", plan.width_matrix.2);
    f(&mut p, "width_rr", plan.width_matrix.3);
    b(&mut p, "eq_used", plan.eq_used);
    b(&mut p, "eq_pre_algo", plan.eq_pre_algo);
    for band in &plan.eq_bands {
        let shape = match band.shape {
            FacetPlanShape::Bell => "bell",
            FacetPlanShape::LowShelf => "low_shelf",
            FacetPlanShape::HighShelf => "high_shelf",
            FacetPlanShape::LowCut => "low_cut",
            FacetPlanShape::HighCut => "high_cut",
            FacetPlanShape::Notch => "notch",
        };
        p.insert(format!("hybrid_eq_band{}_shape", band.band), ParamValue::Text(shape.into()));
        f(&mut p, &format!("eq_band{}_hz", band.band), band.hz);
        f(&mut p, &format!("eq_band{}_db", band.band), band.db);
        f(&mut p, &format!("eq_band{}_q", band.band), band.q);
        p.insert(format!("hybrid_eq_band{}_slope_db", band.band), ParamValue::Int(band.slope_db as i64));
        f(&mut p, &format!("eq_band{}_hz_value", band.band), band.hz_value as f64);
        f(&mut p, &format!("eq_band{}_gain_value", band.band), band.gain_value as f64);
        f(&mut p, &format!("eq_band{}_q_value", band.band), band.q_value as f64);
    }
    b(&mut p, "algo_halo", plan.algo.halo);
    f(&mut p, "algo_decay_value", plan.algo.decay_value as f64);
    f(&mut p, "algo_predelay_value", plan.algo.predelay_value as f64);
    f(&mut p, "algo_size_value", plan.algo.size_value);
    f(&mut p, "algo_shift_value", plan.algo.shift_value);
    f(&mut p, "algo_feedback", plan.algo.feedback);
    f(&mut p, "algo_diffusion_value", plan.algo.diffusion_value);
    f(&mut p, "algo_modulation_value", plan.algo.modulation_value);
    f(&mut p, "algo_high_mult_value", plan.algo.high_mult_value);
    f(&mut p, "algo_bass_value", plan.algo.bass_value as f64);
    f(&mut p, "algo_bass_crossover_value", plan.algo.bass_crossover_value as f64);
    f(&mut p, "algo_prism_crossover_value", plan.algo.prism_crossover_value as f64);
    Some(p)
}

/// Erosion / Erosion2 -> the lot-5 Corrode plan as named parameters. None when the device lacks
/// the fields the C++ gate needs (Amplitude/Freq for Erosion, Amount/Frequency for Erosion2).
fn erosion_params(device: &Element) -> Option<Params> {
    let manual = |name: &str, fb: f64| device.number(&format!("{name}/Manual"), fb);
    let has = |name: &str| device.path(&format!("{name}/Manual")).is_some();
    let legacy = device.name() == "Erosion";
    if legacy {
        if !has("Amplitude") || !has("Freq") {
            return None;
        }
    } else if !has("Amount") || !has("Frequency") {
        return None;
    }
    let plan = if legacy {
        erosion_legacy_plan(manual("Mode", 0.0) as i32, manual("Freq", 1000.0), manual("Amplitude", 0.0), manual("BandQ", 0.5))
    } else {
        erosion2_plan(
            manual("Amount", 0.5),
            manual("Frequency", 1000.0),
            manual("FilterWidth", 0.5),
            manual("NoiseBlend", 1.0),
            manual("StereoWidth", 0.0),
        )
    };
    let mut p = Params::new();
    p.insert("corrode_legacy".into(), ParamValue::Bool(plan.legacy));
    p.insert("corrode_mode".into(), ParamValue::Int(plan.mode as i64));
    for (k, v) in [
        ("amount_value", plan.amount_value as f64),
        ("frequency_value", plan.frequency_value as f64),
        ("width_value", plan.width_value as f64),
        ("noise_value", plan.noise_value as f64),
        ("stereo_value", plan.stereo_value as f64),
    ] {
        p.insert(format!("corrode_{k}"), ParamValue::Float(v));
    }
    p.insert("corrode_stereo_partial".into(), ParamValue::Bool(plan.stereo_partial));
    Some(p)
}

/// Vinyl Distortion -> the lot-5 Platter plan as named parameters. None when the device lacks
/// Drive/Gain1/CracleVolume (the C++ gate).
fn vinyl_params(device: &Element) -> Option<Params> {
    let manual = |name: &str, fb: f64| device.number(&format!("{name}/Manual"), fb);
    let has = |name: &str| device.path(&format!("{name}/Manual")).is_some();
    if !has("Drive") || !has("Gain1") || !has("CracleVolume") {
        return None;
    }
    let input = VinylInput {
        gain1: manual("Gain1", 0.5),
        band_freq1: manual("BandFreq1", 1000.0),
        band_q1: manual("BandQ1", 3.0),
        gain2: manual("Gain2", 0.5),
        band_freq2: manual("BandFreq2", 684.0),
        band_q2: manual("BandQ2", 0.32),
        drive: manual("Drive", 0.0),
        soft_hard: manual("SoftHard", 0.0),
        normal_mono: manual("NormalMono", 0.0),
        crackle_density: manual("CracleDensity", 10.0),
        crackle_volume: manual("CracleVolume", 0.0),
        band1_on: device.boolean("Band1On/Manual", true),
        band2_on: device.boolean("Band2On/Manual", true),
    };
    let plan = vinyl_plan(&input);
    let mut p = Params::new();
    for (k, v) in [
        ("tracing_drive", plan.tracing_drive as f64),
        ("tracing_freq_value", plan.tracing_freq_value as f64),
        ("tracing_width_value", plan.tracing_width_value as f64),
        ("pinch_drive", plan.pinch_drive as f64),
        ("pinch_freq_value", plan.pinch_freq_value as f64),
        ("pinch_width_value", plan.pinch_width_value as f64),
        ("drive", plan.drive as f64),
        ("hard", plan.hard as f64),
        ("mono", plan.mono as f64),
        ("crackle_density_value", plan.crackle_density_value as f64),
        ("crackle_volume", plan.crackle_volume as f64),
    ] {
        p.insert(format!("platter_{k}"), ParamValue::Float(v));
    }
    for (k, v) in [
        ("tracing_on", plan.tracing_on),
        ("pinch_on", plan.pinch_on),
        ("crackle_note", plan.crackle_note),
    ] {
        p.insert(format!("platter_{k}"), ParamValue::Bool(v));
    }
    Some(p)
}

/// Looper -> the lot-5 slot plan as named parameters plus the engine kind it becomes (a muted
/// Utility for Monitor 1/2, an empty Edison slot otherwise). None without Monitor/State (the C++ gate).
fn looper_params(device: &Element) -> Option<(Params, &'static str)> {
    let manual = |name: &str, fb: f64| device.number(&format!("{name}/Manual"), fb);
    let has = |name: &str| device.path(&format!("{name}/Manual")).is_some();
    if !has("Monitor") || !has("State") {
        return None;
    }
    let plan = looper_plan(
        manual("Monitor", 0.0) as i32,
        device.boolean("Reverse/Manual", false),
        manual("Pitch", 0.0),
        manual("Feedback", 1.0),
    );
    let mut p = Params::new();
    p.insert("looper_monitor".into(), ParamValue::Int(plan.monitor as i64));
    p.insert("looper_loop_only_dropped".into(), ParamValue::Bool(plan.loop_only_dropped));
    let (kind, name, gain) = match plan.kind {
        LooperKind::UtilityMuted => ("utility", "utility_muted", Some(0.0)),
        LooperKind::Edison => ("edison", "edison", None),
    };
    p.insert("looper_kind".into(), ParamValue::Text(name.into()));
    if let Some(gain) = gain {
        p.insert("looper_gain".into(), ParamValue::Float(gain));
    }
    Some((p, kind))
}

/// Corpus -> the lot-5 Soundboard plan as named parameters. None when the device lacks
/// ResonanceType/Frequency/Decay (the C++ gate) or fails the pipe/tube opening quality gate.
fn corpus_params(device: &Element) -> Option<Params> {
    let manual = |name: &str, fb: f64| device.number(&format!("{name}/Manual"), fb);
    let has = |name: &str| device.path(&format!("{name}/Manual")).is_some();
    if !has("ResonanceType") || !has("Frequency") || !has("Decay") {
        return None;
    }
    let input = CorpusInput {
        resonance_type: manual("ResonanceType", 3.0),
        quality: manual("ResonatorQuality", 3.0),
        frequency: manual("Frequency", 0.25),
        decay: manual("Decay", 0.5),
        freq_damping: manual("FreqDamping", 0.0),
        amp_freq: manual("AmpFreq", 0.0),
        inharmonics: manual("Inharmonics", 0.0),
        radius: manual("Radius", 0.5),
        tube_opening: manual("TubeOpening", 1.0),
        ratio: manual("Ratio", 0.5),
        excitation_x: manual("ExcitationX", 0.5),
        listening_xl: manual("ListeningXL", 0.3),
        listening_xr: manual("ListeningXR", 0.7),
        detune: manual("Detune", 0.0),
        drive: manual("Drive", 0.0),
        bleed: manual("Bleed", 0.0),
        dry_wet: manual("DryWet", 1.0),
        stereo_width: manual("StereoWidth", 1.0),
        filter_mid_freq: manual("FilterMidFreq", 1000.0),
        filter_band_width: manual("FilterBandWidth", 4.0),
        filter_on: device.boolean("FilterOn/Manual", false),
    };
    let plan = corpus_plan(&input)?;
    let mut p = Params::new();
    p.insert("soundboard_kind".into(), ParamValue::Text(plan.kind.name().into()));
    p.insert("soundboard_filter_on".into(), ParamValue::Bool(plan.filter_on));
    for (k, v) in [
        ("kind_value", plan.kind_value as f64),
        ("quality_value", plan.quality_value as f64),
        ("tune", plan.tune as f64),
        ("decay", plan.decay as f64),
        ("material", plan.material as f64),
        ("brightness", plan.brightness as f64),
        ("inharmonics", plan.inharmonics as f64),
        ("radius", plan.radius as f64),
        ("opening", plan.opening as f64),
        ("ratio", plan.ratio as f64),
        ("hit", plan.hit as f64),
        ("listen_l", plan.listen_l as f64),
        ("listen_r", plan.listen_r as f64),
        ("spread", plan.spread as f64),
        ("gain", plan.gain as f64),
        ("bleed", plan.bleed as f64),
        ("dry_wet", plan.dry_wet as f64),
        ("width", plan.width as f64),
        ("filter_hz_value", plan.filter_hz_value as f64),
        ("filter_width_value", plan.filter_width_value as f64),
    ] {
        p.insert(format!("soundboard_{k}"), ParamValue::Float(v));
    }
    for (k, v) in [
        ("opening_note", plan.opening_note),
        ("damping_note", plan.damping_note),
        ("string_shapes_note", plan.string_shapes_note),
    ] {
        p.insert(format!("soundboard_{k}"), ParamValue::Bool(v));
    }
    Some(p)
}

/// A Velocity/MIDI member as Live saves it: `<name><Manual Value=../></name>` or `<name Value=../>`,
/// booleans as 1/0.
fn read_live_value(device: &Element, name: &str) -> Option<f64> {
    let e = device.path(name)?;
    let raw = match e.child("Manual") {
        Some(m) => m.attr("Value"),
        None => e.attr("Value"),
    };
    match raw.as_str() {
        "true" => Some(1.0),
        "false" => Some(0.0),
        _ => raw.parse().ok(),
    }
}

/// Meld -> the lot-6 Braid plan as named parameters: the full state by index, the pitch-bend range,
/// the engines on and the matrix row-name mismatches.
fn meld_params(device: &Element) -> Option<Params> {
    if device.name() != "InstrumentMeld" {
        return None;
    }
    let mut values: [Option<f64>; BRAID_PARAM_COUNT] = [None; BRAID_PARAM_COUNT];
    for (i, v) in values.iter_mut().enumerate() {
        *v = read_live_value(device, &braid_live_name(i));
    }
    // The modulation matrix: 50 rows in a fixed order, 19 amounts each.
    let mut rows = Vec::new();
    for c in device.path("ModulationConnections").map(|mc| mc.children("")).unwrap_or_default() {
        let name = c.value("TargetName", "");
        let name = (!name.is_empty()).then_some(name);
        let mut amounts = [0.0; BRAID_SOURCE_COUNT];
        for (s, a) in amounts.iter_mut().enumerate() {
            *a = c.number(&format!("ModulationAmounts.{s}"), 0.0);
        }
        rows.push((name, amounts));
    }
    let plan = meld_plan(&values, &rows);
    let mut p = Params::new();
    for (i, v) in plan.state.iter().enumerate() {
        p.insert(format!("braid_state_{i}"), ParamValue::Float(*v as f64));
    }
    if let Some(range) = plan.pitch_range {
        p.insert("braid_pitch_range".into(), ParamValue::Int(range as i64));
    }
    p.insert("braid_engine_a_on".into(), ParamValue::Bool(plan.engines_on[0]));
    p.insert("braid_engine_b_on".into(), ParamValue::Bool(plan.engines_on[1]));
    p.insert("braid_row_mismatch_count".into(), ParamValue::Int(plan.row_mismatches.len() as i64));
    for (i, name) in plan.row_mismatches.iter().enumerate() {
        p.insert(format!("braid_row_mismatch{i}"), ParamValue::Text(name.clone()));
    }
    Some(p)
}

/// Spectral Time -> the lot-6 Timeprism plan as named parameters, with the delay time at the set's
/// tempo. None when the device lacks Freezer_On/Delay_On (the C++ gate).
fn spectral_time_params(device: &Element, bpm: f64) -> Option<Params> {
    let manual = |name: &str, fb: f64| device.number(&format!("{name}/Manual"), fb);
    let has = |name: &str| device.path(&format!("{name}/Manual")).is_some();
    if !has("Freezer_On") || !has("Delay_On") {
        return None;
    }
    let input = SpectralTimeInput {
        freezer_on: manual("Freezer_On", 0.0),
        freeze: manual("Freezer_FreezeOn", 0.0),
        freeze_mode: manual("Freezer_MainMode", 0.0),
        retrigger: manual("Freezer_RetriggerMode", 1.0),
        sync_units: manual("Freezer_SyncIntervalUnits", 0.0),
        sync_interval_seconds: manual("Freezer_SyncIntervalSeconds", 0.5),
        sync_interval_beats: manual("Freezer_SyncIntervalBeats", 6.0),
        fade_type: manual("Freezer_FadeType", 0.0),
        fade_in: manual("Freezer_FadeIn", 0.0056),
        fade_out: manual("Freezer_FadeOut", 0.04),
        crossfade: manual("Freezer_CrossfadePercent", 0.0),
        sensitivity: manual("Freezer_Sensitivity", 0.5),
        delay_on: manual("Delay_On", 1.0),
        time_unit: manual("Delay_TimeUnit", 0.0),
        time_seconds: manual("Delay_TimeSeconds", 0.25),
        time_divisions: manual("Delay_TimeDivisions", 15.0),
        time_sixteenths: manual("Delay_TimeSixteenths", 3.0),
        feedback: manual("Delay_Feedback", 0.5),
        tilt: manual("Delay_Tilt", 0.0),
        spray: manual("Delay_Spray", 0.0),
        mask: manual("Delay_Mask", 0.0),
        stereo_spread: manual("Delay_StereoSpread", 0.0),
        frequency_shift: manual("Delay_FrequencyShift", 0.0),
        delay_dry_wet: manual("Delay_DryWet", 0.5),
        input_send_gain: manual("InputSendGain", 1.0),
        resolution: manual("Resolution", 3.0),
        dry_wet: manual("DryWet", 1.0),
        processing_order: manual("ProcessingOrder", 0.0),
    };
    let plan = spectral_time_plan(&input);
    let mut p = Params::new();
    for (k, v) in [
        ("freezer_on", plan.freezer_on),
        ("freeze", plan.freeze),
        ("freeze_mode", plan.freeze_mode),
        ("retrigger", plan.retrigger),
        ("sync_units", plan.sync_units),
        ("interval_value", plan.interval_value),
        ("interval_beats_value", plan.interval_beats_value),
        ("fade_type", plan.fade_type),
        ("fade_in_value", plan.fade_in_value),
        ("fade_out_value", plan.fade_out_value),
        ("crossfade", plan.crossfade),
        ("sensitivity", plan.sensitivity),
        ("delay_on", plan.delay_on),
        ("time_unit_value", plan.time_unit_value),
        ("time_value", plan.time_value),
        ("divisions_value", plan.divisions_value),
        ("sixteenths_value", plan.sixteenths_value),
        ("feedback", plan.feedback),
        ("tilt_value", plan.tilt_value),
        ("spray_value", plan.spray_value),
        ("mask_value", plan.mask_value),
        ("stereo", plan.stereo),
        ("shift_value", plan.shift_value),
        ("delay_mix", plan.delay_mix),
        ("input", plan.input),
        ("resolution_value", plan.resolution_value),
        ("mix", plan.mix),
        ("order", plan.order),
    ] {
        p.insert(format!("timeprism_{k}"), ParamValue::Float(v as f64));
    }
    p.insert("timeprism_delay_seconds".into(), ParamValue::Float(spectral_time_delay_seconds(&plan, bpm)));
    for (k, v) in [
        ("manual_freeze_note", plan.manual_freeze_note),
        ("onsets_note", plan.onsets_note),
        ("spray_note", plan.spray_note),
    ] {
        p.insert(format!("timeprism_{k}"), ParamValue::Bool(v));
    }
    Some(p)
}

/// Spectral Resonator -> the lot-6 Harmonia plan as named parameters. None when the device lacks
/// FrequencyHz/DecayTime (the C++ gate) or fails the 190ko quality gate.
fn spectral_resonator_params(device: &Element) -> Option<Params> {
    let manual = |name: &str, fb: f64| device.number(&format!("{name}/Manual"), fb);
    let has = |name: &str| device.path(&format!("{name}/Manual")).is_some();
    if !has("PartialFrequencies_FrequencyHz") || !has("DecayDamping_DecayTime") {
        return None;
    }
    let input = SpectralResonatorInput {
        frequency_hz: manual("PartialFrequencies_FrequencyHz", 110.0),
        frequency_note: manual("PartialFrequencies_FrequencyNote", 45.0),
        frequency_dial_mode: manual("PartialFrequencies_FrequencyDialMode", 0.0),
        shift: manual("PartialFrequencies_Shift", 0.0),
        partial_stretch: manual("PartialFrequencies_PartialStretch", 0.0),
        decay_time: manual("DecayDamping_DecayTime", 1.0),
        high_freq_damp: manual("DecayDamping_HighFreqDamp", 0.0),
        low_freq_damp: manual("DecayDamping_LowFreqDamp", 0.0),
        mod_mode: manual("Modulation_ModMode", 0.0),
        mod_rate: manual("Modulation_ModRate", 0.1),
        pitch_mod_amount: manual("Modulation_PitchModAmount", 0.0),
        num_harmonics: manual("Global_NumHarmonics", 256.0),
        unison: manual("Global_Unison", 0.0),
        unison_amount: manual("Global_UnisonAmount", 0.0),
        input_send_db: manual("Global_InputSend", 0.0),
        dry_wet: manual("Global_DryWet", 0.5),
    };
    let plan = spectral_resonator_plan(&input)?;
    let mut p = Params::new();
    p.insert("harmonia_dial_note".into(), ParamValue::Bool(plan.dial_note));
    for (k, v) in [
        ("frequency_value", plan.frequency_value as f64),
        ("frequency_hz", plan.frequency_hz),
        ("shift_value", plan.shift_value as f64),
        ("stretch_value", plan.stretch_value as f64),
        ("decay_value", plan.decay_value as f64),
        ("hf_damp", plan.hf_damp as f64),
        ("lf_damp", plan.lf_damp as f64),
        ("mod_mode_value", plan.mod_mode_value as f64),
        ("mod_rate", plan.mod_rate as f64),
        ("pitch_mod_value", plan.pitch_mod_value as f64),
        ("harmonics_value", plan.harmonics_value as f64),
        ("unison_value", plan.unison_value as f64),
        ("unison_amount", plan.unison_amount as f64),
        ("input_value", plan.input_value as f64),
        ("mix", plan.mix as f64),
    ] {
        p.insert(format!("harmonia_{k}"), ParamValue::Float(v));
    }
    Some(p)
}

/// EQ Three -> the lot-3 Prism plan as named parameters. None when the device lacks
/// GainLo/FreqLo/FreqHi (the C++ gate).
fn eq_three_params(device: &Element) -> Option<Params> {
    let manual = |name: &str, fb: f64| device.number(&format!("{name}/Manual"), fb);
    let has = |name: &str| device.path(&format!("{name}/Manual")).is_some();
    if !has("GainLo") || !has("FreqLo") || !has("FreqHi") {
        return None;
    }
    let gains = [manual("GainLo", 1.0), manual("GainMid", 1.0), manual("GainHi", 1.0)];
    let on = [
        device.boolean("LowOn/Manual", true),
        device.boolean("MidOn/Manual", true),
        device.boolean("HighOn/Manual", true),
    ];
    let plan = eq_three_plan(gains, on, manual("FreqLo", 250.0), manual("FreqHi", 2500.0), manual("Slope", 1.0));
    let mut p = Params::new();
    p.insert("prism_band_count".into(), ParamValue::Int(3));
    p.insert("prism_minimum_phase".into(), ParamValue::Bool(true));
    p.insert("prism_lo_hz".into(), ParamValue::Float(plan.lo_hz));
    p.insert("prism_hi_hz".into(), ParamValue::Float(plan.hi_hz));
    p.insert("prism_slope_db".into(), ParamValue::Int(plan.slope_db as i64));
    for b in 0..3 {
        p.insert(format!("prism_band{b}_level_db"), ParamValue::Float(plan.band_level_db[b]));
        p.insert(format!("prism_band{b}_level_value"), ParamValue::Float(plan.band_level_value[b] as f64));
        p.insert(format!("prism_band{b}_sounds"), ParamValue::Bool(plan.sounds[b]));
    }
    p.insert("prism_alive".into(), ParamValue::Int(plan.alive as i64));
    if let Some(solo) = plan.solo {
        for (b, v) in solo.iter().enumerate() {
            p.insert(format!("prism_band{b}_solo"), ParamValue::Float(*v as f64));
        }
    }
    p.insert("prism_clamped".into(), ParamValue::Bool(plan.clamped));
    if let Some(output) = plan.output_value {
        p.insert("prism_output_value".into(), ParamValue::Float(output as f64));
    }
    p.insert("prism_mix_value".into(), ParamValue::Float(plan.mix_value as f64));
    Some(p)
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
            let mut device_kind = effect_kind(device.name(), &plugin_name(&device));
            let mut params = Params::new();
            let mut counter = 0;
            collect_params(&device, "", &mut params, &mut targets, base, &mut counter);
            if device.name() == "DrumBuss" {
                if let Some(extra) = drum_buss_params(&device) {
                    params.extend(extra);
                    report.approximated(&format!("{label}: Drum Buss as fitted Ember/Facet/Crest/Shell stages"), 1);
                }
            }
            if device.name() == "Hybrid" {
                if let Some(extra) = hybrid_params(&device, bpm) {
                    params.extend(extra);
                    report.approximated(&format!("{label}: Hybrid Reverb as Atrium/Halo, EQ and width"), 1);
                }
            }
            if device.name() == "Erosion" || device.name() == "Erosion2" {
                if let Some(extra) = erosion_params(&device) {
                    params.extend(extra);
                    report.approximated(&format!("{label}: Erosion as Corrode"), 1);
                }
            }
            if device.name() == "Vinyl" {
                if let Some(extra) = vinyl_params(&device) {
                    params.extend(extra);
                    report.approximated(&format!("{label}: Vinyl Distortion as Platter"), 1);
                }
            }
            if device.name() == "Looper" {
                if let Some((extra, kind)) = looper_params(&device) {
                    params.extend(extra);
                    device_kind = kind.to_string();
                    report.approximated(&format!("{label}: Looper as {kind}"), 1);
                }
            }
            if device.name() == "Corpus" {
                if let Some(extra) = corpus_params(&device) {
                    params.extend(extra);
                    report.approximated(&format!("{label}: Corpus as Soundboard"), 1);
                }
            }
            if device.name() == "Spectral" {
                if let Some(extra) = spectral_time_params(&device, bpm) {
                    params.extend(extra);
                    report.approximated(&format!("{label}: Spectral Time as Timeprism"), 1);
                }
            }
            if device.name() == "Transmute" {
                if let Some(extra) = spectral_resonator_params(&device) {
                    params.extend(extra);
                    report.approximated(&format!("{label}: Spectral Resonator as Harmonia"), 1);
                }
            }
            if device.name() == "FilterEQ3" {
                if let Some(extra) = eq_three_params(&device) {
                    params.extend(extra);
                    report.approximated(&format!("{label}: EQ Three as Prism multiband"), 1);
                }
            }
            master.effects.push(EffectInfo {
                name: label.clone(),
                kind: device_kind,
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
                    } else if tag == "InstrumentMeld" {
                        if let Some(extra) = meld_params(device) {
                            params.extend(extra);
                            report.approximated(&format!("{label}: Meld as Braid"), 1);
                        }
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
            let mut device_kind = effect_kind(device.name(), &plugin_name(device));
            let mut params = Params::new();
            let mut counter = 0;
            collect_params(device, "", &mut params, &mut targets, base, &mut counter);
            if device.name() == "DrumBuss" {
                if let Some(extra) = drum_buss_params(device) {
                    params.extend(extra);
                    report.approximated(&format!("{label}: Drum Buss as fitted Ember/Facet/Crest/Shell stages"), 1);
                }
            }
            if device.name() == "Hybrid" {
                if let Some(extra) = hybrid_params(device, bpm) {
                    params.extend(extra);
                    report.approximated(&format!("{label}: Hybrid Reverb as Atrium/Halo, EQ and width"), 1);
                }
            }
            if device.name() == "Erosion" || device.name() == "Erosion2" {
                if let Some(extra) = erosion_params(device) {
                    params.extend(extra);
                    report.approximated(&format!("{label}: Erosion as Corrode"), 1);
                }
            }
            if device.name() == "Vinyl" {
                if let Some(extra) = vinyl_params(device) {
                    params.extend(extra);
                    report.approximated(&format!("{label}: Vinyl Distortion as Platter"), 1);
                }
            }
            if device.name() == "Looper" {
                if let Some((extra, kind)) = looper_params(device) {
                    params.extend(extra);
                    device_kind = kind.to_string();
                    report.approximated(&format!("{label}: Looper as {kind}"), 1);
                }
            }
            if device.name() == "Corpus" {
                if let Some(extra) = corpus_params(device) {
                    params.extend(extra);
                    report.approximated(&format!("{label}: Corpus as Soundboard"), 1);
                }
            }
            if device.name() == "Spectral" {
                if let Some(extra) = spectral_time_params(device, bpm) {
                    params.extend(extra);
                    report.approximated(&format!("{label}: Spectral Time as Timeprism"), 1);
                }
            }
            if device.name() == "Transmute" {
                if let Some(extra) = spectral_resonator_params(device) {
                    params.extend(extra);
                    report.approximated(&format!("{label}: Spectral Resonator as Harmonia"), 1);
                }
            }
            if device.name() == "FilterEQ3" {
                if let Some(extra) = eq_three_params(device) {
                    params.extend(extra);
                    report.approximated(&format!("{label}: EQ Three as Prism multiband"), 1);
                }
            }
            params.insert("live_device".into(), ParamValue::Text(device.name().to_string()));
            insert_info.effects.push(EffectInfo {
                name: label.clone(),
                kind: device_kind,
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

    // AlsDevices190ed/190ek Drum Buss import: XML -> lot-3 plan -> named slot parameters.
    #[test]
    fn drum_buss_device_imports_onto_fitted_stages() {
        let text = r#"<?xml version="1.0"?>
<Ableton MajorVersion="5"><LiveSet><MainTrack><DeviceChain><Mixer><Tempo><Manual Value="120"/></Tempo><TimeSignature><Manual Value="201"/></TimeSignature></Mixer></DeviceChain></MainTrack>
<Tracks><AudioTrack Id="1"><Name><UserName Value="Drums"/></Name><DeviceChain><DeviceChain><Devices>
<DrumBuss><UserName Value=""/>
 <DriveAmount><Manual Value="0.5"/></DriveAmount><DriveType><Manual Value="1"/></DriveType>
 <DampingFrequency><Manual Value="6000"/></DampingFrequency><TransientShaping><Manual Value="0.4"/></TransientShaping>
 <BoomAmount><Manual Value="0.3"/></BoomAmount><BoomFrequency><Manual Value="60"/></BoomFrequency><BoomDecay><Manual Value="1"/></BoomDecay>
 <CrunchAmount><Manual Value="0"/></CrunchAmount><InputTrim><Manual Value="0.501187"/></InputTrim>
 <OutputGain><Manual Value="0.707946"/></OutputGain><DryWet><Manual Value="1"/></DryWet>
 <EnableCompression><Manual Value="true"/></EnableCompression>
</DrumBuss>
</Devices></DeviceChain><Mixer><Volume><Manual Value="1"/></Volume><Pan><Manual Value="0"/></Pan></Mixer></DeviceChain></AudioTrack></Tracks></LiveSet></Ableton>"#;
        let doc = parse(text);
        let mut song = MemoryProject::new();
        let report = import_als_into(&doc, &mut song).unwrap();
        let insert = song.mixer_inserts.iter().find(|i| i.index == 1).expect("track insert");
        assert_eq!(insert.effects.len(), 1);
        let fx = &insert.effects[0];
        assert_eq!(fx.kind, "drum_buss");
        let get = |k: &str| fx.parameters[k].as_f64().expect(k);
        // 190ed case: trim -6 dB -> Ember input 0.375; Medium drive stage 9.48 dB at 50%;
        // output -3 dB -> Shell 0.425; transients +0.4; Boom bell +14.86 dB at 60 Hz (190ek fit)
        assert!((get("drumbuss_ember_input") - 0.375).abs() < 1e-4);
        assert!((get("drumbuss_stage_drive_db") - 9.48).abs() < 1e-9);
        assert!((get("drumbuss_ember_drive") - 9.48 / 36.0).abs() < 1e-6);
        assert!((get("drumbuss_shell_output") - 0.425).abs() < 1e-4);
        assert!((get("drumbuss_transient_amount") - 0.4).abs() < 1e-6);
        assert!((get("drumbuss_colour_band2_db") - 14.864408).abs() < 1e-5);
        assert!((get("drumbuss_colour_band2_hz") - 60.0).abs() < 1e-9);
        assert!((get("drumbuss_macro_drive") - 0.5).abs() < 1e-9);
        // 190ed: damping 6 kHz -> Ember high cut and the Damping macro, BoomFreq macro at 60 Hz
        let high_cut = (6000f64 / 1000.0).ln() / (20000f64 / 1000.0).ln();
        assert!((get("drumbuss_ember_high_cut") - high_cut).abs() < 1e-7);
        assert!((get("drumbuss_macro_damping") - high_cut).abs() < 1e-7);
        assert!((get("drumbuss_macro_boom_freq") - 0.5).abs() < 1e-9);
        // Medium type EQ is Facet band 7 (a bell); the Boom high pass sits on band 3
        assert_eq!(fx.parameters["drumbuss_colour_band7_shape"], ParamValue::Text("bell".into()));
        assert!((get("drumbuss_colour_band3_hz") - 29.376).abs() < 1e-3);
        assert_eq!(fx.parameters["drumbuss_comp_on"], ParamValue::Bool(true));
        assert_eq!(fx.parameters["drumbuss_transient_on"], ParamValue::Bool(true));
        assert_eq!(fx.parameters["drumbuss_transient_invert"], ParamValue::Bool(false));
        assert_eq!(fx.parameters["drumbuss_has_dry_chain"], ParamValue::Bool(false));
        assert_eq!(fx.parameters["drumbuss_shown_macros"], ParamValue::Int(8));
        // the raw Live parameters are still collected alongside the plan
        assert!((get("DriveAmount") - 0.5).abs() < 1e-12);
        assert!(report.approximated.values().sum::<i32>() >= 1);
        // the gate: without TransientShaping there is no plan (device kept raw, as the C++ rejects it)
        let bare = text.replace("<TransientShaping><Manual Value=\"0.4\"/></TransientShaping>", "");
        let doc2 = parse(&bare);
        let mut song2 = MemoryProject::new();
        import_als_into(&doc2, &mut song2).unwrap();
        let fx2 = &song2.mixer_inserts.iter().find(|i| i.index == 1).unwrap().effects[0];
        assert!(fx2.parameters.keys().all(|k| !k.starts_with("drumbuss_")), "gate leaked plan params");
    }

    // AlsDevices190edTests.inc als190ed_drum_buss_becomes_a_rack, second case: 41 % wet, negative transients.
    #[test]
    fn drum_buss_dry_chain_and_negative_transients_are_mapped() {
        let text = r#"<?xml version="1.0"?>
<Ableton MajorVersion="5"><LiveSet><MainTrack><DeviceChain><Mixer><Tempo><Manual Value="120"/></Tempo><TimeSignature><Manual Value="201"/></TimeSignature></Mixer></DeviceChain></MainTrack>
<Tracks><AudioTrack Id="1"><Name><UserName Value="Drums"/></Name><DeviceChain><DeviceChain><Devices>
<DrumBuss>
 <DriveAmount><Manual Value="0"/></DriveAmount><DriveType><Manual Value="2"/></DriveType>
 <DampingFrequency><Manual Value="1200"/></DampingFrequency><TransientShaping><Manual Value="-0.45"/></TransientShaping>
 <BoomAmount><Manual Value="0"/></BoomAmount><DryWet><Manual Value="0.41"/></DryWet>
</DrumBuss>
</Devices></DeviceChain><Mixer><Volume><Manual Value="1"/></Volume><Pan><Manual Value="0"/></Pan></Mixer></DeviceChain></AudioTrack></Tracks></LiveSet></Ableton>"#;
        let doc = parse(text);
        let mut song = MemoryProject::new();
        import_als_into(&doc, &mut song).unwrap();
        let fx = &song.mixer_inserts.iter().find(|i| i.index == 1).expect("track insert").effects[0];
        let get = |k: &str| fx.parameters[k].as_f64().expect(k);
        // the dry chain beside the wet one, its volumes 0.41 / 0.59, ten macros shown
        assert_eq!(fx.parameters["drumbuss_has_dry_chain"], ParamValue::Bool(true));
        assert!((get("drumbuss_wet_volume") - 0.41).abs() < 1e-12);
        assert!((get("drumbuss_dry_volume") - 0.59).abs() < 1e-12);
        assert_eq!(fx.parameters["drumbuss_shown_macros"], ParamValue::Int(10));
        // Hard drive type: band 7 is a low shelf; 1.2 kHz high cut on Ember and its macro
        assert_eq!(fx.parameters["drumbuss_colour_band7_shape"], ParamValue::Text("low_shelf".into()));
        let high_cut = (1200f64 / 1000.0).ln() / (20000f64 / 1000.0).ln();
        assert!((get("drumbuss_ember_high_cut") - high_cut).abs() < 1e-7);
        assert!((get("drumbuss_macro_damping") - high_cut).abs() < 1e-7);
        // negative transients: on, inverted, amount 0.45
        assert_eq!(fx.parameters["drumbuss_transient_on"], ParamValue::Bool(true));
        assert_eq!(fx.parameters["drumbuss_transient_invert"], ParamValue::Bool(true));
        assert!((get("drumbuss_transient_amount") - 0.45).abs() < 1e-6);
        assert!((get("drumbuss_macro_transients") - 0.45).abs() < 1e-6);
        assert!((get("drumbuss_macro_drive") - 0.0).abs() < 1e-12);
    }

    // AlsDevices190fmTests.inc als190fm_hybrid_reverb_algorithm_rack (data parts): XML -> lot-4 plan -> named slots.
    #[test]
    fn hybrid_reverb_device_imports_onto_atrium_halo_eq_and_width() {
        let text = r#"<?xml version="1.0"?>
<Ableton MajorVersion="5"><LiveSet><MainTrack><DeviceChain><Mixer><Tempo><Manual Value="120"/></Tempo><TimeSignature><Manual Value="201"/></TimeSignature></Mixer></DeviceChain></MainTrack>
<Tracks><AudioTrack Id="1"><Name><UserName Value="FX"/></Name><DeviceChain><DeviceChain><Devices>
<Hybrid Id="7"><On><Manual Value="true"/></On>
 <Routing><Manual Value="2"/></Routing><Algorithm_Type><Manual Value="0"/></Algorithm_Type>
 <Algorithm_Decay><Manual Value="3.5"/></Algorithm_Decay><Algorithm_Size><Manual Value="0.4"/></Algorithm_Size>
 <Algorithm_Damping><Manual Value="0.3"/></Algorithm_Damping><Algorithm_Diffusion><Manual Value="0.8"/></Algorithm_Diffusion>
 <Algorithm_Modulation><Manual Value="0.25"/></Algorithm_Modulation>
 <Algorithm_BassMultiplier><Manual Value="1.5"/></Algorithm_BassMultiplier><Algorithm_BassCrossover><Manual Value="440"/></Algorithm_BassCrossover>
 <DryWet><Manual Value="0.5"/></DryWet><ConvoAlgoBlend><Manual Value="0.5"/></ConvoAlgoBlend>
 <Eq_On><Manual Value="true"/></Eq_On><Eq_PreAlgo><Manual Value="false"/></Eq_PreAlgo>
 <Eq_LowBandType><Manual Value="0"/></Eq_LowBandType><Eq_LowBandFrequency><Manual Value="80"/></Eq_LowBandFrequency>
 <Eq_LowBandSlope><Manual Value="4"/></Eq_LowBandSlope>
 <Eq_HighBandType><Manual Value="1"/></Eq_HighBandType><Eq_HighBandGain><Manual Value="1"/></Eq_HighBandGain>
 <Eq_Peak1Gain><Manual Value="2"/></Eq_Peak1Gain><Eq_Peak1Frequency><Manual Value="700"/></Eq_Peak1Frequency>
 <Eq_Peak1Q><Manual Value="0.7071"/></Eq_Peak1Q><Eq_Peak2Gain><Manual Value="1"/></Eq_Peak2Gain>
 <StereoWidth><Manual Value="1.5"/></StereoWidth>
 <PreDelay_Sync><Manual Value="false"/></PreDelay_Sync><PreDelay_Time><Manual Value="0.02"/></PreDelay_Time>
</Hybrid>
</Devices></DeviceChain><Mixer><Volume><Manual Value="1"/></Volume><Pan><Manual Value="0"/></Pan></Mixer></DeviceChain></AudioTrack></Tracks></LiveSet></Ableton>"#;
        let doc = parse(text);
        let mut song = MemoryProject::new();
        let report = import_als_into(&doc, &mut song).unwrap();
        let insert = song.mixer_inserts.iter().find(|i| i.index == 1).expect("track insert");
        assert_eq!(insert.effects.len(), 1);
        let fx = &insert.effects[0];
        assert_eq!(fx.kind, "hybrid");
        let get = |k: &str| fx.parameters[k].as_f64().expect(k);
        // Algorithm only: no convolution half; Dark Hall -> Atrium
        assert_eq!(fx.parameters["hybrid_use_algo"], ParamValue::Bool(true));
        assert_eq!(fx.parameters["hybrid_use_convo"], ParamValue::Bool(false));
        assert_eq!(fx.parameters["hybrid_algo_halo"], ParamValue::Bool(false));
        // Atrium reads back 3.5 s through its skew law; size, high mult 1 - damping, diffusion, modulation
        let back = 0.1 + 99.9 * get("hybrid_algo_decay_value").powf(5.717);
        assert!((back - 3.5).abs() < 0.02, "back={back}");
        assert!((get("hybrid_algo_size_value") - 0.4).abs() < 1e-12);
        assert!((get("hybrid_algo_high_mult_value") - 0.7).abs() < 1e-12);
        assert!((get("hybrid_algo_diffusion_value") - 0.8).abs() < 1e-12);
        assert!((get("hybrid_algo_modulation_value") - 0.25).abs() < 1e-12);
        assert!((500.0 * get("hybrid_algo_predelay_value") - 20.0).abs() < 0.01);
        assert!((0.5 + 1.5 * get("hybrid_algo_bass_value") - 1.5).abs() < 1e-5);
        assert!((100.0 + 9900.0 * get("hybrid_algo_bass_crossover_value") - 440.0).abs() < 0.01);
        // EQ: band 0 a 30 dB/oct low cut at 80 Hz, band 1 a +6.02 dB bell at 700 Hz; flat high shelf left out
        assert_eq!(fx.parameters["hybrid_eq_band0_shape"], ParamValue::Text("low_cut".into()));
        assert!((get("hybrid_eq_band0_hz") - 80.0).abs() < 1e-12);
        assert_eq!(fx.parameters["hybrid_eq_band0_slope_db"], ParamValue::Int(30));
        assert_eq!(fx.parameters["hybrid_eq_band1_shape"], ParamValue::Text("bell".into()));
        assert!((get("hybrid_eq_band1_db") - 6.02).abs() < 0.02);
        assert!(!fx.parameters.contains_key("hybrid_eq_band3_shape"));
        // width 1.5: L->L = 1.25, R->L = -0.25; blend halves the two chains
        assert_eq!(fx.parameters["hybrid_width_on"], ParamValue::Bool(true));
        assert!((get("hybrid_width_ll") - 1.25).abs() < 1e-12);
        assert!((get("hybrid_width_rl") + 0.25).abs() < 1e-12);
        assert!((get("hybrid_blend") - 0.5).abs() < 1e-12);
        assert!((get("hybrid_decay_macro_place") - 3.4 / 59.9).abs() < 1e-12);
        // raw Live parameters are still collected alongside the plan
        assert!((get("Routing") - 2.0).abs() < 1e-12);
        assert!(report.approximated.values().sum::<i32>() >= 1);
        // the gate: without Algorithm_Decay there is no plan (the C++ rejects the device)
        let bare = text.replace("<Algorithm_Decay><Manual Value=\"3.5\"/></Algorithm_Decay>", "");
        let doc2 = parse(&bare);
        let mut song2 = MemoryProject::new();
        import_als_into(&doc2, &mut song2).unwrap();
        let fx2 = &song2.mixer_inserts.iter().find(|i| i.index == 1).unwrap().effects[0];
        assert!(fx2.parameters.keys().all(|k| !k.starts_with("hybrid_")), "gate leaked plan params");
    }

    // LiveDev190kkTests.inc livedev190kk_erosion_imports_onto_corrode_with_the_measured_depths (data parts).
    #[test]
    fn erosion_devices_import_onto_corrode_with_the_measured_depths() {
        use crate::als_devices::{corrode_noise_depth_us, corrode_sine_depth_us};
        let text = r#"<?xml version="1.0"?>
<Ableton MajorVersion="5"><LiveSet><MainTrack><DeviceChain><Mixer><Tempo><Manual Value="120"/></Tempo><TimeSignature><Manual Value="201"/></TimeSignature></Mixer></DeviceChain></MainTrack>
<Tracks><AudioTrack Id="1"><Name><UserName Value="FX"/></Name><DeviceChain><DeviceChain><Devices>
<Erosion2><Amount><Manual Value="0.5"/></Amount><Frequency><Manual Value="1000"/></Frequency>
 <FilterWidth><Manual Value="0.5"/></FilterWidth><NoiseBlend><Manual Value="0"/></NoiseBlend><StereoWidth><Manual Value="1"/></StereoWidth></Erosion2>
<Erosion><Mode><Manual Value="2"/></Mode><Freq><Manual Value="5000"/></Freq>
 <Amplitude><Manual Value="50"/></Amplitude><BandQ><Manual Value="0.3"/></BandQ></Erosion>
<Erosion><Mode><Manual Value="1"/></Mode><Freq><Manual Value="5000"/></Freq>
 <Amplitude><Manual Value="150"/></Amplitude><BandQ><Manual Value="0.3"/></BandQ></Erosion>
<Erosion2><Amount><Manual Value="0.5"/></Amount><Frequency><Manual Value="1000"/></Frequency>
 <FilterWidth><Manual Value="0.5"/></FilterWidth><NoiseBlend><Manual Value="0"/></NoiseBlend><StereoWidth><Manual Value="0.5"/></StereoWidth></Erosion2>
</Devices></DeviceChain><Mixer><Volume><Manual Value="1"/></Volume><Pan><Manual Value="0"/></Pan></Mixer></DeviceChain></AudioTrack></Tracks></LiveSet></Ableton>"#;
        let doc = parse(text);
        let mut song = MemoryProject::new();
        import_als_into(&doc, &mut song).unwrap();
        let insert = song.mixer_inserts.iter().find(|i| i.index == 1).expect("track insert");
        assert_eq!(insert.effects.len(), 4);
        assert!(insert.effects.iter().all(|e| e.kind == "corrode"));
        let get = |i: usize, k: &str| insert.effects[i].parameters[k].as_f64().expect(k);
        // Erosion2: one to one; frequency and width read back through Corrode's forward laws
        assert_eq!(insert.effects[0].parameters["corrode_legacy"], ParamValue::Bool(false));
        assert!((get(0, "corrode_amount_value") - 0.5).abs() < 1e-12);
        assert!((20.0 * 900f64.powf(get(0, "corrode_frequency_value")) - 1000.0).abs() < 0.5);
        assert!((0.1 + 2.4 * get(0, "corrode_width_value") - 0.5).abs() < 1e-4);
        assert!((get(0, "corrode_noise_value") - 0.0).abs() < 1e-12);
        assert!((get(0, "corrode_stereo_value") - 1.0).abs() < 1e-12);
        assert_eq!(insert.effects[0].parameters["corrode_stereo_partial"], ParamValue::Bool(false));
        // legacy Mode 2 is the sine: 0.81 us per unit of Amplitude
        assert_eq!(insert.effects[1].parameters["corrode_legacy"], ParamValue::Bool(true));
        assert_eq!(insert.effects[1].parameters["corrode_mode"], ParamValue::Int(2));
        assert!((get(1, "corrode_noise_value") - 0.0).abs() < 1e-12);
        assert!((corrode_sine_depth_us(get(1, "corrode_amount_value")) - 40.5).abs() < 0.1);
        // legacy Mode 1 is wide noise: 0.34 us per unit at width 0.3, 5 kHz
        assert_eq!(insert.effects[2].parameters["corrode_mode"], ParamValue::Int(1));
        assert!((get(2, "corrode_noise_value") - 1.0).abs() < 1e-12);
        assert!((get(2, "corrode_stereo_value") - 1.0).abs() < 1e-12);
        assert!((corrode_noise_depth_us(get(2, "corrode_amount_value"), 0.3, 5000.0) - 51.0).abs() < 0.5);
        // stereo strictly between the ends is flagged
        assert_eq!(insert.effects[3].parameters["corrode_stereo_partial"], ParamValue::Bool(true));
        // the gate: Erosion2 without Frequency keeps no plan parameters
        let bare = text.replace("<Frequency><Manual Value=\"1000\"/></Frequency>", "");
        let doc2 = parse(&bare);
        let mut song2 = MemoryProject::new();
        import_als_into(&doc2, &mut song2).unwrap();
        let fx2 = &song2.mixer_inserts.iter().find(|i| i.index == 1).unwrap().effects[0];
        assert!(fx2.parameters.keys().all(|k| !k.starts_with("corrode_")), "gate leaked plan params");
    }

    // LiveDev190kkTests.inc livedev190kk_vinyl_distortion_imports_onto_platter (data parts).
    #[test]
    fn vinyl_distortion_imports_onto_platter() {
        let text = r#"<?xml version="1.0"?>
<Ableton MajorVersion="5"><LiveSet><MainTrack><DeviceChain><Mixer><Tempo><Manual Value="120"/></Tempo><TimeSignature><Manual Value="201"/></TimeSignature></Mixer></DeviceChain></MainTrack>
<Tracks><AudioTrack Id="1"><Name><UserName Value="FX"/></Name><DeviceChain><DeviceChain><Devices>
<Vinyl><Band1On><Manual Value="true"/></Band1On><Gain1><Manual Value="0.5"/></Gain1>
 <BandFreq1><Manual Value="1000"/></BandFreq1><BandQ1><Manual Value="3"/></BandQ1>
 <Band2On><Manual Value="false"/></Band2On><Gain2><Manual Value="0.5"/></Gain2>
 <BandFreq2><Manual Value="684"/></BandFreq2><BandQ2><Manual Value="0.32"/></BandQ2>
 <Drive><Manual Value="0"/></Drive><SoftHard><Manual Value="0"/></SoftHard><NormalMono><Manual Value="0"/></NormalMono>
 <CracleDensity><Manual Value="10"/></CracleDensity><CracleVolume><Manual Value="0"/></CracleVolume></Vinyl>
<Vinyl><Band1On><Manual Value="true"/></Band1On><Gain1><Manual Value="0.5"/></Gain1>
 <BandFreq1><Manual Value="1000"/></BandFreq1><BandQ1><Manual Value="3"/></BandQ1>
 <Band2On><Manual Value="false"/></Band2On><Gain2><Manual Value="0.5"/></Gain2>
 <BandFreq2><Manual Value="684"/></BandFreq2><BandQ2><Manual Value="0.32"/></BandQ2>
 <Drive><Manual Value="1"/></Drive><SoftHard><Manual Value="0"/></SoftHard><NormalMono><Manual Value="0"/></NormalMono>
 <CracleDensity><Manual Value="10"/></CracleDensity><CracleVolume><Manual Value="0"/></CracleVolume></Vinyl>
</Devices></DeviceChain><Mixer><Volume><Manual Value="1"/></Volume><Pan><Manual Value="0"/></Pan></Mixer></DeviceChain></AudioTrack></Tracks></LiveSet></Ableton>"#;
        let doc = parse(text);
        let mut song = MemoryProject::new();
        import_als_into(&doc, &mut song).unwrap();
        let insert = song.mixer_inserts.iter().find(|i| i.index == 1).expect("track insert");
        assert_eq!(insert.effects.len(), 2);
        assert!(insert.effects.iter().all(|e| e.kind == "platter"));
        let fx = &insert.effects[0];
        let get = |k: &str| fx.parameters[k].as_f64().expect(k);
        // the default bands: Tracing at G 1, Pinch at G 0.5, frequencies and widths read back
        assert!((get("platter_tracing_drive") - 0.5).abs() < 1e-12);
        assert!((50.0 * 360f64.powf(get("platter_tracing_freq_value")) - 1000.0).abs() < 0.5);
        assert!((0.1 + 2.9 * get("platter_tracing_width_value") - 3.0).abs() < 1e-4);
        assert!((50.0 * 360f64.powf(get("platter_pinch_freq_value")) - 684.0).abs() < 0.5);
        assert!((0.1 + 2.9 * get("platter_pinch_width_value") - 0.32).abs() < 1e-4);
        assert_eq!(fx.parameters["platter_tracing_on"], ParamValue::Bool(true));
        assert_eq!(fx.parameters["platter_pinch_on"], ParamValue::Bool(false));
        assert!((get("platter_drive") - 0.0).abs() < 1e-12);
        assert!((get("platter_hard") - 0.0).abs() < 1e-12);
        assert!((get("platter_mono") - 0.0).abs() < 1e-12);
        assert!((get("platter_crackle_density_value") - 0.2).abs() < 1e-7);
        assert!((get("platter_crackle_volume") - 0.0).abs() < 1e-12);
        assert_eq!(fx.parameters["platter_crackle_note"], ParamValue::Bool(false));
        let get1 = |k: &str| insert.effects[1].parameters[k].as_f64().expect(k);
        assert!((get1("platter_drive") - 1.0).abs() < 1e-12);
        // the gate: without CracleVolume there is no plan (the C++ rejects the device)
        let bare = text.replace("<CracleVolume><Manual Value=\"0\"/></CracleVolume>", "");
        let doc2 = parse(&bare);
        let mut song2 = MemoryProject::new();
        import_als_into(&doc2, &mut song2).unwrap();
        let fx2 = &song2.mixer_inserts.iter().find(|i| i.index == 1).unwrap().effects[0];
        assert!(fx2.parameters.keys().all(|k| !k.starts_with("platter_")), "gate leaked plan params");
    }

    // LiveDev190kkTests.inc livedev190kk_looper_follows_its_monitor_setting (data parts).
    #[test]
    fn looper_follows_its_monitor_setting() {
        let looper = |monitor: i32, reverse: bool| {
            format!(
                r#"<Looper><State><Manual Value="0"/></State><Feedback><Manual Value="1"/></Feedback>
<Reverse><Manual Value="{reverse}"/></Reverse><Monitor><Manual Value="{monitor}"/></Monitor><Pitch><Manual Value="0"/></Pitch></Looper>"#
            )
        };
        let devices: String = (0..4).map(|m| looper(m, false)).collect::<Vec<_>>().join("") + &looper(0, true);
        let text = format!(
            r#"<?xml version="1.0"?>
<Ableton MajorVersion="5"><LiveSet><MainTrack><DeviceChain><Mixer><Tempo><Manual Value="120"/></Tempo><TimeSignature><Manual Value="201"/></TimeSignature></Mixer></DeviceChain></MainTrack>
<Tracks><AudioTrack Id="1"><Name><UserName Value="FX"/></Name><DeviceChain><DeviceChain><Devices>{devices}</Devices></DeviceChain>
<Mixer><Volume><Manual Value="1"/></Volume><Pan><Manual Value="0"/></Pan></Mixer></DeviceChain></AudioTrack></Tracks></LiveSet></Ableton>"#
        );
        let doc = parse(&text);
        let mut song = MemoryProject::new();
        import_als_into(&doc, &mut song).unwrap();
        let insert = song.mixer_inserts.iter().find(|i| i.index == 1).expect("track insert");
        assert_eq!(insert.effects.len(), 5);
        // Monitor 1/2 is a muted Utility (the gain knob at its bottom); 0/3 pass into an empty Edison slot
        let kinds: Vec<&str> = insert.effects.iter().map(|e| e.kind.as_str()).collect();
        assert_eq!(kinds, ["edison", "utility", "utility", "edison", "edison"]);
        for (m, fx) in insert.effects.iter().enumerate().take(4) {
            assert_eq!(fx.parameters["looper_monitor"], ParamValue::Int(m as i64));
            assert_eq!(fx.parameters["looper_loop_only_dropped"], ParamValue::Bool(false));
        }
        assert_eq!(insert.effects[1].parameters["looper_kind"], ParamValue::Text("utility_muted".into()));
        assert_eq!(insert.effects[1].parameters["looper_gain"], ParamValue::Float(0.0));
        assert!(!insert.effects[0].parameters.contains_key("looper_gain"));
        // Reverse acts on the loop only: flagged dropped
        assert_eq!(insert.effects[4].parameters["looper_loop_only_dropped"], ParamValue::Bool(true));
        // the gate: without State there is no plan (the C++ rejects the device)
        let bare = text.replace("<State><Manual Value=\"0\"/></State>", "");
        let doc2 = parse(&bare);
        let mut song2 = MemoryProject::new();
        import_als_into(&doc2, &mut song2).unwrap();
        let fx2 = &song2.mixer_inserts.iter().find(|i| i.index == 1).unwrap().effects[0];
        assert!(fx2.parameters.keys().all(|k| !k.starts_with("looper_")), "gate leaked plan params");
    }

    // LiveDev190kkTests.inc livedev190kk_corpus_imports_onto_soundboard_with_its_modes (data parts).
    #[test]
    fn corpus_imports_onto_soundboard_with_its_modes() {
        use crate::als_devices::soundboard_tune_hz;
        let corpus = |ty: f64, opening: f64| {
            format!(
                r#"<Corpus><ResonanceType><Manual Value="{ty}"/></ResonanceType><ResonatorQuality><Manual Value="3"/></ResonatorQuality>
<Frequency><Manual Value="0.5"/></Frequency><Decay><Manual Value="0.5"/></Decay><FreqDamping><Manual Value="0"/></FreqDamping>
<AmpFreq><Manual Value="0"/></AmpFreq><Inharmonics><Manual Value="0"/></Inharmonics><Radius><Manual Value="0.5"/></Radius>
<TubeOpening><Manual Value="{opening}"/></TubeOpening><Ratio><Manual Value="0.5"/></Ratio><ExcitationX><Manual Value="0.5"/></ExcitationX>
<ListeningXL><Manual Value="0.3"/></ListeningXL><ListeningXR><Manual Value="0.3"/></ListeningXR><Detune><Manual Value="0"/></Detune>
<Drive><Manual Value="0"/></Drive><Bleed><Manual Value="0"/></Bleed><DryWet><Manual Value="1"/></DryWet>
<StereoWidth><Manual Value="1"/></StereoWidth><FilterMidFreq><Manual Value="1000"/></FilterMidFreq>
<FilterBandWidth><Manual Value="4"/></FilterBandWidth><FilterOn><Manual Value="false"/></FilterOn>
<LfoOnOff><Manual Value="false"/></LfoOnOff></Corpus>"#
            )
        };
        let devices = corpus(2.0, 1.0) + &corpus(5.0, 0.5);
        let text = format!(
            r#"<?xml version="1.0"?>
<Ableton MajorVersion="5"><LiveSet><MainTrack><DeviceChain><Mixer><Tempo><Manual Value="120"/></Tempo><TimeSignature><Manual Value="201"/></TimeSignature></Mixer></DeviceChain></MainTrack>
<Tracks><AudioTrack Id="1"><Name><UserName Value="FX"/></Name><DeviceChain><DeviceChain><Devices>{devices}</Devices></DeviceChain>
<Mixer><Volume><Manual Value="1"/></Volume><Pan><Manual Value="0"/></Pan></Mixer></DeviceChain></AudioTrack></Tracks></LiveSet></Ableton>"#
        );
        let doc = parse(&text);
        let mut song = MemoryProject::new();
        import_als_into(&doc, &mut song).unwrap();
        let insert = song.mixer_inserts.iter().find(|i| i.index == 1).expect("track insert");
        assert_eq!(insert.effects.len(), 2);
        assert!(insert.effects.iter().all(|e| e.kind == "soundboard"));
        let fx = &insert.effects[0];
        let get = |k: &str| fx.parameters[k].as_f64().expect(k);
        // type 2 is String; tune 0.5 reads back 261.7 Hz (0.25 -> 66.1)
        assert_eq!(fx.parameters["soundboard_kind"], ParamValue::Text("String".into()));
        assert!((get("soundboard_kind_value") - 2.0 / 6.0).abs() < 1e-7);
        assert!((soundboard_tune_hz(get("soundboard_tune") as f32) - 261.7).abs() < 0.1);
        assert!((soundboard_tune_hz(0.25) - 66.1).abs() < 0.1);
        assert!((get("soundboard_quality_value") - 1.0).abs() < 1e-12);
        assert_eq!(fx.parameters["soundboard_string_shapes_note"], ParamValue::Bool(true));
        assert_eq!(fx.parameters["soundboard_opening_note"], ParamValue::Bool(false));
        assert_eq!(fx.parameters["soundboard_damping_note"], ParamValue::Bool(false));
        assert_eq!(fx.parameters["soundboard_filter_on"], ParamValue::Bool(false));
        // the quality gate: a pipe/tube with Opening 50 % stays dropped (no plan parameters)
        let fx1 = &insert.effects[1];
        assert!(fx1.parameters.keys().all(|k| !k.starts_with("soundboard_")), "quality gate leaked plan params");
        // the C++ gate: without Decay there is no plan
        let bare = text.replace("<Decay><Manual Value=\"0.5\"/></Decay>", "");
        let doc2 = parse(&bare);
        let mut song2 = MemoryProject::new();
        import_als_into(&doc2, &mut song2).unwrap();
        let fx2 = &song2.mixer_inserts.iter().find(|i| i.index == 1).unwrap().effects[0];
        assert!(fx2.parameters.keys().all(|k| !k.starts_with("soundboard_")), "gate leaked plan params");
    }

    // Meld190koTests.inc meld190ko_meld_imports_onto_braid_with_its_values_matrix_and_automation (data parts).
    #[test]
    fn meld_imports_onto_braid_with_its_values_matrix_and_engines() {
        use crate::als_devices::{
            braid_eng, braid_engine_base, braid_matrix_index, braid_target_name, BRAID_DRIVE, BRAID_SOURCE_COUNT, BRAID_STATE_SIZE,
            BRAID_TARGET_COUNT, BRAID_TGT_PER_ENGINE, BRAID_VOLUME, BRAID_SRC_VELOCITY,
        };
        let values = [
            ("MeldVoice_EngineA_Oscillator_OscillatorType", 8.0),
            ("MeldVoice_EngineA_Oscillator_Macro1", 0.25),
            ("MeldVoice_EngineB_Filter_Frequency", 1234.5),
            ("MeldVoice_Drive", 0.4),
            ("Volume", 0.7),
            ("MeldVoice_EngineA_On", 1.0),
            ("MeldVoice_EngineB_On", 0.0),
        ];
        let mut device = String::from("<InstrumentMeld><UserName Value=\"Meld\"/>");
        for (id, (k, v)) in values.iter().enumerate() {
            device += &format!("<{k}><Manual Value=\"{v}\"/><AutomationTarget Id=\"{}\"/></{k}>", 7000 + id);
        }
        device += "<ModulationConnections>";
        for t in 0..BRAID_TARGET_COUNT {
            device += &format!("<ModulationConnectionsForMeld><TargetName Value=\"{}\"/>", braid_target_name(t));
            for s in 0..BRAID_SOURCE_COUNT {
                let amount = if t == BRAID_TGT_PER_ENGINE && s == BRAID_SRC_VELOCITY { 0.5 } else { 0.0 };
                device += &format!("<ModulationAmounts.{s} Value=\"{amount}\"/>");
            }
            device += "</ModulationConnectionsForMeld>";
        }
        device += "</ModulationConnections></InstrumentMeld>";
        let text = format!(
            r#"<?xml version="1.0"?>
<Ableton MajorVersion="5"><LiveSet><MainTrack><DeviceChain><Mixer><Tempo><Manual Value="120"/></Tempo><TimeSignature><Manual Value="201"/></TimeSignature></Mixer></DeviceChain></MainTrack>
<Tracks><MidiTrack Id="1"><Name><UserName Value="Meld"/></Name><DeviceChain><DeviceChain><Devices>{device}</Devices></DeviceChain>
<Mixer><Volume><Manual Value="1"/></Volume><Pan><Manual Value="0"/></Pan></Mixer></DeviceChain></MidiTrack></Tracks></LiveSet></Ableton>"#
        );
        let doc = parse(&text);
        let mut song = MemoryProject::new();
        import_als_into(&doc, &mut song).unwrap();
        let inst = &song.instruments[0];
        assert_eq!(inst.kind, "braid");
        let get = |k: &str| inst.parameters[k].as_f64().expect(k);
        // the whole state is kept, Meld's units copied as stored
        assert_eq!(inst.parameters.keys().filter(|k| k.starts_with("braid_state_")).count(), BRAID_STATE_SIZE);
        assert_eq!(get(&format!("braid_state_{}", braid_engine_base(0) + braid_eng::OSC_TYPE)), 8.0);
        assert!((get(&format!("braid_state_{}", braid_engine_base(0) + braid_eng::OSC_MACRO1)) - 0.25).abs() < 1e-7);
        assert!((get(&format!("braid_state_{}", braid_engine_base(1) + braid_eng::FILTER_FREQ)) - 1234.5).abs() < 1e-3);
        assert!((get(&format!("braid_state_{BRAID_DRIVE}")) - 0.4).abs() < 1e-7);
        assert!((get(&format!("braid_state_{BRAID_VOLUME}")) - 0.7).abs() < 1e-7);
        // members the element lacks keep Live's default Meld (A's volume -3 dB)
        assert!((get(&format!("braid_state_{}", braid_engine_base(0) + braid_eng::VOLUME)) + 3.0).abs() < 1e-7);
        // the set's matrix row is copied over the default
        let at = braid_matrix_index(BRAID_TGT_PER_ENGINE, BRAID_SRC_VELOCITY);
        assert!((get(&format!("braid_state_{at}")) - 0.5).abs() < 1e-7);
        assert_eq!(inst.parameters["braid_engine_a_on"], ParamValue::Bool(true));
        assert_eq!(inst.parameters["braid_engine_b_on"], ParamValue::Bool(false));
        // the set's matrix replaces the default one: its pitch-bend row is 0, so no range is carried
        assert!(!inst.parameters.contains_key("braid_pitch_range"));
        assert_eq!(inst.parameters["braid_row_mismatch_count"], ParamValue::Int(0));
    }

    // Meld190koTests.inc meld190ko_spectral_time_and_resonator_import_onto_timeprism_and_harmonia (Spectral Time half).
    #[test]
    fn spectral_time_imports_onto_timeprism() {
        let text = r#"<?xml version="1.0"?>
<Ableton MajorVersion="5"><LiveSet><MainTrack><DeviceChain><Mixer><Tempo><Manual Value="120"/></Tempo><TimeSignature><Manual Value="201"/></TimeSignature></Mixer></DeviceChain></MainTrack>
<Tracks><AudioTrack Id="1"><Name><UserName Value="FX"/></Name><DeviceChain><DeviceChain><Devices>
<Spectral>
 <Freezer_On><Manual Value="0"/></Freezer_On><Freezer_FreezeOn><Manual Value="0"/></Freezer_FreezeOn>
 <Freezer_MainMode><Manual Value="1"/></Freezer_MainMode><Freezer_RetriggerMode><Manual Value="1"/></Freezer_RetriggerMode>
 <Freezer_SyncIntervalUnits><Manual Value="0"/></Freezer_SyncIntervalUnits><Freezer_SyncIntervalBeats><Manual Value="6"/></Freezer_SyncIntervalBeats>
 <Freezer_SyncIntervalSeconds><Manual Value="0.5"/></Freezer_SyncIntervalSeconds><Freezer_FadeType><Manual Value="0"/></Freezer_FadeType>
 <Freezer_FadeIn><Manual Value="0.0056"/></Freezer_FadeIn><Freezer_CrossfadePercent><Manual Value="0"/></Freezer_CrossfadePercent>
 <Freezer_FadeOut><Manual Value="0.04"/></Freezer_FadeOut><Freezer_Sensitivity><Manual Value="0.5"/></Freezer_Sensitivity>
 <Delay_On><Manual Value="1"/></Delay_On><Delay_TimeSeconds><Manual Value="0.25"/></Delay_TimeSeconds>
 <Delay_TimeUnit><Manual Value="0"/></Delay_TimeUnit><Delay_TimeSixteenths><Manual Value="3"/></Delay_TimeSixteenths>
 <Delay_TimeDivisions><Manual Value="15"/></Delay_TimeDivisions><Delay_Feedback><Manual Value="0.6"/></Delay_Feedback>
 <Delay_Tilt><Manual Value="1.0"/></Delay_Tilt><Delay_Spray><Manual Value="0.1"/></Delay_Spray>
 <Delay_Mask><Manual Value="-0.5"/></Delay_Mask><Delay_StereoSpread><Manual Value="0.25"/></Delay_StereoSpread>
 <Delay_FrequencyShift><Manual Value="100"/></Delay_FrequencyShift><Delay_DryWet><Manual Value="1"/></Delay_DryWet>
 <InputSendGain><Manual Value="1"/></InputSendGain><Resolution><Manual Value="3"/></Resolution>
 <DryWet><Manual Value="1"/></DryWet><ProcessingOrder><Manual Value="0"/></ProcessingOrder>
</Spectral>
</Devices></DeviceChain><Mixer><Volume><Manual Value="1"/></Volume><Pan><Manual Value="0"/></Pan></Mixer></DeviceChain></AudioTrack></Tracks></LiveSet></Ableton>"#;
        let doc = parse(text);
        let mut song = MemoryProject::new();
        import_als_into(&doc, &mut song).unwrap();
        let fx = &song.mixer_inserts.iter().find(|i| i.index == 1).expect("track insert").effects[0];
        assert_eq!(fx.kind, "timeprism");
        let get = |k: &str| fx.parameters[k].as_f64().expect(k);
        // the values read back through Timeprism's forward laws
        assert!((0.01 * 300f64.powf(get("timeprism_time_value")) - 0.25).abs() < 1e-4);
        assert!((-2.0 + 4.0 * get("timeprism_tilt_value") - 1.0).abs() < 1e-5);
        assert!((0.4 * get("timeprism_spray_value") - 0.1).abs() < 1e-6);
        assert!((-1.0 + 2.0 * get("timeprism_mask_value") + 0.5).abs() < 1e-6);
        assert!((-400.0 + 800.0 * get("timeprism_shift_value") - 100.0).abs() < 1e-3);
        assert_eq!((get("timeprism_resolution_value") * 3.0).round() as i32, 3);
        assert!((get("timeprism_feedback") - 0.6).abs() < 1e-6);
        assert!((get("timeprism_delay_seconds") - 0.25).abs() < 1e-4);
        assert_eq!(fx.parameters["timeprism_spray_note"], ParamValue::Bool(true));
        assert_eq!(fx.parameters["timeprism_manual_freeze_note"], ParamValue::Bool(false));
        assert_eq!(fx.parameters["timeprism_onsets_note"], ParamValue::Bool(false));
        // the gate: without Delay_On there is no plan (the C++ rejects the device)
        let bare = text.replace("<Delay_On><Manual Value=\"1\"/></Delay_On>", "");
        let doc2 = parse(&bare);
        let mut song2 = MemoryProject::new();
        import_als_into(&doc2, &mut song2).unwrap();
        let fx2 = &song2.mixer_inserts.iter().find(|i| i.index == 1).unwrap().effects[0];
        assert!(fx2.parameters.keys().all(|k| !k.starts_with("timeprism_")), "gate leaked plan params");
    }

    // Meld190koTests.inc meld190ko_spectral_time_and_resonator_import_onto_timeprism_and_harmonia (Resonator half).
    #[test]
    fn spectral_resonator_imports_onto_harmonia() {
        use crate::als_devices::harmonia_unison_voices;
        let resonator = |decay: f64| {
            format!(
                r#"<Transmute>
<PartialFrequencies_FrequencyDialMode><Manual Value="1"/></PartialFrequencies_FrequencyDialMode>
<PartialFrequencies_FrequencyHz><Manual Value="300"/></PartialFrequencies_FrequencyHz>
<PartialFrequencies_FrequencyNote><Manual Value="57"/></PartialFrequencies_FrequencyNote>
<PartialFrequencies_Shift><Manual Value="7"/></PartialFrequencies_Shift>
<PartialFrequencies_PartialStretch><Manual Value="0.5"/></PartialFrequencies_PartialStretch>
<DecayDamping_DecayTime><Manual Value="{decay}"/></DecayDamping_DecayTime>
<DecayDamping_HighFreqDamp><Manual Value="0.3"/></DecayDamping_HighFreqDamp>
<DecayDamping_LowFreqDamp><Manual Value="0.2"/></DecayDamping_LowFreqDamp>
<Modulation_ModMode><Manual Value="2"/></Modulation_ModMode><Modulation_ModRate><Manual Value="0.1"/></Modulation_ModRate>
<Modulation_PitchModAmount><Manual Value="1"/></Modulation_PitchModAmount>
<Global_PitchMode><Manual Value="0"/></Global_PitchMode><Global_NumHarmonics><Manual Value="64"/></Global_NumHarmonics>
<Global_Unison><Manual Value="2"/></Global_Unison><Global_UnisonAmount><Manual Value="0.2"/></Global_UnisonAmount>
<Global_InputSend><Manual Value="-6"/></Global_InputSend><Global_DryWet><Manual Value="0.5"/></Global_DryWet>
</Transmute>"#
            )
        };
        let devices = resonator(2.0) + &resonator(15.0);
        let text = format!(
            r#"<?xml version="1.0"?>
<Ableton MajorVersion="5"><LiveSet><MainTrack><DeviceChain><Mixer><Tempo><Manual Value="120"/></Tempo><TimeSignature><Manual Value="201"/></TimeSignature></Mixer></DeviceChain></MainTrack>
<Tracks><AudioTrack Id="1"><Name><UserName Value="FX"/></Name><DeviceChain><DeviceChain><Devices>{devices}</Devices></DeviceChain>
<Mixer><Volume><Manual Value="1"/></Volume><Pan><Manual Value="0"/></Pan></Mixer></DeviceChain></AudioTrack></Tracks></LiveSet></Ableton>"#
        );
        let doc = parse(&text);
        let mut song = MemoryProject::new();
        import_als_into(&doc, &mut song).unwrap();
        let insert = song.mixer_inserts.iter().find(|i| i.index == 1).expect("track insert");
        assert_eq!(insert.effects.len(), 2);
        let fx = &insert.effects[0];
        assert_eq!(fx.kind, "harmonia");
        let get = |k: &str| fx.parameters[k].as_f64().expect(k);
        // Freq as a note (dial mode 1): MIDI 57 = 220 Hz, whatever the stored 300 Hz says
        assert_eq!(fx.parameters["harmonia_dial_note"], ParamValue::Bool(true));
        assert!((get("harmonia_frequency_hz") - 220.0).abs() < 0.05);
        assert!((-48.0 + 96.0 * get("harmonia_shift_value") - 7.0).abs() < 1e-4);
        assert!((1.0 + 255.0 * get("harmonia_harmonics_value") - 64.0).abs() < 0.5);
        assert_eq!(harmonia_unison_voices(get("harmonia_unison_value") as f32), 5);
        assert!((0.001 * 20000f64.powf(get("harmonia_decay_value")) - 2.0).abs() < 1e-3);
        assert!((-24.0 + 48.0 * get("harmonia_input_value") + 6.0).abs() < 1e-4);
        assert_eq!((get("harmonia_mod_mode_value") * 3.0).round() as i32, 2);
        assert!((-1.0 + 2.0 * get("harmonia_stretch_value") - 0.5).abs() < 1e-6);
        assert!((get("harmonia_hf_damp") - 0.3).abs() < 1e-6 && (get("harmonia_lf_damp") - 0.2).abs() < 1e-6);
        assert!((4.0 * get("harmonia_pitch_mod_value") - 1.0).abs() < 1e-6);
        assert!((get("harmonia_mix") - 0.5).abs() < 1e-6);
        // the quality gate: a 15 s decay stays dropped (no plan parameters)
        assert!(insert.effects[1].parameters.keys().all(|k| !k.starts_with("harmonia_")), "quality gate leaked plan params");
        // the C++ gate: without DecayTime there is no plan
        let bare = text.replace("<DecayDamping_DecayTime><Manual Value=\"2\"/></DecayDamping_DecayTime>", "");
        let doc2 = parse(&bare);
        let mut song2 = MemoryProject::new();
        import_als_into(&doc2, &mut song2).unwrap();
        let fx2 = &song2.mixer_inserts.iter().find(|i| i.index == 1).unwrap().effects[0];
        assert!(fx2.parameters.keys().all(|k| !k.starts_with("harmonia_")), "gate leaked plan params");
    }

    // AlsDevices190edTests.inc als190ed_eq_three_becomes_prism (data parts).
    #[test]
    fn eq_three_imports_onto_prism_multiband() {
        let eq3 = |lo: f64, mid: f64, hi: f64, on: (bool, bool, bool), flo: f64, fhi: f64, slope: f64| {
            format!(
                r#"<FilterEQ3><GainLo><Manual Value="{lo}"/></GainLo><GainMid><Manual Value="{mid}"/></GainMid><GainHi><Manual Value="{hi}"/></GainHi>
<FreqLo><Manual Value="{flo}"/></FreqLo><FreqHi><Manual Value="{fhi}"/></FreqHi>
<LowOn><Manual Value="{}"/></LowOn><MidOn><Manual Value="{}"/></MidOn><HighOn><Manual Value="{}"/></HighOn>
<Slope><Manual Value="{slope}"/></Slope></FilterEQ3>"#,
                on.0, on.1, on.2
            )
        };
        let devices = eq3(0.501187, 1.412538, 1.0, (true, true, true), 300.0, 3000.0, 1.0)
            + &eq3(1.0, 1.0, 0.000316227757, (false, true, true), 250.0, 2500.0, 0.0)
            + &eq3(1.0, 1.0, 1.0, (false, false, false), 250.0, 2500.0, 1.0)
            + &eq3(0.01, 1.0, 1.0, (true, true, true), 250.0, 2500.0, 1.0);
        let text = format!(
            r#"<?xml version="1.0"?>
<Ableton MajorVersion="5"><LiveSet><MainTrack><DeviceChain><Mixer><Tempo><Manual Value="120"/></Tempo><TimeSignature><Manual Value="201"/></TimeSignature></Mixer></DeviceChain></MainTrack>
<Tracks><AudioTrack Id="1"><Name><UserName Value="FX"/></Name><DeviceChain><DeviceChain><Devices>{devices}</Devices></DeviceChain>
<Mixer><Volume><Manual Value="1"/></Volume><Pan><Manual Value="0"/></Pan></Mixer></DeviceChain></AudioTrack></Tracks></LiveSet></Ableton>"#
        );
        let doc = parse(&text);
        let mut song = MemoryProject::new();
        import_als_into(&doc, &mut song).unwrap();
        let insert = song.mixer_inserts.iter().find(|i| i.index == 1).expect("track insert");
        assert_eq!(insert.effects.len(), 4);
        assert!(insert.effects.iter().all(|e| e.kind == "prism_multiband"));
        let fx = &insert.effects[0];
        let get = |k: &str| fx.parameters[k].as_f64().expect(k);
        // -6 dB low, +3 dB mid, 0 dB high, 48 dB/oct at 300 Hz / 3 kHz
        assert!((get("prism_lo_hz") - 300.0).abs() < 0.5 && (get("prism_hi_hz") - 3000.0).abs() < 3.0);
        assert_eq!(fx.parameters["prism_slope_db"], ParamValue::Int(48));
        assert!((get("prism_band0_level_db") + 6.0).abs() < 0.01);
        assert!((get("prism_band1_level_db") - 3.0).abs() < 0.01);
        assert!((get("prism_band2_level_db") - 0.0).abs() < 0.01);
        assert_eq!(fx.parameters["prism_alive"], ParamValue::Int(3));
        assert!(!fx.parameters.contains_key("prism_band0_solo"));
        assert_eq!(fx.parameters["prism_clamped"], ParamValue::Bool(false));
        // a kill switch: the sounding bands are soloed, the killed one is gone; -inf counts as killed
        let killed = &insert.effects[1];
        assert_eq!(killed.parameters["prism_slope_db"], ParamValue::Int(24));
        assert_eq!(killed.parameters["prism_band0_sounds"], ParamValue::Bool(false));
        assert_eq!(killed.parameters["prism_band1_sounds"], ParamValue::Bool(true));
        assert_eq!(killed.parameters["prism_band0_solo"], ParamValue::Float(0.0));
        assert_eq!(killed.parameters["prism_band1_solo"], ParamValue::Float(1.0));
        // every band off: Prism's lowest output
        let silent = &insert.effects[2];
        assert_eq!(silent.parameters["prism_alive"], ParamValue::Int(0));
        assert_eq!(silent.parameters["prism_output_value"], ParamValue::Float(0.0));
        // a band gain under -30 dB flags clamped
        assert_eq!(insert.effects[3].parameters["prism_clamped"], ParamValue::Bool(true));
        // the gate: without FreqLo there is no plan (the C++ rejects the device)
        let bare = text.replace("<FreqLo><Manual Value=\"300\"/></FreqLo>", "");
        let doc2 = parse(&bare);
        let mut song2 = MemoryProject::new();
        import_als_into(&doc2, &mut song2).unwrap();
        let fx2 = &song2.mixer_inserts.iter().find(|i| i.index == 1).unwrap().effects[0];
        assert!(fx2.parameters.keys().all(|k| !k.starts_with("prism_")), "gate leaked plan params");
    }
}
