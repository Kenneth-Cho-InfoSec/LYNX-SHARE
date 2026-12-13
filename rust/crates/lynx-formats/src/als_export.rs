//! Port of src/core/AlsExport.cpp: a project (`ProjectSource`) as an Ableton Live set (XML, gzip-stored like
//! Live's own files). The elements mirror what `AlsImport` reads: LiveSet/MainTrack, Tracks with their devices,
//! mixer, MIDI / audio clips, automation envelopes, locators and the loop brace.

use crate::als::{self, time_signature_code};
use crate::gzip;
use crate::model::{AutomationTarget, ClipKind, MarkerAction, ParamValue, ProjectSource, TrackKind};
use crate::xml::escape;

fn param_xml(name: &str, value: &ParamValue) -> String {
    let text = match value {
        ParamValue::Float(v) => v.to_string(),
        ParamValue::Int(v) => v.to_string(),
        ParamValue::Bool(v) => v.to_string(),
        ParamValue::Text(v) => v.clone(),
        ParamValue::Bytes(v) => als::hex_encode(v, usize::MAX),
    };
    format!("<Param Name=\"{}\"><Manual Value=\"{}\"/></Param>", escape(name), escape(&text))
}

fn sample_ref_xml(song: &dyn ProjectSource, sample: usize) -> String {
    let s = song.samples().get(sample);
    let path = s.and_then(|s| s.path.clone()).unwrap_or_default();
    let rate = s.map(|s| s.sample_rate).unwrap_or(0.0);
    format!(
        "<SampleRef><FileRef><Path Value=\"{}\"/><DefaultSampleRate Value=\"{}\"/></FileRef></SampleRef>",
        escape(&path),
        rate
    )
}

fn instrument_tag(kind: &str) -> &str {
    match kind {
        "sampler" => "OriginalSimpler",
        "drum_rack" => "DrumGroupDevice",
        "instrument_rack" => "InstrumentGroupDevice",
        "operator" => "Operator",
        "analog" => "UltraAnalog",
        "vector" => "InstrumentVector",
        "drift" => "Drift",
        "meld" => "InstrumentMeld",
        "impulse" => "InstrumentImpulse",
        _ => "",
    }
}

fn effect_tag(kind: &str) -> &str {
    match kind {
        "audio_effect_rack" => "AudioEffectGroupDevice",
        _ => "",
    }
}

/// The multisample zones as the `Player/MultiSampleMap` the importer reads (key/velocity ranges,
/// tuning, pan and the sample's sustain loop).
fn zones_xml(song: &dyn ProjectSource, inst: &crate::model::InstrumentInfo) -> String {
    if inst.zones.is_empty() {
        return String::new();
    }
    let mut out = String::from("<Player><MultiSampleMap><SampleParts>");
    for z in &inst.zones {
        let (loop_start, loop_end) = song
            .samples()
            .get(z.sample)
            .map(|s| (s.loop_start.unwrap_or(0), s.loop_end.unwrap_or(0)))
            .unwrap_or((0, 0));
        out.push_str(&format!(
            "<MultiSamplePart>{}<RootKey Value=\"{}\"/><KeyRange><Min Value=\"{}\"/><Max Value=\"{}\"/></KeyRange>\
             <VelocityRange><Min Value=\"{}\"/><Max Value=\"{}\"/></VelocityRange><Detune Value=\"{}\"/><Pan Value=\"{}\"/>\
             <SustainLoop><Mode Value=\"{}\"/><Start Value=\"{loop_start}\"/><End Value=\"{loop_end}\"/></SustainLoop></MultiSamplePart>",
            sample_ref_xml(song, z.sample),
            z.root_key,
            z.low_key,
            z.high_key,
            z.low_velocity,
            z.high_velocity,
            z.tune * 100.0,
            z.pan,
            if loop_end > loop_start { 1 } else { 0 }
        ));
    }
    out.push_str("</SampleParts></MultiSampleMap></Player>");
    out
}

/// The volume envelope in Live's millisecond ADSR shape (attack / decay / sustain / release), the
/// inverse of the importer's `envelope_points`.
fn envelope_xml(env: &crate::model::EnvelopeInfo, bpm: f64) -> String {
    let ms = |ticks: i32| ticks as f64 / als::PPQ as f64 * 60_000.0 / bpm.max(1.0);
    let at = |i: usize| env.points.get(i).map(|p| p.0).unwrap_or(0);
    let attack = at(1);
    let (decay, sustain, release) = if env.points.len() >= 4 {
        (at(2) - attack, env.points[2].1 as f64 / 64.0, at(3) - at(2))
    } else if env.points.len() == 3 {
        (at(2) - attack, env.points[2].1 as f64 / 64.0, 0)
    } else {
        (0, env.sustain as f64 / 64.0, 0)
    };
    format!(
        "<VolumeAndPan><Envelope><AttackTime><Manual Value=\"{}\"/></AttackTime><DecayTime><Manual Value=\"{}\"/></DecayTime>\
         <SustainLevel><Manual Value=\"{}\"/></SustainLevel><ReleaseTime><Manual Value=\"{}\"/></ReleaseTime></Envelope></VolumeAndPan>",
        ms(attack),
        ms(decay.max(0)),
        sustain.clamp(0.0, 1.0),
        ms(release.max(0))
    )
}

