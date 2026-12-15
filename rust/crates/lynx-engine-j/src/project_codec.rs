//! Native project document codec (exact): port of the core of `ProjectFile.cpp` via `lynx-app`'s
//! `project_file.rs`, adapted to this crate's `Json` and extended with the fields the remote
//! exact-document suite needs (entity uids, full note/clip trailers, arrangement clips).
//!
//! Ordinary-save rounding is not offered here: remote snapshots are always exact.

use lynx_core::adr::{AdrCue, AdrSession, AdrTake, Status as AdrStatus};
use lynx_core::song::automation::{Automation, AutomationLink, AutomationLfo, AutomationPoint, AutomationTarget, AutomationTargetKind, PatternEvents};
use lynx_core::song::channel::{AraDocumentArchive, ChannelDef, InstrumentKind, PluginRef, SamplerSettings, SampleZone, SynthSettings};
use lynx_core::song::clip::{Clip, ClipKind};
use lynx_core::song::links::{
    AutomationLane, ModKind, ModRoute, ModShape, Modulator, PlaylistTrackMode, Press, Motion, Sync, TrackPerformance,
};
use lynx_core::song::marker::Marker;
use lynx_core::song::mixer::{EffectBranch, EffectLink, EffectSlot, MAX_EFFECT_PARAMS, MixerTrack, PatchNode, PatcherDoc};
use lynx_core::song::note::Note;
use lynx_core::song::pattern::Pattern;
use lynx_core::song::playlist::{PlaylistTrack, TrackVersion};
use lynx_core::song::project::{
    Arrangement, ClipFollow, ClipGrid, ClipGridScene, ClipGridSlot, FollowKind, Groove, GrooveBase, GroovePoint,
    GroovePool, LaunchMode, LaunchQuant, OutputMode, PlayMode, SessionCue, SessionInfo, SessionMixerView,
    SessionParticipant, SongChord, SongSection, TrackerGroup, TrackerSettings,
};
use lynx_core::song::song::{InitialValue, Song};
use lynx_core::song::values::{
    ChannelLfo, LFO_TARGETS, ModEnvelope, PatchParam, PatchWire, PatchWireKind, PatchZone, SurfaceControl,
    SurfaceControlKind, SynthOscillator, WarpPoint, Waveform,
};
use lynx_core::song::video::{VideoClip, VideoSettings, VideoTrack};
use lynx_core::videotime::{rate_from_id, rate_id};
use lynx_core_e::plugin_substitutes::{foreign_from_text, foreign_to_text};
use crate::json::Json;

use crate::effect_kinds;

pub(crate) trait LooseJson {
    fn loose_f64(&self) -> f64;
    fn loose_str(&self) -> &str;
    fn loose_bool(&self) -> bool;
}

impl LooseJson for Json {
    fn loose_f64(&self) -> f64 {
        match self {
            Json::Number(n) => *n,
            Json::Bool(b) => if *b { 1.0 } else { 0.0 },
            Json::String(s) => s.trim().parse().unwrap_or(0.0),
            _ => 0.0,
        }
    }
    fn loose_str(&self) -> &str {
        match self { Json::String(s) => s, _ => "" }
    }
    fn loose_bool(&self) -> bool {
        match self {
            Json::Bool(b) => *b,
            Json::Number(n) => *n != 0.0,
            Json::String(s) => !s.is_empty(),
            _ => false,
        }
    }
}

pub const EXTENSION: &str = ".lynx";
pub const CURRENT_VERSION: i64 = 1;
pub const SAVED_BY: &str = env!("CARGO_PKG_VERSION");

// --- small JSON helpers ---------------------------------------------------------------------------

fn obj<K: Into<String>>(members: Vec<(K, Json)>) -> Json {
    Json::Object(members.into_iter().map(|(k, v)| (k.into(), v)).collect())
}

fn arr(items: Vec<Json>) -> Json {
    Json::Array(items)
}

fn text(value: &str) -> Json {
    Json::String(value.to_owned())
}

fn number(value: f64) -> Json {
    Json::Number(value)
}



fn integer(value: i64) -> Json {
    Json::Number(value as f64)
}

fn flag(value: bool) -> Json {
    Json::Bool(value)
}

fn get<'a>(v: &'a Json, key: &str) -> Option<&'a Json> {
    v.get(key)
}

fn as_f64(v: Option<&Json>, default: f64) -> f64 {
    v.and_then(Json::as_f64).unwrap_or(default)
}

fn as_i64(v: Option<&Json>, default: i64) -> i64 {
    v.and_then(Json::as_f64).map(|x| x as i64).unwrap_or(default)
}

fn as_bool(v: Option<&Json>, default: bool) -> bool {
    v.and_then(Json::as_bool).unwrap_or(default)
}

// A uid as the C++ `uidFrom`: a hex string, or a number for older documents.
fn uid_from_json(v: Option<&Json>) -> u64 {
    match v {
        Some(Json::String(s)) => lynx_core::song::session_ids::from_hex(s),
        Some(j) => j.as_f64().unwrap_or(0.0).max(0.0) as u64,
        None => 0,
    }
}

fn as_str(v: Option<&Json>) -> String {
    v.and_then(Json::as_str).unwrap_or("").to_owned()
}

fn list(v: Option<&Json>) -> &[Json] {
    match v {
        Some(Json::Array(items)) => items,
        _ => &[],
    }
}

fn clamp(value: f64, lo: f64, hi: f64) -> f64 {
    value.max(lo).min(hi)
}

fn json_text(value: &Json) -> String {
    let mut out = String::new();
    write_json(value, &mut out);
    out
}

fn write_json(value: &Json, out: &mut String) {
    match value {
        Json::Null => out.push_str("null"),
        Json::Bool(b) => out.push_str(if *b { "true" } else { "false" }),
        Json::Number(n) => {
            if n.is_finite() && n.fract() == 0.0 && n.abs() < 1e15 {
                out.push_str(&format!("{}", *n as i64));
            } else {
                out.push_str(&format!("{n}"));
            }
        }
        Json::String(s) => quote(s, out),
        Json::Array(items) => {
            out.push('[');
            for (i, item) in items.iter().enumerate() {
                if i > 0 {
                    out.push(',');
                }
                write_json(item, out);
            }
            out.push(']');
        }
        Json::Object(members) => {
            out.push('{');
            for (i, (key, item)) in members.iter().enumerate() {
                if i > 0 {
                    out.push(',');
                }
                quote(key, out);
                out.push(':');
                write_json(item, out);
            }
            out.push('}');
        }
    }
}

fn quote(s: &str, out: &mut String) {
    out.push('"');
    for c in s.chars() {
        match c {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            c if (c as u32) < 0x20 => out.push_str(&format!("\\u{:04x}", c as u32)),
            c => out.push(c),
        }
    }
    out.push('"');
}

// --- base64 (JUCE's Base64 for plugin states) ------------------------------------------------------

const B64: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";

fn base64_encode(data: &[u8]) -> String {
    let mut out = String::new();
    for chunk in data.chunks(3) {
        let b = [chunk[0], *chunk.get(1).unwrap_or(&0), *chunk.get(2).unwrap_or(&0)];
        let n = ((b[0] as u32) << 16) | ((b[1] as u32) << 8) | b[2] as u32;
        out.push(B64[(n >> 18) as usize & 63] as char);
        out.push(B64[(n >> 12) as usize & 63] as char);
        out.push(if chunk.len() > 1 { B64[(n >> 6) as usize & 63] as char } else { '=' });
        out.push(if chunk.len() > 2 { B64[n as usize & 63] as char } else { '=' });
    }
    out
}

fn base64_decode(text: &str) -> Option<Vec<u8>> {
    let mut out = Vec::new();
    let mut acc = 0u32;
    let mut bits = 0;
    for c in text.bytes() {
        if c == b'=' || c.is_ascii_whitespace() {
            continue;
        }
        let v = B64.iter().position(|&x| x == c)? as u32;
        acc = (acc << 6) | v;
        bits += 6;
        if bits >= 8 {
            bits -= 8;
            out.push((acc >> bits) as u8);
        }
    }
    Some(out)
}

// --- instruments ------------------------------------------------------------------------------------

const INSTRUMENTS: &[(InstrumentKind, &str)] = &[
    (InstrumentKind::Kick, "kick"),
    (InstrumentKind::Snare, "snare"),
    (InstrumentKind::Hat, "hat"),
    (InstrumentKind::Clap, "clap"),
    (InstrumentKind::Synth, "synth"),
    (InstrumentKind::Sampler, "sampler"),
    (InstrumentKind::AudioClip, "audioClip"),
    (InstrumentKind::Plugin, "plugin"),
    (InstrumentKind::Controller, "controller"),
    (InstrumentKind::Sakura, "sakura"),
    (InstrumentKind::Drumpad, "drumpad"),
    (InstrumentKind::Boobass, "boobass"),
    (InstrumentKind::Drumsynth, "drumsynth"),
    (InstrumentKind::Harmless, "harmless"),
    (InstrumentKind::Sytrus, "sytrus"),
    (InstrumentKind::Harmor, "harmor"),
    (InstrumentKind::Gms, "gms"),
    (InstrumentKind::Morphine, "morphine"),
    (InstrumentKind::Ogun, "ogun"),
    (InstrumentKind::Minisynth, "minisynth"),
    (InstrumentKind::Dx10, "dx10"),
    (InstrumentKind::Kepler, "kepler"),
    (InstrumentKind::Poizone, "poizone"),
    (InstrumentKind::Fruitkick, "fruitkick"),
    (InstrumentKind::Bassdrum, "bassdrum"),
    (InstrumentKind::Toxic, "toxic"),
    (InstrumentKind::Threeosc, "threeosc"),
    (InstrumentKind::Autogun, "autogun"),
    (InstrumentKind::Transistorbass, "transistorbass"),
    (InstrumentKind::Simsynth, "simsynth"),
    (InstrumentKind::Wasp, "wasp"),
    (InstrumentKind::Plucked, "plucked"),
    (InstrumentKind::Beepmap, "beepmap"),
    (InstrumentKind::Sawer, "sawer"),
    (InstrumentKind::Flkeys, "flkeys"),
    (InstrumentKind::Granulizer, "granulizer"),
    (InstrumentKind::Drumaxx, "drumaxx"),
    (InstrumentKind::Slayer, "slayer"),
    (InstrumentKind::Fruitydance, "fruitydance"),
    (InstrumentKind::Directwave, "directwave"),
    (InstrumentKind::MidiOut, "midiOut"),
    (InstrumentKind::Patcher, "patcher"),
    (InstrumentKind::Soundfont, "soundfont"),
    (InstrumentKind::Layer, "layer"),
    (InstrumentKind::Dashboard, "dashboard"),
    (InstrumentKind::Voltage, "voltage"),
    (InstrumentKind::Vfx, "vfx"),
    (InstrumentKind::Videoplayer, "videoplayer"),
    (InstrumentKind::KeplerExo, "keplerExo"),
    (InstrumentKind::Wavetraveller, "wavetraveller"),
    (InstrumentKind::Fruityslicer, "fruityslicer"),
    (InstrumentKind::Slicex, "slicex"),
    (InstrumentKind::Fpc, "fpc"),
    (InstrumentKind::PocketSuperSaw, "pocketSuperSaw"),
    (InstrumentKind::Tetra, "tetra"),
    (InstrumentKind::Helix, "helix"),
    (InstrumentKind::Braid, "braid"),
    (InstrumentKind::LynxModel, "lynxModel"),
];

pub fn instrument_id(kind: InstrumentKind) -> &'static str {
    INSTRUMENTS.iter().find(|(k, _)| *k == kind).map(|(_, id)| *id).unwrap_or("synth")
}

pub fn instrument_from_id(id: &str) -> InstrumentKind {
    INSTRUMENTS.iter().find(|(_, name)| *name == id).map(|(k, _)| *k).unwrap_or(InstrumentKind::Synth)
}

// --- plugin references ------------------------------------------------------------------------------

fn plugin_to_json(p: &PluginRef) -> Json {
    let mut o = vec![("id", text(&p.id)), ("name", text(&p.name)), ("state", text(&p.state.str()))];
    if p.foreign.format != lynx_core::song::channel::ForeignPluginFormat::None {
        o.push(("foreign", text(&foreign_to_text(&p.foreign))));
    }
    if p.fixed_buffers {
        o.push(("fixedBuffers", flag(true)));
    }
    if !p.threaded {
        o.push(("threaded", flag(false)));
    }
    if p.midi_in_port >= 0 {
        o.push(("midiInPort", integer(p.midi_in_port as i64)));
    }
    if p.midi_out_port >= 0 {
        o.push(("midiOutPort", integer(p.midi_out_port as i64)));
    }
    if p.bend_range != 12 {
        o.push(("bendRange", integer(p.bend_range as i64)));
    }
    if p.mpe {
        o.push(("mpe", flag(true)));
    }
    for (key, source) in [("outputs", &p.outputs), ("inputs", &p.inputs)] {
        let mut routes = source.clone();
        while routes.last() == Some(&lynx_core::song::values::PluginOutputRoute::default()) {
            routes.pop();
        }
        if routes.is_empty() {
            continue;
        }
        o.push((
            key,
            arr(routes
                .iter()
                .map(|r| arr(vec![integer(r.offset as i64), integer(r.active as i64)]))
                .collect()),
        ));
    }
    if !p.values.is_empty() {
        let mut values = Vec::new();
        for (index, value) in &p.values {
            values.push(integer(*index as i64));
            values.push(number(*value as f64));
        }
        o.push(("values", arr(values)));
    }
    if p.velocity_mode != 0 {
        o.push(("velocityMode", integer(p.velocity_mode as i64)));
        o.push(("fixedVelocity", integer(p.fixed_velocity as i64)));
    }
    obj(o)
}

fn plugin_from_json(v: &Json) -> PluginRef {
    let mut p = PluginRef::default();
    p.id = as_str(get(v, "id"));
    p.name = as_str(get(v, "name"));
    p.state = lynx_core::cowvector::CowString::from(as_str(get(v, "state")));
    if let Some(foreign) = get(v, "foreign") {
        p.foreign = foreign_from_text(&as_str(Some(foreign))).unwrap_or_default();
    }
    p.fixed_buffers = as_bool(get(v, "fixedBuffers"), false);
    p.threaded = as_bool(get(v, "threaded"), true);
    p.midi_in_port = as_i64(get(v, "midiInPort"), -1).clamp(-1, 255) as i32;
    p.midi_out_port = as_i64(get(v, "midiOutPort"), -1).clamp(-1, 255) as i32;
    p.bend_range = as_i64(get(v, "bendRange"), 12).clamp(1, 48) as i32;
    p.mpe = as_bool(get(v, "mpe"), false);
    for (key, target) in [("outputs", &mut p.outputs), ("inputs", &mut p.inputs)] {
        for r in list(get(v, key)) {
            if target.len() >= 256 {
                break;
            }
            let Json::Array(a) = r else { continue };
            target.push(lynx_core::song::values::PluginOutputRoute {
                offset: a.first().map(|x| x.loose_f64() as i32).unwrap_or(0).clamp(-999, 999),
                active: a.get(1).map(|x| x.loose_f64() as i8).unwrap_or(-1).clamp(-1, 1),
            });
        }
    }
    if let Some(Json::Array(values)) = get(v, "values") {
        for pair in values.chunks(2) {
            if pair.len() == 2 && p.values.len() < 65536 {
                p.values.push((pair[0].loose_f64() as i32, pair[1].loose_f64() as f32));
            }
        }
    }
    p.velocity_mode =
        lynx_core::preferences::clamp_plugin_velocity_mode(as_i64(get(v, "velocityMode"), 0) as i32);
    p.fixed_velocity = lynx_core::preferences::clamp_fixed_velocity(
        as_i64(get(v, "fixedVelocity"), lynx_core::preferences::DEFAULT_FIXED_VELOCITY as i64) as i32,
    );
    p
}

// --- channels: sampler, synth, envelopes and LFOs -------------------------------------------------

fn envelope_to_json(e: &ModEnvelope) -> Json {
    let mut values = vec![
        number(e.amount as f64),
        number(e.attack as f64),
        number(e.hold as f64),
        number(e.decay as f64),
        number(e.sustain as f64),
        number(e.release as f64),
    ];
    if e.shape != 0 {
        values.push(integer(e.shape as i64));
    }
    arr(values)
}

fn envelope_from_json(v: Option<&Json>, limit: f32) -> ModEnvelope {
    let Some(Json::Array(items)) = v else { return ModEnvelope::default() };
    if items.len() < 6 {
        return ModEnvelope::default();
    }
    let shape = if items.len() >= 7 { clamp(as_i64(Some(&items[6]), 0) as f64, 0.0, 1.0) as i32 } else { 0 };
    let time = |i: usize| clamp(as_f64(items.get(i), 0.0), 0.0, if shape == 1 { 50.0 } else { 20.0 }) as f32;
    ModEnvelope {
        amount: clamp(as_f64(Some(&items[0]), 0.0), -limit as f64, limit as f64) as f32,
        attack: time(1),
        hold: time(2),
        decay: time(3),
        sustain: clamp(as_f64(Some(&items[4]), 0.0), 0.0, 1.0) as f32,
        release: time(5),
        shape,
    }
}

fn lfos_to_json(lfo: &[ChannelLfo; LFO_TARGETS]) -> Json {
    let mut out = Vec::new();
    for (i, l) in lfo.iter().enumerate() {
        if l.amount == 0.0 {
            continue;
        }
        let mut values = vec![
            integer(i as i64),
            number(l.amount as f64),
            number(l.period as f64),
            flag(l.sync),
            integer(l.shape as i64),
            number(l.delay as f64),
            number(l.attack as f64),
            flag(l.global),
        ];
        if l.seconds_timing {
            values.push(flag(true));
        }
        out.push(arr(values));
    }
    arr(out)
}

fn lfos_from_json(v: Option<&Json>, lfo: &mut [ChannelLfo; LFO_TARGETS]) {
    for e in list(v) {
        let Json::Array(a) = e else { continue };
        if a.len() < 7 {
            continue;
        }
        let i = as_i64(Some(&a[0]), -1);
        if !(0..LFO_TARGETS as i64).contains(&i) {
            continue;
        }
        lfo[i as usize] = ChannelLfo {
            amount: clamp(as_f64(Some(&a[1]), 0.0), -48.0, 48.0) as f32,
            period: clamp(as_f64(Some(&a[2]), 0.5), 0.005, 64.0) as f32,
            sync: as_bool(Some(&a[3]), false),
            shape: clamp(as_i64(Some(&a[4]), 0) as f64, 0.0, 2.0) as i32,
            delay: clamp(as_f64(Some(&a[5]), 0.0), 0.0, 64.0) as f32,
            attack: clamp(as_f64(Some(&a[6]), 0.0), 0.0, 64.0) as f32,
            global: a.len() >= 8 && as_bool(Some(&a[7]), false),
            seconds_timing: a.len() >= 9 && as_bool(Some(&a[8]), false),
        };
    }
}

fn sampler_to_json(s: &SamplerSettings) -> Json {
    let mut o = vec![
        ("pitch", number(s.pitch as f64)),
        ("attack", number(s.attack as f64)),
        ("decay", number(s.decay as f64)),
        ("sustain", number(s.sustain as f64)),
        ("release", number(s.release as f64)),
        ("reverse", flag(s.reverse)),
        ("cut", flag(s.cut)),
        ("stretchBeats", number(s.stretch_beats as f64)),
        ("keepPitch", flag(s.keep_pitch)),
        ("filter", arr(vec![number(s.cutoff as f64), number(s.resonance as f64), integer(s.filter_type as i64)])),
        ("gainDb", number(s.gain_db as f64)),
        ("porta", flag(s.porta)),
        ("portaTime", number(s.porta_beats as f64)),
        ("loopStart", integer(s.loop_start)),
        ("loopEnd", integer(s.loop_end)),
        ("region", arr(vec![number(s.region_start as f64), number(s.region_end as f64)])),
        ("startOffset", number(s.start_offset as f64)),
        ("slices", floats_to_json(&s.slices)),
        ("useLoopPoints", flag(s.use_loop_points)),
        ("filterEnv", envelope_to_json(&s.filter_env)),
        ("pitchEnv", envelope_to_json(&s.pitch_env)),
        ("lfo", lfos_to_json(&s.lfo)),
    ];
    if s.clip_note_legacy {
        o.push(("clipNoteLegacy", flag(true)));
    }
    if !s.warp.is_empty() {
        let mut points = Vec::new();
        for p in &s.warp {
            points.push(number(p.seconds));
            points.push(number(p.beats));
        }
        o.push(("warp", arr(points)));
    }
    if !s.fl_channel.is_empty() {
        o.push(("flChannel", ints_to_json(&s.fl_channel)));
    }
    if !s.fl_volume_envelope.is_empty() {
        o.push(("flVolumeEnvelope", ints_to_json(&s.fl_volume_envelope)));
    }
    if !s.flm_pad.is_empty() {
        o.push(("flmPad", floats_to_json(&s.flm_pad)));
    }
    obj(o)
}

fn sampler_from_json(v: &Json, s: &mut SamplerSettings) {
    s.pitch = clamp(as_f64(get(v, "pitch"), s.pitch as f64), -48.0, 48.0) as f32;
    s.attack = clamp(as_f64(get(v, "attack"), s.attack as f64), 0.0, 20.0) as f32;
    s.decay = clamp(as_f64(get(v, "decay"), s.decay as f64), 0.0, 20.0) as f32;
    s.sustain = clamp(as_f64(get(v, "sustain"), s.sustain as f64), 0.0, 1.0) as f32;
    s.release = clamp(as_f64(get(v, "release"), s.release as f64), 0.0, 20.0) as f32;
    s.reverse = as_bool(get(v, "reverse"), s.reverse);
    s.cut = as_bool(get(v, "cut"), s.cut);
    s.stretch_beats = clamp(as_f64(get(v, "stretchBeats"), s.stretch_beats as f64), 0.0, 64.0) as f32;
    s.keep_pitch = as_bool(get(v, "keepPitch"), s.keep_pitch);
    if let Some(Json::Array(f)) = get(v, "filter") {
        if f.len() >= 2 {
            s.cutoff = clamp(f[0].loose_f64(), 20.0, 20000.0) as f32;
            s.resonance = clamp(f[1].loose_f64(), 0.0, 1.0) as f32;
            s.filter_type = f.get(2).map(|x| x.loose_f64() as i32).unwrap_or(0);
        }
    }
    s.gain_db = clamp(as_f64(get(v, "gainDb"), s.gain_db as f64), -24.0, 24.0) as f32;
    s.porta = as_bool(get(v, "porta"), s.porta);
    s.porta_beats = clamp(as_f64(get(v, "portaTime"), s.porta_beats as f64), 0.0, 4.0) as f32;
    if get(v, "loopStart").is_some() && get(v, "loopEnd").is_some() {
        let a = as_i64(get(v, "loopStart"), -1);
        let b = as_i64(get(v, "loopEnd"), -1);
        if a >= 0 && b >= a {
            s.loop_start = a;
            s.loop_end = b;
        }
    }
    if let Some(Json::Array(region)) = get(v, "region") {
        if region.len() >= 2 {
            s.region_start = clamp(region[0].loose_f64(), 0.0, 1.0) as f32;
            s.region_end = clamp(region[1].loose_f64(), 0.0, 1.0) as f32;
        }
    }
    s.start_offset = clamp(as_f64(get(v, "startOffset"), s.start_offset as f64), 0.0, 1.0) as f32;
    if let Some(Json::Array(slices)) = get(v, "slices") {
        s.slices = slices.iter().map(|x| clamp(x.loose_f64(), 0.0, 1.0) as f32).collect();
    }
    s.use_loop_points = as_bool(get(v, "useLoopPoints"), s.use_loop_points);
    s.clip_note_legacy = as_bool(get(v, "clipNoteLegacy"), s.clip_note_legacy);
    s.filter_env = envelope_from_json(get(v, "filterEnv"), 10.0);
    s.pitch_env = envelope_from_json(get(v, "pitchEnv"), 48.0);
    lfos_from_json(get(v, "lfo"), &mut s.lfo);
    read_ints(get(v, "flChannel"), &mut s.fl_channel);
    read_ints(get(v, "flVolumeEnvelope"), &mut s.fl_volume_envelope);
    s.flm_pad = read_float_vec(get(v, "flmPad"));
    if let Some(Json::Array(points)) = get(v, "warp") {
        s.warp.clear();
        for pair in points.chunks(2) {
            if pair.len() == 2 {
                s.warp.push(WarpPoint { seconds: pair[0].loose_f64(), beats: pair[1].loose_f64() });
            }
        }
    }
}

fn waveform_index(w: Waveform) -> i64 {
    match w {
        Waveform::Sine => 0,
        Waveform::Triangle => 1,
        Waveform::Saw => 2,
        Waveform::Square => 3,
        Waveform::Noise => 4,
        Waveform::Spectral => 5,
    }
}

fn waveform_from(i: i64) -> Waveform {
    match i {
        0 => Waveform::Sine,
        1 => Waveform::Triangle,
        3 => Waveform::Square,
        4 => Waveform::Noise,
        5 => Waveform::Spectral,
        _ => Waveform::Saw,
    }
}

fn synth_to_json(s: &SynthSettings) -> Json {
    let osc: Vec<Json> = s
        .osc
        .iter()
        .map(|o| {
            arr(vec![
                integer(waveform_index(o.wave)),
                integer(o.octave as i64),
                number(o.detune as f64),
                number(o.level as f64),
                integer(o.semitones as i64),
                number(o.pan as f64),
            ])
        })
        .collect();
    obj(vec![
        ("osc", arr(osc)),
        (
            "adsr",
            arr(vec![
                number(s.attack as f64),
                number(s.decay as f64),
                number(s.sustain as f64),
                number(s.release as f64),
            ]),
        ),
        ("filter", arr(vec![number(s.cutoff as f64), number(s.resonance as f64), integer(s.filter_type as i64)])),
        ("ladder", flag(s.ladder)),
        ("chorus", integer(s.chorus as i64)),
        ("stereoTremolo", number(s.stereo_tremolo as f64)),
        ("vibratoCents", number(s.vibrato_cents as f64)),
        ("keyTrack", number(s.key_track as f64)),
        ("filterEnv", envelope_to_json(&s.filter_env)),
        ("pitchEnv", envelope_to_json(&s.pitch_env)),
        ("lfo", lfos_to_json(&s.lfo)),
        ("mono", flag(s.mono)),
        ("porta", flag(s.porta)),
        ("portaTime", number(s.porta_beats as f64)),
        ("am", flag(s.am)),
        ("ring", flag(s.ring)),
        ("fm", arr(vec![number(s.fm as f64), number(s.fm_decay as f64), number(s.fm_sustain as f64)])),
        ("spectrum", floats_to_json(&s.spectrum)),
        ("spectrumPhase", floats_to_json(&s.spectrum_phase)),
        ("spectrumDecay", floats_to_json(&s.spectrum_decay)),
        ("spectrumTarget", floats_to_json(&s.spectrum_target)),
    ])
}

fn synth_from_json(v: &Json, s: &mut SynthSettings) {
    if let Some(Json::Array(oscs)) = get(v, "osc") {
        for (i, o) in oscs.iter().take(s.osc.len()).enumerate() {
            let Json::Array(a) = o else { continue };
            if a.len() < 6 {
                continue;
            }
            s.osc[i] = SynthOscillator {
                wave: waveform_from(as_i64(Some(&a[0]), 2)),
                octave: as_i64(Some(&a[1]), 0) as i32,
                detune: as_f64(Some(&a[2]), 0.0) as f32,
                level: as_f64(Some(&a[3]), 0.0) as f32,
                semitones: as_i64(Some(&a[4]), 0) as i32,
                pan: as_f64(Some(&a[5]), 0.0) as f32,
            };
        }
    }
    if let Some(Json::Array(a)) = get(v, "adsr") {
        if a.len() >= 4 {
            s.attack = clamp(a[0].loose_f64(), 0.0, 20.0) as f32;
            s.decay = clamp(a[1].loose_f64(), 0.0, 20.0) as f32;
            s.sustain = clamp(a[2].loose_f64(), 0.0, 1.0) as f32;
            s.release = clamp(a[3].loose_f64(), 0.0, 20.0) as f32;
        }
    }
    if let Some(Json::Array(f)) = get(v, "filter") {
        if f.len() >= 2 {
            s.cutoff = clamp(f[0].loose_f64(), 20.0, 20000.0) as f32;
            s.resonance = clamp(f[1].loose_f64(), 0.0, 1.0) as f32;
            s.filter_type = f.get(2).map(|x| x.loose_f64() as i32).unwrap_or(0);
        }
    }
    s.ladder = as_bool(get(v, "ladder"), s.ladder);
    s.chorus = as_i64(get(v, "chorus"), s.chorus as i64) as i32;
    s.stereo_tremolo = as_f64(get(v, "stereoTremolo"), s.stereo_tremolo as f64) as f32;
    s.vibrato_cents = as_f64(get(v, "vibratoCents"), s.vibrato_cents as f64) as f32;
    s.key_track = as_f64(get(v, "keyTrack"), s.key_track as f64) as f32;
    s.filter_env = envelope_from_json(get(v, "filterEnv"), 10.0);
    s.pitch_env = envelope_from_json(get(v, "pitchEnv"), 48.0);
    lfos_from_json(get(v, "lfo"), &mut s.lfo);
    s.mono = as_bool(get(v, "mono"), s.mono);
    s.porta = as_bool(get(v, "porta"), s.porta);
    s.porta_beats = as_f64(get(v, "portaTime"), s.porta_beats as f64) as f32;
    s.am = as_bool(get(v, "am"), s.am);
    s.ring = as_bool(get(v, "ring"), s.ring);
    if let Some(Json::Array(fm)) = get(v, "fm") {
        if fm.len() >= 3 {
            s.fm = fm[0].loose_f64() as f32;
            s.fm_decay = fm[1].loose_f64() as f32;
            s.fm_sustain = fm[2].loose_f64() as f32;
        }
    }
    read_floats(get(v, "spectrum"), &mut s.spectrum);
    read_floats(get(v, "spectrumPhase"), &mut s.spectrum_phase);
    read_floats(get(v, "spectrumDecay"), &mut s.spectrum_decay);
    read_floats(get(v, "spectrumTarget"), &mut s.spectrum_target);
}

// --- effects --------------------------------------------------------------------------------------

fn effect_id(kind: lynx_core::song::mixer::EffectKind) -> String {
    let name = effect_kinds::name(kind);
    if name == "ParametricEq" {
        return "peq".into();
    }
    let mut chars = name.chars();
    match chars.next() {
        Some(first) => first.to_ascii_lowercase().to_string() + chars.as_str(),
        None => String::new(),
    }
}

fn effect_to_json(e: &EffectSlot) -> Json {
    let used = e.params.iter().rposition(|v| *v != 0.0).map(|i| i + 1).unwrap_or(0);
    let mut o = vec![
        ("kind", text(&effect_id(e.kind))),
        ("on", flag(e.enabled)),
        ("params", arr(e.params[..used].iter().map(|v| number(*v as f64)).collect())),
    ];
    if e.mix < 1.0 {
        o.push(("mix", number(e.mix as f64)));
    }
    if !e.smart_disable {
        o.push(("smartDisable", flag(false)));
    }
    if e.engine_rev != 0 {
        o.push(("engineRev", integer(e.engine_rev as i64)));
    }
    if e.row >= 0 {
        o.push(("row", integer(e.row as i64)));
    }
    if e.look != 0 {
        o.push(("look", integer(e.look as i64)));
    }
    if e.display_view != 0 {
        o.push(("displayView", integer(e.display_view as i64)));
    }
    if e.lock_state {
        o.push(("lockState", flag(true)));
    }
    if e.ara {
        o.push(("ara", flag(true)));
    }
    if e.goal != 0 {
        o.push(("goal", integer(e.goal as i64)));
        o.push(("goalAmount", number(e.goal_amount as f64)));
    }
    if e.sidechain >= 0 {
        o.push(("sidechain", integer(e.sidechain as i64)));
    }
    if e.sidechain2 >= 0 {
        o.push(("sidechain2", integer(e.sidechain2 as i64)));
    }
    if e.send_tracks[0] > 0 {
        o.push(("sendTransient", integer(e.send_tracks[0] as i64)));
    }
    if e.send_tracks[1] > 0 {
        o.push(("sendSustain", integer(e.send_tracks[1] as i64)));
    }
    if !e.state.is_empty() {
        o.push(("state", text(&base64_encode(e.state.vec()))));
    }
    if !e.sample_path.is_empty() {
        o.push(("sample", text(&e.sample_path)));
    }
    if !e.preset_name.is_empty() {
        o.push(("preset", text(&e.preset_name)));
    }
    if !e.title.is_empty() {
        o.push(("title", text(&e.title)));
    }
    if !e.ab_other.is_empty() {
        o.push(("abOther", arr(e.ab_other.iter().map(|v| number(*v as f64)).collect())));
        if e.ab_showing_b {
            o.push(("abB", flag(true)));
        }
    }
    if !e.branches.is_empty() {
        let branches: Vec<Json> = e
            .branches
            .iter()
            .map(|b| {
                obj(vec![
                    ("gain", number(b.gain as f64)),
                    ("chain", arr(b.chain.iter().map(effect_to_json).collect())),
                ])
            })
            .collect();
        o.push(("branches", arr(branches)));
        if !e.links.is_empty() {
            let links: Vec<Json> = e
                .links
                .iter()
                .map(|l| {
                    obj(vec![
                        ("branch", integer(l.branch as i64)),
                        ("source", integer(l.source as i64)),
                        ("target", integer(l.target as i64)),
                        ("param", integer(l.param as i64)),
                        ("curve", arr(l.curve.iter().map(|v| number(*v as f64)).collect())),
                    ])
                })
                .collect();
            o.push(("links", arr(links)));
        }
    }
    if !e.patcher.empty() {
        o.push(("patcher", patcher_to_json(&e.patcher)));
    }
    o.push(("plugin", plugin_to_json(&e.plugin)));
    obj(o)
}

fn effect_from_json(v: &Json) -> Option<EffectSlot> {
    let kind = effect_kinds::from_id(&as_str(get(v, "kind")))?;
    let mut e = EffectSlot { kind, ..EffectSlot::default() };
    e.enabled = as_bool(get(v, "on"), true);
    if let Some(Json::Array(params)) = get(v, "params") {
        for (i, p) in params.iter().take(MAX_EFFECT_PARAMS).enumerate() {
            e.params[i] = clamp(p.loose_f64(), 0.0, 1.0) as f32;
        }
    }
    e.mix = clamp(as_f64(get(v, "mix"), 1.0), 0.0, 1.0) as f32;
    e.smart_disable = as_bool(get(v, "smartDisable"), true);
    e.engine_rev = as_i64(get(v, "engineRev"), 0).clamp(0, 64) as i32;
    e.row = as_i64(get(v, "row"), -1) as i32;
    e.look = as_i64(get(v, "look"), 0).clamp(0, 255) as u8;
    e.display_view = as_i64(get(v, "displayView"), 0).clamp(0, 255) as u8;
    e.lock_state = as_bool(get(v, "lockState"), false);
    e.ara = as_bool(get(v, "ara"), false);
    e.goal = as_i64(get(v, "goal"), 0).clamp(0, 255) as u8;
    e.goal_amount = clamp(as_f64(get(v, "goalAmount"), 0.5), 0.0, 1.0) as f32;
    e.sidechain = as_i64(get(v, "sidechain"), -1) as i32;
    e.sidechain2 = as_i64(get(v, "sidechain2"), -1) as i32;
    e.send_tracks[0] = as_i64(get(v, "sendTransient"), 0) as i32;
    e.send_tracks[1] = as_i64(get(v, "sendSustain"), 0) as i32;
    e.state = lynx_core::cowvector::CowVector::from_vec(base64_decode(&as_str(get(v, "state"))).unwrap_or_default());
    e.sample_path = as_str(get(v, "sample"));
    e.preset_name = as_str(get(v, "preset"));
    e.title = as_str(get(v, "title"));
    if let Some(Json::Array(other)) = get(v, "abOther") {
        e.ab_other = other.iter().take(MAX_EFFECT_PARAMS).map(|x| clamp(x.loose_f64(), 0.0, 1.0) as f32).collect();
        e.ab_showing_b = as_bool(get(v, "abB"), false);
    }
    for b in list(get(v, "branches")) {
        let mut branch = EffectBranch { gain: clamp(as_f64(get(b, "gain"), 1.0), 0.0, 4.0) as f32, ..EffectBranch::default() };
        for child in list(get(b, "chain")) {
            if let Some(effect) = effect_from_json(child) {
                branch.chain.push(effect);
            }
        }
        e.branches.push(branch);
    }
    for l in list(get(v, "links")) {
        let branch = as_i64(get(l, "branch"), 0) as i32;
        if branch < 0 || branch as usize >= e.branches.len() {
            continue;
        }
        let link = EffectLink {
            branch,
            source: as_i64(get(l, "source"), 0) as i32,
            target: as_i64(get(l, "target"), 0) as i32,
            param: as_i64(get(l, "param"), 0) as i32,
            curve: list(get(l, "curve")).iter().map(|x| clamp(x.loose_f64(), 0.0, 1.0) as f32).collect(),
        };
        if link.curve.len() >= 2 {
            e.links.push(link);
        }
    }
    if let Some(p) = get(v, "patcher") {
        e.patcher = patcher_from_json(p);
    }
    if let Some(p) = get(v, "plugin") {
        e.plugin = plugin_from_json(p);
    }
    Some(e)
}

// --- automation -----------------------------------------------------------------------------------

fn target_kind_name(k: AutomationTargetKind) -> &'static str {
    match k {
        AutomationTargetKind::None => "none",
        AutomationTargetKind::ChannelVolume => "channelVolume",
        AutomationTargetKind::ChannelPan => "channelPan",
        AutomationTargetKind::ChannelParam => "channelParam",
        AutomationTargetKind::MixerVolume => "mixerVolume",
        AutomationTargetKind::MixerPan => "mixerPan",
        AutomationTargetKind::EffectParam => "effectParam",
        AutomationTargetKind::Tempo => "tempo",
        AutomationTargetKind::EffectMix => "effectMix",
        AutomationTargetKind::MixerSend => "mixerSend",
        AutomationTargetKind::VcaLevel => "vcaLevel",
        AutomationTargetKind::ChannelAdjust => "channelAdjust",
        AutomationTargetKind::Crossfader => "crossfader",
        AutomationTargetKind::ModulatorMacro => "modulatorMacro",
    }
}

fn target_kind_from_name(name: &str) -> AutomationTargetKind {
    for kind in [
        AutomationTargetKind::ChannelVolume,
        AutomationTargetKind::ChannelPan,
        AutomationTargetKind::ChannelParam,
        AutomationTargetKind::MixerVolume,
        AutomationTargetKind::MixerPan,
        AutomationTargetKind::EffectParam,
        AutomationTargetKind::Tempo,
        AutomationTargetKind::EffectMix,
        AutomationTargetKind::MixerSend,
        AutomationTargetKind::VcaLevel,
        AutomationTargetKind::ChannelAdjust,
        AutomationTargetKind::Crossfader,
        AutomationTargetKind::ModulatorMacro,
    ] {
        if target_kind_name(kind) == name {
            return kind;
        }
    }
    AutomationTargetKind::None
}

fn target_to_json(t: &AutomationTarget) -> Json {
    arr(vec![
        text(target_kind_name(t.kind)),
        integer(t.index as i64),
        integer(t.slot as i64),
        integer(t.param as i64),
    ])
}

fn target_from_json(v: Option<&Json>) -> AutomationTarget {
    let Some(Json::Array(a)) = v else { return AutomationTarget::default() };
    if a.len() < 4 {
        return AutomationTarget::default();
    }
    AutomationTarget {
        kind: target_kind_from_name(&as_str(Some(&a[0]))),
        index: as_i64(Some(&a[1]), 0) as i32,
        slot: as_i64(Some(&a[2]), 0) as i32,
        param: as_i64(Some(&a[3]), 0) as i32,
    }
}

fn automation_to_json(a: &Automation) -> Json {
    let mut o = vec![("name", text(&a.name)), ("target", target_to_json(&a.target))];
    if a.uid != 0 {
        o.push(("uid", text(&format!("{:016x}", a.uid))));
    }
    let points: Vec<Json> = a
        .points
        .iter()
        .map(|p| {
            let mut values = vec![integer(p.tick), number(p.value as f64), number(p.tension as f64)];
            if p.mode != 0 {
                values.push(integer(p.mode as i64));
            }
            arr(values)
        })
        .collect();
    if !points.is_empty() {
        o.push(("points", arr(points)));
    }
    if !a.links.is_empty() {
        let links: Vec<Json> = a
            .links
            .iter()
            .map(|l| {
                let mut values = vec![
                    text(target_kind_name(l.target.kind)),
                    integer(l.target.index as i64),
                    integer(l.target.slot as i64),
                    integer(l.target.param as i64),
                    text(&l.formula),
                ];
                if !l.scale.is_empty() {
                    values.push(arr(l.scale.iter().map(|v| number(*v as f64)).collect()));
                }
                arr(values)
            })
            .collect();
        o.push(("links", arr(links)));
    }
    if a.tempo_markers {
        o.push(("tempoMarkers", flag(true)));
    }
    if a.colour != 0 {
        o.push(("colour", integer((a.colour & 0xFFFFFF) as i64)));
    }
    if a.rack_slot >= 0 {
        o.push(("rackSlot", integer(a.rack_slot as i64)));
    }
    if a.range_min != 0.0 || a.range_max != 1.0 || a.points_min != 0.0 || a.points_max != 1.0 {
        o.push((
            "range",
            arr(vec![
                number(a.range_min as f64),
                number(a.range_max as f64),
                number(a.points_min as f64),
                number(a.points_max as f64),
            ]),
        ));
    }
    if a.muted {
        o.push(("muted", flag(true)));
    }
    if !a.lfo.is_default() {
        let amp: Vec<Json> = a.lfo.amp.iter().map(curve_point_to_json).collect();
        o.push((
            "lfo",
            arr(vec![
                flag(a.lfo.on),
                integer(a.lfo.level as i64),
                flag(a.lfo.add),
                integer(a.lfo.flags as i64),
                integer(a.lfo.speed as i64),
                integer(a.lfo.tension as i64),
                integer(a.lfo.skew as i64),
                integer(a.lfo.pulse_width as i64),
                integer(a.lfo.phase as i64),
                number(a.lfo.range as f64),
                arr(amp),
            ]),
        ));
        if a.lfo.fl.present {
            let mut fl = vec![integer(a.lfo.fl.main_flags as i64), integer(a.lfo.fl.main_enabled as i64)];
            fl.extend(a.lfo.fl.main_loop.iter().map(|v| integer(*v as i64)));
            fl.extend(a.lfo.fl.adsr.iter().map(|v| integer(*v as i64)));
            fl.extend(a.lfo.fl.lfo_loop.iter().map(|v| integer(*v as i64)));
            let raw = if a.lfo.amp == a.lfo.fl.raw_amp { base64_encode(&a.lfo.fl.raw_points) } else { String::new() };
            fl.push(text(&raw));
            o.push(("lfoFl", arr(fl)));
        }
    }
    obj(o)
}

fn automation_from_json(v: &Json) -> Automation {
    let mut a = Automation::default();
    a.name = as_str(get(v, "name"));
    a.target = target_from_json(get(v, "target"));
    a.uid = uid_from_json(get(v, "uid"));
    if let Some(Json::Array(points)) = get(v, "points") {
        for p in points {
            let Json::Array(values) = p else { continue };
            if values.len() < 2 {
                continue;
            }
            a.points.push(AutomationPoint {
                tick: as_i64(Some(&values[0]), 0).max(0),
                value: clamp(as_f64(Some(&values[1]), 0.5), 0.0, 1.0) as f32,
                tension: clamp(as_f64(values.get(2), 0.0), -1.0, 1.0) as f32,
                mode: values.get(3).map(|x| x.loose_f64() as u8).unwrap_or(0),
            });
        }
    }
    if let Some(Json::Array(links)) = get(v, "links") {
        for l in links {
            let Json::Array(values) = l else { continue };
            if values.len() < 5 {
                continue;
            }
            let mut link = AutomationLink {
                target: AutomationTarget {
                    kind: target_kind_from_name(&as_str(Some(&values[0]))),
                    index: as_i64(Some(&values[1]), 0) as i32,
                    slot: as_i64(Some(&values[2]), 0) as i32,
                    param: as_i64(Some(&values[3]), 0) as i32,
                },
                formula: as_str(Some(&values[4])),
                scale: Vec::new(),
            };
            if let Some(Json::Array(scale)) = values.get(5) {
                link.scale = scale.iter().map(|x| x.loose_f64() as f32).collect();
            }
            a.links.push(link);
        }
    }
    a.tempo_markers = as_bool(get(v, "tempoMarkers"), false);
    a.colour = as_i64(get(v, "colour"), 0) as u32;
    a.rack_slot = as_i64(get(v, "rackSlot"), -1) as i32;
    if let Some(Json::Array(r)) = get(v, "range") {
        if r.len() == 4 {
            a.range_min = r[0].loose_f64() as f32;
            a.range_max = r[1].loose_f64() as f32;
            a.points_min = r[2].loose_f64() as f32;
            a.points_max = r[3].loose_f64() as f32;
        }
    }
    a.muted = as_bool(get(v, "muted"), false);
    if let Json::Array(l) = get(v, "lfo").cloned().unwrap_or(Json::Null) {
        if l.len() >= 11 {
            let mut lfo = AutomationLfo::default();
            lfo.on = l[0].loose_bool();
            lfo.level = clamp(l[1].loose_f64(), -128.0, 128.0) as i32;
            lfo.add = l[2].loose_bool();
            lfo.flags = l[3].loose_f64() as i32;
            lfo.speed = clamp(l[4].loose_f64(), 512.0, 65536.0) as i32;
            lfo.tension = clamp(l[5].loose_f64(), -128.0, 128.0) as i32;
            lfo.skew = clamp(l[6].loose_f64(), -128.0, 128.0) as i32;
            lfo.pulse_width = clamp(l[7].loose_f64(), -112.0, 112.0) as i32;
            lfo.phase = l[8].loose_f64() as i64 as u32;
            lfo.range = clamp(l[9].loose_f64(), 0.0, 1.0) as f32;
            lfo.amp = list(Some(&l[10])).iter().filter_map(curve_point_from_json).collect();
            if lfo.amp.is_empty() {
                lfo.amp.push(AutomationPoint { tick: 0, value: 1.0, tension: 0.0, mode: 0 });
            }
            if let Json::Array(f) = get(v, "lfoFl").cloned().unwrap_or(Json::Null) {
                if f.len() >= 13 {
                    lfo.fl.present = true;
                    lfo.fl.main_flags = f[0].loose_f64() as i32;
                    lfo.fl.main_enabled = f[1].loose_f64() as i32;
                    for k in 0..3 {
                        lfo.fl.main_loop[k] = f[2 + k].loose_f64() as i32;
                    }
                    for k in 0..4 {
                        lfo.fl.adsr[k] = f[5 + k].loose_f64() as i32;
                    }
                    for k in 0..3 {
                        lfo.fl.lfo_loop[k] = f[9 + k].loose_f64() as i32;
                    }
                    let raw = f[12].loose_str();
                    if !raw.is_empty() {
                        if let Some(points) = base64_decode(&raw) {
                            lfo.fl.raw_points = points;
                            lfo.fl.raw_amp = lfo.amp.clone();
                        }
                    }
                }
            }
            a.lfo = lfo;
        }
    }
    a
}

// --- grooves, markers, sections, chords, arrangements ----------------------------------------------

fn groove_pool_to_json(pool: &GroovePool) -> Json {
    let grooves: Vec<Json> = pool
        .grooves
        .iter()
        .map(|g| {
            let mut points = Vec::new();
            for p in &g.points {
                points.push(integer(p.tick));
                points.push(number(p.velocity as f64));
            }
            obj(vec![
                ("id", integer(g.id as i64)),
                ("name", text(&g.name)),
                ("base", integer(g.base as i64)),
                ("quantize", number(g.quantize as f64)),
                ("timing", number(g.timing as f64)),
                ("random", number(g.random as f64)),
                ("velocity", number(g.velocity as f64)),
                ("length", integer(g.length)),
                ("points", arr(points)),
            ])
        })
        .collect();
    obj(vec![("amount", number(pool.amount as f64)), ("grooves", arr(grooves))])
}

fn groove_pool_from_json(v: Option<&Json>) -> GroovePool {
    let mut pool = GroovePool::default();
    let Some(v) = v else { return pool };
    pool.amount = clamp(as_f64(get(v, "amount"), 1.0), 0.0, lynx_core::song::groove::MAX_AMOUNT as f64) as f32;
    for g in list(get(v, "grooves")) {
        let id = as_i64(get(g, "id"), 0) as u32;
        if id == 0 || pool.grooves.iter().any(|x| x.id == id) {
            continue;
        }
        let base = match as_i64(get(g, "base"), 3).clamp(0, 5) {
            0 => GrooveBase::Quarter,
            1 => GrooveBase::Eighth,
            2 => GrooveBase::EighthTriplet,
            4 => GrooveBase::SixteenthTriplet,
            5 => GrooveBase::ThirtySecond,
            _ => GrooveBase::Sixteenth,
        };
        let mut groove = Groove {
            id,
            name: as_str(get(g, "name")),
            base,
            quantize: clamp(as_f64(get(g, "quantize"), 0.0), 0.0, 1.0) as f32,
            timing: clamp(as_f64(get(g, "timing"), 1.0), 0.0, 1.0) as f32,
            random: clamp(as_f64(get(g, "random"), 0.0), 0.0, 1.0) as f32,
            velocity: clamp(as_f64(get(g, "velocity"), 0.0), -1.0, 1.0) as f32,
            length: as_i64(get(g, "length"), 4 * 960).max(lynx_core::song::groove::base_ticks(base)),
            points: Vec::new(),
        };
        if let Some(Json::Array(points)) = get(g, "points") {
            for pair in points.chunks(2) {
                if pair.len() == 2 {
                    groove.points.push(GroovePoint {
                        tick: clamp(as_i64(Some(&pair[0]), 0) as f64, 0.0, (groove.length - 1).max(0) as f64) as i64,
                        velocity: clamp(as_f64(Some(&pair[1]), 1.0), 0.0, 1.0) as f32,
                    });
                }
            }
            groove.points.sort_by_key(|p| p.tick);
        }
        pool.grooves.push(groove);
    }
    pool
}

fn marker_to_json(m: &Marker) -> Json {
    let mut values = vec![integer(m.tick), text(&m.name), integer(m.numerator as i64), integer(m.denominator as i64)];
    if m.action != 0 {
        values.push(integer(m.action as i64));
    }
    arr(values)
}

fn marker_from_json(v: &Json) -> Option<Marker> {
    let Json::Array(a) = v else { return None };
    if a.len() < 4 {
        return None;
    }
    Some(Marker {
        tick: as_i64(Some(&a[0]), 0).max(0),
        name: as_str(Some(&a[1])),
        numerator: as_i64(Some(&a[2]), 0).clamp(0, 32) as i32,
        denominator: as_i64(Some(&a[3]), 4).clamp(1, 32) as i32,
        action: a.get(4).map(|x| x.loose_f64() as i32).unwrap_or(0),
        key_root: -1,
        key_fl_scale: -2,
        notes: String::new(),
    })
}

fn markers_to_json(markers: &[Marker]) -> Json {
    let mut list = Vec::new();
    let mut notes = Vec::new();
    let mut keys = Vec::new();
    for (i, m) in markers.iter().enumerate() {
        list.push(marker_to_json(m));
        if !m.notes.is_empty() {
            notes.push(arr(vec![integer(i as i64), text(&m.notes)]));
        }
        if m.action == Marker::KEY_SCALE {
            keys.push(arr(vec![integer(i as i64), integer(m.key_root as i64), integer(m.key_fl_scale as i64)]));
        }
    }
    obj(vec![
        ("markers", arr(list)),
        ("markerNotes", arr(notes)),
        ("markerKeys", arr(keys)),
    ])
}

fn markers_from_json(v: &Json, markers: &mut Vec<Marker>) {
    for m in list(get(v, "markers")) {
        if let Some(marker) = marker_from_json(m) {
            markers.push(marker);
        }
    }
    for n in list(get(v, "markerNotes")) {
        let Json::Array(a) = n else { continue };
        if a.len() >= 2 {
            if let Some(m) = markers.get_mut(as_i64(Some(&a[0]), -1).max(0) as usize) {
                m.notes = as_str(Some(&a[1]));
            }
        }
    }
    for k in list(get(v, "markerKeys")) {
        let Json::Array(a) = k else { continue };
        if a.len() >= 3 {
            if let Some(m) = markers.get_mut(as_i64(Some(&a[0]), -1).max(0) as usize) {
                m.key_root = as_i64(Some(&a[1]), -1) as i32;
                m.key_fl_scale = as_i64(Some(&a[2]), -2) as i32;
            }
        }
    }
    markers.sort_by_key(|m| m.tick);
}

fn sections_to_json(sections: &[SongSection]) -> Json {
    let list: Vec<Json> = sections
        .iter()
        .map(|s| {
            arr(vec![
                integer(s.start),
                integer(s.length),
                text(&s.name),
                integer(s.colour as i64),
                text(&format!("{:016x}", s.uid)),
            ])
        })
        .collect();
    arr(list)
}

fn sections_from_json(v: Option<&Json>) -> Vec<SongSection> {
    let mut out = Vec::new();
    for s in list(v) {
        let Json::Array(a) = s else { continue };
        if a.len() < 3 {
            continue;
        }
        out.push(SongSection {
            start: as_i64(Some(&a[0]), 0).max(0),
            length: as_i64(Some(&a[1]), 0).max(0),
            name: as_str(Some(&a[2])),
            colour: a.get(3).map(|x| x.loose_f64() as u32).unwrap_or(0),
            uid: a.get(4).map(|x| u64::from_str_radix(x.loose_str(), 16).unwrap_or(0)).unwrap_or(0),
        });
    }
    out
}