fn device_xml(
    song: &dyn ProjectSource,
    tag: &str,
    name: &str,
    params: &crate::model::Params,
    plugin: Option<&str>,
    sample: Option<usize>,
    extra: &str,
    enabled: Option<bool>,
) -> String {
    let mut out = format!("<{tag}><UserName Value=\"{}\"/>", escape(name));
    if let Some(on) = enabled {
        out.push_str(&format!("<On><Manual Value=\"{on}\"/></On>"));
    }
    for (k, v) in params {
        out.push_str(&param_xml(k, v));
    }
    if let Some(plugin) = plugin {
        out.push_str(&format!(
            "<PluginDesc><Vst3PluginInfo><Name Value=\"{}\"/></Vst3PluginInfo></PluginDesc>",
            escape(plugin)
        ));
    }
    if let Some(sample) = sample {
        out.push_str(&sample_ref_xml(song, sample));
    }
    out.push_str(extra);
    out.push_str(&format!("</{tag}>"));
    out
}

/// The inserts a track sends to, in insert order.
fn returns_of(song: &dyn ProjectSource) -> Vec<usize> {
    let mut returns: Vec<usize> = song
        .mixer_inserts()
        .iter()
        .flat_map(|m| m.routes.iter().map(|(t, _)| *t))
        .filter(|t| *t > 0)
        .collect();
    returns.sort_unstable();
    returns.dedup();
    returns
}

fn track_name_xml(name: &str) -> String {
    format!("<Name><UserName Value=\"{}\"/><EffectiveName Value=\"{}\"/></Name>", escape(name), escape(name))
}

/// The model's track kind, so Live's own tags do not have to guess it back.
fn track_kind_text(kind: TrackKind) -> &'static str {
    match kind {
        TrackKind::Generic => "generic",
        TrackKind::Instrument => "instrument",
        TrackKind::Sampler => "sampler",
        TrackKind::Drums => "drums",
        TrackKind::Audio => "audio",
        TrackKind::Group => "group",
    }
}

pub(crate) fn marker_action_text(action: &MarkerAction) -> String {
    match action {
        MarkerAction::Normal => "normal".into(),
        MarkerAction::TimeSignature => "timesig".into(),
        MarkerAction::Tempo(bpm) => format!("tempo:{bpm}"),
        MarkerAction::Loop => "loop".into(),
        MarkerAction::MarkerLoop => "marker_loop".into(),
        MarkerAction::MarkerSkip => "marker_skip".into(),
        MarkerAction::MarkerPause => "marker_pause".into(),
        MarkerAction::Start => "start".into(),
        MarkerAction::PatternLength => "pattern_length".into(),
        MarkerAction::BarOverride => "bar_override".into(),
        MarkerAction::PunchIn => "punch_in".into(),
        MarkerAction::PunchOut => "punch_out".into(),
        MarkerAction::LoopLength => "loop_length".into(),
        MarkerAction::KeyScale => "key_scale".into(),
    }
}

fn mixer_xml(song: &dyn ProjectSource, insert: usize, extra: &str, returns: &[usize], mixer_targets: &[(AutomationTarget, String)]) -> String {
    let m = song.mixer_inserts().iter().find(|m| m.index == insert);
    let volume = m.map(|m| m.volume).unwrap_or(1.0);
    let pan = m.map(|m| m.pan).unwrap_or(0.0);
    let muted = m.map(|m| m.muted).unwrap_or(false);
    let solo = m.map(|m| m.solo).unwrap_or(false);
    let volume_target = mixer_targets
        .iter()
        .find(|(t, _)| matches!(t, AutomationTarget::MixerVolume { insert: i } if *i == insert))
        .map(|(_, id)| format!("<AutomationTarget Id=\"{id}\"/>"))
        .unwrap_or_default();
    let pan_target = mixer_targets
        .iter()
        .find(|(t, _)| matches!(t, AutomationTarget::MixerPan { insert: i } if *i == insert))
        .map(|(_, id)| format!("<AutomationTarget Id=\"{id}\"/>"))
        .unwrap_or_default();
    // One send holder per return, in the returns' order: the importer numbers them that way.
    let sends: String = returns
        .iter()
        .map(|r| {
            let level = m.and_then(|m| m.routes.iter().find(|(t, _)| t == r)).map(|(_, l)| *l);
            format!(
                "<TrackSendHolder><Send><Manual Value=\"{}\"/></Send><EnabledByUser Value=\"{}\"/></TrackSendHolder>",
                level.unwrap_or(0.0),
                if level.is_some() { "true" } else { "false" }
            )
        })
        .collect();
    format!(
        "<Mixer LynxInvertPhase=\"{}\" LynxSwapChannels=\"{}\" LynxEffectsOn=\"{}\"><Volume><Manual Value=\"{volume}\"/>{volume_target}</Volume><Pan><Manual Value=\"{pan}\"/>{pan_target}</Pan>\
         <Speaker><Manual Value=\"{}\"/></Speaker><SoloSink Value=\"{}\"/><Sends>{sends}</Sends>{extra}</Mixer>",
        m.map(|m| m.invert_phase).unwrap_or(false),
        m.map(|m| m.swap_channels).unwrap_or(false),
        m.map(|m| m.effects_on).unwrap_or(false),
        if muted { "false" } else { "true" },
        if solo { "true" } else { "false" }
    )
}

fn automation_envelope_xml(i: usize, lane: &crate::model::AutomationLane) -> String {
    let mut out = format!(
        "<AutomationEnvelope LynxMuted=\"{}\"><EnvelopeTarget><PointeeId Value=\"auto_{i}\"/></EnvelopeTarget><LynxName Value=\"{}\"/><Automation><Events>",
        lane.muted,
        escape(&lane.name)
    );
    for (tick, value) in &lane.points {
        out.push_str(&format!("<FloatEvent Time=\"{}\" Value=\"{}\"/>", *tick as f64 / als::PPQ as f64, value));
    }
    out.push_str("</Events></Automation></AutomationEnvelope>");
    out
}

/// The model as an ALS XML document.
pub fn to_xml(song: &dyn ProjectSource) -> String {
    let info = song.info();
    let mut out = String::new();
    out.push_str("<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n");
    out.push_str("<Ableton MajorVersion=\"5\" MinorVersion=\"12\">\n<LiveSet>\n");
    out.push_str(&track_name_xml(&info.title));
    if !info.artist.is_empty() {
        out.push_str(&format!("<Creator Value=\"{}\"/>", escape(&info.artist)));
    }
    if !info.comments.is_empty() {
        out.push_str(&format!("<Description Value=\"{}\"/>", escape(&info.comments)));
    }
    out.push_str(&format!(
        "<LynxSongInfo Genre=\"{}\" Url=\"{}\" KeyRoot=\"{}\" KeyMinor=\"{}\"/>",
        escape(&info.genre),
        escape(&info.url),
        info.key_root,
        info.key_minor
    ));

    // Which track owns each channel (its mixer track's row).
    let track_of_channel = |channel: usize| -> usize {
        song.channels()
            .get(channel)
            .map(|c| (c.mixer_track.max(1) - 1) as usize)
            .unwrap_or(0)
    };
    // The inserts that are send destinations (Live's return tracks).
    let returns = returns_of(song);
    // Automation target ids, one per lane.
    let auto_id = |i: usize| format!("auto_{i}");
    // The extra parameter elements that carry an AutomationTarget for the envelope, attached to the
    // device (channel instrument or insert effect slot) the lane drives, with its parameter index.
    let mut channel_auto: std::collections::BTreeMap<usize, Vec<String>> = std::collections::BTreeMap::new();
    let mut effect_auto: std::collections::BTreeMap<(usize, usize), Vec<String>> = std::collections::BTreeMap::new();
    let mut loose_main: Vec<String> = Vec::new();
    // Mixer volume / pan targets ride on the Mixer's own Volume / Pan elements, not on a device parameter.
    let mut mixer_targets: Vec<(AutomationTarget, String)> = Vec::new();
    for (i, lane) in song.automations().iter().enumerate() {
        let param_index = match lane.target {
            AutomationTarget::ChannelParam { param, .. } | AutomationTarget::EffectParam { param, .. } => param,
            _ => 0,
        };
        let xml = format!(
            "<Param Name=\"automation_{i}\" LynxParamIndex=\"{param_index}\"><Manual Value=\"0\"/><AutomationTarget Id=\"{}\"/></Param>",
            auto_id(i)
        );
        match lane.target {
            AutomationTarget::MixerVolume { .. } | AutomationTarget::MixerPan { .. } => {
                mixer_targets.push((lane.target, auto_id(i)));
            }
            AutomationTarget::EffectParam { insert, slot, .. } => {
                effect_auto.entry((insert, slot as usize)).or_default().push(xml);
            }
            AutomationTarget::ChannelParam { channel, .. } => {
                channel_auto.entry(channel).or_default().push(xml);
            }
            AutomationTarget::Tempo => loose_main.push(xml),
        }
    }
    let effect_auto_xml = |insert: usize, slot: usize| -> String {
        effect_auto.get(&(insert, slot)).map(|v| v.concat()).unwrap_or_default()
    };

    // Main track: tempo, meter, master mixer and its effects.
    let main_mixer = format!(
        "<Tempo><Manual Value=\"{}\"/></Tempo><TimeSignature><Manual Value=\"{}\"/></TimeSignature>\
         <Volume><Manual Value=\"{}\"/></Volume><Pan><Manual Value=\"{}\"/></Pan>",
        info.bpm,
        time_signature_code(info.numerator, info.denominator),
        song.mixer_inserts().iter().find(|m| m.index == 0).map(|m| m.volume).unwrap_or(1.0),
        song.mixer_inserts().iter().find(|m| m.index == 0).map(|m| m.pan).unwrap_or(0.0),
    );
    let mut main_devices = String::new();
    if let Some(master) = song.mixer_inserts().iter().find(|m| m.index == 0) {
        for (slot, fx) in master.effects.iter().enumerate() {
            let tag = effect_tag(&fx.kind);
            if tag.is_empty() && fx.name.is_empty() {
                continue;
            }
            let tag = if tag.is_empty() { "PluginDevice" } else { tag };
            let extra = effect_auto_xml(0, slot);
            main_devices.push_str(&device_xml(song, tag, &fx.name, &fx.parameters, Some(&fx.name), None, &extra, Some(fx.enabled)));
        }
    }
    main_devices.push_str(&loose_main.concat());
    out.push_str(&format!(
        "<MainTrack><DeviceChain><DeviceChain><Devices>{main_devices}</Devices></DeviceChain>{}</DeviceChain></MainTrack>\n",
        mixer_xml(song, 0, &main_mixer, &returns_of(song), &mixer_targets)
    ));

    let insert_of_row = |row: usize| -> usize {
        song.channels()
            .iter()
            .find(|c| (c.mixer_track.max(1) - 1) as usize == row)
            .map(|c| c.mixer_track.max(1) as usize)
            .unwrap_or(row + 1)
    };
    let mut group_row_of_insert: std::collections::BTreeMap<usize, usize> = std::collections::BTreeMap::new();
    for (row, t) in song.tracks().iter().enumerate() {
        if t.kind == crate::model::TrackKind::Group {
            group_row_of_insert.insert(insert_of_row(row), row);
        }
    }

    out.push_str("<Tracks>\n");
    let track_count = song.tracks().len().max(1);
    for row in 0..track_count {
        let track = song.tracks().get(row);
        let name = track.map(|t| t.name.clone()).unwrap_or_else(|| format!("Track {}", row + 1));
        let is_audio = track.map(|t| t.audio).unwrap_or(false);
        let is_group = track.map(|t| t.kind == TrackKind::Group).unwrap_or(false);
        let tag = if is_group { "GroupTrack" } else if is_audio { "AudioTrack" } else { "MidiTrack" };
        let insert = insert_of_row(row);
        let track_kind = track.map(|t| t.kind).unwrap_or(TrackKind::Generic);
        let arrangement = track.map(|t| t.arrangement).unwrap_or(0);
        out.push_str(&format!(
            "<{tag} Id=\"{row}\" LynxInsert=\"{insert}\" LynxKind=\"{}\" LynxArrangement=\"{arrangement}\">\n",
            track_kind_text(track_kind)
        ));
        out.push_str(&track_name_xml(&name));
        let colour = track.map(|t| t.arrangement).unwrap_or(0);
        let _ = colour;
        if let Some(t) = track {
            if let Some(ch) = t_colour(song, insert) {
                out.push_str(&format!("<Color Value=\"{}\"/>", als::colour_index(ch)));
            }
        }
        // Every instrument on this row's channels, then its effects.
        let row_channels: Vec<(usize, &crate::model::ChannelInfo)> =
            song.channels().iter().enumerate().filter(|(_, c)| (c.mixer_track.max(1) - 1) as usize == row).collect();
        // Output routing: into a group track, nowhere, or the master.
        let output = song.mixer_inserts().iter().find(|m| m.index == insert).map(|m| m.output).unwrap_or(0);
        let group_row = if output > 0 { group_row_of_insert.get(&(output as usize)).copied() } else { None };
        if let Some(group_row) = group_row {
            out.push_str(&format!("<TrackGroupId Value=\"{group_row}\"/>"));
        }
        out.push_str("<DeviceChain>");
        if group_row.is_some() {
            out.push_str("<AudioOutputRouting><Target Value=\"AudioOut/GroupTrack\"/></AudioOutputRouting>");
        } else if output < 0 {
            out.push_str("<AudioOutputRouting><Target Value=\"AudioOut/None\"/></AudioOutputRouting>");
        } else {
            out.push_str("<AudioOutputRouting><Target Value=\"AudioOut/Main\"/></AudioOutputRouting>");
        }
        out.push_str("<DeviceChain><Devices>");
        for &(global, ch) in row_channels.iter() {
            if let Some(inst) = ch.instrument.and_then(|i| song.instruments().get(i)) {
                let tag = instrument_tag(&inst.kind);
                let plugin = inst.parameters.get("plugin_name").and_then(|v| match v {
                    ParamValue::Text(t) => Some(t.as_str()),
                    _ => None,
                });
                let use_zones = !inst.zones.is_empty() && (inst.zones.len() > 1 || tag == "OriginalSimpler" || tag == "DrumGroupDevice");
                let sample = if use_zones { None } else { inst.zones.first().map(|z| z.sample) };
                let mut extra = String::new();
                if use_zones {
                    extra.push_str(&zones_xml(song, inst));
                }
                if let Some(env) = &inst.volume_envelope {
                    extra.push_str(&envelope_xml(env, info.bpm));
                }
                if let Some(v) = channel_auto.get(&global) {
                    extra.push_str(&v.concat());
                }
                if tag.is_empty() {
                    out.push_str(&device_xml(song, "PluginDevice", &inst.name, &inst.parameters, plugin.or(Some(inst.name.as_str())), sample, &extra, None));
                } else {
                    out.push_str(&device_xml(song, tag, &inst.name, &inst.parameters, plugin, sample, &extra, None));
                }
            }
        }
        for (slot, fx) in song
            .mixer_inserts()
            .iter()
            .find(|m| m.index == insert)
            .map(|m| m.effects.iter().enumerate().collect::<Vec<_>>())
            .unwrap_or_default()
        {
            let tag = effect_tag(&fx.kind);
            let tag = if tag.is_empty() { "PluginDevice" } else { tag };
            let extra = effect_auto_xml(insert, slot);
            out.push_str(&device_xml(song, tag, &fx.name, &fx.parameters, Some(&fx.name), None, &extra, Some(fx.enabled)));
        }
        out.push_str("</Devices></DeviceChain>");
        out.push_str(&mixer_xml(song, insert, "", &returns_of(song), &mixer_targets));
        if is_group {
            // A group track has no arrangement sequencer of its own.
        } else if is_audio {
            out.push_str("<MainSequencer><Sample><ArrangerAutomation><Events>");
            for clip in song.clips().iter().filter(|c| c.track == row && c.kind == ClipKind::Audio) {
                out.push_str(&audio_clip_xml(song, clip));
            }
            out.push_str("</Events></ArrangerAutomation></Sample></MainSequencer>");
        } else {
            out.push_str("<MainSequencer><ClipTimeable><ArrangerAutomation><Events>");
            for clip in song.clips().iter().filter(|c| c.track == row && c.kind == ClipKind::Pattern) {
                out.push_str(&midi_clip_xml(song, clip));
            }
            out.push_str("</Events></ArrangerAutomation></ClipTimeable></MainSequencer>");
        }
        out.push_str("</DeviceChain>\n");

        // Automation envelopes of the lanes that target this row's channel.
        out.push_str("<AutomationEnvelopes><Envelopes>");
        for (i, lane) in song.automations().iter().enumerate() {
            // A return track's lanes belong on the ReturnTrack element, not on a song track.
            if let AutomationTarget::EffectParam { insert, .. }
            | AutomationTarget::MixerVolume { insert }
            | AutomationTarget::MixerPan { insert } = lane.target
            {
                if returns.contains(&insert) {
                    continue;
                }
            }
            let lane_row = match lane.target {
                AutomationTarget::ChannelParam { channel, .. } => track_of_channel(channel),
                AutomationTarget::EffectParam { insert, .. }
                | AutomationTarget::MixerVolume { insert }
                | AutomationTarget::MixerPan { insert } => insert
                    .saturating_sub(1)
                    .min(song.tracks().len().saturating_sub(1)),
                AutomationTarget::Tempo => 0,
            };
            if lane_row != row {
                continue;
            }
            out.push_str(&automation_envelope_xml(i, lane));
        }
        out.push_str("</Envelopes></AutomationEnvelopes>");
        out.push_str(&format!("</{tag}>\n"));
    }
    // Return tracks: their effects and level, so the sends above have a destination.
    for (k, r) in returns.iter().enumerate() {
        let name = song.mixer_inserts().iter().find(|m| m.index == *r).map(|m| m.name.clone()).unwrap_or_default();
        out.push_str(&format!("<ReturnTrack Id=\"return{k}\" LynxInsert=\"{r}\">"));
        out.push_str(&track_name_xml(&name));
        out.push_str("<DeviceChain><DeviceChain><Devices>");
        let effect_count = song.mixer_inserts().iter().find(|m| m.index == *r).map(|m| m.effects.len()).unwrap_or(0);
        if let Some(insert) = song.mixer_inserts().iter().find(|m| m.index == *r) {
            for (slot, fx) in insert.effects.iter().enumerate() {
                let tag = effect_tag(&fx.kind);
                let tag = if tag.is_empty() { "PluginDevice" } else { tag };
                let extra = effect_auto_xml(*r, slot);
                out.push_str(&device_xml(song, tag, &fx.name, &fx.parameters, Some(&fx.name), None, &extra, Some(fx.enabled)));
            }
        }
        // Lanes whose slot has no effect ride loose (the importer registers their target and skips them).
        for ((lr, slot), xml) in effect_auto.iter().filter(|((lr, slot), _)| *lr == *r && *slot >= effect_count) {
            let _ = (lr, slot);
            out.push_str(&xml.concat());
        }
        out.push_str("</Devices></DeviceChain>");
        out.push_str(&mixer_xml(song, *r, "", &[], &mixer_targets));
        out.push_str("</DeviceChain>");
        // The return's own automation envelopes.
        out.push_str("<AutomationEnvelopes><Envelopes>");
        for (i, lane) in song.automations().iter().enumerate() {
            let own = match lane.target {
                AutomationTarget::EffectParam { insert, .. }
                | AutomationTarget::MixerVolume { insert }
                | AutomationTarget::MixerPan { insert } => insert == *r,
                _ => false,
            };
            if !own {
                continue;
            }
            out.push_str(&automation_envelope_xml(i, lane));
        }
        out.push_str("</Envelopes></AutomationEnvelopes>");
        out.push_str("</ReturnTrack>\n");
    }
    out.push_str("</Tracks>\n");

    out.push_str("<Locators><Locators>");
    for m in song.markers() {
        out.push_str(&format!(
            "<Locator LynxAction=\"{}\" LynxNumerator=\"{}\" LynxDenominator=\"{}\" LynxArrangement=\"{}\"><Time Value=\"{}\"/><Name Value=\"{}\"/></Locator>",
            marker_action_text(&m.action),
            m.numerator,
            m.denominator,
            m.arrangement,
            m.tick as f64 / als::PPQ as f64,
            escape(&m.name)
        ));
    }
    out.push_str("</Locators></Locators>");
    let other_sections: Vec<_> = song.sections().iter().filter(|s| s.name != "Loop").collect();
    if !other_sections.is_empty() {
        out.push_str("<LynxSections>");
        for s in &other_sections {
            out.push_str(&format!(
                "<LynxSection Start=\"{}\" Length=\"{}\" Name=\"{}\"/>",
                s.start,
                s.length,
                escape(&s.name)
            ));
        }
        out.push_str("</LynxSections>");
    }
    if let Some(loop_section) = song.sections().iter().find(|s| s.name == "Loop") {
        out.push_str(&format!(
            "<Transport><LoopStart Value=\"{}\"/><LoopLength Value=\"{}\"/><LoopOn Value=\"true\"/></Transport>",
            loop_section.start as f64 / als::PPQ as f64,
            loop_section.length as f64 / als::PPQ as f64
        ));
    }
    out.push_str("\n</LiveSet>\n</Ableton>\n");
    out
}