fn chords_to_json(chords: &[SongChord]) -> Json {
    let list: Vec<Json> = chords
        .iter()
        .map(|c| {
            arr(vec![
                integer(c.start),
                integer(c.length),
                integer(c.root as i64),
                integer(c.quality as i64),
                arr(c.extensions.iter().map(|e| integer(*e as i64)).collect()),
                integer(c.bass as i64),
                text(&format!("{:016x}", c.uid)),
            ])
        })
        .collect();
    arr(list)
}

fn chords_from_json(v: Option<&Json>) -> Vec<SongChord> {
    let mut out = Vec::new();
    for c in list(v) {
        let Json::Array(a) = c else { continue };
        if a.len() < 4 {
            continue;
        }
        let mut chord = SongChord {
            start: as_i64(Some(&a[0]), 0),
            length: as_i64(Some(&a[1]), 0),
            root: as_i64(Some(&a[2]), 0) as i32,
            quality: as_i64(Some(&a[3]), 0) as i32,
            extensions: Vec::new(),
            bass: a.get(5).map(|x| x.loose_f64() as i32).unwrap_or(-1),
            uid: a.get(6).map(|x| u64::from_str_radix(x.loose_str(), 16).unwrap_or(0)).unwrap_or(0),
        };
        if let Some(Json::Array(ext)) = a.get(4) {
            chord.extensions = ext.iter().map(|e| e.loose_f64() as i32).collect();
        }
        out.push(chord);
    }
    out
}

fn arrangement_to_json(a: &Arrangement) -> Json {
    let mut o: Vec<(String, Json)> = vec![("name".to_string(), text(&a.name))];
    if a.loop_end > a.loop_start {
        o.push(("loop".to_string(), arr(vec![integer(a.loop_start), integer(a.loop_end)])));
    }
    if !a.markers.is_empty() {
        let markers = markers_to_json(&a.markers);
        if let Json::Object(members) = markers {
            o.extend(members);
        }
    }
    if !a.sections.is_empty() {
        o.push(("sections".to_string(), sections_to_json(&a.sections)));
    }
    if !a.chords.is_empty() {
        o.push(("chords".to_string(), chords_to_json(&a.chords)));
    }
    if a.uid != 0 {
        o.push(("uid".to_string(), text(&format!("{:016x}", a.uid))));
    }
    obj(o)
}

fn arrangement_from_json(v: &Json) -> Arrangement {
    let mut a = Arrangement::default();
    a.name = as_str(get(v, "name"));
    if let Some(Json::Array(l)) = get(v, "loop") {
        if l.len() == 2 {
            a.loop_start = as_i64(Some(&l[0]), 0);
            a.loop_end = as_i64(Some(&l[1]), 0);
        }
    }
    markers_from_json(v, &mut a.markers);
    a.sections = sections_from_json(get(v, "sections"));
    a.chords = chords_from_json(get(v, "chords"));
    a.uid = get(v, "uid").map(|x| u64::from_str_radix(x.loose_str(), 16).unwrap_or(0)).unwrap_or(0);
    a
}

// --- video, ADR, ARA, session ---------------------------------------------------------------------

fn video_to_json(settings: &VideoSettings, tracks: &[VideoTrack]) -> Json {
    let track_list: Vec<Json> = tracks
        .iter()
        .map(|t| {
            let clips: Vec<Json> = t
                .clips
                .iter()
                .map(|c| {
                    obj(vec![
                        ("path", text(&c.path)),
                        ("start", number(c.start)),
                        ("offset", number(c.offset)),
                        ("length", number(c.length)),
                        ("duration", number(c.duration)),
                        ("uid", text(&format!("{:016x}", c.uid))),
                    ])
                })
                .collect();
            obj(vec![
                ("name", text(&t.name)),
                ("muted", flag(t.muted)),
                ("height", integer(t.height as i64)),
                ("colour", integer((t.colour & 0xFFFFFF) as i64)),
                ("clips", arr(clips)),
            ])
        })
        .collect();
    obj(vec![
        ("rate", text(&rate_id(&settings.rate))),
        ("startTimecode", number(settings.start_timecode)),
        ("rateFromVideo", flag(settings.rate_from_video)),
        ("timecodeRuler", flag(settings.show_timecode_ruler)),
        ("burnIn", flag(settings.burn_in)),
        ("tracks", arr(track_list)),
    ])
}

fn video_from_json(v: &Json, song: &mut Song) {
    if let Some(rate) = rate_from_id(&as_str(get(v, "rate"))) {
        song.video.rate = rate;
    }
    song.video.start_timecode = clamp(as_f64(get(v, "startTimecode"), 0.0), 0.0, 86400.0);
    song.video.rate_from_video = as_bool(get(v, "rateFromVideo"), true);
    song.video.show_timecode_ruler = as_bool(get(v, "timecodeRuler"), true);
    song.video.burn_in = as_bool(get(v, "burnIn"), false);
    for t in list(get(v, "tracks")).iter().take(64) {
        let mut track = VideoTrack {
            name: as_str(get(t, "name")),
            muted: as_bool(get(t, "muted"), false),
            height: as_i64(get(t, "height"), 0) as i32,
            colour: as_i64(get(t, "colour"), 0) as u32,
            clips: Vec::new(),
        };
        for c in list(get(t, "clips")) {
            track.clips.push(VideoClip {
                path: as_str(get(c, "path")),
                start: as_f64(get(c, "start"), 0.0),
                offset: as_f64(get(c, "offset"), 0.0),
                length: as_f64(get(c, "length"), 0.0),
                duration: as_f64(get(c, "duration"), 0.0),
                uid: get(c, "uid").map(|x| u64::from_str_radix(x.loose_str(), 16).unwrap_or(0)).unwrap_or(0),
            });
        }
        song.video_tracks.push(track);
    }
}