fn t_colour(song: &dyn ProjectSource, insert: usize) -> Option<u32> {
    let m = song.mixer_inserts().iter().find(|m| m.index == insert)?;
    if m.colour == 0 {
        None
    } else {
        Some(m.colour)
    }
}

fn midi_clip_xml(song: &dyn ProjectSource, clip: &crate::model::ClipInfo) -> String {
    let Some(pattern) = clip.pattern.and_then(|p| song.patterns().get(p)) else { return String::new() };
    let start = clip.start as f64 / als::PPQ as f64;
    let end = (clip.start + clip.length) as f64 / als::PPQ as f64;
    let colour = pattern
        .colour
        .filter(|c| *c != 0)
        .map(|c| format!("<Color Value=\"{}\"/>", als::colour_index(c)))
        .unwrap_or_default();
    let mut out = format!(
        "<MidiClip><Name Value=\"{}\"/>{colour}<CurrentStart Value=\"{}\"/><CurrentEnd Value=\"{}\"/>{}<Loop><LoopStart Value=\"0\"/><LoopEnd Value=\"{}\"/><LoopOn Value=\"false\"/><OutMarker Value=\"{}\"/></Loop>\
         <Fades><FadeInLength Value=\"{}\"/><FadeOutLength Value=\"{}\"/></Fades>",
        escape(&pattern.name),
        start,
        end,
        clip_extras(clip),
        end - start,
        end - start,
        clip.fade_in as f64 / als::PPQ as f64,
        clip.fade_out as f64 / als::PPQ as f64
    );
    out.push_str("<Notes><KeyTracks>");
    for n in &pattern.notes {
        out.push_str(&format!(
            "<KeyTrack><MidiKey Value=\"{}\"/><Notes><MidiNoteEvent Time=\"{}\" Duration=\"{}\" Velocity=\"{}\" OffVelocity=\"{}\" IsEnabled=\"{}\" LynxChannel=\"{}\" LynxPan=\"{}\" LynxFinePitch=\"{}\" LynxSampleOffset=\"{}\" LynxModX=\"{}\" LynxModY=\"{}\" LynxGroup=\"{}\" LynxSlide=\"{}\" LynxPorta=\"{}\"/></Notes></KeyTrack>",
            n.key,
            n.start as f64 / als::PPQ as f64,
            n.length as f64 / als::PPQ as f64,
            (n.velocity * 127.0).round() as i32,
            (n.release * 127.0).round() as i32,
            if n.muted { "false" } else { "true" },
            n.channel,
            n.pan,
            n.fine_pitch,
            n.sample_offset,
            n.mod_x,
            n.mod_y,
            n.group,
            n.slide,
            n.porta
        ));
    }
    out.push_str("</KeyTracks></Notes></MidiClip>");
    out
}