fn adr_to_json(a: &AdrSession) -> Json {
    let s = &a.settings;
    let settings = obj(vec![
        ("preRoll", number(s.pre_roll)),
        ("postRoll", number(s.post_roll)),
        ("beeps", flag(s.beeps)),
        ("beepFrequency", number(s.beep_frequency)),
        ("streamer", flag(s.streamer)),
        ("streamerLength", number(s.streamer_length)),
        ("streamerColour", integer((s.streamer_colour & 0xFFFFFF) as i64)),
        ("punch", flag(s.punch)),
        ("cycle", flag(s.cycle)),
        ("guideInsert", integer(s.guide_insert as i64)),
        ("headphoneOutput", integer(s.headphone_output as i64)),
        ("recordInsert", integer(s.record_insert as i64)),
        ("takeTrack", integer(s.take_track as i64)),
    ]);
    let cues: Vec<Json> = a
        .cues
        .iter()
        .map(|c| {
            let takes: Vec<Json> = c
                .takes
                .iter()
                .map(|t| {
                    obj(vec![
                        ("number", integer(t.number as i64)),
                        ("name", text(&t.name)),
                        ("clip", text(&format!("{:016x}", t.clip))),
                        ("rating", integer(t.rating as i64)),
                        ("circled", flag(t.circled)),
                        ("note", text(&t.note)),
                        ("aligned", flag(t.aligned)),
                    ])
                })
                .collect();
            obj(vec![
                ("id", text(&c.id)),
                ("in", number(c.r#in)),
                ("out", number(c.out)),
                ("character", text(&c.character)),
                ("line", text(&c.line)),
                ("notes", text(&c.notes)),
                ("status", text(lynx_core::adr::status_name(c.status))),
                ("selected", integer(c.selected as i64)),
                ("takes", arr(takes)),
            ])
        })
        .collect();
    obj(vec![("settings", settings), ("current", integer(a.current as i64)), ("cues", arr(cues))])
}

fn adr_from_json(v: &Json, a: &mut AdrSession) {
    if let Some(s) = get(v, "settings") {
        a.settings.pre_roll = as_f64(get(s, "preRoll"), a.settings.pre_roll);
        a.settings.post_roll = as_f64(get(s, "postRoll"), a.settings.post_roll);
        a.settings.beeps = as_bool(get(s, "beeps"), a.settings.beeps);
        a.settings.beep_frequency = as_f64(get(s, "beepFrequency"), a.settings.beep_frequency);
        a.settings.streamer = as_bool(get(s, "streamer"), a.settings.streamer);
        a.settings.streamer_length = as_f64(get(s, "streamerLength"), a.settings.streamer_length);
        a.settings.streamer_colour = 0xFF00_0000 | (as_i64(get(s, "streamerColour"), 0) as u32 & 0xFFFFFF);
        a.settings.punch = as_bool(get(s, "punch"), a.settings.punch);
        a.settings.cycle = as_bool(get(s, "cycle"), a.settings.cycle);
        a.settings.guide_insert = as_i64(get(s, "guideInsert"), a.settings.guide_insert as i64) as i32;
        a.settings.headphone_output = as_i64(get(s, "headphoneOutput"), a.settings.headphone_output as i64) as i32;
        a.settings.record_insert = as_i64(get(s, "recordInsert"), a.settings.record_insert as i64) as i32;
        a.settings.take_track = as_i64(get(s, "takeTrack"), a.settings.take_track as i64) as i32;
    }
    a.current = as_i64(get(v, "current"), a.current as i64) as i32;
    for c in list(get(v, "cues")) {
        let mut cue = AdrCue {
            id: as_str(get(c, "id")),
            r#in: as_f64(get(c, "in"), 0.0),
            out: as_f64(get(c, "out"), 0.0),
            character: as_str(get(c, "character")),
            line: as_str(get(c, "line")),
            notes: as_str(get(c, "notes")),
            status: lynx_core::adr::status_from_name(&as_str(get(c, "status"))).unwrap_or(AdrStatus::Todo),
            selected: as_i64(get(c, "selected"), 0) as i32,
            ..AdrCue::default()
        };
        for t in list(get(c, "takes")) {
            cue.takes.push(AdrTake {
                number: as_i64(get(t, "number"), 0) as i32,
                name: as_str(get(t, "name")),
                clip: get(t, "clip").map(|x| u64::from_str_radix(x.loose_str(), 16).unwrap_or(0)).unwrap_or(0),
                rating: as_i64(get(t, "rating"), 0) as i32,
                circled: as_bool(get(t, "circled"), false),
                note: as_str(get(t, "note")),
                aligned: as_bool(get(t, "aligned"), false),
            });
        }
        a.cues.push(cue);
    }
}

fn ara_to_json(docs: &[AraDocumentArchive]) -> Json {
    arr(docs
        .iter()
        .map(|d| arr(vec![text(&d.plugin_id), text(&d.archive), text(&d.archive_id)]))
        .collect())
}

fn ara_from_json(v: Option<&Json>) -> Vec<AraDocumentArchive> {
    let mut out = Vec::new();
    for d in list(v) {
        let Json::Array(a) = d else { continue };
        if a.len() >= 3 {
            out.push(AraDocumentArchive {
                plugin_id: as_str(Some(&a[0])),
                archive: as_str(Some(&a[1])),
                archive_id: as_str(Some(&a[2])),
            });
        }
    }
    out
}

fn session_to_json(s: &SessionInfo) -> Json {
    let people: Vec<Json> = s
        .participants
        .iter()
        .map(|p| {
            let mut o = vec![
                ("tag", integer(p.tag as i64)),
                ("name", text(&p.name)),
                ("colour", text(&format!("{:06x}", p.colour & 0xFFFFFF))),
            ];
            if p.insert_count > 0 {
                o.push(("inserts", arr(vec![integer(p.insert_first as i64), integer(p.insert_count as i64)])));
            }
            if p.row_count > 0 {
                o.push(("rows", arr(vec![integer(p.row_first as i64), integer(p.row_count as i64)])));
            }
            if p.keep_full {
                o.push(("keepFull", flag(true)));
            }
            obj(o)
        })
        .collect();
    obj(vec![("me", integer(s.me as i64)), ("participants", arr(people))])
}

fn session_from_json(v: &Json, s: &mut SessionInfo) {
    s.me = as_i64(get(v, "me"), s.me as i64) as u32;
    for p in list(get(v, "participants")) {
        let mut person = SessionParticipant {
            tag: as_i64(get(p, "tag"), 0) as u32,
            name: as_str(get(p, "name")),
            colour: u32::from_str_radix(&as_str(get(p, "colour")), 16).unwrap_or(0),
            keep_full: as_bool(get(p, "keepFull"), false),
            ..SessionParticipant::default()
        };
        if let Some(Json::Array(i)) = get(p, "inserts") {
            if i.len() == 2 {
                person.insert_first = i[0].loose_f64() as i32;
                person.insert_count = i[1].loose_f64() as i32;
            }
        }
        if let Some(Json::Array(r)) = get(p, "rows") {
            if r.len() == 2 {
                person.row_first = r[0].loose_f64() as i32;
                person.row_count = r[1].loose_f64() as i32;
            }
        }
        s.participants.push(person);
    }
}

// --- window layout, mixer-track state, exact snapshots ---------------------------------------------

/// A mixer track's own state ("Save mixer track state as..."): its effects and settings, not its routing,
/// input, mute or solo.
pub fn mixer_track_state_to_json(track: &MixerTrack) -> String {
    let mut state = track.clone();
    state.sends.clear();
    state.lost_sends.clear();
    state.to_master = true;
    state.master_level = 1.0;
    state.input_channel = -1;
    state.output_channel = -1;
    state.monitor = Default::default();
    state.muted = false;
    state.solo = false;
    state.stand_ins.clear();
    json_text(&obj(vec![
        ("format", text("lynx-mixer-track")),
        ("version", integer(1)),
        ("track", mixer_to_json(&state)),
    ]))
}

pub fn mixer_track_state_from_json(json: &str) -> Result<MixerTrack, String> {
    let root = Json::from_text(json).ok().ok_or_else(|| "invalid JSON".to_owned())?;
    if as_str(get(&root, "format")) != "lynx-mixer-track" {
        return Err("not a LYNX SHARE mixer track state".into());
    }
    let track = get(&root, "track").ok_or_else(|| "not a LYNX SHARE mixer track state".to_owned())?;
    Ok(mixer_from_json(track))
}

/// Remote snapshots keep model float precision. Ordinary saved files round their numbers; this keeps
/// every digit (the C++ `toJsonExact` / `exactNumbers`).
pub fn to_json_exact(song: &Song) -> String {
    to_json(song, true)
}

// --- more channel members: zones, arp, misc, spectra, FL snapshots ---------------------------------

fn zones_to_json(zones: &[SampleZone]) -> Json {
    arr(zones
        .iter()
        .map(|z| {
            arr(vec![
                text(&z.path),
                integer(z.root_key as i64),
                integer(z.low_key as i64),
                integer(z.high_key as i64),
                integer(z.low_velocity as i64),
                integer(z.high_velocity as i64),
                number(z.tune as f64),
                number(z.gain as f64),
                integer(z.loop_start),
                integer(z.loop_end),
                integer(z.loop_mode as i64),
            ])
        })
        .collect())
}

fn zones_from_json(v: Option<&Json>) -> Vec<SampleZone> {
    let mut out = Vec::new();
    for z in list(v) {
        let Json::Array(a) = z else { continue };
        if a.len() < 8 {
            continue;
        }
        out.push(SampleZone {
            path: as_str(Some(&a[0])),
            root_key: clamp(as_i64(Some(&a[1]), 60) as f64, 0.0, 127.0) as i32,
            low_key: clamp(as_i64(Some(&a[2]), 0) as f64, 0.0, 127.0) as i32,
            high_key: clamp(as_i64(Some(&a[3]), 127) as f64, 0.0, 127.0) as i32,
            low_velocity: clamp(as_i64(Some(&a[4]), 0) as f64, 0.0, 127.0) as i32,
            high_velocity: clamp(as_i64(Some(&a[5]), 127) as f64, 0.0, 127.0) as i32,
            tune: clamp(as_f64(Some(&a[6]), 0.0), -48.0, 48.0) as f32,
            gain: clamp(as_f64(Some(&a[7]), 1.0), 0.0, 4.0) as f32,
            loop_start: as_i64(a.get(8), 0).max(0),
            loop_end: as_i64(a.get(9), 0).max(0),
            loop_mode: clamp(as_i64(a.get(10), 0) as f64, 0.0, 2.0) as i32,
        });
    }
    out
}

fn arp_to_json(a: &lynx_core::song::values::ArpSettings) -> Json {
    obj(vec![
        ("direction", integer(a.direction as i64)),
        ("range", integer(a.range as i64)),
        ("stepBeats", number(a.step_beats as f64)),
        ("gate", number(a.gate as f64)),
        ("repeat", integer(a.repeat as i64)),
        ("chord", arr(a.chord.iter().map(|c| integer(*c as i64)).collect())),
        ("chordSustain", flag(a.chord_sustain)),
        ("slide", flag(a.slide)),
        ("octaveRepeat", integer(a.octave_repeat as i64)),
    ])
}

fn arp_from_json(v: &Json, a: &mut lynx_core::song::values::ArpSettings) {
    a.direction = clamp(as_i64(get(v, "direction"), a.direction as i64) as f64, 0.0, 5.0) as i32;
    a.range = clamp(as_i64(get(v, "range"), a.range as i64) as f64, 1.0, 4.0) as i32;
    a.step_beats = clamp(as_f64(get(v, "stepBeats"), a.step_beats as f64), 1.0 / 192.0, 4.0) as f32;
    a.gate = clamp(as_f64(get(v, "gate"), a.gate as f64), 0.05, 128.0 / 48.0) as f32;
    a.repeat = clamp(as_i64(get(v, "repeat"), a.repeat as i64) as f64, 1.0, 16.0) as i32;
    if let Some(Json::Array(chord)) = get(v, "chord") {
        a.chord = chord.iter().map(|c| clamp(c.loose_f64(), -48.0, 48.0) as i32).collect();
    }
    a.chord_sustain = as_bool(get(v, "chordSustain"), a.chord_sustain);
    a.slide = as_bool(get(v, "slide"), a.slide);
    a.octave_repeat = clamp(as_i64(get(v, "octaveRepeat"), a.octave_repeat as i64) as f64, 0.0, 16.0) as i32;
}

fn misc_to_json(m: &lynx_core::song::channel::ChannelMisc) -> Json {
    let mut o = vec![
        ("shift", number(m.shift_beats as f64)),
        ("gate", number(m.gate_beats as f64)),
        ("fullPorta", flag(m.full_porta)),
        ("mono", flag(m.mono)),
        ("porta", flag(m.porta)),
        ("portaTime", number(m.porta_beats as f64)),
        ("echo", echo_to_json(&m.echo)),
        ("velocityTracking", tracking_to_json(&m.velocity)),
        ("keyTracking", tracking_to_json(&m.key)),
        ("pitchRange", integer(m.pitch_range as i64)),
        ("mainPitch", flag(m.main_pitch)),
        ("rootNote", integer(m.root_note as i64)),
        ("addToKey", flag(m.add_to_key)),
        ("fineTune", number(m.fine_tune as f64)),
    ];
    // FL's Levels adjustment (C++ `misc.levels`): only what differs from neutral.
    if !m.levels.neutral() {
        o.push((
            "levels",
            arr(vec![
                number(m.levels.pan as f64),
                number(m.levels.volume as f64),
                number(m.levels.mod_x as f64),
                number(m.levels.mod_y as f64),
            ]),
        ));
    }
    obj(o)
}

fn misc_from_json(v: &Json, m: &mut lynx_core::song::channel::ChannelMisc) {
    m.shift_beats = clamp(as_f64(get(v, "shift"), m.shift_beats as f64), 0.0, 1.0) as f32;
    m.gate_beats = clamp(as_f64(get(v, "gate"), m.gate_beats as f64), 0.0, 4.0) as f32;
    m.full_porta = as_bool(get(v, "fullPorta"), m.full_porta);
    m.mono = as_bool(get(v, "mono"), m.mono);
    m.porta = as_bool(get(v, "porta"), m.porta);
    m.porta_beats = clamp(as_f64(get(v, "portaTime"), m.porta_beats as f64), 0.0, 8.0) as f32;
    echo_from_json(get(v, "echo"), &mut m.echo);
    tracking_from_json(get(v, "velocityTracking"), &mut m.velocity);
    tracking_from_json(get(v, "keyTracking"), &mut m.key);
    m.pitch_range = as_i64(get(v, "pitchRange"), m.pitch_range as i64).clamp(0, 48) as i32;
    m.main_pitch = as_bool(get(v, "mainPitch"), m.main_pitch);
    m.root_note = as_i64(get(v, "rootNote"), m.root_note as i64).clamp(0, 127) as i32;
    m.add_to_key = as_bool(get(v, "addToKey"), m.add_to_key);
    m.fine_tune = clamp(as_f64(get(v, "fineTune"), m.fine_tune as f64), -100.0, 100.0) as f32;
    if let Some(Json::Array(l)) = get(v, "levels") {
        if l.len() >= 4 {
            m.levels.pan = clamp(l[0].loose_f64(), -1.0, 1.0) as f32;
            m.levels.volume = clamp(l[1].loose_f64(), 0.0, 2.0) as f32;
            m.levels.mod_x = clamp(l[2].loose_f64(), -1.0, 1.0) as f32;
            m.levels.mod_y = clamp(l[3].loose_f64(), -1.0, 1.0) as f32;
        }
    }
}

/// A float array with its trailing zeros dropped (spectra and FL snapshots).
fn floats_to_json(values: &[f32]) -> Json {
    let used = values.iter().rposition(|v| *v != 0.0).map(|i| i + 1).unwrap_or(0);
    arr(values[..used].iter().map(|v| number(*v as f64)).collect())
}

fn ints_to_json(values: &[i32]) -> Json {
    arr(values.iter().map(|v| integer(*v as i64)).collect())
}

fn read_float_vec(v: Option<&Json>) -> Vec<f32> {
    list(v).iter().map(|x| x.loose_f64() as f32).collect()
}

fn read_floats(v: Option<&Json>, out: &mut [f32]) {
    for (i, x) in list(v).iter().take(out.len()).enumerate() {
        out[i] = x.loose_f64() as f32;
    }
}

fn read_ints(v: Option<&Json>, out: &mut Vec<i32>) {
    out.clear();
    out.extend(list(v).iter().map(|x| x.loose_f64() as i32));
}

// --- pattern events, clip grid, playlist tracks ---------------------------------------------------

fn pattern_events_to_json(events: &[PatternEvents]) -> Json {
    arr(events
        .iter()
        .map(|e| {
            obj(vec![
                ("target", target_to_json(&e.target)),
                (
                    "events",
                    arr(e.events.iter().map(|p| arr(vec![integer(p.tick), number(p.value as f64)])).collect()),
                ),
            ])
        })
        .collect())
}

fn pattern_events_from_json(v: Option<&Json>) -> Vec<PatternEvents> {
    let mut out = Vec::new();
    for e in list(v) {
        let mut lane = PatternEvents { target: target_from_json(get(e, "target")), events: Vec::new() };
        for p in list(get(e, "events")) {
            let Json::Array(a) = p else { continue };
            if a.len() >= 2 {
                lane.events.push(lynx_core::song::automation::PatternEvent {
                    tick: as_i64(Some(&a[0]), 0),
                    value: clamp(as_f64(Some(&a[1]), 0.5), 0.0, 1.0) as f32,
                });
            }
        }
        out.push(lane);
    }
    out
}

fn launch_quant_value(q: LaunchQuant) -> i64 {
    match q {
        LaunchQuant::Global => 0,
        LaunchQuant::None => 1,
        LaunchQuant::Bars8 => 2,
        LaunchQuant::Bars4 => 3,
        LaunchQuant::Bars2 => 4,
        LaunchQuant::Bar => 5,
        LaunchQuant::Half => 6,
        LaunchQuant::HalfTriplet => 7,
        LaunchQuant::Quarter => 8,
        LaunchQuant::QuarterTriplet => 9,
        LaunchQuant::Eighth => 10,
        LaunchQuant::EighthTriplet => 11,
        LaunchQuant::Sixteenth => 12,
        LaunchQuant::SixteenthTriplet => 13,
        LaunchQuant::ThirtySecond => 14,
    }
}

fn launch_quant_from(i: i64) -> LaunchQuant {
    match i {
        0 => LaunchQuant::Global,
        1 => LaunchQuant::None,
        2 => LaunchQuant::Bars8,
        3 => LaunchQuant::Bars4,
        4 => LaunchQuant::Bars2,
        5 => LaunchQuant::Bar,
        6 => LaunchQuant::Half,
        7 => LaunchQuant::HalfTriplet,
        8 => LaunchQuant::Quarter,
        9 => LaunchQuant::QuarterTriplet,
        10 => LaunchQuant::Eighth,
        11 => LaunchQuant::EighthTriplet,
        12 => LaunchQuant::Sixteenth,
        13 => LaunchQuant::SixteenthTriplet,
        _ => LaunchQuant::ThirtySecond,
    }
}

fn launch_mode_value(m: LaunchMode) -> i64 {
    match m {
        LaunchMode::Trigger => 0,
        LaunchMode::Gate => 1,
        LaunchMode::Toggle => 2,
        LaunchMode::Repeat => 3,
    }
}

fn launch_mode_from(i: i64) -> LaunchMode {
    match i {
        1 => LaunchMode::Gate,
        2 => LaunchMode::Toggle,
        3 => LaunchMode::Repeat,
        _ => LaunchMode::Trigger,
    }
}

fn clip_grid_to_json(g: &ClipGrid, envelopes: Option<&[i32]>) -> Json {
    let scenes: Vec<Json> = g
        .scenes
        .iter()
        .map(|s| {
            obj(vec![
                ("name", text(&s.name)),
                ("colour", integer(s.colour as i64)),
                ("tempo", number(s.tempo)),
                ("beatsPerBar", integer(s.beats_per_bar as i64)),
                ("beatUnit", integer(s.beat_unit as i64)),
                ("follow", follow_to_json(&s.follow)),
            ])
        })
        .collect();
    let clips: Vec<Json> = g
        .clips
        .iter()
        .filter_map(|c| {
            let index = c.grid_slot;
            if index < 0 || index as usize >= g.slots.len() {
                return None;
            }
            let s = &g.slots[index as usize];
            Some(obj(vec![
                ("scene", integer(s.scene as i64)),
                ("name", text(&s.name)),
                ("colour", integer(s.colour as i64)),
                ("mode", integer(launch_mode_value(s.mode))),
                ("quant", integer(launch_quant_value(s.quant))),
                ("legato", flag(s.legato)),
                ("loop", flag(s.r#loop)),
                ("noStop", flag(s.no_stop)),
                ("blankName", flag(s.blank_name)),
                ("groove", integer(s.groove as i64)),
                ("startMarker", integer(s.start_marker)),
                ("clipScale", arr(vec![flag(s.own_scale), flag(s.scale_on), integer(s.scale_root as i64), integer(s.scale_index as i64)])),
                ("inactive", flag(!s.active)),
                ("follow", follow_to_json(&s.follow)),
                ("clip", arr(vec![clip_to_json_with(c, envelopes)])),
            ]))
        })
        .collect();
    obj(vec![
        ("quant", integer(launch_quant_value(g.global_quant))),
        ("backOnStop", flag(g.back_on_stop)),
        ("followActions", flag(g.follow_actions)),
        ("scenes", arr(scenes)),
        ("clips", arr(clips)),
        ("mixerView", mixer_view_to_json(&g.mixer_view)),
        (
            "cue",
            obj(vec![
                ("mode", flag(g.cue.cue_mode)),
                ("out", integer(g.cue.out as i64)),
                ("outMode", integer(g.cue.out_mode as i64)),
                ("volume", number(g.cue.volume as f64)),
            ]),
        ),
    ])
}

fn clip_grid_from_json(v: Option<&Json>, counts: ClipCounts, envelope_count: usize) -> Option<ClipGrid> {
    let v = v?;
    let mut g = ClipGrid {
        global_quant: launch_quant_from(as_i64(get(v, "quant"), 5)),
        back_on_stop: as_bool(get(v, "backOnStop"), false),
        follow_actions: as_bool(get(v, "followActions"), true),
        ..ClipGrid::default()
    };
    for s in list(get(v, "scenes")) {
        g.scenes.push(ClipGridScene {
            name: as_str(get(s, "name")),
            colour: as_i64(get(s, "colour"), 0) as u32,
            tempo: as_f64(get(s, "tempo"), 0.0),
            beats_per_bar: as_i64(get(s, "beatsPerBar"), 0) as i32,
            beat_unit: as_i64(get(s, "beatUnit"), 4) as i32,
            follow: follow_from_json(get(s, "follow")),
            ..ClipGridScene::default()
        });
    }
    let mut slots: Vec<ClipGridSlot> = Vec::new();
    for s in list(get(v, "slots")) {
        let mut slot = ClipGridSlot {
            scene: as_i64(get(s, "scene"), 0) as i32,
            name: as_str(get(s, "name")),
            colour: as_i64(get(s, "colour"), 0) as u32,
            mode: launch_mode_from(as_i64(get(s, "mode"), 0)),
            quant: launch_quant_from(as_i64(get(s, "quant"), 0)),
            legato: as_bool(get(s, "legato"), false),
            r#loop: as_bool(get(s, "loop"), true),
            no_stop: as_bool(get(s, "noStop"), false),
            blank_name: as_bool(get(s, "blankName"), false),
            groove: as_i64(get(s, "groove"), 0) as u32,
            start_marker: as_i64(get(s, "startMarker"), 0),
            active: !as_bool(get(s, "inactive"), false),
            follow: follow_from_json(get(s, "follow")),
            ..ClipGridSlot::default()
        };
        if let Some(Json::Array(scale)) = get(s, "clipScale") {
            if scale.len() == 4 {
                slot.own_scale = as_bool(Some(&scale[0]), false);
                slot.scale_on = as_bool(Some(&scale[1]), true);
                slot.scale_root = scale[2].loose_f64() as i8;
                slot.scale_index = scale[3].loose_f64() as i16;
            }
        }
        slots.push(slot);
    }
    g.mixer_view = mixer_view_from(get(v, "mixerView"));
    match get(v, "cue") {
        // The C++ object form.
        Some(cue) if cue.as_object().is_some() => {
            g.cue = SessionCue {
                cue_mode: as_bool(get(cue, "mode"), false),
                out: as_i64(get(cue, "out"), lynx_core::song::project::OUTPUT_DEFAULT as i64)
                    .clamp(lynx_core::song::project::OUTPUT_DEFAULT as i64, 255) as i32,
                out_mode: output_mode_from(as_i64(get(cue, "outMode"), 0)),
                volume: clamp(as_f64(get(cue, "volume"), 0.85), 0.0, 1.0) as f32,
            };
        }
        // This port's earlier array form.
        Some(Json::Array(cue)) if cue.len() >= 4 => {
            g.cue = SessionCue {
                cue_mode: cue[0].loose_bool(),
                out: (cue[1].loose_f64() as i64)
                    .clamp(lynx_core::song::project::OUTPUT_DEFAULT as i64, 255) as i32,
                out_mode: output_mode_from(cue[2].loose_f64() as i64),
                volume: cue[3].loose_f64() as f32,
            };
        }
        _ => {}
    }
    // Entries carrying their own slot fields (the C++ `clipGridToVar` shape, one slot per clip,
    // `clip` an array holding the one clip) extend the slot list in order; this port's earlier
    // entries name their slot with `slot`.
    for c in list(get(v, "clips")) {
        let Some(clip_json) = get(c, "clip") else { continue };
        let entries: Vec<Json> = match clip_json {
            Json::Array(items) if items.first().and_then(Json::as_array).is_some() => items.clone(),
            other => vec![other.clone()],
        };
        // The C++ `clipGridFromVar` keeps the entry only when its clip list reads as exactly one clip.
        let kept = clips_from_json(&entries, counts, envelope_count);
        if kept.len() != 1 {
            continue;
        }
        let mut clip = kept.into_iter().next().unwrap().1;
        if get(c, "scene").is_some() {
            let scene = as_i64(get(c, "scene"), 0).clamp(0, 4095) as i32;
            let mut slot = ClipGridSlot {
                scene,
                name: as_str(get(c, "name")),
                colour: as_i64(get(c, "colour"), 0) as u32,
                mode: launch_mode_from(as_i64(get(c, "mode"), 0)),
                quant: launch_quant_from(as_i64(get(c, "quant"), 0)),
                legato: as_bool(get(c, "legato"), false),
                r#loop: as_bool(get(c, "loop"), true),
                no_stop: as_bool(get(c, "noStop"), false),
                blank_name: as_bool(get(c, "blankName"), false),
                groove: as_i64(get(c, "groove"), 0) as u32,
                start_marker: as_i64(get(c, "startMarker"), 0).max(0),
                active: !as_bool(get(c, "inactive"), false),
                follow: follow_from_json(get(c, "follow")),
                ..ClipGridSlot::default()
            };
            if let Some(Json::Array(scale)) = get(c, "clipScale") {
                if scale.len() >= 4 {
                    slot.own_scale = scale[0].loose_bool();
                    slot.scale_on = scale[1].loose_bool();
                    slot.scale_root = clamp(scale[2].loose_f64(), 0.0, 11.0) as i8;
                    slot.scale_index = (scale[3].loose_f64() as i64).max(0) as i16;
                }
            }
            clip.start = 0;
            clip.grid_slot = slots.len() as i16;
            while (g.scenes.len() as i32) <= scene {
                g.scenes.push(ClipGridScene::default());
            }
            slots.push(slot);
        } else {
            clip.grid_slot = as_i64(get(c, "slot"), -1) as i16;
        }
        g.clips.push(clip);
    }
    g.slots = slots;
    if g.scenes.is_empty() {
        g.scenes.push(ClipGridScene::default());
    }
    Some(g)
}

fn playlist_track_mode_value(m: PlaylistTrackMode) -> i64 {
    match m {
        PlaylistTrackMode::Unassigned => 0,
        PlaylistTrackMode::Audio => 1,
        PlaylistTrackMode::Instrument => 2,
    }
}

fn playlist_track_mode_from(i: i64) -> PlaylistTrackMode {
    match i {
        1 => PlaylistTrackMode::Audio,
        2 => PlaylistTrackMode::Instrument,
        _ => PlaylistTrackMode::Unassigned,
    }
}

/// `[[clip index in the saved list, text]...]` for the clips of a list that carry a note
/// (`Clip.note` is 1-based into `Song.clip_notes`), the C++ `playlistClipNotes` rows.
fn clip_notes_rows(clips: &[Clip], notes: &[String]) -> Vec<Json> {
    clips
        .iter()
        .enumerate()
        .filter_map(|(i, c)| {
            let note_text = if c.note > 0 { notes.get((c.note - 1) as usize) } else { None }?;
            (!note_text.is_empty()).then(|| arr(vec![integer(i as i64), text(note_text)]))
        })
        .collect()
}

/// The C++ `clipNotesFromVar`: rows key by the clip's index in the list as saved
/// (`sourceIndex` from `clipsFromVar`), so a note stays on its clip when invalid
/// clips ahead of it were skipped; the last row for an index wins.
fn apply_clip_notes_saved(rows: Option<&Json>, pairs: &mut [(usize, Clip)], notes: &mut Vec<String>) {
    let mut texts: std::collections::BTreeMap<i64, String> = std::collections::BTreeMap::new();
    for row in list(rows) {
        if let Json::Array(a) = row {
            if a.len() >= 2 && a[1].as_str().is_some() {
                let text = a[1].loose_str();
                if !text.is_empty() {
                    texts.insert(a[0].loose_f64() as i64, text.to_owned());
                }
            }
        }
    }
    for (saved, clip) in pairs.iter_mut() {
        if let Some(text) = texts.get(&(*saved as i64)) {
            if notes.len() < 0xffff {
                notes.push(text.clone());
                clip.note = notes.len() as u16;
            }
        }
    }
}

fn playlist_tracks_to_json(tracks: &[PlaylistTrack], clip_notes: &[String], envelopes: Option<&[i32]>) -> Json {
    arr(tracks
        .iter()
        .map(|t| {
            let versions: Vec<Json> = t
                .versions
                .iter()
                .map(|v| {
                    obj(vec![
                        ("name", text(&v.name)),
                        ("hasChain", flag(v.has_chain)),
                        ("clips", arr(v.clips.iter().map(|c| clip_to_json_with(c, envelopes)).collect())),
                        ("clipNotes", arr(clip_notes_rows(&v.clips, clip_notes))),
                        ("lanes", arr(v.lanes.iter().map(|l| arr(vec![integer(l.automation as i64), integer(l.height as i64)])).collect())),
                        ("chain", arr(v.chain.iter().map(effect_to_json).collect())),
                    ])
                })
                .collect();
            obj(vec![
                ("name", text(&t.name)),
                ("muted", flag(t.muted)),
                ("height", integer(t.height as i64)),
                ("colour", integer(t.colour as i64)),
                ("grouped", flag(t.grouped)),
                ("collapsed", flag(t.collapsed)),
                ("nest", integer(t.nest as i64)),
                ("compTrack", flag(t.comp_track)),
                ("takeLane", flag(t.take_lane)),
                ("mode", integer(playlist_track_mode_value(t.mode))),
                ("mixer", integer(t.mixer_track as i64)),
                ("channel", integer(t.channel as i64)),
                ("performance", performance_to_json(&t.performance)),
                ("lanes", arr(t.lanes.iter().map(|l| arr(vec![integer(l.automation as i64), integer(l.height as i64)])).collect())),
                ("hidden", flag(t.hidden)),
                ("pinned", flag(t.pinned)),
                ("folded", flag(t.folded)),
                ("lanesFolded", flag(t.lanes_folded)),
                ("soloLock", flag(t.solo_lock)),
                ("lockedToContent", flag(t.locked_to_content)),
                ("lockedHeight", integer(t.locked_height as i64)),
                ("ownClips", flag(t.own_clips)),
                ("versionArrangement", integer(t.version_arrangement as i64)),
                ("icon", integer(t.icon as i64)),
                ("notes", text(&t.notes)),
                ("activeVersion", integer(t.active_version as i64)),
                ("versions", arr(versions)),
            ])
        })
        .collect())
}

fn playlist_tracks_from_json(v: Option<&Json>, clip_notes: &mut Vec<String>, counts: ClipCounts, envelope_count: usize) -> Vec<PlaylistTrack> {
    let mut out = Vec::new();
    for t in list(v) {
        let mut track = PlaylistTrack {
            name: as_str(get(t, "name")),
            muted: as_bool(get(t, "muted"), false),
            height: as_i64(get(t, "height"), 0) as i32,
            colour: as_i64(get(t, "colour"), 0) as u32,
            grouped: as_bool(get(t, "grouped"), false),
            collapsed: as_bool(get(t, "collapsed"), false),
            nest: as_i64(get(t, "nest"), 0) as i32,
            comp_track: as_bool(get(t, "compTrack"), false),
            take_lane: as_bool(get(t, "takeLane"), false),
            mode: playlist_track_mode_from(as_i64(get(t, "mode"), 0)),
            mixer_track: as_i64(get(t, "mixer"), -1) as i32,
            channel: as_i64(get(t, "channel"), -1) as i32,
            performance: performance_from(get(t, "performance")),
            hidden: as_bool(get(t, "hidden"), false),
            pinned: as_bool(get(t, "pinned"), false),
            folded: as_bool(get(t, "folded"), false),
            lanes_folded: as_bool(get(t, "lanesFolded"), false),
            solo_lock: as_bool(get(t, "soloLock"), false),
            locked_to_content: as_bool(get(t, "lockedToContent"), false),
            locked_height: as_i64(get(t, "lockedHeight"), -1).clamp(-1000, 1000) as i32,
            own_clips: as_bool(get(t, "ownClips"), false),
            version_arrangement: as_i64(get(t, "versionArrangement"), 0).max(0) as i32,
            icon: as_i64(get(t, "icon"), 0) as i32,
            notes: as_str(get(t, "notes")),
            active_version: as_i64(get(t, "activeVersion"), -1) as i32,
            ..PlaylistTrack::default()
        };
        for l in list(get(t, "lanes")) {
            let Json::Array(a) = l else { continue };
            if a.len() >= 2 {
                track.lanes.push(AutomationLane { automation: a[0].loose_f64() as i32, height: a[1].loose_f64() as i32 });
            }
        }
        for v in list(get(t, "versions")) {
            let mut version = TrackVersion {
                name: as_str(get(v, "name")),
                has_chain: as_bool(get(v, "hasChain"), false),
                ..TrackVersion::default()
            };
            let mut pairs = clips_from_json(list(get(v, "clips")), counts, envelope_count);
            apply_clip_notes_saved(get(v, "clipNotes").or_else(|| get(v, "playlistClipNotes")), &mut pairs, clip_notes);
            version.clips = pairs.into_iter().map(|(_, c)| c).collect();
            for l in list(get(v, "lanes")) {
                let Json::Array(a) = l else { continue };
                if a.len() >= 2 {
                    version.lanes.push(AutomationLane { automation: a[0].loose_f64() as i32, height: a[1].loose_f64() as i32 });
                }
            }
            for e in list(get(v, "chain")) {
                if let Some(effect) = effect_from_json(e) {
                    version.chain.push(effect);
                }
            }
            track.versions.push(version);
        }
        out.push(track);
    }
    out
}

/// The C++ root rows this port's own `playlistTracks` objects do not carry: track versions
/// (`playlistTrackVersions`; the active version holds only its name), locks and own-clips flags,
/// and track notes (`playlistTrackNotes`).
fn playlist_versions_from_root(root: &Json, tracks: &mut Vec<PlaylistTrack>, clip_notes: &mut Vec<String>, counts: ClipCounts, envelope_count: usize) {
    for row in list(get(root, "playlistTrackVersions")) {
        let index = as_i64(get(row, "track"), -1);
        let versions = list(get(row, "versions"));
        if !(0..500).contains(&index) || versions.len() < 2 {
            continue;
        }
        let index = index as usize;
        if tracks.len() <= index {
            tracks.resize_with(index + 1, PlaylistTrack::default);
        }
        let track = &mut tracks[index];
        track.versions.clear();
        track.active_version = as_i64(get(row, "active"), 0).clamp(0, versions.len() as i64 - 1) as i32;
        track.version_arrangement = as_i64(get(row, "arrangement"), 0).max(0) as i32;
        for (v, o) in versions.iter().enumerate() {
            let mut version = TrackVersion { name: as_str(get(o, "name")), ..TrackVersion::default() };
            if v as i32 != track.active_version {
                let mut pairs = clips_from_json(list(get(o, "clips")), counts, envelope_count);
                for (_, clip) in pairs.iter_mut() {
                    clip.track = index as i32;
                }
                apply_clip_notes_saved(get(o, "playlistClipNotes"), &mut pairs, clip_notes);
                version.clips = pairs.into_iter().map(|(_, c)| c).collect();
                for l in list(get(o, "lanes")) {
                    if let Json::Array(a) = l {
                        if !a.is_empty() {
                            version.lanes.push(AutomationLane {
                                automation: a[0].loose_f64() as i32,
                                height: if a.len() >= 2 { clamp(a[1].loose_f64(), 0.0, 2000.0) as i32 } else { 0 },
                            });
                        }
                    }
                }
                if get(o, "chain").is_some() {
                    version.has_chain = true;
                    for e in list(get(o, "chain")) {
                        if let Some(effect) = effect_from_json(e) {
                            version.chain.push(effect);
                        }
                    }
                }
            }
            track.versions.push(version);
        }
    }
    for row in list(get(root, "playlistTrackLocks")) {
        if let Json::Array(a) = row {
            if a.len() >= 3 && (0..500).contains(&(a[0].loose_f64() as i64)) {
                let index = a[0].loose_f64() as usize;
                if tracks.len() <= index {
                    tracks.resize_with(index + 1, PlaylistTrack::default);
                }
                tracks[index].locked_to_content = a[1].loose_f64() != 0.0;
                tracks[index].locked_height = clamp(a[2].loose_f64(), -1000.0, 1000.0) as i32;
            }
        }
    }
    for row in list(get(root, "playlistOwnClips")) {
        let index = row.loose_f64() as i64;
        if (0..500).contains(&index) {
            let index = index as usize;
            if tracks.len() <= index {
                tracks.resize_with(index + 1, PlaylistTrack::default);
            }
            tracks[index].own_clips = true;
        }
    }
    for row in list(get(root, "playlistTrackNotes")) {
        if let Json::Array(a) = row {
            if a.len() >= 2 && a[1].as_str().is_some() && (0..500).contains(&(a[0].loose_f64() as i64)) {
                let index = a[0].loose_f64() as usize;
                if tracks.len() <= index {
                    tracks.resize_with(index + 1, PlaylistTrack::default);
                }
                tracks[index].notes = a[1].loose_str().to_owned();
            }
        }
    }
}

// --- modulators and initial values ----------------------------------------------------------------

fn mod_shape_index(s: ModShape) -> i64 {
    match s {
        ModShape::Sine => 0,
        ModShape::Triangle => 1,
        ModShape::SawUp => 2,
        ModShape::SawDown => 3,
        ModShape::Square => 4,
        ModShape::Random => 5,
        ModShape::SmoothRandom => 6,
    }
}

fn mod_shape_from(i: i64) -> ModShape {
    match i {
        1 => ModShape::Triangle,
        2 => ModShape::SawUp,
        3 => ModShape::SawDown,
        4 => ModShape::Square,
        5 => ModShape::Random,
        6 => ModShape::SmoothRandom,
        _ => ModShape::Sine,
    }
}

fn mod_kind_from(i: i64) -> ModKind {
    match i {
        1 => ModKind::Follower,
        2 => ModKind::Envelope,
        3 => ModKind::Steps,
        4 => ModKind::Random,
        5 => ModKind::Macro,
        6 => ModKind::Keytrack,
        7 => ModKind::Velocity,
        _ => ModKind::Lfo,
    }
}

fn modulators_to_json(mods: &[Modulator]) -> Json {
    arr(mods
        .iter()
        .map(|m| {
            let routes: Vec<Json> = m
                .routes
                .iter()
                .map(|r| {
                    let target = match target_to_json(&r.target) {
                        Json::Array(items) => items,
                        _ => Vec::new(),
                    };
                    let mut values = target;
                    values.push(number(r.depth as f64));
                    values.push(number(r.base as f64));
                    arr(values)
                })
                .collect();
            obj(vec![
                ("name", text(&m.name)),
                ("shape", integer(mod_shape_index(m.shape))),
                ("sync", flag(m.sync)),
                ("beats", number(m.beats)),
                ("hz", number(m.hz)),
                ("phase", number(m.phase as f64)),
                ("unipolar", flag(m.unipolar)),
                ("seed", integer(m.seed as i64)),
                ("kind", integer(m.kind as i64)),
                ("host", target_to_json(&m.host)),
                ("input", target_to_json(&m.input)),
                ("attack", number(m.attack as f64)),
                ("decay", number(m.decay as f64)),
                ("sustain", number(m.sustain as f64)),
                ("release", number(m.release as f64)),
                ("gain", number(m.gain as f64)),
                ("steps", arr(m.steps.iter().map(|s| number(*s as f64)).collect())),
                ("glide", number(m.glide as f64)),
                ("smooth", number(m.smooth as f64)),
                ("macroValue", number(m.macro_value as f64)),
                ("routes", arr(routes)),
            ])
        })
        .collect())
}

fn modulators_from_json(v: Option<&Json>, out: &mut Vec<Modulator>) {
    for m in list(v) {
        let mut modulator = Modulator {
            name: as_str(get(m, "name")),
            shape: mod_shape_from(as_i64(get(m, "shape"), 0)),
            sync: as_bool(get(m, "sync"), true),
            beats: as_f64(get(m, "beats"), 4.0),
            hz: as_f64(get(m, "hz"), 1.0),
            phase: as_f64(get(m, "phase"), 0.0) as f32,
            unipolar: as_bool(get(m, "unipolar"), false),
            seed: as_i64(get(m, "seed"), 1) as u32,
            kind: mod_kind_from(as_i64(get(m, "kind"), 0)),
            host: target_from_json(get(m, "host")),
            input: target_from_json(get(m, "input")),
            attack: as_f64(get(m, "attack"), 10.0) as f32,
            decay: as_f64(get(m, "decay"), 300.0) as f32,
            sustain: as_f64(get(m, "sustain"), 0.6) as f32,
            release: as_f64(get(m, "release"), 250.0) as f32,
            gain: as_f64(get(m, "gain"), 0.0) as f32,
            glide: as_f64(get(m, "glide"), 0.0) as f32,
            smooth: as_f64(get(m, "smooth"), 0.0) as f32,
            macro_value: as_f64(get(m, "macroValue"), 0.0) as f32,
            ..Modulator::default()
        };
        for s in list(get(m, "steps")) {
            modulator.steps.push(s.loose_f64() as f32);
        }
        for r in list(get(m, "routes")) {
            let Json::Array(a) = r else { continue };
            if a.len() >= 6 {
                // [kind, index, slot, param, depth, base]
                let target = AutomationTarget {
                    kind: target_kind_from_name(&as_str(Some(&a[0]))),
                    index: as_i64(Some(&a[1]), 0) as i32,
                    slot: as_i64(Some(&a[2]), 0) as i32,
                    param: as_i64(Some(&a[3]), 0) as i32,
                };
                modulator.routes.push(ModRoute {
                    target,
                    depth: a[4].loose_f64() as f32,
                    base: a[5].loose_f64() as f32,
                });
            }
        }
        out.push(modulator);
    }
}

fn initial_values_to_json(values: &[InitialValue]) -> Json {
    arr(values
        .iter()
        .map(|v| {
            let target = match target_to_json(&v.target) {
                Json::Array(items) => items,
                _ => Vec::new(),
            };
            let mut items = target;
            items.push(number(v.value as f64));
            arr(items)
        })
        .collect())
}

fn initial_values_from_json(v: Option<&Json>) -> Vec<InitialValue> {
    let mut out = Vec::new();
    for e in list(v) {
        let Json::Array(a) = e else { continue };
        if a.len() >= 5 {
            out.push(InitialValue {
                target: AutomationTarget {
                    kind: target_kind_from_name(&as_str(Some(&a[0]))),
                    index: as_i64(Some(&a[1]), 0) as i32,
                    slot: as_i64(Some(&a[2]), 0) as i32,
                    param: as_i64(Some(&a[3]), 0) as i32,
                },
                value: a[4].loose_f64() as f32,
            });
        }
    }
    out
}

// --- patcher documents, channel extras, clip follow, playlist performance -------------------------

fn patch_zone_to_json(z: &lynx_core::song::values::RackZone) -> Json {
    arr(vec![integer(z.lo as i64), integer(z.hi as i64), integer(z.fade_lo as i64), integer(z.fade_hi as i64)])
}

fn patch_zone_from(v: Option<&Json>) -> lynx_core::song::values::RackZone {
    let Some(Json::Array(a)) = v else { return Default::default() };
    lynx_core::song::values::RackZone {
        lo: as_i64(a.first(), 0) as i32,
        hi: as_i64(a.get(1), 0) as i32,
        fade_lo: as_i64(a.get(2), 0) as i32,
        fade_hi: as_i64(a.get(3), 0) as i32,
    }
}

fn rack_kind_value(k: lynx_core::song::mixer::RackKind) -> i64 {
    use lynx_core::song::mixer::RackKind;
    match k {
        RackKind::AudioEffect => 0,
        RackKind::Instrument => 1,
        RackKind::MidiEffect => 2,
    }
}

fn rack_kind_from(i: i64) -> lynx_core::song::mixer::RackKind {
    use lynx_core::song::mixer::RackKind;
    match i {
        1 => RackKind::Instrument,
        2 => RackKind::MidiEffect,
        _ => RackKind::AudioEffect,
    }
}

fn rack_chain_to_json(c: &lynx_core::song::mixer::RackChain, drum_pads: bool) -> Json {
    let mut o = vec![
        ("name", text(&c.name)),
        ("active", flag(c.active)),
        ("volume", number(c.volume as f64)),
        ("pan", number(c.pan as f64)),
        ("key", patch_zone_to_json(&c.key)),
        ("velocity", patch_zone_to_json(&c.velocity)),
        ("select", patch_zone_to_json(&c.select)),
        ("nodes", ints_to_json(&c.nodes)),
        ("mixer", integer(c.mixer as i64)),
    ];
    if c.colour >= 0 {
        o.push(("colour", integer(c.colour as i64)));
    }
    if c.solo {
        o.push(("solo", flag(true)));
    }
    if c.gate >= 0 {
        o.push(("gate", integer(c.gate as i64)));
    }
    if drum_pads {
        o.push((
            "pad",
            arr(vec![integer(c.receive as i64), integer(c.play as i64), integer(c.choke as i64), integer(c.audio_to as i64)]),
        ));
        if !c.sends.is_empty() {
            o.push((
                "sends",
                arr(c.sends.iter().map(|s| arr(vec![number(s.level as f64), flag(s.on)])).collect()),
            ));
        }
    }
    obj(o)
}

fn rack_to_json(r: &lynx_core::song::mixer::RackDoc) -> Json {
    use lynx_core::song::mixer::RackTarget;
    let mut o = vec![("kind", integer(rack_kind_value(r.kind)))];
    if !r.name.is_empty() {
        o.push(("name", text(&r.name)));
    }
    o.push(("chains", arr(r.chains.iter().map(|c| rack_chain_to_json(c, r.drum)).collect())));
    if r.drum {
        o.push(("drum", flag(true)));
        if !r.returns.is_empty() {
            o.push(("returns", arr(r.returns.iter().map(|c| rack_chain_to_json(c, false)).collect())));
        }
        o.push((
            "drumView",
            arr(vec![flag(r.show_pads), flag(r.show_io), flag(r.show_sends), flag(r.show_returns), integer(r.pad_scroll as i64)]),
        ));
    }
    let macros: Vec<Json> = r
        .macros
        .iter()
        .map(|m| {
            let mut v = vec![("value", number(m.value as f64))];
            if !m.name.is_empty() {
                v.push(("name", text(&m.name)));
            }
            if m.colour >= 0 {
                v.push(("colour", integer(m.colour as i64)));
            }
            if m.default_value >= 0.0 {
                v.push(("default", number(m.default_value as f64)));
            }
            if m.exclude_from_random {
                v.push(("noRandom", flag(true)));
            }
            if m.exclude_from_variations {
                v.push(("noVariations", flag(true)));
            }
            if !m.mappings.is_empty() {
                v.push((
                    "maps",
                    arr(m
                        .mappings
                        .iter()
                        .map(|x| {
                            arr(vec![
                                integer(match x.target {
                                    RackTarget::Param => 0,
                                    RackTarget::ChainVolume => 1,
                                    RackTarget::ChainPan => 2,
                                    RackTarget::Selector => 3,
                                }),
                                integer(x.node as i64),
                                integer(x.chain as i64),
                                integer(x.param as i64),
                                number(x.min as f64),
                                number(x.max as f64),
                            ])
                        })
                        .collect()),
                ));
            }
            obj(v)
        })
        .collect();
    o.push(("macros", arr(macros)));
    o.push(("shown", integer(r.shown_macros as i64)));
    o.push(("selector", number(r.selector as f64)));
    if r.selector_filters_ctrl {
        o.push(("selectorFiltersCtrl", flag(true)));
    }
    if !r.variations.is_empty() {
        o.push((
            "variations",
            arr(r
                .variations
                .iter()
                .map(|x| {
                    obj(vec![
                        ("name", text(&x.name)),
                        (
                            "values",
                            arr((0..lynx_core::song::mixer::RACK_MACRO_COUNT)
                                .map(|k| number(if x.has[k] { x.values[k] as f64 } else { -1.0 }))
                                .collect()),
                        ),
                    ])
                })
                .collect()),
        ));
    }
    o.push(("selectedVariation", integer(r.selected_variation as i64)));
    if r.morph_on || r.morph_a >= 0 || r.morph_b >= 0 || r.morph != 0.0 || r.glide_ms != 0.0 {
        o.push((
            "morph",
            arr(vec![flag(r.morph_on), integer(r.morph_a as i64), integer(r.morph_b as i64), number(r.morph as f64), number(r.glide_ms as f64)]),
        ));
    }
    if !r.children.is_empty() {
        o.push(("children", ints_to_json(&r.children)));
    }
    o.push((
        "view",
        arr(vec![
            flag(r.show_macros),
            flag(r.show_chains),
            flag(r.show_devices),
            flag(r.show_variations),
            integer(r.zone_editor as i64),
            integer(r.selected_chain as i64),
            flag(r.auto_select),
        ]),
    ));
    obj(o)
}

fn rack_chain_from_json(v: &Json, node_count: i32, pads: bool, drum: bool) -> lynx_core::song::mixer::RackChain {
    use lynx_core::song::mixer::RackChain;
    let node = |x: i64| if x >= 0 && x < i64::from(node_count) { x as i32 } else { -1 };
    let mut c = RackChain::default();
    c.name = as_str(get(v, "name"));
    c.colour = as_i64(get(v, "colour"), -1) as i32;
    c.active = as_bool(get(v, "active"), true);
    c.solo = as_bool(get(v, "solo"), false);
    c.volume = clamp(as_f64(get(v, "volume"), 1.0), 0.0, 2.0) as f32;
    c.pan = clamp(as_f64(get(v, "pan"), 0.0), -1.0, 1.0) as f32;
    if get(v, "key").is_some() {
        c.key = patch_zone_from(get(v, "key"));
    }
    if get(v, "velocity").is_some() {
        c.velocity = patch_zone_from(get(v, "velocity"));
    }
    if get(v, "select").is_some() {
        c.select = patch_zone_from(get(v, "select"));
    }
    c.nodes = list(get(v, "nodes")).iter().map(|n| node(n.loose_f64() as i64)).filter(|n| *n >= 0).collect();
    c.mixer = node(as_i64(get(v, "mixer"), -1));
    c.gate = node(as_i64(get(v, "gate"), -1));
    if pads && drum {
        if let Some(Json::Array(p)) = get(v, "pad") {
            if p.len() >= 4 {
                c.receive = as_i64(Some(&p[0]), -1).clamp(-1, 127) as i32;
                c.play = as_i64(Some(&p[1]), 0).clamp(0, 127) as i32;
                c.choke = as_i64(Some(&p[2]), 0).clamp(0, 4095) as i32;
                c.audio_to = as_i64(Some(&p[3]), -1).max(-1) as i32;
            }
        }
        for s in list(get(v, "sends")) {
            if let Json::Array(a) = s {
                if a.len() >= 2 {
                    c.sends.push(lynx_core::song::mixer::RackSend {
                        level: clamp(a[0].loose_f64(), 0.0, 1.0) as f32,
                        on: a[1].loose_bool(),
                    });
                }
            }
        }
    } else if !pads {
        c.receive = -1;
    }
    c
}

fn rack_from_json(v: &Json, node_count: i32) -> lynx_core::song::mixer::RackDoc {
    use lynx_core::song::mixer::{RACK_MACRO_COUNT, RackKind, RackTarget, RackVariation};
    let mut r = lynx_core::song::mixer::RackDoc::default();
    r.kind = rack_kind_from(as_i64(get(v, "kind"), 0));
    r.name = as_str(get(v, "name"));
    r.drum = as_bool(get(v, "drum"), false) && r.kind == RackKind::Instrument;
    r.chains = list(get(v, "chains")).iter().map(|c| rack_chain_from_json(c, node_count, true, r.drum)).collect();
    if r.drum {
        r.returns = list(get(v, "returns")).iter().map(|c| rack_chain_from_json(c, node_count, false, r.drum)).collect();
        let returns = r.returns.len() as i32;
        for c in &mut r.chains {
            c.sends.resize(returns.max(0) as usize, Default::default());
            if c.audio_to >= returns {
                c.audio_to = -1;
            }
        }
        if let Some(Json::Array(view)) = get(v, "drumView") {
            if view.len() >= 5 {
                r.show_pads = view[0].loose_bool();
                r.show_io = view[1].loose_bool();
                r.show_sends = view[2].loose_bool();
                r.show_returns = view[3].loose_bool();
                r.pad_scroll = as_i64(Some(&view[4]), 0).clamp(0, 4095) as i32;
            }
        }
    }
    for (k, m) in list(get(v, "macros")).iter().take(RACK_MACRO_COUNT).enumerate() {
        let macro_ = &mut r.macros[k];
        macro_.name = as_str(get(m, "name"));
        macro_.colour = as_i64(get(m, "colour"), -1) as i32;
        macro_.value = clamp(as_f64(get(m, "value"), 0.0), 0.0, 127.0) as f32;
        macro_.default_value = clamp(as_f64(get(m, "default"), -1.0), -1.0, 127.0) as f32;
        macro_.exclude_from_random = as_bool(get(m, "noRandom"), false);
        macro_.exclude_from_variations = as_bool(get(m, "noVariations"), false);
        for x in list(get(m, "maps")) {
            if let Json::Array(a) = x {
                if a.len() >= 6 {
                    let target = match as_i64(Some(&a[0]), 0) {
                        1 => RackTarget::ChainVolume,
                        2 => RackTarget::ChainPan,
                        3 => RackTarget::Selector,
                        _ => RackTarget::Param,
                    };
                    let node_raw = a[1].loose_f64() as i64;
                    let node_i = if node_raw >= 0 && node_raw < node_count as i64 { node_raw as i32 } else { -1 };
                    let mapping = lynx_core::song::mixer::RackMapping {
                        target,
                        node: node_i,
                        chain: as_i64(Some(&a[2]), -1).clamp(-1, r.chains.len() as i64 - 1) as i32,
                        param: as_i64(Some(&a[3]), 0).max(0) as i32,
                        min: clamp(a[4].loose_f64(), 0.0, 1.0) as f32,
                        max: clamp(a[5].loose_f64(), 0.0, 1.0) as f32,
                    };
                    if mapping.target != RackTarget::Param || mapping.node >= 0 {
                        macro_.mappings.push(mapping);
                    }
                }
            }
        }
    }
    r.shown_macros = as_i64(get(v, "shown"), 8).clamp(1, RACK_MACRO_COUNT as i64) as i32;
    r.selector = clamp(as_f64(get(v, "selector"), 0.0), 0.0, 127.0) as f32;
    r.selector_filters_ctrl = as_bool(get(v, "selectorFiltersCtrl"), false);
    for x in list(get(v, "variations")) {
        let mut variation = RackVariation::default();
        variation.name = as_str(get(x, "name"));
        for (k, value) in list(get(x, "values")).iter().take(RACK_MACRO_COUNT).enumerate() {
            let value = value.loose_f64() as f32;
            variation.has[k] = value >= 0.0;
            variation.values[k] = if value >= 0.0 { value.clamp(0.0, 127.0) } else { -1.0 };
        }
        r.variations.push(variation);
    }
    let variation_index = |x: i64| if x >= 0 && (x as usize) < r.variations.len() { x as i32 } else { -1 };
    r.selected_variation = variation_index(as_i64(get(v, "selectedVariation"), -1));
    if let Some(Json::Array(m)) = get(v, "morph") {
        if m.len() >= 5 {
            r.morph_on = m[0].loose_bool();
            r.morph_a = variation_index(m[1].loose_f64() as i64);
            r.morph_b = variation_index(m[2].loose_f64() as i64);
            r.morph = clamp(m[3].loose_f64(), 0.0, 1.0) as f32;
            r.glide_ms = clamp(m[4].loose_f64(), 0.0, 60000.0) as f32;
        }
    }
    r.children = list(get(v, "children")).iter().map(|c| c.loose_f64().clamp(0.0, 4095.0) as i32).collect();
    if let Some(Json::Array(view)) = get(v, "view") {
        if view.len() >= 7 {
            r.show_macros = view[0].loose_bool();
            r.show_chains = view[1].loose_bool();
            r.show_devices = view[2].loose_bool();
            r.show_variations = view[3].loose_bool();
            r.zone_editor = as_i64(Some(&view[4]), -1).clamp(-1, 2) as i32;
            let max_chain = (r.chains.len() as i32 - 1).max(0);
            r.selected_chain = as_i64(Some(&view[5]), 0).clamp(0, max_chain as i64) as i32;
            r.auto_select = view[6].loose_bool();
        }
    }
    r
}

fn patcher_to_json(d: &PatcherDoc) -> Json {
    let nodes: Vec<Json> = d
        .nodes
        .iter()
        .map(|n| {
            let mut o = if n.generator {
                vec![("channel", channel_to_json(&n.channel))]
            } else {
                vec![("effect", effect_to_json(&n.effect))]
            };
            o.extend([
                ("label", text(&n.label)),
                ("x", number(n.x as f64)),
                ("y", number(n.y as f64)),
                ("paramIns", ints_to_json(&n.param_ins)),
                ("paramOuts", ints_to_json(&n.param_outs)),
            ]);
            if !n.bus_heads.is_empty() {
                o.push((
                    "busHeads",
                    arr(n
                        .bus_heads
                        .iter()
                        .map(|h| {
                            let mut hv = vec![("bus", integer(h.bus as i64)), ("gain", number(h.gain as f64))];
                            if let Some(head) = &h.head {
                                hv.push(("head", effect_to_json(head)));
                            }
                            obj(hv)
                        })
                        .collect()),
                ));
            }
            obj(o)
        })
        .collect();
    let wires: Vec<Json> = d
        .wires
        .iter()
        .map(|w| {
            let mut values = vec![
                integer(w.kind as i64),
                integer(w.from as i64),
                integer(w.from_port as i64),
                integer(w.to as i64),
                integer(w.to_port as i64),
                number(w.gain as f64),
                flag(w.enabled),
            ];
            values.extend(w.curve.iter().map(|v| number(*v as f64)));
            arr(values)
        })
        .collect();
    let published: Vec<Json> = d
        .published
        .iter()
        .map(|p| {
            let mut values = vec![integer(p.node as i64), integer(p.param as i64), text(&p.name)];
            values.extend(p.curve.iter().map(|v| number(*v as f64)));
            arr(values)
        })
        .collect();
    let surface: Vec<Json> = d
        .surface
        .iter()
        .map(|s| {
            let mut values = vec![
                integer(s.kind as i64),
                text(&s.name),
                number(s.value as f64),
                number(s.value_y as f64),
                number(s.x as f64),
                number(s.y as f64),
            ];
            if s.size != 1.0 || s.midi != lynx_core::song::values::SurfaceMidi::None {
                values.push(number(s.size as f64));
            }
            if s.midi != lynx_core::song::values::SurfaceMidi::None {
                values.push(integer(s.midi as i64));
                values.push(integer(s.midi_number as i64));
                values.push(integer(s.midi_low as i64));
                values.push(integer(s.midi_high as i64));
            }
            arr(values)
        })
        .collect();
    let mut o = vec![
        ("nodes", arr(nodes)),
        ("wires", arr(wires)),
        ("io", arr(vec![
            number(d.input_x as f64),
            number(d.input_y as f64),
            number(d.output_x as f64),
            number(d.output_y as f64),
        ])),
    ];
    if !published.is_empty() {
        o.push(("published", arr(published)));
    }
    if !d.output_tracks.is_empty() {
        o.push(("outputTracks", ints_to_json(&d.output_tracks)));
    }
    if !d.from_midi_ports.is_empty() {
        o.push(("fromMidiPorts", ints_to_json(&d.from_midi_ports)));
    }
    if !d.to_midi_ports.is_empty() {
        o.push(("toMidiPorts", ints_to_json(&d.to_midi_ports)));
    }
    if d.from_notes_hidden {
        o.push(("fromNotesHidden", flag(true)));
    }
    if !surface.is_empty() {
        o.push(("surface", arr(surface)));
        o.push(("surfaceAt", arr(vec![number(d.surface_x as f64), number(d.surface_y as f64)])));
    }
    if d.is_rack() {
        o.push(("rack", rack_to_json(&d.rack[0])));
    }
    obj(o)
}

fn surface_midi_from(value: i64) -> lynx_core::song::values::SurfaceMidi {
    use lynx_core::song::values::SurfaceMidi;
    match value {
        0 => SurfaceMidi::Cc,
        1 => SurfaceMidi::Rpn,
        2 => SurfaceMidi::Nrpn,
        3 => SurfaceMidi::Pressure,
        5 => SurfaceMidi::Note,
        _ => SurfaceMidi::None,
    }
}

fn patcher_from_json(v: &Json) -> PatcherDoc {
    let mut d = PatcherDoc::default();
    for n in list(get(v, "nodes")) {
        let mut node = PatchNode {
            label: as_str(get(n, "label")),
            x: as_f64(get(n, "x"), 0.0) as f32,
            y: as_f64(get(n, "y"), 0.0) as f32,
            ..PatchNode::default()
        };
        if let Some(c) = get(n, "channel") {
            node.generator = true;
            node.channel = channel_from_json(c);
        } else if let Some(effect) = get(n, "effect").and_then(effect_from_json) {
            node.effect = effect;
        } else {
            // an effect from a future version: a pass-through
            node.effect = lynx_core::song::mixer::EffectSlot {
                kind: lynx_core::song::mixer::EffectKind::Utility,
                ..Default::default()
            };
        }
        for p in list(get(n, "paramIns")) {
            node.param_ins.push(p.loose_f64() as i32);
        }
        for p in list(get(n, "paramOuts")) {
            node.param_outs.push(p.loose_f64() as i32);
        }
        for h in list(get(n, "busHeads")) {
            let mut head = lynx_core::song::mixer::BusHead {
                bus: as_i64(get(h, "bus"), 1).clamp(1, 64) as i32,
                gain: clamp(as_f64(get(h, "gain"), 1.0), 0.0, 16.0) as f32,
                head: None,
            };
            if let Some(e) = get(h, "head") {
                head.head = effect_from_json(e);
            }
            node.bus_heads.push(head);
        }
        d.nodes.push(node);
    }
    for w in list(get(v, "wires")) {
        let Json::Array(a) = w else { continue };
        if a.len() < 5 {
            continue;
        }
        let kind = match as_i64(a.first(), 0) {
            1 => PatchWireKind::Midi,
            2 => PatchWireKind::Control,
            _ => PatchWireKind::Audio,
        };
        let mut wire = PatchWire {
            kind,
            from: as_i64(a.get(1), 0) as i32,
            from_port: as_i64(a.get(2), 0) as i32,
            to: as_i64(a.get(3), 0) as i32,
            to_port: as_i64(a.get(4), 0) as i32,
            gain: as_f64(a.get(5), 1.0) as f32,
            enabled: as_bool(a.get(6), true),
            ..PatchWire::default()
        };
        match a.get(7) {
            // a curve saved as one nested array by an earlier build
            Some(Json::Array(curve)) => {
                wire.curve = curve.iter().map(|x| x.loose_f64() as f32).collect();
                wire.zone = as_i64(a.get(8), -1) as i32;
                wire.pan = as_f64(a.get(9), 0.0) as f32;
                wire.gain_source = as_i64(a.get(10), -1) as i32;
            }
            // the C++ form: [kind, from, fromPort, to, toPort, gain, on, curve...]
            _ => wire.curve = a.iter().skip(7).map(|x| x.loose_f64() as f32).collect(),
        }
        d.wires.push(wire);
    }
    for p in list(get(v, "published")) {
        let Json::Array(a) = p else { continue };
        if a.len() >= 3 {
            let mut param = PatchParam { node: as_i64(a.first(), -1) as i32, param: as_i64(a.get(1), 0) as i32, ..PatchParam::default() };
            if let Json::Array(curve) = &a[2] {
                // an earlier build: [node, param, curve, name]
                param.curve = curve.iter().map(|x| x.loose_f64() as f32).collect();
                param.name = a.get(3).map(|x| x.loose_str().to_owned()).unwrap_or_default();
            } else {
                // the C++ form: [node, param, name, curve...]
                param.name = a[2].loose_str().to_owned();
                param.curve = a[3..].iter().map(|x| x.loose_f64() as f32).collect();
            }
            d.published.push(param);
        }
    }
    if let Some(Json::Array(io)) = get(v, "io") {
        if io.len() == 4 {
            d.input_x = io[0].loose_f64() as f32;
            d.input_y = io[1].loose_f64() as f32;
            d.output_x = io[2].loose_f64() as f32;
            d.output_y = io[3].loose_f64() as f32;
        }
    }
    if let Some(Json::Array(io)) = get(v, "input") {
        if io.len() == 2 {
            d.input_x = io[0].loose_f64() as f32;
            d.input_y = io[1].loose_f64() as f32;
        }
    }
    if let Some(Json::Array(io)) = get(v, "output") {
        if io.len() == 2 {
            d.output_x = io[0].loose_f64() as f32;
            d.output_y = io[1].loose_f64() as f32;
        }
    }
    for x in list(get(v, "outputTracks")) {
        d.output_tracks.push(x.loose_f64() as i32);
    }
    for x in list(get(v, "fromMidiPorts")) {
        d.from_midi_ports.push(x.loose_f64() as i32);
    }
    for x in list(get(v, "toMidiPorts")) {
        d.to_midi_ports.push(x.loose_f64() as i32);
    }
    d.from_notes_hidden = as_bool(get(v, "fromNotesHidden"), false);
    for s in list(get(v, "surface")) {
        let Json::Array(a) = s else { continue };
        if a.len() < 6 {
            continue;
        }
        let kind = match as_i64(a.first(), 0) {
            1 => SurfaceControlKind::Slider,
            2 => SurfaceControlKind::Button,
            3 => SurfaceControlKind::CheckBox,
            4 => SurfaceControlKind::Xy,
            _ => SurfaceControlKind::Knob,
        };
        let mut control = SurfaceControl {
            kind,
            name: a[1].loose_str().to_owned(),
            value: a[2].loose_f64() as f32,
            value_y: a[3].loose_f64() as f32,
            x: a[4].loose_f64() as f32,
            y: a[5].loose_f64() as f32,
            ..SurfaceControl::default()
        };
        if a.len() >= 7 {
            control.size = a[6].loose_f64() as f32;
        }
        if a.len() >= 11 {
            // the C++ form: [.., size, midi type, number, low, high]
            control.midi = surface_midi_from(as_i64(a.get(7), -1));
            control.midi_number = a[8].loose_f64() as i32;
            control.midi_low = a[9].loose_f64() as i32;
            control.midi_high = a[10].loose_f64() as i32;
        } else if a.len() == 10 {
            // an earlier build: [.., size, midi number, low, high]
            control.midi_number = a[7].loose_f64() as i32;
            control.midi_low = a[8].loose_f64() as i32;
            control.midi_high = a[9].loose_f64() as i32;
        }
        d.surface.push(control);
    }
    if let Some(Json::Array(at)) = get(v, "surfaceAt") {
        if at.len() == 2 {
            d.surface_x = at[0].loose_f64() as f32;
            d.surface_y = at[1].loose_f64() as f32;
        }
    }
    for z in list(get(v, "zones")) {
        d.zones.push(PatchZone {
            key: patch_zone_from(get(z, "key")),
            velocity: patch_zone_from(get(z, "velocity")),
            select: patch_zone_from(get(z, "select")),
            selector: as_i64(get(z, "selector"), -1) as i32,
            selector_min: as_f64(get(z, "selectorMin"), 0.0) as f32,
            selector_max: as_f64(get(z, "selectorMax"), 1.0) as f32,
            selector_scales_velocity: as_bool(get(z, "scalesVelocity"), false),
            selector_filters_ctrl: as_bool(get(z, "filtersCtrl"), false),
            play_key: as_i64(get(z, "playKey"), -1) as i32,
            choke: as_i64(get(z, "choke"), 0) as i32,
            choke_node: as_i64(get(z, "chokeNode"), 0) as i32,
        });
    }
    if let Some(Json::Array(io)) = get(v, "io") {
        if io.len() == 4 {
            d.input_x = io[0].loose_f64() as f32;
            d.input_y = io[1].loose_f64() as f32;
            d.output_x = io[2].loose_f64() as f32;
            d.output_y = io[3].loose_f64() as f32;
        }
    }
    if let Some(rack) = get(v, "rack") {
        // The saved nodes/wires are kept as written; the C++ recompiles its cables from the RackDoc on load.
        d.rack.push(rack_from_json(rack, d.nodes.size() as i32));
    }
    d
}

fn echo_to_json(e: &lynx_core::song::values::EchoSettings) -> Json {
    arr(vec![
        number(e.feedback as f64),
        number(e.pan as f64),
        number(e.pitch as f64),
        number(e.mod_x as f64),
        number(e.mod_y as f64),
        integer(e.echoes as i64),
        number(e.time_beats as f64),
        flag(e.ping_pong),
        flag(e.fat),
    ])
}

fn echo_from_json(v: Option<&Json>, e: &mut lynx_core::song::values::EchoSettings) {
    let Some(Json::Array(a)) = v else { return };
    if a.len() < 6 {
        return;
    }
    e.feedback = a[0].loose_f64() as f32;
    e.pan = a[1].loose_f64() as f32;
    e.pitch = a[2].loose_f64() as f32;
    e.mod_x = a[3].loose_f64() as f32;
    e.mod_y = a[4].loose_f64() as f32;
    e.echoes = a[5].loose_f64() as i32;
    e.time_beats = a.get(6).map(|x| x.loose_f64() as f32).unwrap_or(e.time_beats);
    e.ping_pong = a.get(7).map(|x| x.loose_bool()).unwrap_or(false);
    e.fat = a.get(8).map(|x| x.loose_bool()).unwrap_or(false);
}

fn tracking_to_json(t: &lynx_core::song::values::NoteTracking) -> Json {
    arr(vec![integer(t.mid as i64), number(t.pan as f64), number(t.mod_x as f64), number(t.mod_y as f64)])
}

fn tracking_from_json(v: Option<&Json>, t: &mut lynx_core::song::values::NoteTracking) {
    if let Some(Json::Array(a)) = v {
        if a.len() >= 4 {
            t.mid = a[0].loose_f64() as i32;
            t.pan = a[1].loose_f64() as f32;
            t.mod_x = a[2].loose_f64() as f32;
            t.mod_y = a[3].loose_f64() as f32;
        }
    }
}

fn follow_to_json(f: &ClipFollow) -> Json {
    arr(vec![
        flag(f.enabled),
        integer(f.a as i64),
        integer(f.b as i64),
        integer(f.chance_a as i64),
        integer(f.chance_b as i64),
        integer(f.jump_a as i64),
        integer(f.jump_b as i64),
        flag(f.linked),
        integer(f.iterations as i64),
        integer(f.ticks),
    ])
}

fn follow_from_json(v: Option<&Json>) -> ClipFollow {
    let mut f = ClipFollow::default();
    let Some(Json::Array(a)) = v else { return f };
    if a.len() < 10 {
        return f;
    }
    f.enabled = a[0].loose_bool();
    f.a = follow_kind_from(a[1].loose_f64() as i64);
    f.b = follow_kind_from(a[2].loose_f64() as i64);
    f.chance_a = a[3].loose_f64() as i32;
    f.chance_b = a[4].loose_f64() as i32;
    f.jump_a = a[5].loose_f64() as i32;
    f.jump_b = a[6].loose_f64() as i32;
    f.linked = a[7].loose_bool();
    f.iterations = (a[8].loose_f64() as i32).max(1);
    f.ticks = (a[9].loose_f64() as i64).max(1);
    f
}

fn follow_kind_from(i: i64) -> FollowKind {
    match i {
        1 => FollowKind::Stop,
        2 => FollowKind::PlayAgain,
        3 => FollowKind::Previous,
        4 => FollowKind::Next,
        5 => FollowKind::First,
        6 => FollowKind::Last,
        7 => FollowKind::Any,
        8 => FollowKind::Other,
        9 => FollowKind::Jump,
        _ => FollowKind::None,
    }
}

fn mixer_view_to_json(v: &SessionMixerView) -> Json {
    arr(vec![
        flag(v.shown),
        flag(v.io),
        flag(v.sends),
        flag(v.volume),
        flag(v.track_options),
        flag(v.returns),
        flag(v.crossfader),
    ])
}

fn mixer_view_from(v: Option<&Json>) -> SessionMixerView {
    let mut m = SessionMixerView::default();
    if let Some(Json::Array(a)) = v {
        if a.len() >= 5 {
            m.shown = a[0].loose_bool();
            m.io = a[1].loose_bool();
            m.sends = a[2].loose_bool();
            m.volume = a[3].loose_bool();
            m.track_options = a[4].loose_bool();
            if a.len() >= 7 {
                m.returns = a[5].loose_bool();
                m.crossfader = a[6].loose_bool();
            }
        }
    }
    m
}

fn output_mode_from(i: i64) -> OutputMode {
    match i {
        1 => OutputMode::MonoSum,
        2 => OutputMode::MonoLeft,
        3 => OutputMode::MonoRight,
        _ => OutputMode::Stereo,
    }
}

fn press_from(i: i64) -> Press {
    match i {
        1 => Press::HoldStop,
        2 => Press::HoldMotion,
        3 => Press::Latch,
        _ => Press::Retrigger,
    }
}

fn motion_from(i: i64) -> Motion {
    match i {
        1 => Motion::OneShot,
        2 => Motion::MarchWrap,
        3 => Motion::MarchStay,
        4 => Motion::MarchStop,
        5 => Motion::Random,
        6 => Motion::ExclusiveRandom,
        _ => Motion::Stay,
    }
}

fn sync_from(i: i64) -> Sync {
    match i {
        1 => Sync::QuarterBeat,
        2 => Sync::HalfBeat,
        3 => Sync::Beat,
        4 => Sync::TwoBeats,
        5 => Sync::FourBeats,
        6 => Sync::AutoLength,
        _ => Sync::Off,
    }
}

fn performance_to_json(p: &TrackPerformance) -> Json {
    arr(vec![
        integer(p.press as i64),
        integer(p.motion as i64),
        integer(p.trigger_sync as i64),
        flag(p.queue),
        flag(p.tolerant),
        integer(p.position_sync as i64),
    ])
}

fn performance_from(v: Option<&Json>) -> TrackPerformance {
    let mut p = TrackPerformance::default();
    if let Some(Json::Array(a)) = v {
        if a.len() >= 6 {
            p.press = press_from(a[0].loose_f64() as i64);
            p.motion = motion_from(a[1].loose_f64() as i64);
            p.trigger_sync = sync_from(a[2].loose_f64() as i64);
            p.queue = a[3].loose_bool();
            p.tolerant = a[4].loose_bool();
            p.position_sync = sync_from(a[5].loose_f64() as i64);
        }
    }
    p
}

// --- the project ------------------------------------------------------------------------------------

/// The project as JSON, compact like the C++ writer's `JSON::toString (..., false)`.
pub fn to_json(song: &Song, stamp_version: bool) -> String {
    let mut root: Vec<(&str, Json)> = vec![
        ("format", text("lynx-project")),
        ("version", integer(CURRENT_VERSION)),
    ];
    if stamp_version {
        root.push(("savedBy", text(SAVED_BY)));
    }
    // Audio clip channels without "clipNoteLegacy" play notes on FL's law (round 190lq).
    root.push(("clipNotes190lq", flag(true)));
    root.push(("bpm", number(song.bpm)));
    root.push(("beatsPerBar", integer(song.beats_per_bar as i64)));
    root.push(("beatUnit", integer(song.beat_unit as i64)));
    root.push(("swing", number(song.swing as f64)));
    if song.chance_seed != 0 {
        root.push(("chanceSeed", integer(song.chance_seed as i64)));
    }
    if song.next_uid != 0 {
        root.push(("nextUid", text(&lynx_core::song::session_ids::to_hex(song.next_uid))));
    }
    if song.arrangements.iter().any(|a| a.uid != 0) {
        let ids: Vec<Json> = song
            .arrangements
            .iter()
            .map(|a| text(&lynx_core::song::session_ids::to_hex(a.uid)))
            .collect();
        root.push(("arrangementUids", arr(ids)));
    }
    root.push(("masterPitch", number(song.master_pitch as f64)));
    root.push(("mainVolume", number(song.main_volume as f64)));
    if !song.data_folder.is_empty() {
        root.push(("dataFolder", text(&song.data_folder)));
    }
    root.push(("currentPattern", integer(song.current_pattern as i64)));

    if !song.info.empty() {
        let mut info = Vec::new();
        for (key, value) in [
            ("title", &song.info.title),
            ("author", &song.info.author),
            ("genre", &song.info.genre),
            ("url", &song.info.url),
            ("comments", &song.info.comments),
        ] {
            if !value.is_empty() {
                info.push((key, text(value)));
            }
        }
        if song.info.show_on_open {
            info.push(("showOnOpen", flag(true)));
        }
        if song.info.created > 0.0 {
            info.push(("created", number(song.info.created)));
        }
        if song.info.work_seconds > 0.0 {
            info.push(("workSeconds", number(song.info.work_seconds)));
        }
        root.push(("info", obj(info)));
    }

    let channels: Vec<Json> = song.channels.iter().map(channel_to_json).collect();
    root.push(("channels", arr(channels)));

    let patterns: Vec<Json> = song.patterns.iter().map(pattern_to_json).collect();
    root.push(("patterns", arr(patterns)));

    let mut envelope_count = 0;
    let mut envelope_remap = lynx_core::song::clipenv::used_order(song, Some(&mut envelope_count));
    // The C++ `usedOrder` visits every stored clip list (`forEachClipList`), track
    // versions included; core's copy stops at the grid. Extend it in the same order:
    // grid first (core already did), then each track's versions. This port's own
    // shape also writes the active version's clips, so scan every version here.
    for track in &song.playlist_tracks {
        for version in &track.versions {
            for c in &version.clips {
                if c.kind == ClipKind::Audio
                    && c.envelope >= 0
                    && (c.envelope as usize) < envelope_remap.len()
                    && envelope_remap[c.envelope as usize] < 0
                {
                    envelope_remap[c.envelope as usize] = envelope_count;
                    envelope_count += 1;
                }
            }
        }
    }
    let envelopes: Option<&[i32]> = if envelope_count > 0 { Some(&envelope_remap) } else { None };
    if let Some(remap) = envelopes {
        root.push(("clipEnvelopes", clip_envelopes_to_json(song, remap, envelope_count)));
    }
    let clips: Vec<Json> = song.playlist.iter().map(|c| clip_to_json_with(c, envelopes)).collect();
    root.push(("playlist", arr(clips)));
    let playlist_notes = clip_notes_rows(song.playlist.as_slice(), &song.clip_notes);
    if !playlist_notes.is_empty() {
        root.push(("playlistClipNotes", arr(playlist_notes)));
    }

    let mixer: Vec<Json> = song.mixer.iter().map(mixer_to_json).collect();
    root.push(("mixer", arr(mixer)));

    if !song.automations.is_empty() {
        let automations: Vec<Json> = song.automations.iter().map(automation_to_json).collect();
        root.push(("automations", arr(automations)));
    }
    if song.arrangements.len() > 1
        || song
            .arrangements
            .iter()
            .any(|a| !a.markers.is_empty() || !a.sections.is_empty() || !a.chords.is_empty() || !a.clips.is_empty())
    {
        let arrangements: Vec<Json> = song.arrangements.iter().map(arrangement_to_json).collect();
        root.push(("arrangements", arr(arrangements)));
        root.push(("currentArrangement", integer(song.current_arrangement as i64)));
    }
    if !song.grooves.grooves.is_empty() {
        root.push(("grooves", groove_pool_to_json(&song.grooves)));
    }
    if !song.video_tracks.is_empty() || song.video != VideoSettings::default() {
        root.push(("video", video_to_json(&song.video, &song.video_tracks)));
    }
    if song.adr != AdrSession::default() {
        root.push(("adr", adr_to_json(&song.adr)));
    }
    if !song.ara_documents.is_empty() {
        root.push(("araDocuments", ara_to_json(&song.ara_documents)));
    }
    if !song.session.empty() {
        root.push(("session", session_to_json(&song.session)));
    }
    if let Some(grid) = &song.clip_grid {
        root.push(("clipGrid", clip_grid_to_json(grid, envelopes)));
    }
    if !song.playlist_tracks.is_empty() {
        root.push(("playlistTracks", playlist_tracks_to_json(&song.playlist_tracks, &song.clip_notes, envelopes)));
    }
    if !song.modulators.is_empty() {
        root.push(("modulators", modulators_to_json(&song.modulators)));
    }
    if !song.vcas.is_empty() {
        let vcas: Vec<Json> = song
            .vcas
            .iter()
            .map(|v| {
                let mut o = vec![("name", text(&v.name))];
                if v.colour != 0 {
                    o.push(("colour", text(&format!("{:06x}", v.colour & 0xFFFFFF))));
                }
                o.push(("level", number(v.level as f64)));
                if v.muted {
                    o.push(("muted", flag(true)));
                }
                o.push(("members", arr(v.members.iter().map(|m| integer(*m as i64)).collect())));
                if v.parent >= 0 {
                    o.push(("parent", integer(v.parent as i64)));
                }
                obj(o)
            })
            .collect();
        root.push(("vcas", arr(vcas)));
    }
    if !song.initial_values.is_empty() {
        root.push(("initialValues", initial_values_to_json(&song.initial_values)));
    }

    root.push(("mode", text(if song.mode == PlayMode::Song { "song" } else { "pattern" })));
    if song.loop_start != 0 || song.loop_end != 0 {
        root.push(("loop", arr(vec![integer(song.loop_start), integer(song.loop_end)])));
    }
    if song.loop_off {
        root.push(("loopOff", flag(true)));
    }
    if song.export_markers {
        root.push(("exportMarkers", flag(true)));
    }
    if !song.tracker.is_default() {
        root.push(("tracker", tracker_to_json(&song.tracker)));
    }
    if !song.project_id.is_empty() {
        root.push(("projectId", text(&song.project_id)));
    }
    root.push(("clipFadesPerClip", flag(true)));
    json_text(&obj(root))
}

fn channel_to_json(c: &ChannelDef) -> Json {
    let mut o = vec![
        ("name", text(&c.name)),
        ("instrument", text(instrument_id(c.instrument))),
        ("volume", number(c.volume as f64)),
        ("pan", number(c.pan as f64)),
        ("muted", flag(c.muted)),
        ("mixer", integer(c.mixer_track as i64)),
    ];
    if c.uid != 0 {
        o.push(("uid", text(&format!("{:016x}", c.uid))));
    }
    if !c.patcher.empty() {
        o.push(("patcher", patcher_to_json(&c.patcher)));
    }
    if !c.sample_path.is_empty() {
        o.push(("sample", text(&c.sample_path)));
    }
    if c.max_polyphony > 0 {
        o.push(("maxPolyphony", integer(c.max_polyphony as i64)));
    }
    if c.colour != 0 {
        o.push(("colour", text(&format!("{:06x}", c.colour & 0xFFFFFF))));
    }
    if !c.plugin_state.is_empty() {
        o.push(("pluginState", text(&base64_encode(c.plugin_state.vec()))));
    }
    if !c.controller_state.is_empty() {
        o.push(("controllerState", text(&base64_encode(&c.controller_state))));
    }
    if !c.model_params.is_empty() {
        let values: Vec<String> = c.model_params.iter().map(|v| format!("{v}")).collect();
        o.push(("modelParams", text(&values.join(" "))));
    }
    if c.engine_rev != 0 {
        o.push(("engineRev", integer(c.engine_rev as i64)));
    }
    if c.swing_mix != 1.0 {
        o.push(("swingMix", number(c.swing_mix as f64)));
    }
    if c.group >= 0 {
        o.push(("group", integer(c.group as i64)));
    }
    if !c.key_labels.is_empty() {
        let labels: Vec<(String, Json)> =
            c.key_labels.iter().map(|(key, label)| (key.to_string(), text(label))).collect();
        o.push(("keyLabels", obj(labels)));
    }
    o.push(("samplerSettings", sampler_to_json(&c.sampler)));
    o.push(("synthSettings", synth_to_json(&c.synth)));
    if !c.zones.is_empty() {
        o.push(("zones", zones_to_json(&c.zones)));
    }
    if c.arp.enabled() {
        o.push((
            "arp",
            arr(vec![
                integer(c.arp.direction as i64),
                integer(c.arp.range as i64),
                number(c.arp.step_beats as f64),
                number(c.arp.gate as f64),
                integer(c.arp.repeat as i64),
            ]),
        ));
        o.push((
            "arpFl",
            obj(vec![
                ("chord", arr(c.arp.chord.iter().map(|x| integer(*x as i64)).collect())),
                ("chordSustain", flag(c.arp.chord_sustain)),
                ("slide", flag(c.arp.slide)),
                ("octaveRepeat", integer(c.arp.octave_repeat as i64)),
            ]),
        ));
    }
    o.push(("misc", misc_to_json(&c.misc)));
    if !c.layer.children.is_empty() || c.layer.random || c.layer.crossfade || c.layer.sequential || c.layer.fade != 0.0 {
        o.push((
            "layer",
            obj(vec![
                ("children", ints_to_json(&c.layer.children)),
                ("random", flag(c.layer.random)),
                ("crossfade", flag(c.layer.crossfade)),
                ("sequential", flag(c.layer.sequential)),
                ("fade", number(c.layer.fade as f64)),
            ]),
        ));
    }
    if c.simple_pad.index >= 0 {
        o.push((
            "simplePad",
            arr(vec![
                integer(c.simple_pad.index as i64),
                integer(c.simple_pad.mode as i64),
                number(c.simple_pad.tone as f64),
                number(c.simple_pad.release as f64),
                integer(c.simple_pad.group as i64),
                integer(c.simple_pad.colour as i64),
            ]),
        ));
    }
    if c.ara.active() {
        o.push(("ara", arr(vec![text(&c.ara.plugin_id), text(&c.ara.plugin_name)])));
    }
    if !c.poly_edit.is_empty() {
        o.push(("polyEdit", text(&base64_encode(&c.poly_edit))));
    }
    o.push(("plugin", plugin_to_json(&c.plugin)));
    obj(o)
}

fn channel_from_json(v: &Json) -> ChannelDef {
    let mut c = ChannelDef::default();
    c.name = as_str(get(v, "name"));
    c.instrument = instrument_from_id(&as_str(get(v, "instrument")));
    c.volume = clamp(as_f64(get(v, "volume"), 0.8), 0.0, 1.0) as f32;
    c.pan = clamp(as_f64(get(v, "pan"), 0.0), -1.0, 1.0) as f32;
    c.muted = as_bool(get(v, "muted"), false);
    c.uid = get(v, "uid").map(|x| u64::from_str_radix(x.loose_str(), 16).unwrap_or(0)).unwrap_or(0);
    if let Some(p) = get(v, "patcher") {
        c.patcher = patcher_from_json(p);
    }
    c.mixer_track = as_i64(get(v, "mixer"), 0) as i32;
    c.sample_path = as_str(get(v, "sample"));
    c.max_polyphony = as_i64(get(v, "maxPolyphony"), 0).clamp(0, 128) as i32;
    if let Some(colour) = get(v, "colour") {
        c.colour = 0xFF00_0000 | u32::from_str_radix(colour.loose_str(), 16).unwrap_or(0);
    }
    if let Some(state) = base64_decode(&as_str(get(v, "pluginState"))) {
        c.plugin_state = lynx_core::cowvector::CowVector::from_vec(state);
    }
    c.controller_state = base64_decode(&as_str(get(v, "controllerState"))).unwrap_or_default();
    for value in as_str(get(v, "modelParams")).split_whitespace() {
        if let Ok(f) = value.parse::<f32>() {
            c.model_params.push(f);
        }
    }
    c.engine_rev = as_i64(get(v, "engineRev"), 0) as i32;
    c.swing_mix = clamp(as_f64(get(v, "swingMix"), 1.0), 0.0, 1.0) as f32;
    c.group = as_i64(get(v, "group"), -1) as i32;
    if let Some(Json::Object(labels)) = get(v, "keyLabels") {
        for (key, value) in labels {
            let number = key.parse::<i32>().unwrap_or(0);
            let label = value.loose_str().trim();
            if (0..128).contains(&number) && !label.is_empty() {
                c.key_labels.insert(number, label.to_owned());
            }
        }
    }
    if let Some(s) = get(v, "samplerSettings") {
        sampler_from_json(s, &mut c.sampler);
    }
    if let Some(s) = get(v, "synthSettings") {
        synth_from_json(s, &mut c.synth);
    }
    c.zones = zones_from_json(get(v, "zones"));
    match get(v, "arp") {
        Some(Json::Array(a)) if a.len() >= 5 => {
            c.arp.direction = clamp(a[0].loose_f64(), 0.0, 5.0) as i32;
            c.arp.range = clamp(a[1].loose_f64(), 1.0, 4.0) as i32;
            c.arp.step_beats = clamp(a[2].loose_f64(), 1.0 / 192.0, 4.0) as f32;
            c.arp.gate = clamp(a[3].loose_f64(), 0.05, 128.0 / 48.0) as f32;
            c.arp.repeat = clamp(a[4].loose_f64(), 1.0, 16.0) as i32;
        }
        // an earlier build wrote the whole object here
        Some(arp) => arp_from_json(arp, &mut c.arp),
        None => {}
    }
    if let Some(fl) = get(v, "arpFl") {
        if let Some(Json::Array(chord)) = get(fl, "chord") {
            c.arp.chord = chord.iter().map(|x| clamp(x.loose_f64(), -48.0, 48.0) as i32).collect();
        }
        c.arp.chord_sustain = as_bool(get(fl, "chordSustain"), c.arp.chord_sustain);
        c.arp.slide = as_bool(get(fl, "slide"), c.arp.slide);
        c.arp.octave_repeat = clamp(as_i64(get(fl, "octaveRepeat"), c.arp.octave_repeat as i64) as f64, 0.0, 16.0) as i32;
    }
    if let Some(m) = get(v, "misc") {
        misc_from_json(m, &mut c.misc);
    }
    echo_from_json(get(v, "echo"), &mut c.misc.echo);
    if let Some(t) = get(v, "miscTracking") {
        tracking_from_json(get(t, "velocity"), &mut c.misc.velocity);
        tracking_from_json(get(t, "key"), &mut c.misc.key);
    }
    if let Some(l) = get(v, "layer") {
        c.layer.children = list(get(l, "children")).iter().map(|x| x.loose_f64() as i32).collect();
        c.layer.random = as_bool(get(l, "random"), false);
        c.layer.crossfade = as_bool(get(l, "crossfade"), false);
        c.layer.sequential = as_bool(get(l, "sequential"), false);
        c.layer.fade = as_f64(get(l, "fade"), 0.0) as f32;
    }
    if let Some(Json::Array(sp)) = get(v, "simplePad") {
        if sp.len() >= 6 && sp[0].loose_f64() >= 0.0 {
            c.simple_pad.index = sp[0].loose_f64() as i32;
            c.simple_pad.mode = sp[1].loose_f64() as u8;
            c.simple_pad.tone = sp[2].loose_f64() as f32;
            c.simple_pad.release = sp[3].loose_f64() as f32;
            c.simple_pad.group = sp[4].loose_f64() as i32;
            c.simple_pad.colour = sp[5].loose_f64() as i32;
        }
    }
    if let Some(Json::Array(ara)) = get(v, "ara") {
        if ara.len() >= 2 {
            c.ara.plugin_id = ara[0].loose_str().to_owned();
            c.ara.plugin_name = ara[1].loose_str().to_owned();
        }
    }
    c.poly_edit = base64_decode(&as_str(get(v, "polyEdit"))).unwrap_or_default();
    if let Some(p) = get(v, "plugin") {
        c.plugin = plugin_from_json(p);
    }
    c
}

fn pattern_to_json(p: &Pattern) -> Json {
    let mut o = vec![("name", text(&p.name))];
    if p.uid != 0 {
        o.push(("uid", text(&format!("{:016x}", p.uid))));
    }
    if p.loop_mode != lynx_core::song::pattern::RackLoopMode::Steps {
        o.push(("loopMode", integer(p.loop_mode as i64)));
    }
    if !p.loop_starter_genre.is_empty() {
        o.push(("loopStarterGenre", text(&p.loop_starter_genre)));
    }
    if p.length_ticks > 0 {
        o.push(("length", integer(p.length_ticks)));
    }
    if p.draft_length && p.length_ticks > 0 {
        o.push(("draftLength", flag(true)));
    }
    if p.colour != 0 {
        o.push(("colour", text(&format!("{:06x}", p.colour & 0xFFFFFF))));
    }
    if p.loop_on {
        o.push(("loopOn", flag(true)));
    }
    if p.track_clip {
        o.push(("trackClip", flag(true)));
    }
    if !p.channel_loops.is_empty() {
        o.push((
            "channelLoops",
            arr(p.channel_loops.iter().map(|l| arr(vec![integer(l.channel as i64), integer(l.setting as i64)])).collect()),
        ));
    }
    let mut held = Vec::new();
    let notes: Vec<Json> = p
        .notes
        .iter()
        .enumerate()
        .map(|(i, n)| {
            if n.held {
                held.push(integer(i as i64));
            }
            note_to_json(n)
        })
        .collect();
    o.push(("notes", arr(notes)));
    if !held.is_empty() {
        o.push(("heldNotes", arr(held)));
    }
    if !p.auto_notes.is_empty() {
        o.push(("autoNotes", arr(p.auto_notes.iter().map(auto_note_to_json).collect())));
    }
    if !p.events.is_empty() {
        o.push(("events", pattern_events_to_json(&p.events)));
    }
    if !p.markers.is_empty() {
        if let Json::Object(members) = markers_to_json(&p.markers) {
            for (key, value) in members {
                match key.as_str() {
                    "markers" => o.push(("markers", value)),
                    "markerNotes" => o.push(("markerNotes", value)),
                    "markerKeys" => o.push(("markerKeys", value)),
                    _ => {}
                }
            }
        }
    }
    obj(o)
}

fn pattern_from_json(v: &Json, channel_count: usize) -> Pattern {
    let mut p = Pattern::default();
    p.name = as_str(get(v, "name"));
    p.length_ticks = as_i64(get(v, "length"), 0).max(0);
    p.draft_length = p.length_ticks > 0 && as_bool(get(v, "draftLength"), false);
    if let Some(colour) = get(v, "colour") {
        p.colour = 0xFF00_0000 | u32::from_str_radix(colour.loose_str(), 16).unwrap_or(0);
    }
    p.uid = get(v, "uid").map(|x| u64::from_str_radix(x.loose_str(), 16).unwrap_or(0)).unwrap_or(0);
    p.loop_mode = match as_i64(get(v, "loopMode"), 1) {
        2 => lynx_core::song::pattern::RackLoopMode::All,
        3 => lynx_core::song::pattern::RackLoopMode::Advanced,
        _ => lynx_core::song::pattern::RackLoopMode::Steps,
    };
    p.loop_starter_genre = as_str(get(v, "loopStarterGenre"));
    p.loop_on = as_bool(get(v, "loopOn"), false);
    p.track_clip = as_bool(get(v, "trackClip"), false);
    for l in list(get(v, "channelLoops")) {
        let Json::Array(a) = l else { continue };
        if a.len() >= 2 && a[0].loose_f64() >= 0.0 {
            p.channel_loops.push(lynx_core::song::pattern::ChannelLoop {
                channel: a[0].loose_f64() as i32,
                setting: a[1].loose_f64() as i32,
            });
        }
    }
    let mut held_at: Vec<i64> = list(get(v, "heldNotes")).iter().map(|x| x.loose_f64() as i64).collect();
    held_at.sort_unstable();
    for (note_at, n) in list(get(v, "notes")).iter().enumerate() {
        if let Some(mut note) = note_from_json(n) {
            note.held = held_at.binary_search(&(note_at as i64)).is_ok();
            if note.channel >= 0 && (note.channel as usize) < channel_count {
                p.notes.push(note);
            }
        }
    }
    for n in list(get(v, "autoNotes")) {
        let Some(items) = n.as_array() else { continue };
        if items.len() < 5 || as_i64(Some(&items[2]), -1) < 0 {
            continue;
        }
        let mut note = Note::default();
        note.start = as_i64(Some(&items[0]), 0).max(0);
        note.length = as_i64(Some(&items[1]), 0).max(0);
        note.channel = as_i64(Some(&items[2]), 0) as i32;
        note.key = clamp(as_i64(Some(&items[3]), 60) as f64, 0.0, 127.0) as i32;
        note.velocity = clamp(as_f64(Some(&items[4]), 0.78), 0.0, 1.0) as f32;
        note.muted = items.len() >= 6 && as_bool(Some(&items[5]), false);
        p.auto_notes.push(note);
    }
    p.events = pattern_events_from_json(get(v, "events"));
    markers_from_json(v, &mut p.markers);
    p.sort_notes();
    p
}

fn auto_note_to_json(n: &Note) -> Json {
    let mut values = vec![
        integer(n.start),
        integer(n.length),
        integer(n.channel as i64),
        integer(n.key as i64),
        number(n.velocity as f64),
    ];
    if n.muted {
        values.push(flag(true));
    }
    arr(values)
}

fn curve_point_to_json(pt: &AutomationPoint) -> Json {
    let mut p = vec![integer(pt.tick), number(pt.value as f64)];
    if pt.mode == AutomationPoint::LEGACY_CURVE || (pt.mode == 0 && pt.tension == 0.0) {
        p.push(number(pt.tension as f64));
    } else {
        p.push(number(pt.tension as f64));
        p.push(integer(pt.mode as i64));
    }
    arr(p)
}

fn curve_point_from_json(pt: &Json) -> Option<AutomationPoint> {
    let items = match pt {
        Json::Array(items) if items.len() >= 2 => items,
        _ => return None,
    };
    let tension = if items.len() >= 3 { clamp(items[2].loose_f64(), -1.0, 1.0) as f32 } else { 0.0 };
    let mode = if items.len() >= 4 {
        clamp(items[3].loose_f64(), 0.0, (lynx_core::flcurve::MODE_COUNT - 1) as f64) as u8
    } else if items.len() >= 3 && items[2].loose_f64() != 0.0 {
        AutomationPoint::LEGACY_CURVE
    } else {
        0
    };
    Some(AutomationPoint {
        tick: items[0].loose_f64() as i64,
        value: clamp(items[1].loose_f64(), 0.0, 1.0) as f32,
        tension,
        mode,
    })
}

fn curve_points_from_json(v: Option<&Json>) -> Vec<AutomationPoint> {
    let mut out: Vec<AutomationPoint> = list(v).iter().filter_map(curve_point_from_json).collect();
    out.sort_by_key(|p| p.tick);
    out
}

fn clip_envelopes_to_json(song: &Song, remap: &[i32], count: i32) -> Json {
    let mut used: Vec<Option<&lynx_core::song::links::ClipEnvelope>> = vec![None; count.max(0) as usize];
    for (i, target) in remap.iter().enumerate() {
        if *target >= 0 && (*target as usize) < used.len() {
            used[*target as usize] = song.clip_envelopes.get(i);
        }
    }
    arr(used
        .iter()
        .map(|e| {
            let mut o = Vec::new();
            if let Some(e) = e {
                if !e.volume.is_empty() {
                    o.push(("volume", arr(e.volume.iter().map(curve_point_to_json).collect())));
                }
                if !e.pan.is_empty() {
                    o.push(("pan", arr(e.pan.iter().map(curve_point_to_json).collect())));
                }
                if e.shown != 0 {
                    o.push(("shown", integer(e.shown as i64)));
                }
            }
            obj(o)
        })
        .collect())
}

fn clip_envelopes_from_json(v: Option<&Json>) -> Vec<lynx_core::song::links::ClipEnvelope> {
    list(v)
        .iter()
        .map(|o| lynx_core::song::links::ClipEnvelope {
            volume: curve_points_from_json(get(o, "volume")),
            pan: curve_points_from_json(get(o, "pan")),
            shown: clamp(as_i64(get(o, "shown"), 0) as f64, 0.0, 2.0) as u8,
        })
        .collect()
}

fn note_to_json(n: &Note) -> Json {
    let mut values = vec![
        integer(n.start),
        integer(n.length),
        integer(n.channel as i64),
        integer(n.key as i64),
        number(n.velocity as f64),
    ];
    // The C++ `chanced` uses exactNumbers (always true for remote snapshots).
    let extended = n.ratchets != 0 || n.ratchet_velocity != 0.0 || n.condition != 0 || n.cycle != 0 || n.cycle_mask != 0;
    let repeated = n.repeat != 0 || extended;
    let curved = n.curves.has();
    let chanced = n.has_chance() || n.chance_one || curved || repeated;
    let extra = n.release != 0.5 || n.mod_x != 0.5 || n.mod_y != 0.5 || n.colour != 0 || n.group != 0 || chanced;
    if n.pan != 0.0 || n.fine_pitch != 0.0 || n.muted || n.slide || n.porta || extra {
        values.push(number(n.pan as f64));
        values.push(number(n.fine_pitch as f64));
        values.push(flag(n.muted));
        values.push(flag(n.slide));
        if n.porta || extra {
            values.push(flag(n.porta));
        }
        if extra {
            values.push(number(n.release as f64));
            values.push(number(n.mod_x as f64));
            values.push(number(n.mod_y as f64));
        }
        if n.colour != 0 || n.group != 0 || chanced {
            values.push(integer(n.colour as i64));
        }
        if n.group != 0 || chanced {
            values.push(integer(n.group as i64));
        }
        if chanced {
            values.push(number(n.chance as f64));
            values.push(number(n.velocity_range as f64));
            values.push(integer(n.chance_group as i64));
            values.push(flag(n.chance_one));
        }
        if curved {
            let c = n.curves.get().unwrap();
            let mut lanes = Vec::new();
            for lane in 0..lynx_core::notecurves::NOTE_CURVE_LANE_COUNT {
                let mut points = Vec::new();
                for q in &c.lanes[lane] {
                    points.push(number(q.tick as f64));
                    points.push(number(q.value as f64));
                }
                lanes.push(arr(points));
            }
            values.push(arr(lanes));
        } else if repeated {
            values.push(Json::Null);
        }
        if repeated {
            values.push(integer(n.repeat as i64));
        }
        if extended {
            values.push(integer(n.ratchets as i64));
            values.push(number(n.ratchet_velocity as f64));
            values.push(integer(n.condition as i64));
            values.push(integer(n.cycle as i64));
            values.push(integer(n.cycle_mask as i64));
        }
    }
    arr(values)
}

fn note_from_json(v: &Json) -> Option<Note> {
    let items = match v {
        Json::Array(items) if items.len() >= 5 => items,
        _ => return None,
    };
    let mut n = Note::default();
    n.start = as_i64(Some(&items[0]), 0);
    n.length = as_i64(Some(&items[1]), 1).max(1);
    n.channel = as_i64(Some(&items[2]), 0) as i32;
    n.key = clamp(as_i64(Some(&items[3]), 60) as f64, 0.0, 127.0) as i32;
    n.velocity = clamp(as_f64(Some(&items[4]), 0.78), 0.0, 1.0) as f32;
    if items.len() >= 8 {
        n.pan = clamp(as_f64(Some(&items[5]), 0.0), -1.0, 1.0) as f32;
        n.fine_pitch = clamp(as_f64(Some(&items[6]), 0.0), -120.0, 120.0) as f32;
        n.muted = as_bool(Some(&items[7]), false);
        n.slide = items.len() >= 9 && as_bool(Some(&items[8]), false);
        n.porta = items.len() >= 10 && as_bool(Some(&items[9]), false);
        if items.len() >= 13 {
            n.release = clamp(as_f64(Some(&items[10]), 0.5), 0.0, 1.0) as f32;
            n.mod_x = clamp(as_f64(Some(&items[11]), 0.5), 0.0, 1.0) as f32;
            n.mod_y = clamp(as_f64(Some(&items[12]), 0.5), 0.0, 1.0) as f32;
        }
        if items.len() >= 14 {
            n.colour = clamp(as_i64(Some(&items[13]), 0) as f64, 0.0, (lynx_core::song::note::NOTE_COLOUR_COUNT - 1) as f64) as i32;
        }
        if items.len() >= 15 {
            n.group = as_i64(Some(&items[14]), 0).max(0) as i32;
        }
        if items.len() >= 19 {
            n.chance = clamp(as_f64(Some(&items[15]), 1.0), 0.0, 1.0) as f32;
            n.velocity_range = clamp(as_f64(Some(&items[16]), 0.0), -1.0, 1.0) as f32;
            n.chance_group = as_i64(Some(&items[17]), 0).max(0) as i32;
            n.chance_one = as_bool(Some(&items[18]), false);
        }
        if items.len() >= 20 {
            if let Json::Array(lanes) = &items[19] {
                let mut curves = lynx_core::notecurves::NoteCurves::default();
                for lane in 0..lynx_core::notecurves::NOTE_CURVE_LANE_COUNT.min(lanes.len()) {
                    if let Json::Array(points) = &lanes[lane] {
                        let mut i = 0;
                        while i + 1 < points.len() && i / 2 < lynx_core::notecurves::MAX_POINTS {
                            curves.lanes[lane].push(lynx_core::notecurves::NoteCurvePoint {
                                tick: points[i].loose_f64() as f32,
                                value: points[i + 1].loose_f64() as f32,
                            });
                            i += 2;
                        }
                    }
                }
                n.curves.set(curves);
            }
        }
        if items.len() >= 21 {
            n.repeat = clamp(as_i64(Some(&items[20]), 0) as f64, 0.0, lynx_core::song::noterepeat::RATE_COUNT as f64) as i32;
        }
        if items.len() >= 26 {
            n.ratchets = clamp(as_i64(Some(&items[21]), 0) as f64, 0.0, lynx_core::song::noterepeat::MAX_RATCHETS as f64) as i32;
            n.ratchet_velocity = clamp(as_f64(Some(&items[22]), 0.0), -1.0, 1.0) as f32;
            n.condition = clamp(as_i64(Some(&items[23]), 0) as f64, 0.0, (lynx_core::song::noteconditions::COUNT - 1) as f64) as u8;
            n.cycle = clamp(as_i64(Some(&items[24]), 0) as f64, 0.0, lynx_core::song::noteconditions::MAX_CYCLE as f64) as u8;
            n.cycle_mask = clamp(as_i64(Some(&items[25]), 0) as f64, 0.0, 65535.0) as u16;
        }
    }
    Some(n)
}

fn clip_to_json_with(c: &Clip, envelopes: Option<&[i32]>) -> Json {
    let kind = match c.kind {
        ClipKind::Pattern => 0,
        ClipKind::Audio => 1,
        ClipKind::Automation => 2,
    };
    let mut values = vec![
        integer(c.pattern as i64),
        integer(c.track as i64),
        integer(c.start),
        integer(c.length),
        integer(c.offset),
        integer(kind),
        integer(if c.kind == ClipKind::Automation { c.automation } else { c.channel } as i64),
    ];
    // Up to the last value that is not the default (the C++ `used` ladder, exact numbers).
    let fraction = c.offset_fraction as f64;
    let pan = c.pan as f64;
    let pitch = c.pitch as f64;
    let stretch = c.stretch;
    let envelope = match envelopes {
        Some(remap) if c.kind == ClipKind::Audio && c.envelope >= 0 && (c.envelope as usize) < remap.len() => {
            remap[c.envelope as usize]
        }
        _ => -1,
    };
    let used: i32 = if c.ghosts_hidden {
        17
    } else if envelope >= 0 {
        16
    } else if c.groove != 0 {
        15
    } else if c.follow_key || c.key_shift != 0 {
        14
    } else if c.fade_curve != 0 {
        13
    } else if c.linear_fades != 0 || c.fl_fade_flags != 0 {
        12
    } else if c.fade_in_tension != 0.0 || c.fade_out_tension != 0.0 {
        11
    } else if c.uid != 0 {
        10
    } else if stretch != 1.0 {
        9
    } else if c.reversed {
        8
    } else if pitch != 0.0 {
        7
    } else if pan != 0.0 {
        6
    } else if fraction != 0.0 {
        5
    } else if c.muted {
        4
    } else if c.fade_in > 0 || c.fade_out > 0 || c.gain != 1.0 {
        3
    } else {
        0
    };
    if used > 0 {
        values.push(integer(c.fade_in));
        values.push(integer(c.fade_out));
        values.push(number(c.gain as f64));
        if used >= 4 {
            values.push(flag(c.muted));
        }
        if used >= 5 {
            values.push(number(fraction));
        }
        if used >= 6 {
            values.push(number(pan));
        }
        if used >= 7 {
            values.push(number(pitch));
        }
        if used >= 8 {
            values.push(flag(c.reversed));
        }
        if used >= 9 {
            values.push(number(stretch));
        }
        if used >= 10 {
            values.push(text(&lynx_core::song::session_ids::to_hex(c.uid)));
        }
        if used >= 11 {
            values.push(number(c.fade_in_tension as f64));
            values.push(number(c.fade_out_tension as f64));
        }
        if used >= 12 {
            values.push(integer(c.linear_fades as i64));
            values.push(integer(c.fl_fade_flags as i64));
        }
        if used >= 13 {
            values.push(integer(c.fade_curve as i64));
        }
        if used >= 14 {
            values.push(flag(c.follow_key));
            values.push(integer(c.key_shift as i64));
        }
        if used >= 15 {
            values.push(integer(c.groove as i64));
        }
        if used >= 16 {
            values.push(integer(envelope as i64));
        }
        if used >= 17 {
            values.push(flag(true));
        }
    }
    arr(values)
}

/// Sizes of the tables a saved clip may point into (the C++ `clipsFromVar` validation).
#[derive(Clone, Copy)]
struct ClipCounts {
    channels: usize,
    patterns: usize,
    automations: usize,
}

/// The C++ `clipsFromVar` keep rule: a clip is kept only with a positive length and a
/// kind index inside its table (automation -> automations, audio -> channels,
/// otherwise pattern -> patterns).
fn clip_valid(c: &Clip, counts: ClipCounts) -> bool {
    if c.length <= 0 {
        return false;
    }
    match c.kind {
        ClipKind::Automation => c.automation >= 0 && (c.automation as usize) < counts.automations,
        ClipKind::Audio => c.channel >= 0 && (c.channel as usize) < counts.channels,
        ClipKind::Pattern => c.pattern >= 0 && (c.pattern as usize) < counts.patterns,
    }
}

/// A whole saved clip list as `clipsFromVar` reads it: each kept clip with its index
/// in the saved list (invalid clips are skipped, the index still advances).
fn clips_from_json(entries: &[Json], counts: ClipCounts, envelope_count: usize) -> Vec<(usize, Clip)> {
    entries
        .iter()
        .enumerate()
        .filter_map(|(saved, v)| {
            let c = clip_parse(v, envelope_count)?;
            clip_valid(&c, counts).then_some((saved, c))
        })
        .collect()
}

fn clip_parse(v: &Json, envelope_count: usize) -> Option<Clip> {
    let items = match v {
        Json::Array(items) if items.len() >= 5 => items,
        _ => return None,
    };
    let mut c = Clip::default();
    c.pattern = as_i64(Some(&items[0]), 0) as i32;
    c.track = as_i64(Some(&items[1]), 0).max(0) as i32;
    c.start = as_i64(Some(&items[2]), 0).max(0);
    c.length = as_i64(Some(&items[3]), 0);
    c.offset = as_i64(Some(&items[4]), 0).max(0);
    if items.len() >= 7 {
        // The C++ branches: kind 2 reads the automation index, kind 1 the channel,
        // anything else is a pattern clip and field 6 is not read at all.
        let target = as_i64(Some(&items[6]), -1) as i32;
        match as_i64(Some(&items[5]), 0) {
            2 => {
                c.kind = ClipKind::Automation;
                c.automation = target;
            }
            1 => {
                c.kind = ClipKind::Audio;
                c.channel = target;
            }
            _ => {
                c.kind = ClipKind::Pattern;
            }
        }
    }
    if items.len() >= 10 {
        c.fade_in = as_i64(Some(&items[7]), 0).max(0);
        c.fade_out = as_i64(Some(&items[8]), 0).max(0);
        c.gain = clamp(as_f64(Some(&items[9]), 1.0), 0.0, 63.1) as f32;
        c.muted = items.len() >= 11 && as_bool(Some(&items[10]), false);
        c.offset_fraction = if items.len() >= 12 { clamp(as_f64(Some(&items[11]), 0.0), -0.5, 0.5) as f32 } else { 0.0 };
        c.pan = if items.len() >= 13 { clamp(as_f64(Some(&items[12]), 0.0), -1.0, 1.0) as f32 } else { 0.0 };
        c.pitch = if items.len() >= 14 { clamp(as_f64(Some(&items[13]), 0.0), -48.0, 48.0) as f32 } else { 0.0 };
        c.reversed = items.len() >= 15 && as_bool(Some(&items[14]), false);
        c.stretch = if items.len() >= 16 { clamp(as_f64(Some(&items[15]), 1.0), 0.01, 100.0) } else { 1.0 };
        c.uid = if items.len() >= 17 { lynx_core::song::session_ids::from_hex(items[16].loose_str()) } else { 0 };
        c.fade_in_tension = if items.len() >= 19 { items[17].loose_f64() as f32 } else { 0.0 };
        c.fade_out_tension = if items.len() >= 19 { items[18].loose_f64() as f32 } else { 0.0 };
        c.linear_fades = if items.len() >= 20 { (items[19].loose_f64() as i64 & 3) as u8 } else { 0 };
        c.fl_fade_flags = if items.len() >= 21 { items[20].loose_f64() as u32 } else { 0 };
        c.fade_curve = if items.len() >= 22 { clamp(items[21].loose_f64(), 0.0, 3.0) as u8 } else { 0 };
        c.follow_key = items.len() >= 24 && items[22].loose_bool();
        c.key_shift = if items.len() >= 24 { clamp(items[23].loose_f64(), -12.0, 12.0) as i8 } else { 0 };
        c.groove = if items.len() >= 25 { items[24].loose_f64().max(0.0) as u32 } else { 0 };
        if items.len() >= 26 {
            let e = items[25].loose_f64() as i32;
            if e >= 0 && (e as usize) < envelope_count {
                c.envelope = e;
            }
        }
        c.ghosts_hidden = items.len() >= 27 && items[26].loose_bool();
    }
    Some(c)
}

fn mixer_to_json(t: &MixerTrack) -> Json {
    let mut o = vec![
        ("name", text(&t.name)),
        ("volume", number(t.volume as f64)),
        ("pan", number(t.pan as f64)),
        ("muted", flag(t.muted)),
        ("solo", flag(t.solo)),
    ];
    if t.cue {
        o.push(("cue", flag(true)));
    }
    if t.colour != 0 {
        o.push(("colour", text(&format!("{:06x}", t.colour & 0xFFFFFF))));
    }
    if !t.record_to.is_empty() {
        o.push(("recordTo", text(&t.record_to)));
    }
    if !t.effects.is_empty() {
        o.push(("effects", arr(t.effects.iter().map(effect_to_json).collect())));
    }
    if !t.sends.is_empty() {
        let sends: Vec<Json> = t
            .sends
            .iter()
            .map(|s| arr(vec![integer(s.target as i64), number(s.level as f64)]))
            .collect();
        o.push(("sends", arr(sends)));
    }
    obj(o)
}

fn mixer_from_json(v: &Json) -> MixerTrack {
    let mut t = MixerTrack::default();
    t.name = as_str(get(v, "name"));
    t.volume = clamp(as_f64(get(v, "volume"), 1.0), 0.0, 1.0) as f32;
    t.pan = clamp(as_f64(get(v, "pan"), 0.0), -1.0, 1.0) as f32;
    t.muted = as_bool(get(v, "muted"), false);
    t.solo = as_bool(get(v, "solo"), false);
    t.cue = as_bool(get(v, "cue"), false);
    if let Some(colour) = get(v, "colour") {
        t.colour = 0xFF00_0000 | u32::from_str_radix(colour.loose_str(), 16).unwrap_or(0);
    }
    t.record_to = as_str(get(v, "recordTo"));
    for e in list(get(v, "effects")) {
        if let Some(effect) = effect_from_json(e) {
            t.effects.push(effect);
        }
    }
    for s in list(get(v, "sends")) {
        let Json::Array(a) = s else { continue };
        if a.len() >= 2 {
            t.sends.push(lynx_core::song::mixer::MixerSend {
                target: a[0].loose_f64() as i32,
                level: a[1].loose_f64() as f32,
                ..Default::default()
            });
        }
    }
    t
}

// The tracker editor's view settings (round 190nw): written only when changed.
fn tracker_to_json(t: &TrackerSettings) -> Json {
    let mut o = vec![
        ("rowsPerBeat", integer(t.rows_per_beat as i64)),
        ("pan", flag(t.show_pan)),
        ("delay", flag(t.show_delay)),
        ("fx", flag(t.show_fx)),
    ];
    if !t.groups.is_empty() {
        let groups: Vec<Json> = t
            .groups
            .iter()
            .map(|g| {
                let channels: Vec<Json> =
                    g.channels.iter().map(|uid| text(&lynx_core::song::session_ids::to_hex(*uid))).collect();
                obj(vec![("name", text(&g.name)), ("channels", arr(channels))])
            })
            .collect();
        o.push(("groups", arr(groups)));
    }
    obj(o)
}

fn tracker_from_json(v: &Json) -> TrackerSettings {
    let mut t = TrackerSettings::default();
    t.rows_per_beat = as_i64(get(v, "rowsPerBeat"), 0)
        .clamp(TrackerSettings::MIN_ROWS_PER_BEAT as i64, TrackerSettings::MAX_ROWS_PER_BEAT as i64)
        as i32;
    t.show_pan = as_bool(get(v, "pan"), false);
    t.show_delay = get(v, "delay").map_or(true, |d| as_bool(Some(d), true));
    t.show_fx = get(v, "fx").map_or(true, |f| as_bool(Some(f), true));
    for g in list(get(v, "groups")) {
        let mut group = TrackerGroup { name: as_str(get(g, "name")), channels: Vec::new() };
        for c in list(get(g, "channels")) {
            let uid = uid_from_json(Some(c));
            if uid != 0 {
                group.channels.push(uid);
            }
        }
        if group.channels.len() >= 2 {
            t.groups.push(group);
        }
    }
    t
}

/// Read a project. `savedBy` is the version that wrote it ("" for projects from before round 177d).
pub fn from_json(json: &str) -> Result<Song, String> {
    from_json_with_version(json).map(|(song, _)| song)
}

pub fn from_json_with_version(json: &str) -> Result<(Song, String), String> {
    let root = Json::from_text(json).ok().ok_or_else(|| "invalid JSON".to_owned())?;
    let format = as_str(get(&root, "format"));
    if format != "lynx-project" && format != "daw-project" {
        return Err("not a project from this DAW".into());
    }
    if as_i64(get(&root, "version"), 0) > CURRENT_VERSION {
        return Err("project saved by a newer version of LYNX SHARE".into());
    }
    let saved_by = as_str(get(&root, "savedBy"));

    let mut song = Song::default();
    song.bpm = clamp(as_f64(get(&root, "bpm"), 130.0), 10.0, 999.0);
    song.beats_per_bar = clamp(as_i64(get(&root, "beatsPerBar"), 4) as f64, 1.0, 32.0) as i32;
    song.beat_unit = clamp(as_i64(get(&root, "beatUnit"), 4) as f64, 1.0, 32.0) as i32;
    song.fl_automation_ppq = clamp(as_i64(get(&root, "flAutomationPpq"), 0) as f64, 0.0, 960.0) as i32;
    song.swing = clamp(as_f64(get(&root, "swing"), 0.0), 0.0, 1.0) as f32;
    song.chance_seed = as_i64(get(&root, "chanceSeed"), 0) as u32;
    song.channel_groups = list(get(&root, "channelGroups")).iter().map(|v| as_str(Some(v))).collect();
    song.master_pitch = clamp(as_f64(get(&root, "masterPitch"), 0.0), -1200.0, 1200.0) as f32;
    song.main_volume = clamp(as_f64(get(&root, "mainVolume"), Song::default().main_volume as f64), 0.0, 1.0) as f32;
    song.data_folder = as_str(get(&root, "dataFolder"));

    if let Some(info) = get(&root, "info") {
        song.info.title = as_str(get(info, "title"));
        song.info.author = as_str(get(info, "author"));
        song.info.genre = as_str(get(info, "genre"));
        song.info.url = as_str(get(info, "url"));
        song.info.comments = as_str(get(info, "comments"));
        song.info.show_on_open = as_bool(get(info, "showOnOpen"), false);
        song.info.created = as_f64(get(info, "created"), 0.0).max(0.0);
        song.info.work_seconds = as_f64(get(info, "workSeconds"), 0.0).max(0.0);
    }

    song.current_pattern = as_i64(get(&root, "currentPattern"), 0) as i32;

    for v in list(get(&root, "channels")) {
        song.channels.push(channel_from_json(v));
    }
    for v in list(get(&root, "patterns")) {
        let channel_count = song.channels.size();
        song.patterns.push(pattern_from_json(v, channel_count));
    }
    // The automations come before every clip list: `clipsFromVar` validates the
    // kind index against the tables already loaded (C++ `fromVar` order).
    for v in list(get(&root, "automations")) {
        song.automations.push(automation_from_json(v));
    }
    let counts = ClipCounts {
        channels: song.channels.size(),
        patterns: song.patterns.len(),
        automations: song.automations.size(),
    };
    song.clip_envelopes = clip_envelopes_from_json(get(&root, "clipEnvelopes"));
    let mut playlist_pairs = clips_from_json(list(get(&root, "playlist")), counts, song.clip_envelopes.len());
    apply_clip_notes_saved(get(&root, "playlistClipNotes"), &mut playlist_pairs, &mut song.clip_notes);
    for (_, clip) in playlist_pairs {
        song.playlist.push(clip);
    }
    // Saved before FL's S curve for clip fades: those clips keep the straight fades.
    if get(&root, "clipFadesPerClip").is_none() {
        for clip in song.playlist.edit() {
            clip.linear_fades = (if clip.fade_in > 0 { 1 } else { 0 }) | (if clip.fade_out > 0 { 2 } else { 0 });
        }
    }
    for v in list(get(&root, "mixer")) {
        song.mixer.push(mixer_from_json(v));
    }
    if let Some(Json::Array(arrangements)) = get(&root, "arrangements") {
        song.arrangements = arrangements.iter().map(arrangement_from_json).collect();
    }
    song.current_arrangement = as_i64(get(&root, "currentArrangement"), 0) as i32;
    if let Some(v) = get(&root, "grooves") {
        song.grooves = groove_pool_from_json(Some(v));
    }
    if let Some(v) = get(&root, "video") {
        video_from_json(v, &mut song);
    }
    if let Some(v) = get(&root, "adr") {
        adr_from_json(v, &mut song.adr);
    }
    song.ara_documents = ara_from_json(get(&root, "araDocuments"));
    if let Some(v) = get(&root, "session") {
        session_from_json(v, &mut song.session);
    }
    song.clip_grid = clip_grid_from_json(get(&root, "clipGrid"), counts, song.clip_envelopes.len());
    song.playlist_tracks = playlist_tracks_from_json(get(&root, "playlistTracks"), &mut song.clip_notes, counts, song.clip_envelopes.len());
    playlist_versions_from_root(&root, &mut song.playlist_tracks, &mut song.clip_notes, counts, song.clip_envelopes.len());
    modulators_from_json(get(&root, "modulators"), &mut song.modulators);
    modulators_from_json(get(&root, "modulators190ox"), &mut song.modulators);
    for v in list(get(&root, "vcas")) {
        let mut vca = lynx_core::song::mixer::Vca { name: as_str(get(v, "name")), ..Default::default() };
        if let Some(colour) = get(v, "colour") {
            vca.colour = 0xFF00_0000 | u32::from_str_radix(colour.loose_str(), 16).unwrap_or(0);
        }
        vca.level = clamp(as_f64(get(v, "level"), vca.level as f64), 0.0, 1.0) as f32;
        vca.muted = as_bool(get(v, "muted"), false);
        for m in list(get(v, "members")) {
            let member = m.loose_f64() as i32;
            if member > 0 && member < lynx_core::song::meter::MAX_MIXER_TRACKS {
                vca.members.push(member);
            }
        }
        vca.members.sort_unstable();
        vca.members.dedup();
        vca.parent = as_i64(get(v, "parent"), -1) as i32;
        song.vcas.push(vca);
    }
    song.initial_values = initial_values_from_json(get(&root, "initialValues"));

    song.mode = if as_str(get(&root, "mode")) == "song" { PlayMode::Song } else { PlayMode::Pattern };
    if let Some(Json::Array(loop_points)) = get(&root, "loop") {
        if loop_points.len() == 2 {
            song.loop_start = as_i64(Some(&loop_points[0]), 0);
            song.loop_end = as_i64(Some(&loop_points[1]), 0);
        }
    }
    song.loop_off = as_bool(get(&root, "loopOff"), false);
    song.export_markers = as_bool(get(&root, "exportMarkers"), false);
    if let Some(t) = get(&root, "tracker") {
        song.tracker = tracker_from_json(t);
    }
    song.project_id = as_str(get(&root, "projectId"));
    song.next_uid = uid_from_json(get(&root, "nextUid"));
    if let Some(Json::Array(ids)) = get(&root, "arrangementUids") {
        if ids.len() == song.arrangements.len() {
            for (a, id) in song.arrangements.iter_mut().zip(ids) {
                a.uid = uid_from_json(Some(id));
            }
        }
    }
    // Round 190lq: a project saved before FL's law for the notes of an audio clip channel keeps
    // LYNX's earlier one on its audio clip channels (each note cut at its end, every key at the
    // clip's own pitch).
    if !as_bool(get(&root, "clipNotes190lq"), false) {
        for c in song.channels.edit() {
            if c.instrument == InstrumentKind::AudioClip {
                c.sampler.clip_note_legacy = true;
            }
        }
    }
    Ok((song, saved_by))
}


/// The native `ProjectDocument` codec used by remote project staging.
#[derive(Clone, Copy, Debug, Default)]
pub struct NativeProjectDocument;

impl crate::remote_document::ProjectDocument for NativeProjectDocument {
    fn to_json(&self, song: &Song) -> Result<String, String> {
        Ok(to_json_exact(song))
    }
    fn from_json(&self, text: &str) -> Result<Song, String> {
        from_json(text)
    }
}

#[cfg(test)]
mod codec_tests {
    use super::*;

    // The document shape of tests/RemoteProjectControlTests.cpp `exactDocuments`, through the
    // native codec instead of lynx-app's.
    fn fixture() -> Song {
        let mut song = Song::default();
        song.project_id = "0123456789abcdef0123456789abcdef".into();
        song.bpm = 130.12345678901235;
        song.swing = 0.123456791;
        song.chance_seed = 0x89abcdef;
        let mut channel = ChannelDef::default();
        channel.name = "Lead".into();
        channel.synth.cutoff = 2432.12353515625;
        channel.synth.resonance = 0.123456791;
        channel.model_params = vec![0.123456791, 1.23456788e-12, 1.23456789e20];
        channel.volume = 0.73123455;
        song.channels.edit().push(channel);
        song.mixer.edit().resize(2, Default::default());
        song.mixer.edit()[1].volume = 0.812345683;
        song.mixer.edit()[1].pan = -0.123456791;
        let mut pattern = Pattern { name: "Lead".into(), length_ticks: 3840, ..Default::default() };
        let mut note = Note { channel: 0, start: 13, length: 1001, velocity: 0.73123455, ..Default::default() };
        note.pan = 0.123456791;
        note.fine_pitch = 4.56789112;
        note.release = 0.456789017;
        note.mod_x = 0.89123404;
        note.mod_y = 0.345678925;
        note.chance = 0.73123455;
        note.velocity_range = 0.123456791;
        note.chance_group = 7;
        note.chance_one = true;
        pattern.notes.push(note);
        let mut note = Note { channel: 0, start: 40, length: 24, ..Default::default() };
        note.release = 0.123;
        note.mod_x = 0.25;
        note.mod_y = 0.75;
        note.colour = 5;
        note.group = 3;
        note.chance = 0.5;
        note.velocity_range = -0.25;
        note.chance_group = 2;
        note.chance_one = true;
        note.repeat = 3;
        note.ratchets = 2;
        note.ratchet_velocity = 0.5;
        note.condition = 2;
        note.cycle = 3;
        note.cycle_mask = 42;
        note.held = true;
        note.curves.edit().lanes[0].push(lynx_core::notecurves::NoteCurvePoint { tick: 0.0, value: 12.0 });
        note.curves.edit().lanes[0].push(lynx_core::notecurves::NoteCurvePoint { tick: 100.0, value: -34.0 });
        note.curves.edit().lanes[1].push(lynx_core::notecurves::NoteCurvePoint { tick: 50.0, value: 0.25 });
        note.curves.tidy();
        pattern.notes.push(note);
        pattern.auto_notes.push(Note { start: 5, length: 0, channel: 0, key: 60, velocity: 0.5, muted: true, ..Default::default() });
        song.patterns.push(pattern);
        let mut clip = Clip::default();
        clip.length = 3840;
        clip.gain = 0.123456791;
        clip.offset_fraction = 0.234567896;
        clip.pan = -0.345678925;
        clip.pitch = 0.456789017;
        clip.stretch = 1.123456789012345;
        clip.uid = 1099511627780;
        clip.fade_in = 12;
        clip.fade_out = 13;
        clip.fade_in_tension = 0.5;
        clip.fade_out_tension = -0.5;
        clip.linear_fades = 1;
        clip.fl_fade_flags = 7;
        clip.fade_curve = 2;
        clip.follow_key = true;
        clip.key_shift = -3;
        clip.groove = 4;
        clip.ghosts_hidden = true;
        clip.kind = ClipKind::Audio;
        clip.channel = 0;
        clip.envelope = 0;
        song.playlist.push(clip);
        song.clip_envelopes.push(lynx_core::song::links::ClipEnvelope {
            volume: vec![
                AutomationPoint { tick: 0, value: 0.25, tension: 0.5, mode: 3 },
                AutomationPoint { tick: 480, value: 0.75, tension: 0.0, mode: 0 },
            ],
            pan: vec![AutomationPoint { tick: 0, value: 0.5, tension: 0.0, mode: AutomationPoint::LEGACY_CURVE }],
            shown: 1,
        });
        lynx_core::song::session_ids::normalize(&mut song);
        song
    }

    #[test]
    fn exact_document_round_trip_keeps_notes_clips_and_sampler() {
        let source = fixture();
        let exact = to_json_exact(&source);
        let loaded = from_json(&exact).unwrap();
        assert_eq!(to_json_exact(&loaded), exact);
        assert_eq!(loaded.patterns, source.patterns);
        assert_eq!(loaded.channels, source.channels);
        assert_eq!(loaded.mixer, source.mixer);
        assert_eq!(loaded.playlist, source.playlist);
        assert_eq!(loaded.swing, source.swing);
        assert_eq!(loaded.chance_seed, source.chance_seed);
        // the sampler's -1 loop points are its "none" and stay -1
        assert_eq!(loaded.channels.get(0).unwrap().sampler.loop_start, -1);
        assert_eq!(loaded.channels.get(0).unwrap().sampler.loop_end, -1);
    }

    // tests/RemoteProjectControlTests.cpp: audioClipNoteLaw190lq — a save writes the
    // "clipNotes190lq" mark; an older project (no mark) puts its audio clip channels on
    // LYNX's earlier note law and leaves other channels alone.
    #[test]
    fn audio_clip_note_law_mark_and_legacy_projects() {
        let mut song = Song::default();
        song.channels.edit().push(ChannelDef { instrument: InstrumentKind::AudioClip, name: "Clip".into(), ..Default::default() });
        song.channels.edit().push(ChannelDef { instrument: InstrumentKind::Sampler, name: "Sampler".into(), ..Default::default() });
        assert!(!song.channels[0].sampler.clip_note_legacy);

        let saved = to_json(&song, false);
        assert!(saved.contains("\"clipNotes190lq\""));
        assert!(!saved.contains("clipNoteLegacy"));
        let reopened = from_json(&saved).unwrap();
        assert!(!reopened.channels[0].sampler.clip_note_legacy);

        let old = saved.replace("\"clipNotes190lq\"", "\"someOtherMark\"");
        let legacy = from_json(&old).unwrap();
        assert!(legacy.channels[0].sampler.clip_note_legacy);
        assert!(!legacy.channels[1].sampler.clip_note_legacy);

        let resaved = to_json(&legacy, false);
        assert!(resaved.contains("\"clipNotes190lq\""));
        assert!(resaved.contains("\"clipNoteLegacy\""));
        let again = from_json(&resaved).unwrap();
        assert!(again.channels[0].sampler.clip_note_legacy);
        assert!(!again.channels[1].sampler.clip_note_legacy);
    }

    // tests/RemoteProjectControlTests.cpp: noteCurvesDocuments — a note's MPE curves save in
    // the 20th element, load back, and leave notes without curves in their shorter form.
    #[test]
    fn note_curves_documents() {
        use lynx_core::notecurves::{NoteCurveLane, NoteCurves, NoteCurvePoint};

        let mut song = Song::default();
        song.channels.edit().push(ChannelDef::default());
        let mut pattern = Pattern::default();
        pattern.notes.push(Note::default());
        let mut curved = Note::default();
        curved.repeat = 0;
        let mut curves = NoteCurves::default();
        curves.lane_mut(NoteCurveLane::Pitch).extend([
            NoteCurvePoint { tick: 0.0, value: -12.3456 },
            NoteCurvePoint { tick: 480.25, value: 1200.0 },
            NoteCurvePoint { tick: 960.0, value: -4800.0 },
        ]);
        curves.lane_mut(NoteCurveLane::Timbre).push(NoteCurvePoint { tick: 10.0, value: 0.123456 });
        curves.lane_mut(NoteCurveLane::Pressure).extend([
            NoteCurvePoint { tick: 0.0, value: 0.0 },
            NoteCurvePoint { tick: 333.33, value: 1.0 },
        ]);
        curved.curves.set(curves.clone());
        pattern.notes.push(curved);
        song.patterns.push(pattern);

        let ordinary = from_json(&to_json(&song, false)).unwrap();
        assert!(ordinary.patterns[0].notes[1].curves.has());
        assert!(!ordinary.patterns[0].notes[0].curves.has());
        let loaded = ordinary.patterns[0].notes[1].curves.get().unwrap();
        for lane in [NoteCurveLane::Pitch, NoteCurveLane::Timbre, NoteCurveLane::Pressure] {
            let a = curves.lane(lane);
            let b = loaded.lane(lane);
            assert_eq!(a.len(), b.len());
            for (x, y) in a.iter().zip(b) {
                assert!((x.tick - y.tick).abs() <= 0.005);
                assert!((x.value - y.value).abs() <= if lane == NoteCurveLane::Pitch { 0.005 } else { 0.00005 });
            }
        }
        let exact = from_json(&to_json_exact(&song)).unwrap();
        assert_eq!(exact.patterns, song.patterns);

        let document = Json::from_text(&to_json(&song, false)).unwrap();
        let patterns = list(get(&document, "patterns"));
        let notes = list(get(&patterns[0], "notes"));
        assert!(notes[0].as_array().unwrap().len() < 20);
        assert_eq!(notes[1].as_array().unwrap().len(), 20);
    }

    // tests/RemoteProjectControlTests.cpp: noteRepeatDocuments — a repeat is saved after the
    // curves slot (null without curves) and loads back beside curves.
    #[test]
    fn note_repeat_documents() {
        let mut song = Song::default();
        song.channels.edit().push(ChannelDef::default());
        let mut pattern = Pattern::default();
        pattern.notes.push(Note::default());
        pattern.notes.push(Note { repeat: 12, ..Default::default() });
        song.patterns.push(pattern);

        let ordinary = from_json(&to_json(&song, false)).unwrap();
        assert_eq!(ordinary.patterns[0].notes[1].repeat, 12);
        assert_eq!(ordinary.patterns[0].notes[0].repeat, 0);

        let document = Json::from_text(&to_json(&song, false)).unwrap();
        let patterns = list(get(&document, "patterns"));
        let notes = list(get(&patterns[0], "notes"));
        let repeated = notes[1].as_array().unwrap();
        assert_eq!(repeated.len(), 21);
        assert!(matches!(repeated[19], Json::Null));
        assert_eq!(repeated[20].loose_f64() as i64, 12);
        assert!(notes[0].as_array().unwrap().len() < 20);

        song.patterns[0].notes[1].curves.edit().lanes[0].push(
            lynx_core::notecurves::NoteCurvePoint { tick: 0.0, value: 100.0 },
        );
        song.patterns[0].notes[1].curves.edit().lanes[0].push(
            lynx_core::notecurves::NoteCurvePoint { tick: 240.0, value: 0.0 },
        );
        song.patterns[0].notes[1].curves.tidy();
        let both = from_json(&to_json(&song, false)).unwrap();
        assert_eq!(both.patterns[0].notes[1].repeat, 12);
        assert!(both.patterns[0].notes[1].curves.has());
    }

    fn audio_clip(envelope: i32) -> Clip {
        Clip {
            kind: ClipKind::Audio,
            channel: 0,
            length: 3840,
            envelope,
            ..Default::default()
        }
    }

    // The secondary clip lists map envelopes through the same renumbering as the
    // Playlist (`clipsToVar` with `usedOrder`): a version clip (and a grid clip)
    // keeps its envelope, renumbered, across a round trip.
    #[test]
    fn secondary_clip_lists_keep_their_envelopes() {
        let mut song = fixture();
        // env 1 is used only by the inactive track version: core's `usedOrder`
        // does not visit versions, so the codec extends the remap itself.
        song.clip_envelopes.push(lynx_core::song::links::ClipEnvelope {
            volume: vec![AutomationPoint { tick: 0, value: 0.5, tension: 0.0, mode: 0 }],
            pan: Vec::new(),
            shown: 1,
        });
        let mut version_clip = audio_clip(1);
        version_clip.track = 0;
        let mut track = PlaylistTrack { name: "T1".into(), ..Default::default() };
        track.versions.push(TrackVersion { name: "active".into(), ..Default::default() });
        track.versions.push(TrackVersion { name: "alt".into(), clips: vec![version_clip], ..Default::default() });
        track.active_version = 0;
        song.playlist_tracks.push(track);
        let mut grid_clip = audio_clip(0);
        grid_clip.grid_slot = 0;
        song.clip_grid = Some(ClipGrid {
            scenes: vec![ClipGridScene::default()],
            slots: vec![ClipGridSlot::default()],
            clips: vec![grid_clip],
            ..Default::default()
        });
        lynx_core::song::session_ids::normalize(&mut song);

        let exact = to_json_exact(&song);
        let loaded = from_json(&exact).unwrap();
        assert_eq!(to_json_exact(&loaded), exact);
        assert_eq!(loaded.playlist_tracks.get(0).unwrap().versions[1].clips[0].envelope, 1);
        assert_eq!(loaded.clip_grid.as_ref().unwrap().clips[0].envelope, 0);
    }

    // tests/RemoteProjectControlTests.cpp: currentModelDocuments, the clip fade fields and
    // an automation's LFO amplitude curve through the exact codec.
    #[test]
    fn clip_fades_and_automation_lfo_round_trip() {
        let mut song = fixture();
        {
            let clip = &mut song.playlist.edit()[0];
            clip.fade_in_tension = 0.123456791;
            clip.fade_out_tension = -0.234567896;
            clip.linear_fades = 1;
            clip.fl_fade_flags = 0x12345678;
            clip.fade_curve = 2;
        }
        song.automations.push(Automation {
            name: "LFO".into(),
            lfo: lynx_core::song::automation::AutomationLfo {
                on: true,
                range: 0.345678925,
                amp: vec![
                    AutomationPoint { tick: 0, value: 0.456789017, tension: -0.123456791, mode: 0 },
                    AutomationPoint { tick: 960, value: 0.765432119, tension: 0.234567896, mode: 0 },
                ],
                ..Default::default()
            },
            ..Default::default()
        });

        let loaded = from_json(&to_json_exact(&song)).unwrap();
        assert_eq!(loaded.playlist[0].fade_in_tension, song.playlist[0].fade_in_tension);
        assert_eq!(loaded.playlist[0].fade_out_tension, song.playlist[0].fade_out_tension);
        assert_eq!(loaded.playlist[0].linear_fades, 1);
        assert_eq!(loaded.playlist[0].fl_fade_flags, 0x12345678);
        assert_eq!(loaded.playlist[0].fade_curve, 2);
        assert_eq!(loaded.automations[0].lfo, song.automations[0].lfo);
    }

    // tests/RemoteProjectControlTests.cpp: currentModelDocuments, the secondary lists a
    // metadata edit must preserve: modulator routes, track lanes, the clip grid and video.
    #[test]
    fn current_model_secondary_lists_round_trip() {
        let mut song = fixture();
        song.modulators.push(Modulator {
            name: "Preserve LFO".into(),
            routes: vec![ModRoute {
                target: AutomationTarget { kind: AutomationTargetKind::MixerPan, index: 1, ..Default::default() },
                depth: 0.234567896,
                ..Default::default()
            }],
            ..Default::default()
        });
        song.playlist_tracks.push(PlaylistTrack::default());
        song.playlist_tracks[0].lanes.push(AutomationLane { automation: 0, height: 72 });
        song.playlist_tracks[0].lanes_folded = true;
        let mut grid_clip = song.playlist[0].clone();
        grid_clip.uid = 0;
        grid_clip.start = 0;
        grid_clip.grid_slot = 0;
        song.clip_grid = Some(ClipGrid {
            scenes: vec![ClipGridScene::default()],
            slots: vec![ClipGridSlot::default()],
            clips: vec![grid_clip],
            ..Default::default()
        });
        song.video_tracks.push(VideoTrack {
            name: "Picture".into(),
            clips: vec![VideoClip {
                path: "/videos/existing.mp4".into(),
                start: 0.123456789012345,
                offset: 0.234567890123456,
                length: 3.345678901234567,
                duration: 10.0,
                uid: 99,
            }],
            ..Default::default()
        });

        let loaded = from_json(&to_json_exact(&song)).unwrap();
        assert_eq!(loaded.modulators[0], song.modulators[0]);
        assert_eq!(loaded.playlist_tracks[0].lanes, song.playlist_tracks[0].lanes);
        assert!(loaded.playlist_tracks[0].lanes_folded);
        let loaded_grid = loaded.clip_grid.as_ref().unwrap();
        let source_grid = song.clip_grid.as_ref().unwrap();
        assert_eq!(loaded_grid.clips[0], source_grid.clips[0]);
        assert_eq!(loaded_grid.scenes.len(), 1);
        assert_eq!(loaded_grid.slots.len(), 1);
        assert_eq!(loaded.video_tracks[0], song.video_tracks[0]);
    }

    // `clipsToVar`: the `used` ladder writes only up to its last non-default value, and
    // ghosts, the envelope and the uid each raise it to their own index.
    #[test]
    fn clip_writer_used_ladder() {
        let mut song = Song::default();
        song.clip_envelopes.push(lynx_core::song::links::ClipEnvelope::default());
        song.playlist.push(Clip { length: 960, ..Default::default() });
        song.playlist.push(Clip { length: 960, muted: true, ..Default::default() });
        song.playlist.push(Clip { length: 960, groove: 5, ..Default::default() });
        song.playlist.push(Clip { length: 960, uid: 0x1122334455667788, ..Default::default() });
        song.playlist.push(Clip { length: 960, kind: ClipKind::Audio, envelope: 0, ..Default::default() });
        song.playlist.push(Clip { length: 960, ghosts_hidden: true, ..Default::default() });

        let document = Json::from_text(&to_json(&song, false)).unwrap();
        let rows = list(get(&document, "playlist"));
        let row = |i: usize| rows[i].as_array().unwrap();
        assert_eq!(row(0).len(), 7);
        assert_eq!(row(1).len(), 11);
        assert!(row(1)[10].loose_bool());
        assert_eq!(row(2).len(), 25);
        assert_eq!(row(2)[24].loose_f64() as i64, 5);
        assert_eq!(row(3).len(), 17);
        assert_eq!(row(3)[16].loose_str(), "1122334455667788");
        assert_eq!(row(4).len(), 26);
        assert_eq!(row(4)[25].loose_f64() as i64, 0);
        assert_eq!(row(5).len(), 27);
        assert!(row(5)[26].loose_bool());
    }

    // The C++ root rows for track versions, locks, own clips and track notes fill the
    // Playlist tracks when the `playlistTracks` objects do not carry them.
    #[test]
    fn playlist_track_root_rows_are_read() {
        let doc = concat!(
            "{\"format\":\"lynx-project\",\"version\":1,\"patterns\":[{}],",
            "\"playlistTrackVersions\":[{\"track\":0,\"active\":0,\"arrangement\":2,\"versions\":[",
            "{\"name\":\"active\"},{\"name\":\"alt\",\"clips\":[[0,0,0,960,0,0,0]],",
            "\"playlistClipNotes\":[[0,\"alt note\"]],\"lanes\":[[0,72]],\"chain\":[]}]}],",
            "\"playlistTrackLocks\":[[0,1,144]],\"playlistOwnClips\":[0],",
            "\"playlistTrackNotes\":[[0,\"track note\"]]}"
        );
        let loaded = from_json(doc).unwrap();
        let track = &loaded.playlist_tracks[0];
        assert_eq!(track.versions.len(), 2);
        assert_eq!(track.active_version, 0);
        assert_eq!(track.version_arrangement, 2);
        assert_eq!(track.versions[1].clips[0].track, 0);
        assert_eq!(track.versions[1].clips[0].note, 1);
        assert_eq!(loaded.clip_notes, vec!["alt note".to_owned()]);
        assert_eq!(track.versions[1].lanes[0], AutomationLane { automation: 0, height: 72 });
        assert!(track.locked_to_content);
        assert_eq!(track.locked_height, 144);
        assert!(track.own_clips);
        assert_eq!(track.notes, "track note");
    }

    // tests/RemoteProjectControlTests.cpp: documentFieldsOfNewProjects, the arrangement's
    // sections and chords a 0.1.31 project carries.
    #[test]
    fn arrangement_sections_and_chords_round_trip() {
        let mut song = fixture();
        song.arrangements.push(Default::default());
        song.arrangements[0].sections.push(SongSection {
            start: 0,
            length: 3840,
            name: "Verse".into(),
            colour: 0x112233,
            uid: 1,
        });
        song.arrangements[0].chords.push(SongChord {
            start: 0,
            length: 3840,
            root: 3,
            quality: 2,
            extensions: vec![7, 9],
            bass: 1,
            uid: 2,
        });

        let loaded = from_json(&to_json_exact(&song)).unwrap();
        assert_eq!(loaded.arrangements[0].sections[0], song.arrangements[0].sections[0]);
        assert_eq!(loaded.arrangements[0].chords[0], song.arrangements[0].chords[0]);
    }

    // `clipsFromVar`: every trailer field is clamped to the C++ range, the uid is read
    // as hex and the envelope index needs an existing entry.
    #[test]
    fn clip_list_reading_clamps_its_trailer() {
        let doc = concat!(
            "{\"format\":\"lynx-project\",\"version\":1,\"patterns\":[{}],\"clipEnvelopes\":[{}],\"clipFadesPerClip\":true,",
            "\"playlist\":[[0,-5,-7,960,-9,0,99,-4,-8,999,true,2.0,3.0,99,true,0.0,",
            "\"ffffffffffffffff\",0.5,-0.5,7,4294967295,9,true,99,5,0,true]]}"
        );
        let loaded = from_json(doc).unwrap();
        let c = &loaded.playlist[0];
        assert_eq!(c.track, 0);
        assert_eq!(c.start, 0);
        assert_eq!(c.offset, 0);
        assert_eq!(c.fade_in, 0);
        assert_eq!(c.fade_out, 0);
        assert!((c.gain - 63.1).abs() < 1.0e-5);
        assert!(c.muted);
        assert!((c.offset_fraction - 0.5).abs() < 1.0e-6);
        assert!((c.pan - 1.0).abs() < 1.0e-6);
        assert!((c.pitch - 48.0).abs() < 1.0e-6);
        assert!(c.reversed);
        assert!((c.stretch - 0.01).abs() < 1.0e-9);
        assert_eq!(c.uid, u64::MAX);
        assert!((c.fade_in_tension - 0.5).abs() < 1.0e-6);
        assert!((c.fade_out_tension + 0.5).abs() < 1.0e-6);
        assert_eq!(c.linear_fades, 3);
        assert_eq!(c.fl_fade_flags, u32::MAX);
        assert_eq!(c.fade_curve, 3);
        assert!(c.follow_key);
        assert_eq!(c.key_shift, 12);
        assert_eq!(c.groove, 5);
        assert_eq!(c.envelope, 0);
        assert!(c.ghosts_hidden);
    }

    // `clipsFromVar`: a saved clip whose kind index is outside its table (or with
    // no length) is skipped, and a clip note still lands on the clip its saved
    // index names. A pattern clip does not read field 6 at all.
    #[test]
    fn clip_list_reading_validates_kind_indices() {
        // [pattern, track, start, length, offset, kind, target, ...trailer to index 25]
        let audio_bad_env = "[0,0,0,960,0,1,0,0,0,1,false,0,0,0,false,1,\"0000000000000000\",0,0,0,0,0,false,0,0,5]";
        let doc = format!(
            concat!(
                "{{\"format\":\"lynx-project\",\"version\":1,\"channels\":[{{}}],\"patterns\":[{{}}],",
                "\"automations\":[{{\"name\":\"a\",\"target\":[\"tempo\",0,0,0]}}],",
                "\"clipEnvelopes\":[{{}}],",
                "\"playlist\":[",
                "[5,0,0,960,0,0,-1],",          // 0: pattern 5 of 1 -> skipped
                "[0,0,0,960,0,1,9],",           // 1: channel 9 of 1 -> skipped
                "{env},",                       // 2: audio ch 0, envelope 5 of 1 -> kept, envelope -1
                "[0,0,0,960,0,2,3],",           // 3: automation 3 of 1 -> skipped
                "[0,0,0,960,0,2,0],",           // 4: automation 0 -> kept
                "[0,0,100,960,0,0,7],",         // 5: pattern 0 -> kept, field 6 unread (channel -1)
                "[0,0,0,0,0,0,-1],",            // 6: length 0 -> skipped
                "[0,0,0,960]",                  // 7: short -> skipped
                "],",
                "\"playlistClipNotes\":[[2,\"on third saved\"],[0,\"dropped\"],[4,\"auto note\"]],",
                "\"clipGrid\":{{\"quant\":5,\"scenes\":[],\"clips\":[{{\"slot\":0,\"clip\":[0,0,0,960,0,1,9]}}]}}",
                "}}"
            ),
            env = audio_bad_env
        );
        let loaded = from_json(&doc).unwrap();
        assert_eq!(loaded.playlist.len(), 3);
        assert_eq!(loaded.playlist[0].kind, ClipKind::Audio);
        assert_eq!(loaded.playlist[0].envelope, -1);
        assert_eq!(loaded.playlist[1].kind, ClipKind::Automation);
        assert_eq!(loaded.playlist[1].automation, 0);
        assert_eq!(loaded.playlist[2].kind, ClipKind::Pattern);
        assert_eq!(loaded.playlist[2].channel, -1);
        assert_eq!(loaded.clip_notes, vec!["on third saved".to_owned(), "auto note".to_owned()]);
        assert_eq!(loaded.playlist[0].note, 1);
        assert_eq!(loaded.playlist[1].note, 2);
        assert_eq!(loaded.playlist[2].note, 0);
        // the grid entry's only clip is invalid, so the entry is dropped whole
        assert!(loaded.clip_grid.as_ref().unwrap().clips.is_empty());
        assert!(loaded.clip_grid.as_ref().unwrap().slots.is_empty());
    }

    // `groovePoolFromVar`: amount clamps to `groove::maxAmount` (130 %), an id of 0 or a
    // repeated id is dropped, base clamps to the enum, the four amounts to their ranges,
    // length is at least the base's ticks, and each point pair clamps then sorts stably.
    #[test]
    fn groove_pool_reading_clamps_like_the_cpp() {
        let doc = concat!(
            "{\"format\":\"lynx-project\",\"version\":1,\"patterns\":[{}],",
            "\"grooves\":{\"amount\":5,\"grooves\":[",
            "{\"id\":0,\"name\":\"zero\"},",
            "{\"id\":7,\"name\":\"kept\",\"base\":99,\"quantize\":-2,\"timing\":2,\"random\":-0.5,",
            "\"velocity\":-9,\"length\":0,\"points\":[480,0.5,120,2,120,0.25,9999,-1]},",
            "{\"id\":7,\"name\":\"duplicate\"},",
            "{\"id\":8,\"name\":\"second\",\"base\":-1,\"length\":64,\"points\":[63,1,7]}",
            "]}}"
        );
        let loaded = from_json(doc).unwrap();
        let pool = &loaded.grooves;
        assert_eq!(pool.grooves.len(), 2);
        assert_eq!(pool.amount, 1.3);

        let kept = &pool.grooves[0];
        assert_eq!(kept.id, 7);
        assert_eq!(kept.name, "kept");
        assert_eq!(kept.base, GrooveBase::ThirtySecond);
        assert_eq!(kept.quantize, 0.0);
        assert_eq!(kept.timing, 1.0);
        assert_eq!(kept.random, 0.0);
        assert_eq!(kept.velocity, -1.0);
        // length 0 -> the base's ticks (1/32 = 120), and points clamp to 0..length - 1
        assert_eq!(kept.length, lynx_core::song::groove::base_ticks(GrooveBase::ThirtySecond));
        assert_eq!(
            kept.points,
            vec![
                GroovePoint { tick: 119, velocity: 0.5 },
                GroovePoint { tick: 119, velocity: 1.0 },
                GroovePoint { tick: 119, velocity: 0.25 },
                GroovePoint { tick: 119, velocity: 0.0 },
            ]
        );

        let second = &pool.grooves[1];
        assert_eq!(second.base, GrooveBase::Quarter);
        assert_eq!(second.length, lynx_core::song::groove::base_ticks(GrooveBase::Quarter));
        // the odd trailing point value is ignored
        assert_eq!(second.points, vec![GroovePoint { tick: 63, velocity: 1.0 }]);

        // a negative amount takes the floor, and a pool that is not an object is the default
        let low = from_json(
            "{\"format\":\"lynx-project\",\"version\":1,\"patterns\":[{}],\"grooves\":{\"amount\":-3}}",
        )
        .unwrap();
        assert_eq!(low.grooves.amount, 0.0);
        let other = from_json(
            "{\"format\":\"lynx-project\",\"version\":1,\"patterns\":[{}],\"grooves\":[1,2]}",
        )
        .unwrap();
        assert_eq!(other.grooves, GroovePool::default());
    }
}