fn audio_clip_xml(song: &dyn ProjectSource, clip: &crate::model::ClipInfo) -> String {
    let start = clip.start as f64 / als::PPQ as f64;
    let end = (clip.start + clip.length) as f64 / als::PPQ as f64;
    let sample = clip
        .channel
        .and_then(|c| song.channels().get(c))
        .and_then(|c| c.instrument)
        .and_then(|i| song.instruments().get(i))
        .and_then(|i| i.zones.first())
        .map(|z| z.sample);
    let sample = sample.map(|s| sample_ref_xml(song, s)).unwrap_or_default();
    format!(
        "<AudioClip><CurrentStart Value=\"{start}\"/><CurrentEnd Value=\"{end}\"/>{}<SampleVolume Value=\"{}\"/>\
         <Fades><FadeInLength Value=\"{}\"/><FadeOutLength Value=\"{}\"/></Fades>{sample}</AudioClip>",
        clip_extras(clip),
        clip.gain,
        clip.fade_in as f64 / als::PPQ as f64,
        clip.fade_out as f64 / als::PPQ as f64
    )
}

/// The clip fields Live's own elements have no place for, kept on one element so a round trip does not lose them.
fn clip_extras(clip: &crate::model::ClipInfo) -> String {
    format!(
        "<LynxClip Offset=\"{}\" OffsetFraction=\"{}\" Muted=\"{}\" Pitch=\"{}\" Stretch=\"{}\" Reversed=\"{}\" FadeInTension=\"{}\" FadeOutTension=\"{}\"/>",
        clip.offset, clip.offset_fraction, clip.muted, clip.pitch, clip.stretch, clip.reversed, clip.fade_in_tension, clip.fade_out_tension
    )
}

/// The model as a written ALS file (gzip-stored, like Live's own saves).
pub fn export_als(song: &dyn ProjectSource) -> Vec<u8> {
    gzip::compress_stored(to_xml(song).as_bytes())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::als_import::import_als;
    use crate::model::*;

    fn song() -> MemoryProject {
        let mut s = MemoryProject::new();
        s.set_info(SongInfo {
            title: "Set".into(),
            artist: "Artist".into(),
            comments: "Notes".into(),
            bpm: 126.0,
            numerator: 3,
            denominator: 4,
            ..Default::default()
        });
        let sample = s.add_sample(SampleInfo { name: "vox".into(), path: Some("/v.wav".into()), ..Default::default() });
        let inst = s.add_instrument(InstrumentInfo {
            name: "Bass".into(),
            kind: "operator".into(),
            zones: vec![ZoneInfo { sample, ..Default::default() }],
            parameters: [("Oscillator1_Frequency".to_string(), ParamValue::Float(0.5))].into(),
            ..Default::default()
        });
        let ch = s.add_channel(ChannelInfo { name: "Bass".into(), instrument: Some(inst), mixer_track: 1, kind: "instrument".into(), ..Default::default() });
        let pat = s.add_pattern(PatternInfo {
            name: "P".into(),
            notes: vec![
                NoteInfo { start: 0, length: 960, key: 36, velocity: 1.0, channel: ch, ..Default::default() },
                NoteInfo { start: 960, length: 480, key: 40, velocity: 0.5, channel: ch, ..Default::default() },
            ],
            ..Default::default()
        });
        let track = s.add_track(TrackInfo { name: "Bass".into(), ..Default::default() });
        s.add_clip(ClipInfo {
            kind: ClipKind::Pattern,
            track,
            pattern: Some(pat),
            length: 1920,
            offset: 120,
            offset_fraction: 0.25,
            muted: true,
            pitch: 2.0,
            stretch: 1.5,
            reversed: true,
            fade_in_tension: 0.3,
            fade_out_tension: -0.2,
            ..Default::default()
        });
        s.add_automation(AutomationLane {
            channel: ch,
            name: "Freq".into(),
            target: AutomationTarget::ChannelParam { channel: ch, param: 0 },
            points: vec![(0, 0.25), (1920, 0.75)],
            ..Default::default()
        });
        s.add_marker(MarkerInfo { tick: 3840, name: "End".into(), ..Default::default() });
        s.set_mixer_insert(MixerInsertInfo { index: 1, name: "Bass".into(), volume: 0.8, pan: 0.5, colour: als::live_colour(8), ..Default::default() });
        s
    }

    #[test]
    fn export_parse_import_round_trip() {
        let bytes = export_als(&song());
        let (back, _) = import_als(&bytes).expect("export parses");
        assert_eq!(back.info.title, "Set");
        assert_eq!(back.info.artist, "Artist");
        assert_eq!(back.info.comments, "Notes");
        assert_eq!(back.info.bpm, 126.0);
        assert_eq!(back.info.numerator, 3);
        assert_eq!(back.info.denominator, 4);
        assert!(back.channels.len() >= 1);
        assert_eq!(back.instruments[0].kind, "operator");
        assert_eq!(back.instruments[0].parameters["Oscillator1_Frequency"], ParamValue::Float(0.5));
        assert_eq!(back.patterns[0].notes.len(), 2);
        assert_eq!(back.patterns[0].notes[1].start, 960);
        assert!(back.clips.iter().any(|c| c.kind == ClipKind::Pattern));
        // The clip fields Live has no element for survive on LynxClip.
        let clip = back.clips.iter().find(|c| c.kind == ClipKind::Pattern).unwrap();
        assert_eq!(clip.offset, 120);
        assert!((clip.offset_fraction - 0.25).abs() < 1e-6);
        assert!(clip.muted);
        assert!((clip.pitch - 2.0).abs() < 1e-6);
        assert!((clip.stretch - 1.5).abs() < 1e-6);
        assert!(clip.reversed);
        assert!((clip.fade_in_tension - 0.3).abs() < 1e-6);
        assert!((clip.fade_out_tension + 0.2).abs() < 1e-6);
        assert_eq!(back.automations[0].points, vec![(0, 0.25), (1920, 0.75)]);
        assert_eq!(back.markers[0].name, "End");
        assert_eq!(back.mixer_inserts.iter().find(|m| m.index == 1).unwrap().volume, 0.8);
    }

    #[test]
    fn track_kind_arrangement_marker_and_insert_gaps_round_trip() {
        let mut s = MemoryProject::new();
        s.add_track(TrackInfo { name: "D".into(), kind: TrackKind::Drums, arrangement: 2, ..Default::default() });
        s.set_mixer_insert(MixerInsertInfo { index: 1, name: "D".into(), routes: vec![(5, 0.4)], ..Default::default() });
        s.set_mixer_insert(MixerInsertInfo { index: 5, name: "FX".into(), ..Default::default() });
        s.add_marker(MarkerInfo {
            tick: 480,
            name: "M".into(),
            action: MarkerAction::TimeSignature,
            numerator: 7,
            denominator: 8,
            arrangement: 1,
        });
        let back = import_als(&export_als(&s)).unwrap().0;
        assert_eq!(back.tracks[0].kind, TrackKind::Drums);
        assert_eq!(back.tracks[0].arrangement, 2);
        assert_eq!(back.markers[0].action, MarkerAction::TimeSignature);
        assert_eq!((back.markers[0].numerator, back.markers[0].denominator), (7, 8));
        assert_eq!(back.markers[0].arrangement, 1);
        assert!(back.mixer_inserts.iter().any(|m| m.index == 5), "the return keeps insert 5");
        assert_eq!(back.mixer_inserts.iter().find(|m| m.index == 1).unwrap().routes, vec![(5, 0.4)]);
    }

    #[test]
    fn several_channels_on_one_track_round_trip() {
        let mut s = MemoryProject::new();
        s.add_track(TrackInfo { name: "Kit".into(), kind: TrackKind::Instrument, ..Default::default() });
        let kick = s.add_instrument(InstrumentInfo { name: "Kick".into(), kind: "sampler".into(), ..Default::default() });
        let snare = s.add_instrument(InstrumentInfo { name: "Snare".into(), kind: "sampler".into(), ..Default::default() });
        s.add_channel(ChannelInfo { name: "Kick".into(), instrument: Some(kick), mixer_track: 1, ..Default::default() });
        s.add_channel(ChannelInfo { name: "Snare".into(), instrument: Some(snare), mixer_track: 1, ..Default::default() });
        s.set_mixer_insert(MixerInsertInfo { index: 1, name: "Kit".into(), ..Default::default() });
        let back = import_als(&export_als(&s)).unwrap().0;
        assert_eq!(back.tracks.len(), 1);
        assert_eq!(back.channels.len(), 2, "both channels of the track survive");
        assert_eq!(back.instruments.len(), 2);
    }

    #[test]
    fn return_track_automation_round_trips() {
        let mut s = MemoryProject::new();
        s.add_track(TrackInfo { name: "T".into(), ..Default::default() });
        s.set_mixer_insert(MixerInsertInfo { index: 1, name: "T".into(), routes: vec![(2, 0.5)], ..Default::default() });
        s.set_mixer_insert(MixerInsertInfo { index: 2, name: "Reverb".into(), ..Default::default() });
        s.add_automation(AutomationLane {
            channel: 0,
            name: "Reverb Vol".into(),
            target: AutomationTarget::MixerVolume { insert: 2 },
            points: vec![(0, 0.2), (960, 0.9)],
            ..Default::default()
        });
        let back = import_als(&export_als(&s)).unwrap().0;
        let lane = back
            .automations
            .iter()
            .find(|a| matches!(a.target, AutomationTarget::MixerVolume { insert: 2 }))
            .expect("return lane");
        assert_eq!(lane.points, vec![(0, 0.2), (960, 0.9)]);
    }

    #[test]
    fn mixer_automation_round_trips() {
        let mut s = MemoryProject::new();
        s.add_track(TrackInfo { name: "T".into(), ..Default::default() });
        s.set_mixer_insert(MixerInsertInfo { index: 1, name: "T".into(), ..Default::default() });
        s.add_automation(AutomationLane {
            channel: 0,
            name: "Vol".into(),
            target: AutomationTarget::MixerVolume { insert: 1 },
            points: vec![(0, 0.25), (960, 0.75)],
            ..Default::default()
        });
        s.add_automation(AutomationLane {
            channel: 0,
            name: "Pan".into(),
            target: AutomationTarget::MixerPan { insert: 1 },
            points: vec![(0, -0.5), (960, 0.5)],
            ..Default::default()
        });
        let back = import_als(&export_als(&s)).unwrap().0;
        let vol = back
            .automations
            .iter()
            .find(|a| matches!(a.target, AutomationTarget::MixerVolume { insert: 1 }))
            .expect("volume lane");
        assert_eq!(vol.points, vec![(0, 0.25), (960, 0.75)]);
        let pan = back
            .automations
            .iter()
            .find(|a| matches!(a.target, AutomationTarget::MixerPan { insert: 1 }))
            .expect("pan lane");
        assert_eq!(pan.points, vec![(0, -0.5), (960, 0.5)]);
    }

    #[test]
    fn group_output_routing_round_trips() {
        let mut s = MemoryProject::new();
        s.add_track(TrackInfo { name: "Bus".into(), kind: TrackKind::Group, ..Default::default() });
        s.add_track(TrackInfo { name: "Lead".into(), kind: TrackKind::Instrument, ..Default::default() });
        s.set_mixer_insert(MixerInsertInfo { index: 1, name: "Bus".into(), ..Default::default() });
        s.set_mixer_insert(MixerInsertInfo { index: 2, name: "Lead".into(), output: 1, ..Default::default() });

        let bytes = export_als(&s);
        // The XML names the group and the member's routing into it.
        let xml = String::from_utf8_lossy(&als::decode(&bytes).unwrap()).to_string();
        assert!(xml.contains("<GroupTrack"), "{xml}");
        assert!(xml.contains("<TrackGroupId Value=\"0\"/>"), "{xml}");
        assert!(xml.contains("AudioOut/GroupTrack"), "{xml}");

        let (back, _) = import_als(&bytes).unwrap();
        assert_eq!(back.tracks[0].kind, TrackKind::Group);
        assert_eq!(back.tracks[1].kind, TrackKind::Instrument);
        assert_eq!(back.mixer_inserts.iter().find(|m| m.index == 2).unwrap().output, 1);
        assert_eq!(back.mixer_inserts.iter().find(|m| m.index == 1).unwrap().output, 0);
    }
}
