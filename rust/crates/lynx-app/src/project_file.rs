//! Native project file (`.lynx`): versioned JSON. Port of the core of `src/engine/ProjectFile.cpp`.
//!
//! The C++ file maps the whole `Song` (channels, patterns, playlist, mixer, sessions, video, ADR, ...).
//! This port maps the project's core: the root settings, project info, channels (name, instrument,
//! level, pan, mute, sample, mixer track, colour, plugin reference), patterns and their notes, the
//! Playlist clips and the mixer tracks' name / level / pan / mute / solo / colour. Members it does not
//! know are skipped on load (the C++ reader also ignores unknown members); everything outside that
//! core is listed in the crate's PORTING.md.

use std::path::{Path, PathBuf};

use lynx_core::adr::{AdrCue, AdrSession, AdrTake, Status as AdrStatus};
use lynx_core::song::automation::{Automation, AutomationLink, AutomationPoint, AutomationTarget, AutomationTargetKind, PatternEvents, MAX_TEMPO, MIN_TEMPO};
use lynx_core::song::channel::{AraDocumentArchive, ChannelDef, InstrumentKind, PluginRef, SamplerSettings, SampleZone, SynthSettings};
use lynx_core::song::clip::{Clip, ClipKind};
use lynx_core::song::clipenv;
use lynx_core::song::groove;
use lynx_core::song::links::{
    AutomationLane, ClipEnvelope, KeyboardChord, ModKind, ModRoute, ModShape, Modulator, PlaylistTrackMode, Press, Motion, Sync, TrackPerformance,
};
use lynx_core::song::marker::Marker;
use lynx_core::song::mixer::{EffectBranch, EffectLink, EffectSlot, MAX_EFFECT_PARAMS, MixerTrack, PatchNode, PatcherDoc};
use lynx_core::song::note::Note;
use lynx_core::song::pattern::Pattern;
use lynx_core::song::playlist::{PlaylistTrack, TrackVersion};
use lynx_core::song::project::{
    Arrangement, ClipFollow, ClipGrid, ClipGridScene, ClipGridSlot, FollowKind, Groove, GrooveBase, GroovePoint,
    GroovePool, LaunchMode, LaunchQuant, MasterLookSettings, OutputMode, PatternBlock, PlayMode, SessionCue, SessionInfo,
    SessionMixerView, SessionParticipant, SongChord, SongSection, TrackRange, TrackerGroup, TrackerSettings,
};
use lynx_core::song::session_ids::{from_hex, to_hex};
use lynx_core::song::song::{InitialValue, Song};
use lynx_core::song::values::{
    ChannelLfo, FlOrigin, FreezeState, LFO_TARGETS, ModEnvelope, PATCH_FROM_HOST, PATCH_MIDI_PORTS, PATCH_PARAM_OUTPUT_BASE, PATCH_SURFACE,
    PATCH_TO_HOST, PatchParam, PatchWire, PatchWireKind, PatchZone, SamplePrecompute, StandIn, StretchMethod, SurfaceControl, SurfaceControlKind,
    SurfaceMidi, SynthOscillator, WarpModeSettings, WarpPoint, Waveform,
};
use lynx_core::song::values::STRETCH_METHOD_COUNT;
use lynx_core::song::video::{VideoClip, VideoSettings, VideoTrack};
use lynx_core::videotime::{rate_from_id, rate_id};
use lynx_formats::model::{
    ChannelInfo, ClipInfo, ClipKind as ModelClipKind, MemoryProject, NoteInfo, PatternInfo, TrackInfo,
};
use lynx_platform::theme_settings::{Json, parse};
use lynx_core::midigen;

use crate::effect_kinds;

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

fn exact_numbers() -> bool {
    EXACT_NUMBERS.with(|e| e.get())
}

fn project_number(value: f64, scale: f64) -> f64 {
    if exact_numbers() {
        value
    } else {
        (value * scale).round() / scale
    }
}

fn number(value: f64) -> Json {
    // The C++ writer rounds ordinary saved files and keeps model precision for remote snapshots
    // (`exactNumbers`). Rust's own float printing is already shortest-round-trip when exact.
    Json::Number(project_number(value, 10000.0))
}

thread_local! {
    static EXACT_NUMBERS: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

fn integer(value: i64) -> Json {
    Json::Number(value as f64)
}

/// The C++ `projectFloatString`: fixed decimals for ordinary saves, the model's own digits for exact ones.
fn project_float_string(value: f32, decimals: usize) -> String {
    if exact_numbers() {
        format!("{value}")
    } else {
        format!("{value:.decimals$}")
    }
}

/// JUCE's `getIntValue` / `getFloatValue`: the leading number, 0 when there is none.
fn int_value(text: &str) -> i64 {
    let t = text.trim_start();
    let b = t.as_bytes();
    let mut i = 0;
    if i < b.len() && (b[i] == b'+' || b[i] == b'-') {
        i += 1;
    }
    while i < b.len() && b[i].is_ascii_digit() {
        i += 1;
    }
    t[..i].parse().unwrap_or(0)
}

fn float_value(text: &str) -> f32 {
    let t = text.trim_start();
    let b = t.as_bytes();
    let mut i = 0;
    if i < b.len() && (b[i] == b'+' || b[i] == b'-') {
        i += 1;
    }
    while i < b.len() && b[i].is_ascii_digit() {
        i += 1;
    }
    if i < b.len() && b[i] == b'.' {
        i += 1;
        while i < b.len() && b[i].is_ascii_digit() {
            i += 1;
        }
    }
    if i < b.len() && (b[i] == b'e' || b[i] == b'E') {
        let mut j = i + 1;
        if j < b.len() && (b[j] == b'+' || b[j] == b'-') {
            j += 1;
        }
        let digits = j;
        while j < b.len() && b[j].is_ascii_digit() {
            j += 1;
        }
        if j > digits {
            i = j;
        }
    }
    t[..i].parse().unwrap_or(0.0)
}

/// `automodes::idOf` / `fromId`: 0 read, 1 touch, 2 latch, 3 write.
fn automation_mode_id(mode: i32) -> &'static str {
    match mode {
        1 => "touch",
        2 => "latch",
        3 => "write",
        _ => "read",
    }
}

fn automation_mode_from(id: &str) -> i32 {
    match id {
        "touch" => 1,
        "latch" => 2,
        "write" => 3,
        _ => 0,
    }
}

/// `polish::minTrackHeight` / `maxTrackHeight` (EditorPolish.h).
const MIN_TRACK_HEIGHT: i32 = 16;
const MAX_TRACK_HEIGHT: i32 = MIN_TRACK_HEIGHT + 512;

fn uid_json(uid: u64) -> Json {
    text(&format!("{uid:016x}"))
}

fn uid_value(v: Option<&Json>) -> u64 {
    v.and_then(|x| u64::from_str_radix(x.as_str(), 16).ok()).unwrap_or(0)
}

fn flag(value: bool) -> Json {
    Json::Bool(value)
}

fn get<'a>(v: &'a Json, key: &str) -> Option<&'a Json> {
    v.get(key)
}

fn as_f64(v: Option<&Json>, default: f64) -> f64 {
    v.map(Json::as_f64).unwrap_or(default)
}

fn as_i64(v: Option<&Json>, default: i64) -> i64 {
    v.map(|x| x.as_f64() as i64).unwrap_or(default)
}

fn as_bool(v: Option<&Json>, default: bool) -> bool {
    v.map(Json::as_bool).unwrap_or(default)
}

fn as_str(v: Option<&Json>) -> String {
    v.map(|x| x.as_str().to_owned()).unwrap_or_default()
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
    obj(o)
}

fn plugin_from_json(v: &Json) -> PluginRef {
    let mut p = PluginRef::default();
    p.id = as_str(get(v, "id"));
    p.name = as_str(get(v, "name"));
    p.state = lynx_core::cowvector::CowString::from(as_str(get(v, "state")));
    p.threaded = as_bool(get(v, "threaded"), true);
    p.midi_in_port = as_i64(get(v, "midiInPort"), -1) as i32;
    p.midi_out_port = as_i64(get(v, "midiOutPort"), -1) as i32;
    p.bend_range = as_i64(get(v, "bendRange"), 12) as i32;
    p.mpe = as_bool(get(v, "mpe"), false);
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

// --- the C++ `samplerSettings` / `synthSettings` objects (ProjectFile.cpp channelToVar) -------------
// Written alongside the port's own `sampler`/`synth` objects and read after them, so a file saved by
// the C++ app keeps its channel settings and a file saved here carries them in the C++ shape too.

fn present(v: &Json, key: &str) -> bool {
    get(v, key).is_some()
}

fn stretch_method_from(i: i64) -> StretchMethod {
    match i.clamp(0, STRETCH_METHOD_COUNT as i64 - 1) {
        1 => StretchMethod::Transients,
        2 => StretchMethod::Mono,
        3 => StretchMethod::Beats,
        4 => StretchMethod::Tones,
        5 => StretchMethod::Texture,
        6 => StretchMethod::Complex,
        _ => StretchMethod::General,
    }
}

/// `warpmodes::toList` / `fromList` (core/WarpModes.h): fewer than nine numbers reads as the defaults.
fn warp_modes_to_list(w: &WarpModeSettings) -> Vec<f64> {
    vec![
        w.beats_preserve as f64, w.beats_loop as f64, w.beats_envelope as f64, w.tones_grain as f64, w.texture_grain as f64,
        w.texture_flux as f64, w.pro_formants as f64, w.pro_envelope as f64, if w.complex_pro { 1.0 } else { 0.0 },
        w.beats_law as f64, w.warp_law as f64,
    ]
}

fn warp_modes_from_list(values: &[f64]) -> WarpModeSettings {
    if values.len() < 9 {
        return WarpModeSettings::default();
    }
    let at = |i: usize| values[i];
    let mut w = WarpModeSettings {
        beats_preserve: (at(0) as i64).clamp(0, WarpModeSettings::PRESERVE_TRANSIENTS as i64) as u8,
        beats_loop: (at(1) as i64).clamp(0, 2) as u8,
        beats_envelope: clamp(at(2), 0.0, 100.0) as f32,
        tones_grain: clamp(at(3), WarpModeSettings::TONES_GRAIN_MIN, WarpModeSettings::TONES_GRAIN_MAX) as f32,
        texture_grain: clamp(at(4), WarpModeSettings::TEXTURE_GRAIN_MIN, WarpModeSettings::TEXTURE_GRAIN_MAX) as f32,
        texture_flux: clamp(at(5), 0.0, 100.0) as f32,
        pro_formants: clamp(at(6), 0.0, 100.0) as f32,
        pro_envelope: clamp(at(7), 8.0, 256.0) as f32,
        complex_pro: at(8) != 0.0,
        beats_law: WarpModeSettings::BEATS_LAW_CLASSIC,
        warp_law: WarpModeSettings::WARP_LAW_CLASSIC,
    };
    if values.len() >= 10 {
        w.beats_law = if at(9) >= 1.5 { WarpModeSettings::BEATS_LAW_PITCH_AWARE } else if at(9) >= 0.5 { WarpModeSettings::BEATS_LAW_MEASURED } else { WarpModeSettings::BEATS_LAW_CLASSIC };
    }
    if values.len() >= 11 && at(10) >= 0.5 {
        w.warp_law = WarpModeSettings::WARP_LAW_MEASURED;
    }
    w
}

fn precompute_to_json(p: &SamplePrecompute) -> Json {
    let mut o: Vec<(&str, Json)> = Vec::new();
    for (name, on) in [
        ("removeDc", p.remove_dc), ("normalize", p.normalize), ("reversePolarity", p.reverse_polarity),
        ("fadeStereo", p.fade_stereo), ("swapStereo", p.swap_stereo), ("pingPong", p.ping_pong),
    ] {
        if on {
            o.push((name, flag(true)));
        }
    }
    for (name, v) in [("fadeIn", p.fade_in), ("fadeOut", p.fade_out), ("crossfade", p.crossfade), ("trim", p.trim)] {
        if v != 0 {
            o.push((name, integer(v as i64)));
        }
    }
    let none = SamplePrecompute::default();
    for (name, v, d) in [
        ("boost", p.boost, none.boost), ("eq", p.eq, none.eq), ("ringMix", p.ring_mix, none.ring_mix),
        ("ringFreq", p.ring_freq, none.ring_freq), ("stereoDelay", p.stereo_delay, none.stereo_delay),
        ("cutoff", p.cutoff, none.cutoff), ("resonance", p.resonance, none.resonance),
        ("reverb", p.reverb, none.reverb), ("reverbType", p.reverb_type, none.reverb_type), ("pogo", p.pogo, none.pogo),
    ] {
        if v != d {
            o.push((name, integer(v as i64)));
        }
    }
    if p.clip {
        o.push(("clip", flag(true)));
    }
    obj(o)
}

fn precompute_from_json(v: &Json) -> SamplePrecompute {
    let d = SamplePrecompute::default();
    let i = |k: &str, lo: i64, hi: i64, def: i64| as_i64(get(v, k), def).clamp(lo, hi) as i32;
    SamplePrecompute {
        remove_dc: as_bool(get(v, "removeDc"), false),
        normalize: as_bool(get(v, "normalize"), false),
        reverse_polarity: as_bool(get(v, "reversePolarity"), false),
        fade_stereo: as_bool(get(v, "fadeStereo"), false),
        swap_stereo: as_bool(get(v, "swapStereo"), false),
        ping_pong: as_bool(get(v, "pingPong"), false),
        fade_in: i("fadeIn", 0, 1024, 0),
        fade_out: i("fadeOut", 0, 1024, 0),
        crossfade: i("crossfade", 0, 2048, 0),
        trim: i("trim", 0, 32768, 0),
        boost: i("boost", 0, 256, d.boost as i64),
        eq: i("eq", 0, 256, 128),
        ring_mix: i("ringMix", 0, 256, 0),
        ring_freq: i("ringFreq", 0, 256, 128),
        stereo_delay: i("stereoDelay", 0, 4096, 2048),
        cutoff: i("cutoff", 16, 1024, 1024),
        resonance: i("resonance", 0, 640, 0),
        reverb: i("reverb", 0, 256, 0),
        reverb_type: if as_i64(get(v, "reverbType"), 1) == 0 { 0 } else { 1 },
        pogo: i("pogo", 0, 512, 256),
        clip: as_bool(get(v, "clip"), false),
    }
}

fn cpp_envelopes(o: &mut Vec<(&str, Json)>, filter: &ModEnvelope, pitch: &ModEnvelope) {
    if filter.amount != 0.0 {
        o.push(("filterEnv", envelope_to_json(filter)));
    }
    if pitch.amount != 0.0 {
        o.push(("pitchEnv", envelope_to_json(pitch)));
    }
}

fn cpp_lfo(o: &mut Vec<(&str, Json)>, lfo: &[ChannelLfo; LFO_TARGETS]) {
    if lfo.iter().any(|l| l.amount != 0.0) {
        o.push(("lfo", lfos_to_json(lfo)));
    }
}

fn sampler_settings_to_json(s: &SamplerSettings) -> Json {
    let mut o: Vec<(&str, Json)> = vec![
        ("pitch", number(s.pitch as f64)),
        ("attack", number(s.attack as f64)),
        ("decay", number(s.decay as f64)),
        ("sustain", number(s.sustain as f64)),
        ("release", number(s.release as f64)),
        ("stretchBeats", number(s.stretch_beats as f64)),
        ("keepPitch", flag(s.keep_pitch)),
    ];
    if s.stretch_method != StretchMethod::General {
        o.push(("stretchMethod", integer(s.stretch_method as i64)));
    }
    if s.fl_stretch_mode != 0 {
        o.push(("flStretchMode", integer(s.fl_stretch_mode as i64)));
    }
    if s.fl_stretch_pitch != 0 {
        o.push(("flStretchPitch", integer(s.fl_stretch_pitch as i64)));
    }
    if s.loop_key_root >= 0 {
        o.push(("loopKey", arr(vec![integer(s.loop_key_root as i64), integer(if s.loop_key_minor { 1 } else { 0 }), integer(s.loop_key_source as i64)])));
    }
    if s.stretch_pitch != 0.0 {
        o.push(("stretchPitch", number(s.stretch_pitch as f64)));
    }
    if s.warp_modes != WarpModeSettings::default() {
        o.push(("warpModes", arr(warp_modes_to_list(&s.warp_modes).into_iter().map(number).collect())));
    }
    if !s.warp.is_empty() {
        o.push(("warp", arr(s.warp.iter().map(|w| arr(vec![number(w.seconds), number(w.beats)])).collect())));
    }
    o.push(("region", arr(vec![number(s.region_start as f64), number(s.region_end as f64)])));
    if s.start_offset > 0.0 {
        o.push(("startOffset", number(s.start_offset as f64)));
    }
    if !s.slices.is_empty() {
        o.push(("slices", arr(s.slices.iter().map(|v| Json::Number(project_number(*v as f64, 100000.0))).collect())));
    }
    o.push(("reverse", flag(s.reverse)));
    o.push(("cut", flag(s.cut)));
    if s.porta {
        o.push(("porta", flag(true)));
    }
    if s.porta_beats != SamplerSettings::default().porta_beats {
        o.push(("portaTime", number(s.porta_beats as f64)));
    }
    o.push(("filter", arr(vec![number(s.cutoff as f64), number(s.resonance as f64), integer(s.filter_type as i64)])));
    if s.gain_db != 0.0 {
        o.push(("gainDb", number(s.gain_db as f64)));
    }
    if s.precompute.any() {
        o.push(("precomputed", precompute_to_json(&s.precompute)));
    }
    if !s.use_loop_points {
        o.push(("useLoopPoints", flag(false)));
    }
    if s.fl_velocity_law {
        o.push(("flVelocityLaw", flag(true)));
    }
    if s.clip_note_legacy {
        o.push(("clipNoteLegacy", flag(true)));
    }
    if s.declick_mode != 0 {
        o.push(("declickMode", integer(s.declick_mode as i64)));
    }
    if s.stretch_mul != 0 {
        o.push(("stretchMul", integer(s.stretch_mul as i64)));
    }
    if s.has_loop_override() {
        o.push(("loopStart", integer(s.loop_start)));
        o.push(("loopEnd", integer(s.loop_end)));
    }
    if s.keep_on_disk {
        o.push(("keepOnDisk", flag(true)));
    }
    if s.resample_on_load {
        o.push(("resample", flag(true)));
    }
    if !s.load_regions {
        o.push(("loadRegions", flag(false)));
    }
    if s.load_slice_markers {
        o.push(("loadSliceMarkers", flag(true)));
    }
    if !s.fl_volume_envelope.is_empty() {
        o.push(("flVolumeEnvelope", Json::Array(s.fl_volume_envelope.iter().map(|v| integer(*v as i64)).collect())));
    }
    if !s.flm_pad.is_empty() {
        o.push(("flmPad", arr(s.flm_pad.iter().map(|v| number(*v as f64)).collect())));
    }
    if !s.fl_channel.is_empty() {
        o.push(("flChannel", Json::Array(s.fl_channel.iter().map(|v| integer(*v as i64)).collect())));
    }
    cpp_envelopes(&mut o, &s.filter_env, &s.pitch_env);
    cpp_lfo(&mut o, &s.lfo);
    obj(o)
}

fn sampler_settings_from_json(v: &Json, s: &mut SamplerSettings) {
    // Only the members the C++ object carries; absent = the port's own value (written first).
    if present(v, "pitch") { s.pitch = clamp(as_f64(get(v, "pitch"), 0.0), -24.0, 24.0) as f32; }
    if present(v, "attack") { s.attack = clamp(as_f64(get(v, "attack"), 0.0), 0.0, 2.0) as f32; }
    if present(v, "release") { s.release = clamp(as_f64(get(v, "release"), 0.0), 0.0, 4.0) as f32; }
    if present(v, "decay") { s.decay = clamp(as_f64(get(v, "decay"), 0.0), 0.0, 10.0) as f32; }
    if present(v, "sustain") { s.sustain = clamp(as_f64(get(v, "sustain"), 1.0), 0.0, 1.0) as f32; }
    if present(v, "stretchBeats") { s.stretch_beats = as_f64(get(v, "stretchBeats"), 0.0).max(0.0) as f32; }
    if present(v, "keepPitch") { s.keep_pitch = as_bool(get(v, "keepPitch"), false); }
    if present(v, "stretchMethod") { s.stretch_method = stretch_method_from(as_i64(get(v, "stretchMethod"), 0)); }
    if present(v, "flStretchMode") { s.fl_stretch_mode = as_i64(get(v, "flStretchMode"), 0) as i32; }
    if present(v, "flStretchPitch") { s.fl_stretch_pitch = as_i64(get(v, "flStretchPitch"), 0) as i32; }
    if let Some(Json::Array(k)) = get(v, "loopKey") {
        if k.len() >= 3 {
            s.loop_key_root = clamp(as_f64(Some(&k[0]), 0.0), 0.0, 11.0) as i32;
            s.loop_key_minor = as_i64(Some(&k[1]), 0) != 0;
            s.loop_key_source = clamp(as_f64(Some(&k[2]), 0.0), 0.0, 3.0) as u8;
        }
    }
    if present(v, "stretchPitch") { s.stretch_pitch = clamp(as_f64(get(v, "stretchPitch"), 0.0), -48.0, 48.0) as f32; }
    if let Some(Json::Array(m)) = get(v, "warpModes") {
        s.warp_modes = warp_modes_from_list(&m.iter().map(|x| x.as_f64()).collect::<Vec<_>>());
    }
    if let Some(Json::Array(warp)) = get(v, "warp") {
        s.warp.clear();
        for w in warp {
            if let Json::Array(pair) = w {
                if pair.len() >= 2 {
                    s.warp.push(WarpPoint { seconds: pair[0].as_f64(), beats: pair[1].as_f64() });
                }
            }
        }
    }
    if let Some(Json::Array(region)) = get(v, "region") {
        if region.len() == 2 {
            s.region_start = clamp(region[0].as_f64(), 0.0, 1.0) as f32;
            s.region_end = clamp(region[1].as_f64(), 0.0, 1.0) as f32;
        }
    }
    if present(v, "startOffset") { s.start_offset = clamp(as_f64(get(v, "startOffset"), 0.0), 0.0, 1.0) as f32; }
    if present(v, "slices") {
        s.slices = list(get(v, "slices")).iter().map(|x| clamp(x.as_f64(), 0.0, 1.0) as f32).collect();
    }
    if present(v, "reverse") { s.reverse = as_bool(get(v, "reverse"), false); }
    if present(v, "cut") { s.cut = as_bool(get(v, "cut"), false); }
    if present(v, "porta") { s.porta = as_bool(get(v, "porta"), false); }
    if present(v, "portaTime") { s.porta_beats = clamp(as_f64(get(v, "portaTime"), SamplerSettings::default().porta_beats as f64), 0.0, 8.0) as f32; }
    if let Some(Json::Array(filter)) = get(v, "filter") {
        if filter.len() >= 2 {
            s.cutoff = clamp(filter[0].as_f64(), 20.0, 20000.0) as f32;
            s.resonance = clamp(filter[1].as_f64(), 0.0, 1.0) as f32;
            s.filter_type = if filter.len() >= 3 { clamp(filter[2].as_f64(), 0.0, 3.0) as i32 } else { 0 };
        }
    }
    if present(v, "gainDb") { s.gain_db = clamp(as_f64(get(v, "gainDb"), 0.0), -24.0, 24.0) as f32; }
    if let Some(pre) = get(v, "precomputed") {
        if pre.is_object() {
            s.precompute = precompute_from_json(pre);
        }
    }
    // Absent in the C++ object means true (written only when false).
    s.use_loop_points = as_bool(get(v, "useLoopPoints"), true);
    if present(v, "flVelocityLaw") { s.fl_velocity_law = as_bool(get(v, "flVelocityLaw"), false); }
    if present(v, "clipNoteLegacy") { s.clip_note_legacy = as_bool(get(v, "clipNoteLegacy"), false); }
    if present(v, "declickMode") { s.declick_mode = clamp(as_f64(get(v, "declickMode"), 0.0), 0.0, 5.0) as i32; }
    if present(v, "stretchMul") { s.stretch_mul = (as_i64(get(v, "stretchMul"), 0)).clamp(-20000, 20000) as i32; }
    if present(v, "loopStart") && present(v, "loopEnd") {
        let a = as_i64(get(v, "loopStart"), -1);
        let b = as_i64(get(v, "loopEnd"), -1);
        if a >= 0 && b >= a {
            s.loop_start = a;
            s.loop_end = b;
        }
    }
    if present(v, "keepOnDisk") { s.keep_on_disk = as_bool(get(v, "keepOnDisk"), false); }
    if present(v, "resample") { s.resample_on_load = as_bool(get(v, "resample"), false); }
    s.load_regions = as_bool(get(v, "loadRegions"), true);
    if present(v, "loadSliceMarkers") { s.load_slice_markers = as_bool(get(v, "loadSliceMarkers"), false); }
    if let Some(Json::Array(env)) = get(v, "flVolumeEnvelope") {
        if env.len() == 18 {
            s.fl_volume_envelope = env.iter().map(|x| x.as_f64() as i32).collect();
        }
    }
    if let Some(Json::Array(pad)) = get(v, "flmPad") {
        if pad.len() == 7 {
            s.flm_pad = pad.iter().map(|x| clamp(x.as_f64(), 0.0, 1.0) as f32).collect();
        }
    }
    if let Some(Json::Array(fl)) = get(v, "flChannel") {
        if fl.len() == 89 || fl.len() == 90 {
            s.fl_channel = fl.iter().map(|x| x.as_f64() as i32).collect();
        }
    }
    if present(v, "filterEnv") { s.filter_env = envelope_from_json(get(v, "filterEnv"), 10.0); }
    if present(v, "pitchEnv") { s.pitch_env = envelope_from_json(get(v, "pitchEnv"), 48.0); }
    if present(v, "lfo") { lfos_from_json(get(v, "lfo"), &mut s.lfo); }
}

fn synth_settings_to_json(s: &SynthSettings) -> Json {
    let mut o: Vec<(&str, Json)> = vec![(
        "osc",
        arr(s.osc.iter().map(|osc| arr(vec![
            integer(waveform_index(osc.wave)), integer(osc.octave as i64), number(osc.detune as f64),
            number(osc.level as f64), integer(osc.semitones as i64), number(osc.pan as f64),
        ])).collect()),
    )];
    if s.spectrum.iter().any(|a| *a != 0.0) {
        let joined = |values: &[f32; 256], decimals: usize| text(&values.iter().map(|v| project_float_string(*v, decimals)).collect::<Vec<_>>().join(" "));
        o.push(("spectrum", joined(&s.spectrum, 6)));
        o.push(("spectrumPhase", joined(&s.spectrum_phase, 6)));
        if s.spectrum_decay.iter().any(|a| *a != 0.0) {
            o.push(("spectrumDecay", joined(&s.spectrum_decay, 4)));
            if s.spectrum_target.iter().any(|a| *a != 0.0) {
                o.push(("spectrumTarget", joined(&s.spectrum_target, 6)));
            }
        }
    }
    o.push(("adsr", arr(vec![number(s.attack as f64), number(s.decay as f64), number(s.sustain as f64), number(s.release as f64)])));
    o.push(("filter", arr(vec![number(s.cutoff as f64), number(s.resonance as f64), integer(s.filter_type as i64)])));
    if s.ladder { o.push(("ladder", flag(true))); }
    if s.chorus > 0 { o.push(("chorus", integer(s.chorus as i64))); }
    if s.stereo_tremolo > 0.0 { o.push(("stereoTremolo", number(s.stereo_tremolo as f64))); }
    if s.vibrato_cents > 0.0 { o.push(("vibratoCents", number(s.vibrato_cents as f64))); }
    if s.mono { o.push(("mono", flag(true))); }
    if s.porta { o.push(("porta", flag(true))); }
    if s.porta_beats != SynthSettings::default().porta_beats { o.push(("portaTime", number(s.porta_beats as f64))); }
    if s.am { o.push(("am", flag(true))); }
    if s.ring { o.push(("ring", flag(true))); }
    if s.key_track != 0.0 { o.push(("keyTrack", number(s.key_track as f64))); }
    if s.band_gain != [1.0, 1.0, 1.0] {
        o.push(("bands", text(&s.band_gain.iter().map(|v| format!("{v}")).collect::<Vec<_>>().join(" "))));
    }
    if s.sweep > 0.0 {
        o.push(("sweep", number(s.sweep as f64)));
        o.push(("sweepTime", number(s.sweep_time as f64)));
    }
    if s.fm > 0.0 {
        o.push(("fm", arr(vec![number(s.fm as f64), number(s.fm_decay as f64), number(s.fm_sustain as f64)])));
    }
    cpp_envelopes(&mut o, &s.filter_env, &s.pitch_env);
    cpp_lfo(&mut o, &s.lfo);
    obj(o)
}

fn synth_settings_from_json(v: &Json, s: &mut SynthSettings) {
    if let Some(Json::Array(oscs)) = get(v, "osc") {
        for (i, o) in oscs.iter().take(s.osc.len()).enumerate() {
            let Json::Array(a) = o else { continue };
            if a.len() < 4 { continue; }
            s.osc[i] = SynthOscillator {
                wave: waveform_from(clamp(a[0].as_f64(), 0.0, 5.0) as i64),
                octave: clamp(a[1].as_f64(), -3.0, 3.0) as i32,
                detune: clamp(a[2].as_f64(), -100.0, 100.0) as f32,
                level: clamp(a[3].as_f64(), 0.0, 4.0) as f32,
                semitones: if a.len() >= 6 { clamp(a[4].as_f64(), -11.0, 11.0) as i32 } else { s.osc[i].semitones },
                pan: if a.len() >= 6 { clamp(a[5].as_f64(), -1.0, 1.0) as f32 } else { s.osc[i].pan },
            };
        }
    }
    if let Some(Json::Array(a)) = get(v, "adsr") {
        if a.len() == 4 {
            s.attack = clamp(a[0].as_f64(), 0.0, 10.0) as f32;
            s.decay = clamp(a[1].as_f64(), 0.0, 10.0) as f32;
            s.sustain = clamp(a[2].as_f64(), 0.0, 1.0) as f32;
            s.release = clamp(a[3].as_f64(), 0.0, 10.0) as f32;
        }
    }
    if let Some(Json::Array(f)) = get(v, "filter") {
        if f.len() >= 2 {
            s.cutoff = clamp(f[0].as_f64(), 20.0, 20000.0) as f32;
            s.resonance = clamp(f[1].as_f64(), 0.0, 1.0) as f32;
            s.filter_type = if f.len() >= 3 { clamp(f[2].as_f64(), 0.0, 3.0) as i32 } else { 0 };
            // The C++ reader only touches these inside the filter block.
            s.ladder = as_bool(get(v, "ladder"), false);
            s.chorus = clamp(as_f64(get(v, "chorus"), 0.0), 0.0, 3.0) as i32;
            s.stereo_tremolo = clamp(as_f64(get(v, "stereoTremolo"), 0.0), 0.0, 1.0) as f32;
            s.vibrato_cents = clamp(as_f64(get(v, "vibratoCents"), 0.0), 0.0, 100.0) as f32;
        }
    }
    if present(v, "mono") { s.mono = as_bool(get(v, "mono"), false); }
    if present(v, "porta") { s.porta = as_bool(get(v, "porta"), false); }
    if present(v, "portaTime") { s.porta_beats = clamp(as_f64(get(v, "portaTime"), SynthSettings::default().porta_beats as f64), 0.0, 8.0) as f32; }
    if present(v, "am") { s.am = as_bool(get(v, "am"), false); }
    if present(v, "ring") { s.ring = as_bool(get(v, "ring"), false); }
    for (key, target, lo, hi) in [
        ("spectrum", &mut s.spectrum, -16.0, 16.0),
        ("spectrumPhase", &mut s.spectrum_phase, -16.0, 16.0),
        ("spectrumDecay", &mut s.spectrum_decay, 0.0, 60.0),
        ("spectrumTarget", &mut s.spectrum_target, 0.0, 16.0),
    ] {
        if present(v, key) {
            for (h, token) in as_str(get(v, key)).split_whitespace().take(target.len()).enumerate() {
                target[h] = clamp(float_value(token) as f64, lo, hi) as f32;
            }
        }
    }
    if present(v, "keyTrack") { s.key_track = clamp(as_f64(get(v, "keyTrack"), 0.0), -2.0, 2.0) as f32; }
    if present(v, "bands") {
        let bands_text = as_str(get(v, "bands"));
        let bands: Vec<&str> = bands_text.split_whitespace().collect();
        if bands.len() == 3 {
            for b in 0..3 {
                s.band_gain[b] = clamp(float_value(bands[b]) as f64, 0.0, 4.0) as f32;
            }
        }
    }
    if present(v, "sweep") { s.sweep = clamp(as_f64(get(v, "sweep"), 0.0), 0.0, 200.0) as f32; }
    if present(v, "sweepTime") { s.sweep_time = clamp(as_f64(get(v, "sweepTime"), 0.1), 0.0005, 30.0) as f32; }
    if let Some(Json::Array(fm)) = get(v, "fm") {
        if fm.len() >= 3 {
            s.fm = clamp(fm[0].as_f64(), 0.0, 16.0) as f32;
            s.fm_decay = clamp(fm[1].as_f64(), 0.0, 30.0) as f32;
            s.fm_sustain = clamp(fm[2].as_f64(), 0.0, 1.0) as f32;
        }
    }
    if present(v, "filterEnv") { s.filter_env = envelope_from_json(get(v, "filterEnv"), 10.0); }
    if present(v, "pitchEnv") { s.pitch_env = envelope_from_json(get(v, "pitchEnv"), 48.0); }
    if present(v, "lfo") { lfos_from_json(get(v, "lfo"), &mut s.lfo); }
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
        ("cutoff", number(s.cutoff as f64)),
        ("resonance", number(s.resonance as f64)),
        ("filterType", integer(s.filter_type as i64)),
        ("gain", number(s.gain_db as f64)),
        ("porta", flag(s.porta)),
        ("portaBeats", number(s.porta_beats as f64)),
        ("loopStart", integer(s.loop_start)),
        ("loopEnd", integer(s.loop_end)),
        ("regionStart", number(s.region_start as f64)),
        ("regionEnd", number(s.region_end as f64)),
        ("startOffset", number(s.start_offset as f64)),
        ("slicesToEnd", flag(s.slices_to_end)),
        ("slicesCutAtEnd", flag(s.slices_cut_at_end)),
        ("useLoopPoints", flag(s.use_loop_points)),
        ("filterEnv", envelope_to_json(&s.filter_env)),
        ("pitchEnv", envelope_to_json(&s.pitch_env)),
        ("lfo", lfos_to_json(&s.lfo)),
    ];
    if !s.warp.is_empty() {
        let mut points = Vec::new();
        for p in &s.warp {
            points.push(number(p.seconds));
            points.push(number(p.beats));
        }
        o.push(("warp", arr(points)));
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
    s.cutoff = clamp(as_f64(get(v, "cutoff"), s.cutoff as f64), 20.0, 20000.0) as f32;
    s.resonance = clamp(as_f64(get(v, "resonance"), s.resonance as f64), 0.0, 1.0) as f32;
    s.filter_type = as_i64(get(v, "filterType"), s.filter_type as i64) as i32;
    s.gain_db = clamp(as_f64(get(v, "gain"), s.gain_db as f64), -24.0, 24.0) as f32;
    s.porta = as_bool(get(v, "porta"), s.porta);
    s.porta_beats = clamp(as_f64(get(v, "portaBeats"), s.porta_beats as f64), 0.0, 4.0) as f32;
    s.loop_start = as_i64(get(v, "loopStart"), s.loop_start).max(0);
    s.loop_end = as_i64(get(v, "loopEnd"), s.loop_end).max(0);
    s.region_start = clamp(as_f64(get(v, "regionStart"), s.region_start as f64), 0.0, 1.0) as f32;
    s.region_end = clamp(as_f64(get(v, "regionEnd"), s.region_end as f64), 0.0, 1.0) as f32;
    s.start_offset = clamp(as_f64(get(v, "startOffset"), s.start_offset as f64), 0.0, 1.0) as f32;
    s.slices_to_end = as_bool(get(v, "slicesToEnd"), s.slices_to_end);
    s.slices_cut_at_end = as_bool(get(v, "slicesCutAtEnd"), s.slices_cut_at_end);
    s.use_loop_points = as_bool(get(v, "useLoopPoints"), s.use_loop_points);
    s.filter_env = envelope_from_json(get(v, "filterEnv"), 10.0);
    s.pitch_env = envelope_from_json(get(v, "pitchEnv"), 48.0);
    lfos_from_json(get(v, "lfo"), &mut s.lfo);
    if let Some(Json::Array(points)) = get(v, "warp") {
        s.warp.clear();
        for pair in points.chunks(2) {
            if pair.len() == 2 {
                s.warp.push(WarpPoint { seconds: pair[0].as_f64(), beats: pair[1].as_f64() });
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
        ("attack", number(s.attack as f64)),
        ("decay", number(s.decay as f64)),
        ("sustain", number(s.sustain as f64)),
        ("release", number(s.release as f64)),
        ("cutoff", number(s.cutoff as f64)),
        ("resonance", number(s.resonance as f64)),
        ("filterType", integer(s.filter_type as i64)),
        ("ladder", flag(s.ladder)),
        ("chorus", integer(s.chorus as i64)),
        ("tremolo", number(s.stereo_tremolo as f64)),
        ("vibrato", number(s.vibrato_cents as f64)),
        ("keyTrack", number(s.key_track as f64)),
        ("filterEnv", envelope_to_json(&s.filter_env)),
        ("pitchEnv", envelope_to_json(&s.pitch_env)),
        ("lfo", lfos_to_json(&s.lfo)),
        ("mono", flag(s.mono)),
        ("porta", flag(s.porta)),
        ("portaBeats", number(s.porta_beats as f64)),
        ("am", flag(s.am)),
        ("ring", flag(s.ring)),
        ("fm", number(s.fm as f64)),
        ("fmDecay", number(s.fm_decay as f64)),
        ("fmSustain", number(s.fm_sustain as f64)),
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
    s.attack = clamp(as_f64(get(v, "attack"), s.attack as f64), 0.0, 20.0) as f32;
    s.decay = clamp(as_f64(get(v, "decay"), s.decay as f64), 0.0, 20.0) as f32;
    s.sustain = clamp(as_f64(get(v, "sustain"), s.sustain as f64), 0.0, 1.0) as f32;
    s.release = clamp(as_f64(get(v, "release"), s.release as f64), 0.0, 20.0) as f32;
    s.cutoff = clamp(as_f64(get(v, "cutoff"), s.cutoff as f64), 20.0, 20000.0) as f32;
    s.resonance = clamp(as_f64(get(v, "resonance"), s.resonance as f64), 0.0, 1.0) as f32;
    s.filter_type = as_i64(get(v, "filterType"), s.filter_type as i64) as i32;
    s.ladder = as_bool(get(v, "ladder"), s.ladder);
    s.chorus = as_i64(get(v, "chorus"), s.chorus as i64) as i32;
    s.stereo_tremolo = as_f64(get(v, "tremolo"), s.stereo_tremolo as f64) as f32;
    s.vibrato_cents = as_f64(get(v, "vibrato"), s.vibrato_cents as f64) as f32;
    s.key_track = as_f64(get(v, "keyTrack"), s.key_track as f64) as f32;
    s.filter_env = envelope_from_json(get(v, "filterEnv"), 10.0);
    s.pitch_env = envelope_from_json(get(v, "pitchEnv"), 48.0);
    lfos_from_json(get(v, "lfo"), &mut s.lfo);
    s.mono = as_bool(get(v, "mono"), s.mono);
    s.porta = as_bool(get(v, "porta"), s.porta);
    s.porta_beats = as_f64(get(v, "portaBeats"), s.porta_beats as f64) as f32;
    s.am = as_bool(get(v, "am"), s.am);
    s.ring = as_bool(get(v, "ring"), s.ring);
    s.fm = as_f64(get(v, "fm"), s.fm as f64) as f32;
    s.fm_decay = as_f64(get(v, "fmDecay"), s.fm_decay as f64) as f32;
    s.fm_sustain = as_f64(get(v, "fmSustain"), s.fm_sustain as f64) as f32;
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
            e.params[i] = clamp(p.as_f64(), 0.0, 1.0) as f32;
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
        e.ab_other = other.iter().take(MAX_EFFECT_PARAMS).map(|x| clamp(x.as_f64(), 0.0, 1.0) as f32).collect();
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
            curve: list(get(l, "curve")).iter().map(|x| clamp(x.as_f64(), 0.0, 1.0) as f32).collect(),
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
    obj(o)
}

fn automation_from_json(v: &Json) -> Automation {
    let mut a = Automation::default();
    a.name = as_str(get(v, "name"));
    a.target = target_from_json(get(v, "target"));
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
                mode: values.get(3).map(|x| x.as_f64() as u8).unwrap_or(0),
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
                link.scale = scale.iter().map(|x| x.as_f64() as f32).collect();
            }
            a.links.push(link);
        }
    }
    a.tempo_markers = as_bool(get(v, "tempoMarkers"), false);
    a.colour = 0xFF00_0000 | (as_i64(get(v, "colour"), 0) as u32 & 0xFFFFFF);
    a.rack_slot = as_i64(get(v, "rackSlot"), -1) as i32;
    if let Some(Json::Array(r)) = get(v, "range") {
        if r.len() == 4 {
            a.range_min = r[0].as_f64() as f32;
            a.range_max = r[1].as_f64() as f32;
            a.points_min = r[2].as_f64() as f32;
            a.points_max = r[3].as_f64() as f32;
        }
    }
    a.muted = as_bool(get(v, "muted"), false);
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
    pool.amount = clamp(as_f64(get(v, "amount"), 1.0), 0.0, 1.0) as f32;
    for g in list(get(v, "grooves")) {
        let id = as_i64(get(g, "id"), 0) as u32;
        if id == 0 || pool.grooves.iter().any(|x| x.id == id) {
            continue;
        }
        let mut groove = Groove {
            id,
            name: as_str(get(g, "name")),
            base: match as_i64(get(g, "base"), 3) {
                0 => GrooveBase::Quarter,
                1 => GrooveBase::Eighth,
                2 => GrooveBase::EighthTriplet,
                4 => GrooveBase::SixteenthTriplet,
                5 => GrooveBase::ThirtySecond,
                _ => GrooveBase::Sixteenth,
            },
            quantize: as_f64(get(g, "quantize"), 0.0) as f32,
            timing: as_f64(get(g, "timing"), 1.0) as f32,
            random: as_f64(get(g, "random"), 0.0) as f32,
            velocity: as_f64(get(g, "velocity"), 0.0) as f32,
            length: as_i64(get(g, "length"), 4 * 960).max(1),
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
        action: a.get(4).map(|x| x.as_f64() as i32).unwrap_or(0),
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
            colour: a.get(3).map(|x| x.as_f64() as u32).unwrap_or(0),
            uid: a.get(4).map(|x| u64::from_str_radix(x.as_str(), 16).unwrap_or(0)).unwrap_or(0),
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
            bass: a.get(5).map(|x| x.as_f64() as i32).unwrap_or(-1),
            uid: a.get(6).map(|x| u64::from_str_radix(x.as_str(), 16).unwrap_or(0)).unwrap_or(0),
        };
        if let Some(Json::Array(ext)) = a.get(4) {
            chord.extensions = ext.iter().map(|e| e.as_f64() as i32).collect();
        }
        out.push(chord);
    }
    out
}

// FL's legacy Pattern Blocks: [[pattern, start], ...]; a muted block has a third element, 1.
fn blocks_to_json(list: &[PatternBlock]) -> Json {
    arr(list
        .iter()
        .map(|b| {
            if b.muted {
                arr(vec![integer(b.pattern as i64), integer(b.start), integer(1)])
            } else {
                arr(vec![integer(b.pattern as i64), integer(b.start)])
            }
        })
        .collect())
}

fn blocks_from_json(v: Option<&Json>, pattern_count: i32) -> Vec<PatternBlock> {
    let mut out = Vec::new();
    for b in list(v) {
        if let Json::Array(items) = b {
            if items.len() == 2 || items.len() == 3 {
                out.push(PatternBlock {
                    pattern: items[0].as_f64() as i32,
                    start: items[1].as_f64() as i64,
                    muted: items.len() == 3 && items[2].as_f64() as i32 != 0,
                });
            }
        }
    }
    lynx_core::song::patternblocks::normalize(&mut out, pattern_count);
    out
}

fn arrangement_to_json(a: &Arrangement, current: bool) -> Json {
    let mut o: Vec<(String, Json)> = vec![("name".to_string(), text(&a.name))];
    // The current arrangement's blocks travel at the root, same as the C++ writer.
    if !current && !a.blocks.is_empty() {
        o.push(("blocks".to_string(), blocks_to_json(&a.blocks)));
    }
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

fn arrangement_from_json(v: &Json, pattern_count: i32) -> Arrangement {
    let mut a = Arrangement::default();
    a.name = as_str(get(v, "name"));
    a.blocks = blocks_from_json(get(v, "blocks"), pattern_count);
    if let Some(Json::Array(l)) = get(v, "loop") {
        if l.len() == 2 {
            a.loop_start = as_i64(Some(&l[0]), 0);
            a.loop_end = as_i64(Some(&l[1]), 0);
        }
    }
    markers_from_json(v, &mut a.markers);
    a.sections = sections_from_json(get(v, "sections"));
    a.chords = chords_from_json(get(v, "chords"));
    a.uid = get(v, "uid").map(|x| u64::from_str_radix(x.as_str(), 16).unwrap_or(0)).unwrap_or(0);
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
                uid: get(c, "uid").map(|x| u64::from_str_radix(x.as_str(), 16).unwrap_or(0)).unwrap_or(0),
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
                clip: get(t, "clip").map(|x| u64::from_str_radix(x.as_str(), 16).unwrap_or(0)).unwrap_or(0),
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
                person.insert_first = i[0].as_f64() as i32;
                person.insert_count = i[1].as_f64() as i32;
            }
        }
        if let Some(Json::Array(r)) = get(p, "rows") {
            if r.len() == 2 {
                person.row_first = r[0].as_f64() as i32;
                person.row_count = r[1].as_f64() as i32;
            }
        }
        s.participants.push(person);
    }
}

// --- window layout, mixer-track state, exact snapshots ---------------------------------------------

/// The window layout a project carries beside the Song (`ProjectFile::WindowLayout`).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct WindowLayout {
    pub style: i32,
    pub text: String,
    /// The channel / plugin window places (`windowPlaces`), kept as JSON.
    pub places: Option<Json>,
}

/// Add the layout at the end of a project text (unchanged when the layout is empty).
pub fn with_window_layout(json: &str, layout: &WindowLayout) -> String {
    let Some(end) = json.rfind('}') else { return json.to_owned() };
    if layout.text.is_empty() && layout.places.is_none() {
        return json.to_owned();
    }
    let mut add = String::new();
    if !layout.text.is_empty() {
        add.push_str(&format!(",\n  \"windowLayout\": {}", json_text(&arr(vec![integer(layout.style as i64), text(&layout.text)]))));
    }
    if let Some(places) = &layout.places {
        add.push_str(&format!(",\n  \"windowPlaces\": {}", json_text(places)));
    }
    format!("{}{}\n{}", json[..end].trim_end(), add, &json[end..])
}

/// The layout a parsed project root holds.
pub fn window_layout_of(root: &Json) -> WindowLayout {
    let mut layout = WindowLayout::default();
    if let Some(Json::Array(v)) = get(root, "windowLayout") {
        if v.len() == 2 {
            layout.style = v[0].as_f64() as i32;
            layout.text = v[1].as_str().to_owned();
        }
    }
    layout.places = get(root, "windowPlaces").cloned();
    layout
}

/// A mixer track's own state ("Save mixer track state as..."): its effects and settings, not its routing,
/// input, mute or solo.
pub fn mixer_track_state_to_json(track: &MixerTrack) -> String {
    let mut state = track.clone();
    state.sends.clear();
    state.lost_sends.clear();
    state.to_master = true;
    state.master_level = 1.0;
    state.input_channel = -1;
    state.output_channel = lynx_core::song::project::OUTPUT_DEFAULT;
    state.output_mode = OutputMode::Stereo;
    state.monitor = lynx_core::song::mixer::InputMonitor::Automatic;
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
    let root = parse(json).ok_or_else(|| "invalid JSON".to_owned())?;
    if as_str(get(&root, "format")) != "lynx-mixer-track" {
        return Err("not a LYNX SHARE mixer track state".into());
    }
    let track = get(&root, "track").ok_or_else(|| "not a LYNX SHARE mixer track state".to_owned())?;
    Ok(mixer_from_json(track))
}

/// FL's "Open mixer track state": the effects and the track's settings; the routing stays.
pub fn apply_mixer_track_state(target: &mut MixerTrack, state: &MixerTrack, take_name: bool) {
    if take_name && !state.name.is_empty() {
        target.name = state.name.clone();
    }
    if take_name || state.colour != 0 {
        target.colour = state.colour;
    }
    target.volume = state.volume;
    target.pan = state.pan;
    target.stereo = state.stereo;
    target.invert_phase = state.invert_phase;
    target.swap_channels = state.swap_channels;
    target.eq = state.eq.clone();
    target.threaded = state.threaded;
    target.effects = state.effects.clone();
    // Round 190bu: a state is the whole chain, its Blend and its preset name too.
    target.chain_blend = state.chain_blend;
    target.chain_preset = state.chain_preset.clone();
    target.smart_controls = state.smart_controls.clone(); // (round 190ke)
}

/// One channel as the project stores it, for a LYNX device inside a DAWproject file
/// (`core/DawProject.h`'s nativeInstrumentState): LYNX -> DAWproject -> LYNX keeps every field.
pub fn channel_state_bytes(channel: &ChannelDef) -> Vec<u8> {
    json_text(&obj(vec![
        ("format", text("lynx-channel")),
        ("channel", channel_to_json(channel)),
    ]))
    .into_bytes()
}

pub fn channel_from_state_bytes(bytes: &[u8]) -> Option<ChannelDef> {
    let root = parse(std::str::from_utf8(bytes).ok()?)?;
    if as_str(get(&root, "format")) != "lynx-channel" {
        return None;
    }
    let channel = get(&root, "channel")?;
    if !channel.is_object() {
        return None;
    }
    Some(channel_from_json(channel))
}

pub fn effect_state_bytes(slot: &EffectSlot) -> Vec<u8> {
    json_text(&obj(vec![
        ("format", text("lynx-effect")),
        ("effect", effect_to_json(slot)),
    ]))
    .into_bytes()
}

pub fn effect_from_state_bytes(bytes: &[u8]) -> Option<EffectSlot> {
    let root = parse(std::str::from_utf8(bytes).ok()?)?;
    if as_str(get(&root, "format")) != "lynx-effect" {
        return None;
    }
    let effect = get(&root, "effect")?;
    if !effect.is_object() {
        return None;
    }
    effect_from_json(effect)
}

/// Remote snapshots keep model float precision. Ordinary saved files round their numbers; this keeps
/// every digit (the C++ `toJsonExact` / `exactNumbers`).
pub fn to_json_exact(song: &Song) -> String {
    struct Reset;
    impl Drop for Reset {
        fn drop(&mut self) {
            EXACT_NUMBERS.with(|e| e.set(false));
        }
    }
    EXACT_NUMBERS.with(|e| e.set(true));
    let _reset = Reset;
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
        a.chord = chord.iter().map(|c| clamp(c.as_f64(), -48.0, 48.0) as i32).collect();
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
            m.levels.pan = clamp(l[0].as_f64(), -1.0, 1.0) as f32;
            m.levels.volume = clamp(l[1].as_f64(), 0.0, 2.0) as f32;
            m.levels.mod_x = clamp(l[2].as_f64(), -1.0, 1.0) as f32;
            m.levels.mod_y = clamp(l[3].as_f64(), -1.0, 1.0) as f32;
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
    list(v).iter().map(|x| x.as_f64() as f32).collect()
}

fn read_floats(v: Option<&Json>, out: &mut [f32]) {
    for (i, x) in list(v).iter().take(out.len()).enumerate() {
        out[i] = x.as_f64() as f32;
    }
}

fn read_ints(v: Option<&Json>, out: &mut Vec<i32>) {
    out.clear();
    out.extend(list(v).iter().map(|x| x.as_f64() as i32));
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

fn saved_point_mode(pt: &[Json]) -> u8 {
    if pt.len() >= 4 {
        as_i64(Some(&pt[3]), 0).clamp(0, (lynx_core::flcurve::MODE_COUNT - 1) as i64) as u8
    } else if pt.len() >= 3 && as_f64(Some(&pt[2]), 0.0) != 0.0 {
        AutomationPoint::LEGACY_CURVE
    } else {
        0
    }
}

fn curve_points_to_json(list: &[AutomationPoint]) -> Json {
    let points: Vec<Json> = list
        .iter()
        .map(|pt| {
            let mut p = vec![integer(pt.tick), Json::Number(project_number(pt.value as f64, 10000.0))];
            if pt.mode == AutomationPoint::LEGACY_CURVE || (pt.mode == 0 && pt.tension == 0.0) {
                p.push(Json::Number(project_number(pt.tension as f64, 1000.0)));
            } else {
                p.push(Json::Number(pt.tension as f64));
                p.push(integer(pt.mode as i64));
            }
            arr(p)
        })
        .collect();
    arr(points)
}

fn curve_points_from_json(v: Option<&Json>) -> Vec<AutomationPoint> {
    let mut out = Vec::new();
    for pt in list(v) {
        let Json::Array(values) = pt else { continue };
        if values.len() < 2 {
            continue;
        }
        out.push(AutomationPoint {
            tick: as_i64(Some(&values[0]), 0),
            value: clamp(as_f64(Some(&values[1]), 0.5), 0.0, 1.0) as f32,
            tension: clamp(as_f64(values.get(2), 0.0), -1.0, 1.0) as f32,
            mode: saved_point_mode(values),
        });
    }
    out.sort_by_key(|p| p.tick);
    out
}

fn clip_envelopes_to_json(song: &Song, remap: &[i32], count: usize) -> Json {
    let mut used: Vec<Option<&ClipEnvelope>> = vec![None; count];
    for (i, &slot) in remap.iter().enumerate() {
        if slot >= 0 && (slot as usize) < count {
            if let Some(env) = song.clip_envelopes.get(i) {
                used[slot as usize] = Some(env);
            }
        }
    }
    let out: Vec<Json> = used
        .into_iter()
        .map(|entry| {
            let mut o = Vec::new();
            if let Some(e) = entry {
                if !e.volume.is_empty() {
                    o.push(("volume", curve_points_to_json(&e.volume)));
                }
                if !e.pan.is_empty() {
                    o.push(("pan", curve_points_to_json(&e.pan)));
                }
                if e.shown != 0 {
                    o.push(("shown", integer(e.shown as i64)));
                }
            }
            obj(o)
        })
        .collect();
    arr(out)
}

fn clip_envelopes_from_json(v: Option<&Json>) -> Vec<ClipEnvelope> {
    list(v)
        .into_iter()
        .map(|o| ClipEnvelope {
            volume: curve_points_from_json(get(o, "volume")),
            pan: curve_points_from_json(get(o, "pan")),
            shown: as_i64(get(o, "shown"), 0).clamp(0, 2) as u8,
        })
        .collect()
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
    let slots: Vec<Json> = g
        .slots
        .iter()
        .map(|s| {
            obj(vec![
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
            ])
        })
        .collect();
    let clips: Vec<Json> = g
        .clips
        .iter()
        .map(|c| obj(vec![("slot", integer(c.grid_slot as i64)), ("clip", clip_to_json_with_envelopes(c, envelopes))]))
        .collect();
    obj(vec![
        ("quant", integer(launch_quant_value(g.global_quant))),
        ("backOnStop", flag(g.back_on_stop)),
        ("followActions", flag(g.follow_actions)),
        ("scenes", arr(scenes)),
        ("clips", arr(clips)),
        ("slots", arr(slots)),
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

fn clip_grid_from_json(v: Option<&Json>, clip_envelope_count: usize) -> Option<ClipGrid> {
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
                slot.scale_root = scale[2].as_f64() as i8;
                slot.scale_index = scale[3].as_f64() as i16;
            }
        }
        slots.push(slot);
    }
    g.mixer_view = mixer_view_from(get(v, "mixerView"));
    match get(v, "cue") {
        // The C++ object form.
        Some(cue) if cue.is_object() => {
            g.cue = SessionCue {
                cue_mode: as_bool(get(cue, "mode"), false),
                out: as_i64(get(cue, "out"), -1).clamp(-1, 255) as i32,
                out_mode: output_mode_from(as_i64(get(cue, "outMode"), 0)),
                volume: clamp(as_f64(get(cue, "volume"), 0.85), 0.0, 1.0) as f32,
            };
        }
        // This port's earlier array form.
        Some(Json::Array(cue)) if cue.len() >= 4 => {
            g.cue = SessionCue {
                cue_mode: cue[0].as_bool(),
                out: cue[1].as_f64() as i32,
                out_mode: output_mode_from(cue[2].as_f64() as i64),
                volume: cue[3].as_f64() as f32,
            };
        }
        _ => {}
    }
    // Entries carrying their own slot fields (the C++ `clipGridToVar` shape, one slot per clip,
    // `clip` an array holding the one clip) extend the slot list in order; this port's earlier
    // entries name their slot with `slot`.
    for c in list(get(v, "clips")) {
        let Some(clip_json) = get(c, "clip") else { continue };
        let single = match clip_json {
            Json::Array(items) if items.first().is_some_and(|i| matches!(i, Json::Array(_))) => items.first(),
            other => Some(other),
        };
        let Some(clip_json) = single else { continue };
        let Some(mut clip) = clip_from_json(clip_json, clip_envelope_count) else { continue };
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
                    slot.own_scale = scale[0].as_bool();
                    slot.scale_on = scale[1].as_bool();
                    slot.scale_root = clamp(scale[2].as_f64(), 0.0, 11.0) as i8;
                    slot.scale_index = (scale[3].as_f64() as i64).max(0) as i16;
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
    if g.scenes.is_empty() {
        g.scenes.push(ClipGridScene::default());
    }
    g.slots = slots;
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

fn apply_clip_notes(rows: Option<&Json>, clips: &mut [Clip], notes: &mut Vec<String>) {
    for row in list(rows) {
        if let Json::Array(a) = row {
            if a.len() >= 2 && a[1].is_string() {
                let text = a[1].as_str().to_owned();
                if !text.is_empty() {
                    if let Some(clip) = clips.get_mut(a[0].as_f64() as usize) {
                        if notes.len() < 0xffff {
                            notes.push(text);
                            clip.note = notes.len() as u16;
                        }
                    }
                }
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
                        ("clips", arr(v.clips.iter().map(|c| clip_to_json_with_envelopes(c, envelopes)).collect())),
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

fn playlist_tracks_from_json(v: Option<&Json>, clip_notes: &mut Vec<String>, clip_envelope_count: usize) -> Vec<PlaylistTrack> {
    let mut out = Vec::new();
    for t in list(v) {
        // The C++ row form: [track index, name, muted] (the rest rides in the root rows).
        if let Json::Array(a) = t {
            if a.len() >= 3 {
                let index = a[0].as_f64() as usize;
                if out.len() <= index {
                    out.resize_with(index + 1, PlaylistTrack::default);
                }
                out[index].name = a[1].as_str().to_owned();
                out[index].muted = a[2].as_bool();
            }
            continue;
        }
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
                track.lanes.push(AutomationLane { automation: a[0].as_f64() as i32, height: a[1].as_f64() as i32 });
            }
        }
        for v in list(get(t, "versions")) {
            let mut version = TrackVersion {
                name: as_str(get(v, "name")),
                has_chain: as_bool(get(v, "hasChain"), false),
                ..TrackVersion::default()
            };
            for c in list(get(v, "clips")) {
                if let Some(clip) = clip_from_json(c, clip_envelope_count) {
                    version.clips.push(clip);
                }
            }
            apply_clip_notes(get(v, "clipNotes").or_else(|| get(v, "playlistClipNotes")), &mut version.clips, clip_notes);
            for l in list(get(v, "lanes")) {
                let Json::Array(a) = l else { continue };
                if a.len() >= 2 {
                    version.lanes.push(AutomationLane { automation: a[0].as_f64() as i32, height: a[1].as_f64() as i32 });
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
fn playlist_versions_from_root(root: &Json, tracks: &mut Vec<PlaylistTrack>, clip_notes: &mut Vec<String>, clip_envelope_count: usize) {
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
                for c in list(get(o, "clips")) {
                    if let Some(mut clip) = clip_from_json(c, clip_envelope_count) {
                        clip.track = index as i32;
                        version.clips.push(clip);
                    }
                }
                apply_clip_notes(get(o, "playlistClipNotes"), &mut version.clips, clip_notes);
                for l in list(get(o, "lanes")) {
                    if let Json::Array(a) = l {
                        if !a.is_empty() {
                            version.lanes.push(AutomationLane {
                                automation: a[0].as_f64() as i32,
                                height: if a.len() >= 2 { clamp(a[1].as_f64(), 0.0, 2000.0) as i32 } else { 0 },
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
            if a.len() >= 3 && (0..500).contains(&(a[0].as_f64() as i64)) {
                let index = a[0].as_f64() as usize;
                if tracks.len() <= index {
                    tracks.resize_with(index + 1, PlaylistTrack::default);
                }
                tracks[index].locked_to_content = a[1].as_f64() != 0.0;
                tracks[index].locked_height = clamp(a[2].as_f64(), -1000.0, 1000.0) as i32;
            }
        }
    }
    for row in list(get(root, "playlistOwnClips")) {
        let index = row.as_f64() as i64;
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
            if a.len() >= 2 && a[1].is_string() && (0..500).contains(&(a[0].as_f64() as i64)) {
                let index = a[0].as_f64() as usize;
                if tracks.len() <= index {
                    tracks.resize_with(index + 1, PlaylistTrack::default);
                }
                tracks[index].notes = a[1].as_str().to_owned();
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

fn modulators_to_json(mods: &[Modulator]) -> (Vec<Json>, Vec<Json>) {
    // C++ splits: LFOs stay in "modulators" (old readers understand them); other kinds go in
    // "modulators190ox" with "at" so mixed lists keep their order. Unknown members are ignored.
    let mixed = mods.iter().any(|m| m.kind != ModKind::Lfo);
    let mut lfos: Vec<Json> = Vec::new();
    let mut more: Vec<Json> = Vec::new();
    for (i, m) in mods.iter().enumerate() {
        let routes: Vec<Json> = m
            .routes
            .iter()
            .map(|r| {
                let mut values = match target_to_json(&r.target) {
                    Json::Array(items) => items,
                    _ => Vec::new(),
                };
                values.push(number(r.depth as f64));
                if r.base >= 0.0 {
                    values.push(number(r.base as f64)); // 6th value = hosted-plugin base
                }
                arr(values)
            })
            .collect();
        let mut o = vec![
            ("name", text(&m.name)),
            ("shape", integer(mod_shape_index(m.shape))),
            ("sync", flag(m.sync)),
            ("beats", number(m.beats)),
            ("hz", number(m.hz)),
            ("phase", number(m.phase as f64)),
            ("unipolar", flag(m.unipolar)),
            ("seed", integer(m.seed as i64)),
        ];
        o.push(("routes", arr(routes)));
        if mixed {
            o.push(("at", integer(i as i64)));
        }
        if m.host.kind != AutomationTargetKind::None {
            o.push(("host", target_to_json(&m.host)));
        }
        if m.kind == ModKind::Lfo {
            lfos.push(obj(o));
            continue;
        }
        o.push(("kind", integer(m.kind as i64)));
        if m.input.kind != AutomationTargetKind::None {
            o.push(("input", target_to_json(&m.input)));
        }
        o.push(("attack", number(m.attack as f64)));
        o.push(("decay", number(m.decay as f64)));
        o.push(("sustain", number(m.sustain as f64)));
        o.push(("release", number(m.release as f64)));
        o.push(("gain", number(m.gain as f64)));
        o.push(("steps", arr(m.steps.iter().map(|s| number(*s as f64)).collect())));
        o.push(("glide", number(m.glide as f64)));
        o.push(("smooth", number(m.smooth as f64)));
        o.push(("macro", number(m.macro_value as f64))); // C++ name
        more.push(obj(o));
    }
    (lfos, more)
}

fn modulators_from_json(v: Option<&Json>, has_extra: bool, out: &mut Vec<(usize, Modulator)>) {
    for (pos, m) in list(v).iter().enumerate() {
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
            // C++ writes "macro"; accept the old "macroValue" name this port used before.
            macro_value: as_f64(get(m, "macro").or_else(|| get(m, "macroValue")), 0.0) as f32,
            ..Modulator::default()
        };
        if !has_extra {
            modulator.kind = ModKind::Lfo;
        }
        for s in list(get(m, "steps")) {
            if modulator.steps.len() < 32 {
                modulator.steps.push(clamp(s.as_f64() as f64, -1.0, 1.0) as f32);
            }
        }
        for r in list(get(m, "routes")) {
            let Json::Array(a) = r else { continue };
            if a.len() >= 5 {
                // [kind, index, slot, param, depth(, base)]
                let target = AutomationTarget {
                    kind: target_kind_from_name(&as_str(Some(&a[0]))),
                    index: as_i64(Some(&a[1]), 0) as i32,
                    slot: as_i64(Some(&a[2]), 0) as i32,
                    param: as_i64(Some(&a[3]), 0) as i32,
                };
                modulator.routes.push(ModRoute {
                    target,
                    depth: a[4].as_f64() as f32,
                    base: if a.len() >= 6 { a[5].as_f64() as f32 } else { -1.0 },
                });
            }
        }
        let at = as_i64(get(m, "at"), out.len() as i64).max(0) as usize; // C++ default: read.size()
        out.push((at, modulator));
    }
}

fn vcas_to_json(vcas: &[lynx_core::song::mixer::Vca]) -> Json {
    arr(vcas.iter().map(|v| {
        let mut o = vec![("name", text(&v.name))];
        if v.colour != 0 {
            o.push(("colour", text(&format!("{:06x}", v.colour & 0xFFFFFF))));
        }
        o.push(("level", number(v.level as f64)));
        if v.muted { o.push(("muted", flag(true))); }
        o.push(("members", arr(v.members.iter().map(|m| integer(*m as i64)).collect())));
        if v.parent >= 0 { o.push(("parent", integer(v.parent as i64))); }
        obj(o)
    }).collect())
}

fn vcas_from_json(v: Option<&Json>) -> Vec<lynx_core::song::mixer::Vca> {
    let mut out = Vec::new();
    for e in list(v) {
        let mut vca = lynx_core::song::mixer::Vca::default();
        vca.name = as_str(get(e, "name"));
        if let Some(colour) = get(e, "colour") {
            vca.colour = 0xFF00_0000 | u32::from_str_radix(colour.as_str(), 16).unwrap_or(0);
        }
        vca.level = as_f64(get(e, "level"), vca.level as f64) as f32;
        vca.muted = as_bool(get(e, "muted"), false);
        for m in list(get(e, "members")) { vca.members.push(m.as_f64() as i32); }
        vca.parent = as_i64(get(e, "parent"), -1) as i32;
        out.push(vca);
    }
    out
}

fn mix_snapshots_to_json(snaps: &[lynx_core::song::mixer::MixSnapshot], current: i32, previous: i32) -> Json {
    let list_json = arr(snaps.iter().map(|snap| {
        let inserts = arr(snap.inserts.iter().map(|e| {
            let sends = arr(e.sends.iter().map(|s| arr(vec![integer(s.target as i64), number(s.level as f64), flag(s.pre)])).collect());
            arr(vec![
                integer(e.track as i64),
                number(e.volume as f64),
                number(e.pan as f64),
                number(e.stereo as f64),
                flag(e.muted),
                flag(e.to_master),
                number(e.master_level as f64),
                sends,
            ])
        }).collect());
        obj(vec![("name", text(&snap.name)), ("inserts", inserts)])
    }).collect());
    obj(vec![("current", integer(current as i64)), ("previous", integer(previous as i64)), ("list", list_json)])
}

fn mix_snapshots_from_json(v: Option<&Json>) -> (Vec<lynx_core::song::mixer::MixSnapshot>, i32, i32) {
    let Some(v) = v else { return (Vec::new(), -1, -1); };
    let current = as_i64(get(v, "current"), -1) as i32;
    let previous = as_i64(get(v, "previous"), -1) as i32;
    let mut out = Vec::new();
    for e in list(get(v, "list")) {
        let mut snap = lynx_core::song::mixer::MixSnapshot::default();
        snap.name = as_str(get(e, "name"));
        for ins in list(get(e, "inserts")) {
            let Json::Array(a) = ins else { continue };
            if a.len() < 7 { continue; }
            let mut entry = lynx_core::song::mixer::MixSnapshotInsert::default();
            entry.track = as_i64(Some(&a[0]), 0) as i32;
            entry.volume = as_f64(Some(&a[1]), entry.volume as f64) as f32;
            entry.pan = as_f64(Some(&a[2]), 0.0) as f32;
            entry.stereo = as_f64(Some(&a[3]), 0.0) as f32;
            entry.muted = as_bool(Some(&a[4]), false);
            entry.to_master = as_bool(Some(&a[5]), true);
            entry.master_level = as_f64(Some(&a[6]), 1.0) as f32;
            if a.len() >= 8 {
                for s in list(Some(&a[7])) {
                    let Json::Array(sa) = s else { continue };
                    if sa.len() >= 3 {
                        entry.sends.push(lynx_core::song::mixer::MixerSend {
                            target: as_i64(Some(&sa[0]), 0) as i32,
                            level: as_f64(Some(&sa[1]), 0.0) as f32,
                            pre: as_bool(Some(&sa[2]), false),
                        });
                    }
                }
            }
            snap.inserts.push(entry);
        }
        out.push(snap);
    }
    (out, current, previous)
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
                value: a[4].as_f64() as f32,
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
    let node = |x: i64| if x >= 0 && x < node_count as i64 { x as i32 } else { -1 };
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
    c.nodes = list(get(v, "nodes")).iter().map(|n| node(n.as_f64() as i64)).filter(|n| *n >= 0).collect();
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
                        level: clamp(a[0].as_f64(), 0.0, 1.0) as f32,
                        on: a[1].as_bool(),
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
                r.show_pads = view[0].as_bool();
                r.show_io = view[1].as_bool();
                r.show_sends = view[2].as_bool();
                r.show_returns = view[3].as_bool();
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
                    let node_raw = a[1].as_f64() as i64;
                    let node_i = if node_raw >= 0 && node_raw < node_count as i64 { node_raw as i32 } else { -1 };
                    let mapping = lynx_core::song::mixer::RackMapping {
                        target,
                        node: node_i,
                        chain: as_i64(Some(&a[2]), -1).clamp(-1, r.chains.len() as i64 - 1) as i32,
                        param: as_i64(Some(&a[3]), 0).max(0) as i32,
                        min: clamp(a[4].as_f64(), 0.0, 1.0) as f32,
                        max: clamp(a[5].as_f64(), 0.0, 1.0) as f32,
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
            let value = value.as_f64() as f32;
            variation.has[k] = value >= 0.0;
            variation.values[k] = if value >= 0.0 { value.clamp(0.0, 127.0) } else { -1.0 };
        }
        r.variations.push(variation);
    }
    let variation_index = |x: i64| if x >= 0 && (x as usize) < r.variations.len() { x as i32 } else { -1 };
    r.selected_variation = variation_index(as_i64(get(v, "selectedVariation"), -1));
    if let Some(Json::Array(m)) = get(v, "morph") {
        if m.len() >= 5 {
            r.morph_on = m[0].as_bool();
            r.morph_a = variation_index(m[1].as_f64() as i64);
            r.morph_b = variation_index(m[2].as_f64() as i64);
            r.morph = clamp(m[3].as_f64(), 0.0, 1.0) as f32;
            r.glide_ms = clamp(m[4].as_f64(), 0.0, 60000.0) as f32;
        }
    }
    r.children = list(get(v, "children")).iter().map(|c| c.as_f64().clamp(0.0, 4095.0) as i32).collect();
    if let Some(Json::Array(view)) = get(v, "view") {
        if view.len() >= 7 {
            r.show_macros = view[0].as_bool();
            r.show_chains = view[1].as_bool();
            r.show_devices = view[2].as_bool();
            r.show_variations = view[3].as_bool();
            r.zone_editor = as_i64(Some(&view[4]), -1).clamp(-1, 2) as i32;
            let max_chain = (r.chains.len() as i32 - 1).max(0);
            r.selected_chain = as_i64(Some(&view[5]), 0).clamp(0, max_chain as i64) as i32;
            r.auto_select = view[6].as_bool();
        }
    }
    r
}

fn patcher_to_json(d: &PatcherDoc) -> Json {
    let nodes: Vec<Json> = d
        .nodes
        .iter()
        .map(|n| {
            let mut o = vec![
                ("generator", flag(n.generator)),
                ("label", text(&n.label)),
                ("x", number(n.x as f64)),
                ("y", number(n.y as f64)),
                ("effect", effect_to_json(&n.effect)),
                ("channel", channel_to_json(&n.channel)),
                ("paramIns", ints_to_json(&n.param_ins)),
                ("paramOuts", ints_to_json(&n.param_outs)),
            ];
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
            arr(vec![
                integer(w.kind as i64),
                integer(w.from as i64),
                integer(w.from_port as i64),
                integer(w.to as i64),
                integer(w.to_port as i64),
                number(w.gain as f64),
                flag(w.enabled),
                floats_to_json(&w.curve),
                integer(w.zone as i64),
                number(w.pan as f64),
                integer(w.gain_source as i64),
            ])
        })
        .collect();
    let published: Vec<Json> = d
        .published
        .iter()
        .map(|p| arr(vec![integer(p.node as i64), integer(p.param as i64), floats_to_json(&p.curve), text(&p.name)]))
        .collect();
    let surface: Vec<Json> = d
        .surface
        .iter()
        .map(|s| {
            arr(vec![
                integer(s.kind as i64),
                text(&s.name),
                number(s.value as f64),
                number(s.value_y as f64),
                number(s.x as f64),
                number(s.y as f64),
                number(s.size as f64),
                integer(s.midi_number as i64),
                integer(s.midi_low as i64),
                integer(s.midi_high as i64),
            ])
        })
        .collect();
    let zones: Vec<Json> = d
        .zones
        .iter()
        .map(|z| {
            obj(vec![
                ("key", patch_zone_to_json(&z.key)),
                ("velocity", patch_zone_to_json(&z.velocity)),
                ("select", patch_zone_to_json(&z.select)),
                ("selector", integer(z.selector as i64)),
                ("selectorMin", number(z.selector_min as f64)),
                ("selectorMax", number(z.selector_max as f64)),
                ("scalesVelocity", flag(z.selector_scales_velocity)),
                ("filtersCtrl", flag(z.selector_filters_ctrl)),
                ("playKey", integer(z.play_key as i64)),
                ("choke", integer(z.choke as i64)),
                ("chokeNode", integer(z.choke_node as i64)),
            ])
        })
        .collect();
    let mut o = vec![
        ("nodes", arr(nodes)),
        ("wires", arr(wires)),
        ("published", arr(published)),
        ("input", arr(vec![number(d.input_x as f64), number(d.input_y as f64)])),
        ("output", arr(vec![number(d.output_x as f64), number(d.output_y as f64)])),
        ("outputTracks", ints_to_json(&d.output_tracks)),
        ("fromMidiPorts", ints_to_json(&d.from_midi_ports)),
        ("toMidiPorts", ints_to_json(&d.to_midi_ports)),
        ("fromNotesHidden", flag(d.from_notes_hidden)),
        ("surface", arr(surface)),
        ("surfaceAt", arr(vec![number(d.surface_x as f64), number(d.surface_y as f64)])),
        ("zones", arr(zones)),
    ];
    if d.is_rack() {
        o.push(("rack", rack_to_json(&d.rack[0])));
    }
    obj(o)
}

fn patcher_from_json(v: &Json) -> PatcherDoc {
    let mut d = PatcherDoc::default();
    for n in list(get(v, "nodes")) {
        // The port's own shape carries an explicit `generator` flag; the C++ shape has none and a
        // node with a `channel` is a generator (ProjectFile.cpp patcherFromVar).
        let own_shape = present(n, "generator");
        let mut node = PatchNode {
            generator: if own_shape { as_bool(get(n, "generator"), false) } else { present(n, "channel") },
            label: as_str(get(n, "label")),
            x: as_f64(get(n, "x"), 0.0) as f32,
            y: as_f64(get(n, "y"), 0.0) as f32,
            ..PatchNode::default()
        };
        if node.generator {
            if let Some(c) = get(n, "channel") {
                node.channel = channel_from_json(c);
            }
        } else {
            node.effect = match get(n, "effect").and_then(effect_from_json) {
                Some(effect) => effect,
                // An effect from a future version: a pass-through (the C++ utility substitution).
                None => EffectSlot { kind: lynx_core::song::mixer::EffectKind::Utility, ..EffectSlot::default() },
            };
            if own_shape {
                if let Some(c) = get(n, "channel") {
                    node.channel = channel_from_json(c);
                }
            }
        }
        // Activated parameter ports: in range, deduplicated, sorted (the C++ readParams).
        let mut read_params = |key: &str, out: &mut Vec<i32>| {
            for p in list(get(n, key)) {
                let x = p.as_f64() as i32;
                if (0..PATCH_PARAM_OUTPUT_BASE).contains(&x) && !out.contains(&x) {
                    out.push(x);
                }
            }
            out.sort_unstable();
        };
        read_params("paramIns", &mut node.param_ins);
        read_params("paramOuts", &mut node.param_outs);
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
    let node_count = d.nodes.size() as i32;
    for w in list(get(v, "wires")) {
        let Json::Array(a) = w else { continue };
        if matches!(a.get(7), Some(Json::Array(_))) {
            // The port's own shape: [kind, from, fromPort, to, toPort, gain, on, curve[], zone, pan, gainSource].
            if a.len() < 5 {
                continue;
            }
            let mut wire = PatchWire {
                kind: match as_i64(a.first(), 0) {
                    1 => PatchWireKind::Midi,
                    2 => PatchWireKind::Control,
                    _ => PatchWireKind::Audio,
                },
                from: as_i64(a.get(1), 0) as i32,
                from_port: as_i64(a.get(2), 0) as i32,
                to: as_i64(a.get(3), 0) as i32,
                to_port: as_i64(a.get(4), 0) as i32,
                gain: as_f64(a.get(5), 1.0) as f32,
                enabled: as_bool(a.get(6), true),
                zone: as_i64(a.get(8), -1) as i32,
                pan: as_f64(a.get(9), 0.0) as f32,
                gain_source: as_i64(a.get(10), -1) as i32,
                ..PatchWire::default()
            };
            if let Some(Json::Array(curve)) = a.get(7) {
                wire.curve = curve.iter().map(|x| x.as_f64() as f32).collect();
            }
            d.wires.push(wire);
            continue;
        }
        // The C++ shape: [kind, from, fromPort, to, toPort, gain, on, curve...], clamped and
        // with the host/Surface drops of patcherFromVar.
        if a.len() < 7 {
            continue;
        }
        let kind = match clamp(as_i64(a.first(), 0) as f64, 0.0, 2.0) as i32 {
            1 => PatchWireKind::Midi,
            2 => PatchWireKind::Control,
            _ => PatchWireKind::Audio,
        };
        let wire = PatchWire {
            kind,
            from: (as_i64(a.get(1), 0) as i32).clamp(PATCH_SURFACE, node_count - 1),
            from_port: (as_i64(a.get(2), 0) as i32).max(0),
            to: (as_i64(a.get(3), 0) as i32).clamp(PATCH_TO_HOST, node_count - 1),
            to_port: (as_i64(a.get(4), 0) as i32).max(0),
            gain: clamp(as_f64(a.get(5), 1.0), -16.0, 16.0) as f32,
            enabled: as_bool(a.get(6), false),
            curve: a[7..].iter().map(|x| clamp(x.as_f64(), 0.0, 1.0) as f32).collect(),
            ..PatchWire::default()
        };
        if wire.from != PATCH_TO_HOST && wire.to != PATCH_FROM_HOST && (wire.from != PATCH_SURFACE || wire.kind == PatchWireKind::Control) {
            d.wires.push(wire);
        }
    }
    for p in list(get(v, "published")) {
        let Json::Array(a) = p else { continue };
        if matches!(a.get(2), Some(Json::Array(_))) {
            // The port's own shape: [node, param, curve[], name].
            if a.len() >= 2 {
                let mut param = PatchParam { node: as_i64(a.first(), -1) as i32, param: as_i64(a.get(1), 0) as i32, ..PatchParam::default() };
                if let Some(Json::Array(curve)) = a.get(2) {
                    param.curve = curve.iter().map(|x| x.as_f64() as f32).collect();
                }
                param.name = a.get(3).map(|x| x.as_str().to_owned()).unwrap_or_default();
                d.published.push(param);
            }
            continue;
        }
        // The C++ shape: [node, param, name, curve...].
        if a.len() >= 3 {
            d.published.push(PatchParam {
                node: (as_i64(a.first(), -1) as i32).clamp(-1, node_count - 1),
                param: (as_i64(a.get(1), 0) as i32).max(0),
                name: a[2].as_str().to_owned(),
                curve: a[3..].iter().map(|x| clamp(x.as_f64(), 0.0, 1.0) as f32).collect(),
                ..PatchParam::default()
            });
        }
    }
    if let Some(Json::Array(io)) = get(v, "input") {
        if io.len() == 2 {
            d.input_x = io[0].as_f64() as f32;
            d.input_y = io[1].as_f64() as f32;
        }
    }
    if let Some(Json::Array(io)) = get(v, "output") {
        if io.len() == 2 {
            d.output_x = io[0].as_f64() as f32;
            d.output_y = io[1].as_f64() as f32;
        }
    }
    for x in list(get(v, "outputTracks")) {
        d.output_tracks.push((x.as_f64() as i32).clamp(-1, lynx_core::song::meter::MAX_MIXER_TRACKS - 1));
    }
    // Activated MIDI pins: in range, deduplicated, sorted (the C++ readPorts).
    let mut read_ports = |key: &str, out: &mut Vec<i32>| {
        for x in list(get(v, key)) {
            let port = x.as_f64() as i32;
            if (0..PATCH_MIDI_PORTS).contains(&port) && !out.contains(&port) {
                out.push(port);
            }
        }
        out.sort_unstable();
    };
    read_ports("fromMidiPorts", &mut d.from_midi_ports);
    read_ports("toMidiPorts", &mut d.to_midi_ports);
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
            name: a[1].as_str().to_owned(),
            value: clamp(a[2].as_f64(), 0.0, 1.0) as f32,
            value_y: clamp(a[3].as_f64(), 0.0, 1.0) as f32,
            x: a[4].as_f64() as f32,
            y: a[5].as_f64() as f32,
            size: if a.len() >= 7 { clamp(a[6].as_f64(), 0.5, 3.0) as f32 } else { 1.0 },
            ..SurfaceControl::default()
        };
        if a.len() >= 11 {
            // The C++ shape: [.., size, midiType, number, low, high]; only the known types load.
            let midi = match a[7].as_f64() as i64 {
                0 => Some(SurfaceMidi::Cc),
                1 => Some(SurfaceMidi::Rpn),
                2 => Some(SurfaceMidi::Nrpn),
                3 => Some(SurfaceMidi::Pressure),
                5 => Some(SurfaceMidi::Note),
                _ => None,
            };
            if let Some(midi) = midi {
                control.midi = midi;
                control.midi_number = clamp(a[8].as_f64(), 0.0, 16383.0) as i32;
                control.midi_low = clamp(a[9].as_f64(), 0.0, 16383.0) as i32;
                control.midi_high = clamp(a[10].as_f64(), 0.0, 16383.0) as i32;
            }
        } else if a.len() >= 10 {
            // The port's own shape: [.., size, midiNumber, midiLow, midiHigh].
            control.midi_number = a[7].as_f64() as i32;
            control.midi_low = a[8].as_f64() as i32;
            control.midi_high = a[9].as_f64() as i32;
        }
        d.surface.push(control);
    }
    if let Some(Json::Array(at)) = get(v, "surfaceAt") {
        if at.len() == 2 {
            d.surface_x = at[0].as_f64() as f32;
            d.surface_y = at[1].as_f64() as f32;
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
            d.input_x = io[0].as_f64() as f32;
            d.input_y = io[1].as_f64() as f32;
            d.output_x = io[2].as_f64() as f32;
            d.output_y = io[3].as_f64() as f32;
        }
    }
    // A Surface cable whose control is gone (patcherFromVar's erase_if).
    let surface_outputs = d.surface_outputs();
    d.wires.retain(|w| !(w.from == PATCH_SURFACE && w.from_port >= surface_outputs));
    if let Some(rack) = get(v, "rack") {
        // The saved nodes/wires are kept as written by this lenient loader; the strict loader
        // (`patcher_from_json_checked`) recompiles cables/Surface/published from the RackDoc
        // (`crate::rack::compile`, the C++ `rack::compile`).
        d.rack.push(rack_from_json(rack, d.nodes.size() as i32));
    }
    d
}

/// Strict patcher load: the document must be an object with array members where present, and a
/// RackDoc document's cables, Surface and published parameters are recompiled from the RackDoc
/// (`crate::rack::compile`, the C++ `rack::compile` on load); the lenient `patcher_from_json`
/// keeps the saved nodes/wires instead.
pub fn patcher_from_json_checked(v: &Json) -> Result<PatcherDoc, String> {
    if !v.is_object() {
        return Err("patcher document is not an object".into());
    }
    for key in ["nodes", "wires", "published", "surface", "zones", "outputTracks", "fromMidiPorts", "toMidiPorts"] {
        if let Some(member) = get(v, key) {
            if !member.is_array() {
                return Err(format!("patcher '{key}' is not an array"));
            }
        }
    }
    let mut doc = patcher_from_json(v);
    if !doc.rack.is_empty() {
        crate::rack::compile(&mut doc);
    }
    Ok(doc)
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
    e.feedback = a[0].as_f64() as f32;
    e.pan = a[1].as_f64() as f32;
    e.pitch = a[2].as_f64() as f32;
    e.mod_x = a[3].as_f64() as f32;
    e.mod_y = a[4].as_f64() as f32;
    e.echoes = a[5].as_f64() as i32;
    e.time_beats = a.get(6).map(|x| x.as_f64() as f32).unwrap_or(e.time_beats);
    e.ping_pong = a.get(7).map(|x| x.as_bool()).unwrap_or(false);
    e.fat = a.get(8).map(|x| x.as_bool()).unwrap_or(false);
}

fn tracking_to_json(t: &lynx_core::song::values::NoteTracking) -> Json {
    arr(vec![integer(t.mid as i64), number(t.pan as f64), number(t.mod_x as f64), number(t.mod_y as f64)])
}

fn tracking_from_json(v: Option<&Json>, t: &mut lynx_core::song::values::NoteTracking) {
    if let Some(Json::Array(a)) = v {
        if a.len() >= 4 {
            t.mid = a[0].as_f64() as i32;
            t.pan = a[1].as_f64() as f32;
            t.mod_x = a[2].as_f64() as f32;
            t.mod_y = a[3].as_f64() as f32;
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
    f.enabled = a[0].as_bool();
    f.a = follow_kind_from(a[1].as_f64() as i64);
    f.b = follow_kind_from(a[2].as_f64() as i64);
    f.chance_a = a[3].as_f64() as i32;
    f.chance_b = a[4].as_f64() as i32;
    f.jump_a = a[5].as_f64() as i32;
    f.jump_b = a[6].as_f64() as i32;
    f.linked = a[7].as_bool();
    f.iterations = (a[8].as_f64() as i32).max(1);
    f.ticks = (a[9].as_f64() as i64).max(1);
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
            m.shown = a[0].as_bool();
            m.io = a[1].as_bool();
            m.sends = a[2].as_bool();
            m.volume = a[3].as_bool();
            m.track_options = a[4].as_bool();
            if a.len() >= 7 {
                m.returns = a[5].as_bool();
                m.crossfader = a[6].as_bool();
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
            p.press = press_from(a[0].as_f64() as i64);
            p.motion = motion_from(a[1].as_f64() as i64);
            p.trigger_sync = sync_from(a[2].as_f64() as i64);
            p.queue = a[3].as_bool();
            p.tolerant = a[4].as_bool();
            p.position_sync = sync_from(a[5].as_f64() as i64);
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
    root.push(("bpm", number(song.bpm)));
    root.push(("beatsPerBar", integer(song.beats_per_bar as i64)));
    root.push(("beatUnit", integer(song.beat_unit as i64)));
    root.push(("swing", number(song.swing as f64)));
    root.push(("masterPitch", number(song.master_pitch as f64)));
    root.push(("mainVolume", number(song.main_volume as f64)));
    root.push(("currentPattern", integer(song.current_pattern as i64)));
    if song.fl_automation_ppq > 0 {
        root.push(("flAutomationPpq", integer(song.fl_automation_ppq as i64)));
    }
    if song.chance_seed != 0 {
        root.push(("chanceSeed", integer(song.chance_seed as i64)));
    }
    if !song.channel_groups.is_empty() {
        root.push(("channelGroups", arr(song.channel_groups.iter().map(|g| text(g)).collect())));
    }
    if song.master_look.id != 0 {
        let l = &song.master_look;
        root.push((
            "masterLook",
            text(&format!(
                "{} {} {} {} {} {}",
                l.id,
                project_float_string(l.intensity, 4),
                project_float_string(l.tone[0], 2),
                project_float_string(l.tone[1], 2),
                project_float_string(l.tone[2], 2),
                project_float_string(l.input_db, 2)
            )),
        ));
    }
    if song.substitutes_bypassed {
        root.push(("substitutesBypassed", flag(true)));
    }
    if song.crossfader != 0.0 {
        root.push(("crossfader", number(song.crossfader as f64)));
    }
    if song.crossfade_curve != 2 {
        root.push(("crossfadeCurve", integer(song.crossfade_curve as i64)));
    }
    if song.clean_mixer {
        root.push(("cleanMixer", flag(true)));
    }
    if song.performance_mode {
        root.push(("performanceMode", flag(true)));
    }
    if song.auto_crossfades {
        root.push(("autoCrossfades", flag(true)));
    }
    if song.link_tracks_to_mixer {
        root.push(("linkTracksToMixer", flag(true)));
    }
    if !song.tracker.is_default() {
        let t = &song.tracker;
        let mut o = vec![
            ("rowsPerBeat", integer(t.rows_per_beat as i64)),
            ("pan", flag(t.show_pan)),
            ("delay", flag(t.show_delay)),
            ("fx", flag(t.show_fx)),
        ];
        if !t.groups.is_empty() {
            o.push((
                "groups",
                arr(t
                    .groups
                    .iter()
                    .map(|g| {
                        obj(vec![
                            ("name", text(&g.name)),
                            ("channels", arr(g.channels.iter().map(|c| uid_json(*c)).collect())),
                        ])
                    })
                    .collect()),
            ));
        }
        root.push(("tracker", obj(o)));
    }
    if song.comp_crossfade_ms != Song::DEFAULT_COMP_CROSSFADE_MS {
        root.push(("compCrossfadeMs", number(song.comp_crossfade_ms as f64)));
    }
    for (on, key) in [
        (song.play_truncated_notes, "playTruncatedNotes"),
        (song.mute_runs_effects, "muteRunsEffects"),
        (song.slide_note_props, "slideNoteProps"),
        (song.export_markers, "exportMarkers"),
        (song.pattern_clip_takeover, "patternClipTakeover"),
        (song.muted_inserts_skip, "mutedInsertsSkip"),
        (song.fast_declick, "fastDeclick"),
    ] {
        if on {
            root.push((key, flag(true)));
        }
    }
    if song.pan_triangular {
        root.push(("panLaw", text("triangular")));
    }
    if song.fl_plugin_levels {
        root.push(("pluginLevels", text("fl")));
    }
    if song.fl_trial_saved {
        root.push(("flTrialSaved", flag(true)));
    }
    if !song.auto_pdc {
        root.push(("autoPdc", flag(false)));
    }
    if !song.compensate_automations {
        root.push(("compensateAutomations", flag(false)));
    }
    if song.compensate_mixer_levels {
        root.push(("mixerLevelPdc190hq", flag(true)));
    }
    if song.time_signature_mode {
        root.push(("timeSettings", text("signature")));
    }
    if song.scale_highlight != Default::default() {
        root.push((
            "scaleHighlight",
            arr(vec![integer(song.scale_highlight.scale as i64), integer(song.scale_highlight.root as i64)]),
        ));
    }
    if !song.data_folder.is_empty() {
        root.push(("dataFolder", text(&song.data_folder)));
    }
    if !song.keyboard_chords.is_empty() {
        root.push((
            "keyboardChords",
            arr(song
                .keyboard_chords
                .iter()
                .map(|k| {
                    arr(vec![
                        integer(k.root as i64),
                        integer(k.quality as i64),
                        integer(k.octave as i64),
                        arr(k.extensions.iter().map(|e| integer(*e as i64)).collect()),
                    ])
                })
                .collect()),
        ));
    }
    if !song.midi_generate.is_default() {
        root.push(("midiGenerate", text(&midigen::encode(&song.midi_generate))));
    }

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
    let envelope_remap = clipenv::used_order(song, Some(&mut envelope_count));
    let envelopes = (envelope_count > 0).then_some(envelope_remap.as_slice());
    if envelope_count > 0 {
        root.push(("clipEnvelopes", clip_envelopes_to_json(song, &envelope_remap, envelope_count as usize)));
    }

    let clips: Vec<Json> = song.playlist.iter().map(|c| clip_to_json_with_envelopes(c, envelopes)).collect();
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
            .any(|a| !a.markers.is_empty() || !a.blocks.is_empty() || !a.sections.is_empty() || !a.chords.is_empty())
    {
        let arrangements: Vec<Json> = song
            .arrangements
            .iter()
            .enumerate()
            .map(|(i, a)| arrangement_to_json(a, i == song.current_arrangement as usize))
            .collect();
        root.push(("arrangements", arr(arrangements)));
        root.push(("currentArrangement", integer(song.current_arrangement as i64)));
    }
    if !song.grooves.grooves.is_empty() {
        root.push(("grooves", groove_pool_to_json(&song.grooves)));
    }
    if song.pattern_blocks_on {
        root.push(("patternBlocks", flag(true)));
    }
    if !song.blocks.is_empty() {
        root.push(("blocks", blocks_to_json(&song.blocks)));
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
        let (lfos, more) = modulators_to_json(&song.modulators);
        if !lfos.is_empty() { root.push(("modulators", arr(lfos))); }
        if !more.is_empty() { root.push(("modulators190ox", arr(more))); }
    }
    if song.soundfont_mod_base_real {
        root.push(("sfModBase190he", flag(true))); // C++: Soundfont modulation centres on the knob
    }
    if !song.vcas.is_empty() {
        root.push(("vcas", vcas_to_json(&song.vcas)));
    }
    if !song.mix_snapshots.is_empty() {
        root.push(("mixSnapshots", mix_snapshots_to_json(&song.mix_snapshots, song.mix_snapshot_current, song.mix_snapshot_previous)));
    }
    if !song.initial_values.is_empty() {
        root.push(("initialValues", initial_values_to_json(&song.initial_values)));
    }

    root.push(("playlistRowHeight", integer(song.playlist_row_height as i64)));
    root.push(("mode", text(if song.mode == PlayMode::Song { "song" } else { "pattern" })));
    if song.loop_start != 0 || song.loop_end != 0 {
        root.push(("loop", arr(vec![integer(song.loop_start), integer(song.loop_end)])));
    }
    if song.loop_off {
        root.push(("loopOff", flag(true)));
    }
    if !song.track_range.empty() {
        let mut r = vec![
            ("from", integer(song.track_range.from)),
            ("to", integer(song.track_range.to)),
            ("tracks", arr(song.track_range.tracks.iter().map(|t| integer(*t as i64)).collect())),
        ];
        if song.track_range.lane_automation >= 0 {
            r.push(("lane", integer(song.track_range.lane_automation as i64)));
        }
        root.push(("trackRange", obj(r)));
    }
    if song.automation_write_mode != 0 {
        root.push(("automationWriteMode", text(automation_mode_id(song.automation_write_mode))));
    }
    if song.tempo_view_high > song.tempo_view_low {
        root.push(("tempoView", arr(vec![number(song.tempo_view_low), number(song.tempo_view_high)])));
    }
    if !song.project_id.is_empty() {
        root.push(("projectId", text(&song.project_id)));
    }
    if song.next_uid != 0 {
        root.push(("nextUid", uid_json(song.next_uid)));
    }
    if song.arrangements.iter().any(|a| a.uid != 0) {
        root.push(("arrangementUids", arr(song.arrangements.iter().map(|a| uid_json(a.uid)).collect())));
    }
    json_text(&obj(root))
}

fn stand_ins_to_json(list: &[StandIn]) -> Json {
    arr(list
        .iter()
        .map(|s| {
            let mut o = Vec::new();
            if s.pattern != 0 {
                o.push(("pattern", text(&to_hex(s.pattern))));
            }
            if s.r#loop {
                o.push(("loop", flag(true)));
            }
            o.push(("path", text(&s.path)));
            o.push(("hash", text(&s.source_hash)));
            o.push(("length", integer(s.length_ticks)));
            if !s.plugin.is_empty() {
                o.push(("plugin", text(&s.plugin)));
            }
            if !s.by.is_empty() {
                o.push(("by", text(&s.by)));
            }
            obj(o)
        })
        .collect())
}

fn stand_ins_from_json(v: Option<&Json>) -> Vec<StandIn> {
    let mut out = Vec::new();
    for o in list(v) {
        let s = StandIn {
            pattern: get(o, "pattern").map(|x| from_hex(&x.as_str())).unwrap_or(0),
            r#loop: as_bool(get(o, "loop"), false),
            path: as_str(get(o, "path")),
            source_hash: as_str(get(o, "hash")),
            length_ticks: as_i64(get(o, "length"), 0).max(0),
            plugin: as_str(get(o, "plugin")),
            by: as_str(get(o, "by")),
        };
        if !s.path.is_empty() {
            out.push(s);
        }
    }
    out
}

// A frozen channel: the stems and their source, under a key of their own (track freeze and
// level-holding stems get separate keys so an older reader plays the channel live instead).
fn freeze_to_json(f: &FreezeState) -> Option<(&'static str, Json)> {
    if !f.on() {
        return None;
    }
    let mut o = vec![("stems", stand_ins_to_json(&f.stems)), ("source", text(&f.source))];
    if f.insert != 0 {
        o.push(("insert", integer(f.insert as i64)));
    }
    let key = if f.insert != 0 {
        "trackFreeze"
    } else if f.levels {
        "levelsFreeze"
    } else {
        "freeze"
    };
    Some((key, obj(o)))
}

fn freeze_from_json(v: &Json, f: &mut FreezeState) {
    for key in ["freeze", "trackFreeze", "levelsFreeze"] {
        if let Some(frozen) = get(v, key) {
            if frozen.is_object() {
                f.stems = stand_ins_from_json(get(frozen, "stems"));
                f.source = as_str(get(frozen, "source"));
                f.insert = if key == "trackFreeze" { as_i64(get(frozen, "insert"), -1) as i32 } else { 0 };
                f.levels = key == "levelsFreeze";
            }
        }
    }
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
    if c.follow_chords != 0 {
        o.push(("followChords", integer(c.follow_chords as i64)));
    }
    if c.ghost_hidden {
        o.push(("ghostHidden", flag(true)));
    }
    if c.zipped {
        o.push(("zipped", flag(true)));
    }
    if c.solo_lock {
        o.push(("soloLock", flag(true)));
    }
    if !c.key_labels.is_empty() {
        o.push(("keyLabels", obj(c.key_labels.iter().map(|(k, v)| (k.to_string(), text(v))).collect())));
    }
    if c.cut_group != 0 || c.cut_by != 0 {
        o.push(("cut", arr(vec![integer(c.cut_group as i64), integer(c.cut_by as i64)])));
    }
    if c.cut_others_only {
        o.push(("cutOthersOnly", flag(true)));
    }
    if c.cut_at_note_end {
        o.push(("cutAtNoteEnd", flag(true)));
    }
    if c.has_key_region() {
        o.push(("keyRegion", arr(vec![integer(c.key_low as i64), integer(c.key_high as i64)])));
    }
    if !c.receive_from.is_empty() {
        o.push(("receiveFrom", arr(vec![text(&c.receive_from), integer(c.receive_midi_channel as i64)])));
    }
    if c.icon != 0 {
        o.push(("icon", integer(c.icon as i64)));
    }
    if c.editor_scale != 0 {
        o.push(("editorScale", integer(c.editor_scale as i64)));
    }
    if c.fl_wrapper_flags >= 0 {
        o.push(("flWrapperFlags", integer(c.fl_wrapper_flags as i64)));
    }
    if c.smart_disable {
        o.push(("smartDisable", flag(true)));
    }
    if !c.fl_origin.empty() {
        let mut fo = vec![("plugin", text(&c.fl_origin.plugin))];
        if !c.fl_origin.state.is_empty() {
            fo.push(("state", text(&base64_encode(&c.fl_origin.state))));
        }
        fo.push(("print", text(&format!("{:x}", c.fl_origin.fingerprint))));
        if c.fl_origin.trial_saved {
            fo.push(("trial", flag(true)));
        }
        o.push(("flOrigin", obj(fo)));
    }
    if c.loop_starter_pattern >= 0 {
        o.push(("loopStarter", arr(vec![
            integer(c.loop_starter_pattern as i64), text(&c.loop_starter_slot), text(&c.loop_starter_category), flag(c.loop_starter_locked),
        ])));
    }
    if c.deactivated {
        o.push(("deactivated", flag(true)));
    }
    if c.uid != 0 {
        o.push(("uid", uid_json(c.uid)));
    }
    o.push(("sampler", sampler_to_json(&c.sampler)));
    o.push(("synth", synth_to_json(&c.synth)));
    if c.sampler != SamplerSettings::default() {
        o.push(("samplerSettings", sampler_settings_to_json(&c.sampler)));
    }
    if c.synth != SynthSettings::default() {
        o.push(("synthSettings", synth_settings_to_json(&c.synth)));
    }
    if !c.zones.is_empty() {
        o.push(("zones", zones_to_json(&c.zones)));
    }
    o.push(("arp", arp_to_json(&c.arp)));
    o.push(("misc", misc_to_json(&c.misc)));
    o.push(("echo", echo_to_json(&c.misc.echo)));
    o.push((
        "miscTracking",
        obj(vec![("velocity", tracking_to_json(&c.misc.velocity)), ("key", tracking_to_json(&c.misc.key))]),
    ));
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
    if !c.stand_ins.is_empty() {
        o.push(("standIns", stand_ins_to_json(&c.stand_ins)));
    }
    if let Some((key, frozen)) = freeze_to_json(&c.freeze) {
        o.push((key, frozen));
    }
    if !c.sampler.fl_channel.is_empty() {
        o.push(("flChannel", ints_to_json(&c.sampler.fl_channel)));
    }
    if !c.sampler.fl_volume_envelope.is_empty() {
        o.push(("flVolumeEnvelope", ints_to_json(&c.sampler.fl_volume_envelope)));
    }
    if !c.sampler.flm_pad.is_empty() {
        o.push(("flmPad", floats_to_json(&c.sampler.flm_pad)));
    }
    o.push(("spectrum", floats_to_json(&c.synth.spectrum)));
    o.push(("spectrumPhase", floats_to_json(&c.synth.spectrum_phase)));
    o.push(("spectrumDecay", floats_to_json(&c.synth.spectrum_decay)));
    o.push(("spectrumTarget", floats_to_json(&c.synth.spectrum_target)));
    o.push(("plugin", plugin_to_json(&c.plugin)));
    if c.instrument == InstrumentKind::Patcher || c.instrument == InstrumentKind::Dashboard {
        o.push(("patcher", patcher_to_json(&c.patcher)));
    }
    obj(o)
}

fn channel_from_json(v: &Json) -> ChannelDef {
    let mut c = ChannelDef::default();
    c.name = as_str(get(v, "name"));
    c.instrument = instrument_from_id(&as_str(get(v, "instrument")));
    c.volume = clamp(as_f64(get(v, "volume"), 0.8), 0.0, 1.0) as f32;
    c.pan = clamp(as_f64(get(v, "pan"), 0.0), -1.0, 1.0) as f32;
    c.muted = as_bool(get(v, "muted"), false);
    c.mixer_track = as_i64(get(v, "mixer"), 0) as i32;
    c.sample_path = as_str(get(v, "sample"));
    c.max_polyphony = as_i64(get(v, "maxPolyphony"), 0).clamp(0, 128) as i32;
    if let Some(colour) = get(v, "colour") {
        c.colour = 0xFF00_0000 | u32::from_str_radix(colour.as_str(), 16).unwrap_or(0);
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
    c.follow_chords = as_i64(get(v, "followChords"), 0).clamp(0, 2) as u8;
    c.ghost_hidden = as_bool(get(v, "ghostHidden"), false);
    c.zipped = as_bool(get(v, "zipped"), false);
    c.solo_lock = as_bool(get(v, "soloLock"), false);
    if let Some(Json::Object(labels)) = get(v, "keyLabels") {
        for (key, label) in labels {
            let key = int_value(key);
            let label = label.as_str().trim();
            if (0..128).contains(&key) && !label.is_empty() {
                c.key_labels.insert(key as i32, label.to_owned());
            }
        }
    }
    if let Some(Json::Array(cut)) = get(v, "cut") {
        if cut.len() == 2 {
            c.cut_group = cut[0].as_f64() as i32;
            c.cut_by = cut[1].as_f64() as i32;
        }
    }
    c.cut_others_only = as_bool(get(v, "cutOthersOnly"), false);
    c.cut_at_note_end = as_bool(get(v, "cutAtNoteEnd"), false);
    if let Some(Json::Array(region)) = get(v, "keyRegion") {
        if region.len() >= 2 {
            c.key_low = clamp(region[0].as_f64(), 0.0, 127.0) as i32;
            c.key_high = clamp(region[1].as_f64(), c.key_low as f64, 127.0) as i32;
        }
    }
    if let Some(Json::Array(from)) = get(v, "receiveFrom") {
        if from.len() >= 2 {
            c.receive_from = from[0].as_str().to_owned();
            c.receive_midi_channel = clamp(from[1].as_f64(), 0.0, 16.0) as i32;
        }
    }
    c.icon = clamp(as_f64(get(v, "icon"), 0.0), 0.0, 0xFFFF as f64) as i32;
    if let Some(scale) = get(v, "editorScale") {
        let scale = scale.as_f64() as i64;
        if scale > 0 {
            c.editor_scale = scale.clamp(40, 400) as i32; // editorscale::storedFor
        }
    }
    c.fl_wrapper_flags = as_i64(get(v, "flWrapperFlags"), -1) as i32;
    c.smart_disable = as_bool(get(v, "smartDisable"), false);
    if let Some(fo) = get(v, "flOrigin") {
        if fo.is_object() {
            c.fl_origin = FlOrigin {
                plugin: as_str(get(fo, "plugin")),
                state: base64_decode(&as_str(get(fo, "state"))).unwrap_or_default(),
                fingerprint: u64::from_str_radix(as_str(get(fo, "print")).trim(), 16).unwrap_or(0),
                trial_saved: as_bool(get(fo, "trial"), false),
            };
        }
    }
    if let Some(Json::Array(ls)) = get(v, "loopStarter") {
        if ls.len() >= 4 && ls[0].as_f64() >= 0.0 {
            c.loop_starter_pattern = ls[0].as_f64() as i32;
            c.loop_starter_slot = ls[1].as_str().to_owned();
            c.loop_starter_category = ls[2].as_str().to_owned();
            c.loop_starter_locked = ls[3].as_bool();
        }
    }
    c.deactivated = as_bool(get(v, "deactivated"), false);
    if present(v, "uid") {
        c.uid = uid_value(get(v, "uid"));
    }
    if let Some(s) = get(v, "sampler") {
        sampler_from_json(s, &mut c.sampler);
    }
    if let Some(s) = get(v, "synth") {
        synth_from_json(s, &mut c.synth);
    }
    // The C++ objects, read last so they win over the port's own shape in a mixed file.
    if let Some(s) = get(v, "samplerSettings") {
        if s.is_object() {
            sampler_settings_from_json(s, &mut c.sampler);
        }
    }
    if let Some(s) = get(v, "synthSettings") {
        if s.is_object() {
            synth_settings_from_json(s, &mut c.synth);
        }
    }
    c.zones = zones_from_json(get(v, "zones"));
    if let Some(a) = get(v, "arp") {
        arp_from_json(a, &mut c.arp);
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
        c.layer.children = list(get(l, "children")).iter().map(|x| x.as_f64() as i32).collect();
        c.layer.random = as_bool(get(l, "random"), false);
        c.layer.crossfade = as_bool(get(l, "crossfade"), false);
        c.layer.sequential = as_bool(get(l, "sequential"), false);
        c.layer.fade = as_f64(get(l, "fade"), 0.0) as f32;
    }
    if let Some(Json::Array(sp)) = get(v, "simplePad") {
        if sp.len() >= 6 && sp[0].as_f64() >= 0.0 {
            c.simple_pad.index = sp[0].as_f64() as i32;
            c.simple_pad.mode = sp[1].as_f64() as u8;
            c.simple_pad.tone = sp[2].as_f64() as f32;
            c.simple_pad.release = sp[3].as_f64() as f32;
            c.simple_pad.group = sp[4].as_f64() as i32;
            c.simple_pad.colour = sp[5].as_f64() as i32;
        }
    }
    if let Some(Json::Array(ara)) = get(v, "ara") {
        if ara.len() >= 2 {
            c.ara.plugin_id = ara[0].as_str().to_owned();
            c.ara.plugin_name = ara[1].as_str().to_owned();
        }
    }
    c.poly_edit = base64_decode(&as_str(get(v, "polyEdit"))).unwrap_or_default();
    c.stand_ins = stand_ins_from_json(get(v, "standIns"));
    freeze_from_json(v, &mut c.freeze);
    read_ints(get(v, "flChannel"), &mut c.sampler.fl_channel);
    read_ints(get(v, "flVolumeEnvelope"), &mut c.sampler.fl_volume_envelope);
    c.sampler.flm_pad = read_float_vec(get(v, "flmPad"));
    read_floats(get(v, "spectrum"), &mut c.synth.spectrum);
    read_floats(get(v, "spectrumPhase"), &mut c.synth.spectrum_phase);
    read_floats(get(v, "spectrumDecay"), &mut c.synth.spectrum_decay);
    read_floats(get(v, "spectrumTarget"), &mut c.synth.spectrum_target);
    if let Some(p) = get(v, "plugin") {
        c.plugin = plugin_from_json(p);
    }
    if (c.instrument == InstrumentKind::Patcher || c.instrument == InstrumentKind::Dashboard) && present(v, "patcher") {
        c.patcher = patcher_from_json(get(v, "patcher").unwrap());
    }
    // Projects from before round 168l: an FL engine's Mono / Porta lived only in the Synth settings.
    let misc = get(v, "misc");
    if c.instrument != InstrumentKind::Synth && misc.map_or(true, |m| !present(m, "mono") && !present(m, "porta")) {
        c.misc.mono = c.synth.mono && c.max_polyphony != 1;
        if c.instrument == InstrumentKind::Sampler {
            c.misc.porta = c.sampler.porta;
            c.misc.porta_beats = c.sampler.porta_beats;
        } else {
            c.misc.porta = c.synth.porta;
            c.misc.porta_beats = c.synth.porta_beats;
        }
    }
    c
}

fn pattern_to_json(p: &Pattern) -> Json {
    let mut o = vec![("name", text(&p.name))];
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
    let notes: Vec<Json> = p.notes.iter().map(note_to_json).collect();
    o.push(("notes", arr(notes)));
    let held: Vec<Json> = p.notes.iter().enumerate().filter(|(_, n)| n.held).map(|(i, _)| integer(i as i64)).collect();
    if !held.is_empty() {
        o.push(("heldNotes", arr(held))); // C++: held step notes by their place in "notes"
    }
    if !p.auto_notes.is_empty() {
        o.push(("autoNotes", arr(p.auto_notes.iter().map(note_to_json).collect())));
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

fn pattern_from_json(v: &Json) -> Pattern {
    let mut p = Pattern::default();
    p.name = as_str(get(v, "name"));
    p.length_ticks = as_i64(get(v, "length"), 0).max(0);
    p.draft_length = p.length_ticks > 0 && as_bool(get(v, "draftLength"), false);
    if let Some(colour) = get(v, "colour") {
        p.colour = 0xFF00_0000 | u32::from_str_radix(colour.as_str(), 16).unwrap_or(0);
    }
    p.loop_on = as_bool(get(v, "loopOn"), false);
    p.track_clip = as_bool(get(v, "trackClip"), false);
    for l in list(get(v, "channelLoops")) {
        let Json::Array(a) = l else { continue };
        if a.len() >= 2 && a[0].as_f64() >= 0.0 {
            p.channel_loops.push(lynx_core::song::pattern::ChannelLoop {
                channel: a[0].as_f64() as i32,
                setting: a[1].as_f64() as i32,
            });
        }
    }
    for n in list(get(v, "notes")) {
        if let Some(note) = note_from_json(n) {
            p.notes.push(note);
        }
    }
    for h in list(get(v, "heldNotes")) { // C++: held step notes by their place in "notes"
        let i = h.as_f64() as i64;
        if i >= 0 && (i as usize) < p.notes.len() {
            p.notes[i as usize].held = true;
        }
    }
    for n in list(get(v, "autoNotes")) {
        if let Some(note) = note_from_json(n) {
            p.auto_notes.push(note);
        }
    }
    p.events = pattern_events_from_json(get(v, "events"));
    markers_from_json(v, &mut p.markers);
    p.sort_notes();
    p
}

fn note_to_json(n: &Note) -> Json {
    let mut values = vec![
        integer(n.start),
        integer(n.length),
        integer(n.channel as i64),
        integer(n.key as i64),
        number(n.velocity as f64),
    ];
    if n.pan != 0.0 || n.fine_pitch != 0.0 || n.muted || n.slide || n.porta {
        values.push(number(n.pan as f64));
        values.push(number(n.fine_pitch as f64));
        values.push(flag(n.muted));
        values.push(flag(n.slide));
        values.push(flag(n.porta));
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
    }
    Some(n)
}

fn clip_to_json_with_envelopes(c: &Clip, envelopes: Option<&[i32]>) -> Json {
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
    let fraction = project_number(c.offset_fraction as f64, 10000.0);
    let pan = project_number(c.pan as f64, 1000.0);
    let pitch = project_number(c.pitch as f64, 1000.0);
    let stretch = project_number(c.stretch, 1.0e6);
    let envelope = match envelopes {
        Some(remap) if c.kind == ClipKind::Audio && c.envelope >= 0 && (c.envelope as usize) < remap.len() => {
            remap[c.envelope as usize]
        }
        _ => -1,
    };
    let used = if c.ghosts_hidden {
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
        let gain = if exact_numbers() || c.gain <= 0.0 {
            c.gain as f64
        } else {
            let g = c.gain as f64;
            let scale = 10.0_f64.powf(5.0 - g.log10().floor());
            (g * scale).round() / scale
        };
        values.push(Json::Number(gain));
        if used >= 4 {
            values.push(flag(c.muted));
        }
        if used >= 5 {
            values.push(Json::Number(fraction));
        }
        if used >= 6 {
            values.push(Json::Number(pan));
        }
        if used >= 7 {
            values.push(Json::Number(pitch));
        }
        if used >= 8 {
            values.push(flag(c.reversed));
        }
        if used >= 9 {
            values.push(Json::Number(stretch));
        }
        if used >= 10 {
            values.push(text(&format!("{:016x}", c.uid)));
        }
        if used >= 11 {
            values.push(Json::Number(c.fade_in_tension as f64));
            values.push(Json::Number(c.fade_out_tension as f64));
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

fn clip_from_json(v: &Json, clip_envelope_count: usize) -> Option<Clip> {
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
        c.kind = match as_i64(Some(&items[5]), 0) {
            2 => ClipKind::Automation,
            1 => ClipKind::Audio,
            _ => ClipKind::Pattern,
        };
        let target = as_i64(Some(&items[6]), -1) as i32;
        if c.kind == ClipKind::Automation {
            c.automation = target;
        } else {
            c.channel = target;
        }
    }
    if items.len() >= 10 {
        c.fade_in = as_i64(Some(&items[7]), 0).max(0);
        c.fade_out = as_i64(Some(&items[8]), 0).max(0);
        c.gain = clamp(as_f64(Some(&items[9]), 1.0), 0.0, 63.1) as f32;
        c.muted = items.len() >= 11 && as_bool(Some(&items[10]), false);
        c.offset_fraction = clamp(as_f64(items.get(11), 0.0), -0.5, 0.5) as f32;
        c.pan = clamp(as_f64(items.get(12), 0.0), -1.0, 1.0) as f32;
        c.pitch = clamp(as_f64(items.get(13), 0.0), -48.0, 48.0) as f32;
        c.reversed = items.len() >= 15 && as_bool(Some(&items[14]), false);
        c.stretch = clamp(as_f64(items.get(15), 1.0), 0.01, 100.0);
        c.uid = items.get(16).map(|x| u64::from_str_radix(x.as_str(), 16).unwrap_or(0)).unwrap_or(0);
        c.fade_in_tension = if items.len() >= 19 { as_f64(items.get(17), 0.0) as f32 } else { 0.0 };
        c.fade_out_tension = if items.len() >= 19 { as_f64(items.get(18), 0.0) as f32 } else { 0.0 };
        c.linear_fades = if items.len() >= 20 { (as_i64(items.get(19), 0) & 3) as u8 } else { 0 };
        c.fl_fade_flags = if items.len() >= 21 { as_i64(items.get(20), 0) as u32 } else { 0 };
        c.fade_curve = if items.len() >= 22 { as_i64(items.get(21), 0).clamp(0, 3) as u8 } else { 0 };
        c.follow_key = items.len() >= 24 && as_bool(items.get(22), false);
        c.key_shift = if items.len() >= 24 { as_i64(items.get(23), 0).clamp(-12, 12) as i8 } else { 0 };
        c.groove = if items.len() >= 25 { as_i64(items.get(24), 0).max(0) as u32 } else { 0 };
        if items.len() >= 26 {
            let e = as_i64(items.get(25), -1);
            if e >= 0 && (e as usize) < clip_envelope_count {
                c.envelope = e as i32;
            }
        }
        c.ghosts_hidden = items.len() >= 27 && as_bool(items.get(26), false);
    }
    if c.length <= 0 {
        return None;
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
    if t.colour != 0 {
        o.push(("colour", text(&format!("{:06x}", t.colour & 0xFFFFFF))));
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
    if let Some(colour) = get(v, "colour") {
        t.colour = 0xFF00_0000 | u32::from_str_radix(colour.as_str(), 16).unwrap_or(0);
    }
    for e in list(get(v, "effects")) {
        if let Some(effect) = effect_from_json(e) {
            t.effects.push(effect);
        }
    }
    for s in list(get(v, "sends")) {
        let Json::Array(a) = s else { continue };
        if a.len() >= 2 {
            t.sends.push(lynx_core::song::mixer::MixerSend {
                target: a[0].as_f64() as i32,
                level: a[1].as_f64() as f32,
                ..Default::default()
            });
        }
    }
    t
}

/// Read a project. `savedBy` is the version that wrote it ("" for projects from before round 177d).
pub fn from_json(json: &str) -> Result<Song, String> {
    from_json_with_version(json).map(|(song, _)| song)
}

pub fn from_json_with_version(json: &str) -> Result<(Song, String), String> {
    let root = parse(json).ok_or_else(|| "invalid JSON".to_owned())?;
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

    {
        let look = as_str(get(&root, "masterLook"));
        let t: Vec<&str> = look.split(' ').collect();
        song.master_look = MasterLookSettings::default();
        if t.len() == 6 {
            let l = &mut song.master_look;
            l.id = clamp(int_value(t[0]) as f64, 0.0, 255.0) as i32;
            l.intensity = clamp(float_value(t[1]) as f64, 0.0, 1.0) as f32;
            for i in 0..3 {
                l.tone[i] = clamp(float_value(t[2 + i]) as f64, -6.0, 6.0) as f32;
            }
            l.input_db = clamp(float_value(t[5]) as f64, -18.0, 18.0) as f32;
        }
    }
    song.substitutes_bypassed = as_bool(get(&root, "substitutesBypassed"), false);
    song.crossfader = clamp(as_f64(get(&root, "crossfader"), 0.0), -1.0, 1.0) as f32;
    song.crossfade_curve = clamp(as_i64(get(&root, "crossfadeCurve"), 2) as f64, 0.0, 6.0) as i32;
    song.clean_mixer = as_bool(get(&root, "cleanMixer"), false);
    song.performance_mode = as_bool(get(&root, "performanceMode"), false);
    song.auto_crossfades = as_bool(get(&root, "autoCrossfades"), false);
    song.link_tracks_to_mixer = as_bool(get(&root, "linkTracksToMixer"), false);
    if let Some(t) = get(&root, "tracker") {
        if t.is_object() {
            song.tracker.rows_per_beat = clamp(
                as_i64(get(t, "rowsPerBeat"), TrackerSettings::default().rows_per_beat as i64) as f64,
                TrackerSettings::MIN_ROWS_PER_BEAT as f64,
                TrackerSettings::MAX_ROWS_PER_BEAT as f64,
            ) as i32;
            song.tracker.show_pan = as_bool(get(t, "pan"), false);
            song.tracker.show_delay = as_bool(get(t, "delay"), true);
            song.tracker.show_fx = as_bool(get(t, "fx"), true);
            for g in list(get(t, "groups")) {
                let group = TrackerGroup {
                    name: as_str(get(g, "name")),
                    channels: list(get(g, "channels")).iter().map(|c| uid_value(Some(c))).filter(|c| *c != 0).collect(),
                };
                if group.channels.len() >= 2 {
                    song.tracker.groups.push(group);
                }
            }
        }
    }
    song.comp_crossfade_ms = clamp(
        as_f64(get(&root, "compCrossfadeMs"), Song::DEFAULT_COMP_CROSSFADE_MS as f64),
        0.0,
        100.0,
    ) as f32;
    song.play_truncated_notes = as_bool(get(&root, "playTruncatedNotes"), false);
    song.mute_runs_effects = as_bool(get(&root, "muteRunsEffects"), false);
    song.slide_note_props = as_bool(get(&root, "slideNoteProps"), false);
    song.export_markers = as_bool(get(&root, "exportMarkers"), false);
    song.pattern_clip_takeover = as_bool(get(&root, "patternClipTakeover"), false);
    song.muted_inserts_skip = as_bool(get(&root, "mutedInsertsSkip"), false);
    song.fast_declick = as_bool(get(&root, "fastDeclick"), false);
    song.pan_triangular = as_str(get(&root, "panLaw")) == "triangular";
    song.fl_plugin_levels = as_str(get(&root, "pluginLevels")) == "fl";
    song.fl_trial_saved = as_bool(get(&root, "flTrialSaved"), false);
    song.auto_pdc = as_bool(get(&root, "autoPdc"), true);
    song.compensate_automations = as_bool(get(&root, "compensateAutomations"), true);
    song.compensate_mixer_levels = get(&root, "mixerLevelPdc190hq").is_some();
    song.time_signature_mode = as_str(get(&root, "timeSettings")) == "signature";
    if let Some(Json::Array(sh)) = get(&root, "scaleHighlight") {
        if sh.len() >= 2 {
            song.scale_highlight.scale = clamp(sh[0].as_f64(), -3.0, 255.0) as i32;
            song.scale_highlight.root = clamp(sh[1].as_f64(), 0.0, 11.0) as i32;
        }
    }
    song.data_folder = as_str(get(&root, "dataFolder"));
    for c in list(get(&root, "keyboardChords")) {
        if let Json::Array(a) = c {
            if a.len() >= 3 && song.keyboard_chords.len() < 24 {
                let mut chord = KeyboardChord {
                    root: clamp(a[0].as_f64(), 0.0, 11.0) as i32,
                    quality: clamp(a[1].as_f64(), 0.0, 5.0) as i32,
                    octave: clamp(a[2].as_f64(), 0.0, 9.0) as i32,
                    extensions: Vec::new(),
                };
                if let Some(Json::Array(ext)) = a.get(3) {
                    for e in ext {
                        chord.extensions.push(clamp(e.as_f64(), 1.0, 35.0) as i32);
                    }
                }
                song.keyboard_chords.push(chord);
            }
        }
    }
    song.midi_generate = match get(&root, "midiGenerate") {
        Some(v) => midigen::decode(&as_str(Some(v))),
        None => midigen::Settings::default(),
    };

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
    if let Some(v) = get(&root, "grooves") {
        song.grooves = groove_pool_from_json(Some(v));
    }
    song.clip_envelopes = clip_envelopes_from_json(get(&root, "clipEnvelopes"));
    let clip_envelope_count = song.clip_envelopes.len();
    for v in list(get(&root, "patterns")) {
        song.patterns.push(pattern_from_json(v));
    }
    song.pattern_blocks_on = as_bool(get(&root, "patternBlocks"), false);
    song.blocks = blocks_from_json(get(&root, "blocks"), song.patterns.len() as i32);
    for v in list(get(&root, "playlist")) {
        if let Some(mut clip) = clip_from_json(v, clip_envelope_count) {
            if clip.groove != 0 && (clip.kind != ClipKind::Pattern || groove::find(&song.grooves, clip.groove).is_none()) {
                clip.groove = 0;
            }
            song.playlist.push(clip);
        }
    }
    apply_clip_notes(get(&root, "playlistClipNotes"), song.playlist.edit(), &mut song.clip_notes);
    for v in list(get(&root, "mixer")) {
        song.mixer.push(mixer_from_json(v));
    }

    for v in list(get(&root, "automations")) {
        song.automations.push(automation_from_json(v));
    }
    let saved_arrangements = if let Some(Json::Array(arrangements)) = get(&root, "arrangements") {
        let pattern_count = song.patterns.len() as i32;
        song.arrangements = arrangements.iter().map(|v| arrangement_from_json(v, pattern_count)).collect();
        true
    } else {
        false
    };
    song.current_arrangement = as_i64(get(&root, "currentArrangement"), 0) as i32;
    if saved_arrangements {
        // The current arrangement's blocks are the root's: never keep a second copy.
        if let Some(a) = song.arrangements.get_mut(song.current_arrangement.max(0) as usize) {
            a.blocks.clear();
        }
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
    song.clip_grid = clip_grid_from_json(get(&root, "clipGrid"), clip_envelope_count);
    song.playlist_tracks = playlist_tracks_from_json(get(&root, "playlistTracks"), &mut song.clip_notes, clip_envelope_count);
    playlist_versions_from_root(&root, &mut song.playlist_tracks, &mut song.clip_notes, clip_envelope_count);
    let mut mods: Vec<(usize, Modulator)> = Vec::new();
    modulators_from_json(get(&root, "modulators"), false, &mut mods);
    modulators_from_json(get(&root, "modulators190ox"), true, &mut mods);
    mods.sort_by(|a, b| a.0.cmp(&b.0));
    song.modulators = mods.into_iter().map(|(_, m)| m).collect();
    // C++: absent sfModBase190he = before 190he (false).
    song.soundfont_mod_base_real = as_bool(get(&root, "sfModBase190he"), false);
    song.vcas = vcas_from_json(get(&root, "vcas"));
    let (mix_snaps, snap_cur, snap_prev) = mix_snapshots_from_json(get(&root, "mixSnapshots"));
    if !mix_snaps.is_empty() {
        song.mix_snapshots = mix_snaps;
        song.mix_snapshot_current = snap_cur;
        song.mix_snapshot_previous = snap_prev;
    }
    song.initial_values = initial_values_from_json(get(&root, "initialValues"));

    song.playlist_row_height = clamp(
        as_i64(get(&root, "playlistRowHeight"), Song::LEGACY_ROW_HEIGHT as i64) as f64,
        MIN_TRACK_HEIGHT as f64,
        MAX_TRACK_HEIGHT as f64,
    ) as i32;
    song.mode = if as_str(get(&root, "mode")) == "song" { PlayMode::Song } else { PlayMode::Pattern };
    if let Some(Json::Array(loop_points)) = get(&root, "loop") {
        if loop_points.len() == 2 {
            song.loop_start = as_i64(Some(&loop_points[0]), 0);
            song.loop_end = as_i64(Some(&loop_points[1]), 0);
        }
    }
    song.loop_off = as_bool(get(&root, "loopOff"), false);
    if let Some(range) = get(&root, "trackRange") {
        if range.is_object() {
            let mut r = TrackRange {
                from: as_i64(get(range, "from"), 0).max(0),
                to: as_i64(get(range, "to"), 0).max(0),
                tracks: list(get(range, "tracks"))
                    .iter()
                    .map(|t| t.as_f64() as i32)
                    .filter(|t| (0..500).contains(t))
                    .collect(),
                lane_automation: as_i64(get(range, "lane"), -1).max(-1) as i32,
            };
            r.to = r.to.max(r.from);
            r.tracks.sort_unstable();
            r.tracks.dedup();
            if !r.empty() {
                song.track_range = r;
            }
        }
    }
    song.automation_write_mode = automation_mode_from(&as_str(get(&root, "automationWriteMode")));
    if let Some(Json::Array(view)) = get(&root, "tempoView") {
        if view.len() == 2 && view[1].as_f64() > view[0].as_f64() {
            song.tempo_view_low = clamp(view[0].as_f64(), MIN_TEMPO, MAX_TEMPO);
            song.tempo_view_high = clamp(view[1].as_f64(), song.tempo_view_low + 1.0, MAX_TEMPO);
        }
    }
    song.project_id = as_str(get(&root, "projectId"));
    song.next_uid = uid_value(get(&root, "nextUid"));
    if let Some(Json::Array(ids)) = get(&root, "arrangementUids") {
        if ids.len() == song.arrangements.len() {
            for (a, id) in song.arrangements.iter_mut().zip(ids) {
                a.uid = uid_value(Some(id));
            }
        }
    }
    Ok((song, saved_by))
}

/// The Song's summary-facing view, for the headless report: the same counts the format importers give.
pub fn to_memory_project(song: &Song) -> MemoryProject {
    let mut p = MemoryProject::default();
    p.info.title = song.info.title.clone();
    p.info.artist = song.info.author.clone();
    p.info.genre = song.info.genre.clone();
    p.info.comments = song.info.comments.clone();
    p.info.url = song.info.url.clone();
    p.info.bpm = song.bpm;
    p.info.numerator = song.beats_per_bar;
    p.info.denominator = song.beat_unit;

    for c in song.channels.iter() {
        p.channels.push(ChannelInfo {
            name: c.name.clone(),
            sample_path: c.sample_path.clone(),
            mixer_track: c.mixer_track,
            colour: c.colour & 0xFFFFFF,
            muted: c.muted,
            volume: c.volume,
            pan: c.pan,
            kind: instrument_id(c.instrument).to_owned(),
            ..ChannelInfo::default()
        });
    }
    for pat in &song.patterns {
        p.patterns.push(PatternInfo {
            name: pat.name.clone(),
            colour: (pat.colour != 0).then_some(pat.colour & 0xFFFFFF),
            length_ticks: pat.length_ticks,
            notes: pat
                .notes
                .iter()
                .map(|n| NoteInfo {
                    start: n.start,
                    length: n.length,
                    key: n.key,
                    velocity: n.velocity,
                    pan: n.pan,
                    channel: n.channel.max(0) as usize,
                    fine_pitch: n.fine_pitch,
                    muted: n.muted,
                    slide: n.slide,
                    porta: n.porta,
                    ..NoteInfo::default()
                })
                .collect(),
        });
    }
    let mut tracks: Vec<i32> = song.playlist.iter().map(|c| c.track).collect();
    tracks.sort_unstable();
    tracks.dedup();
    for t in &tracks {
        p.tracks.push(TrackInfo { name: format!("Track {}", t + 1), ..TrackInfo::default() });
    }
    for c in song.playlist.iter() {
        p.clips.push(ClipInfo {
            kind: match c.kind {
                ClipKind::Pattern => ModelClipKind::Pattern,
                ClipKind::Audio => ModelClipKind::Audio,
                ClipKind::Automation => ModelClipKind::Automation,
            },
            track: c.track.max(0) as usize,
            pattern: (c.kind == ClipKind::Pattern && c.pattern >= 0).then_some(c.pattern as usize),
            channel: (c.kind == ClipKind::Audio && c.channel >= 0).then_some(c.channel as usize),
            automation: (c.kind == ClipKind::Automation && c.automation >= 0).then_some(c.automation as usize),
            start: c.start,
            length: c.length,
            offset: c.offset,
            offset_fraction: c.offset_fraction,
            muted: c.muted,
            gain: c.gain,
            pitch: c.pitch,
            reversed: c.reversed,
            stretch: c.stretch,
            fade_in: c.fade_in,
            fade_out: c.fade_out,
            fade_in_tension: c.fade_in_tension,
            fade_out_tension: c.fade_out_tension,
            arrangement: 0,
        });
    }
    p
}

/// `beat.v2` -> `beat.v2.lynx` (the C++ `withProjectExtension`, not `with_extension`).
pub fn with_project_extension(path: &Path) -> PathBuf {
    let name = path.to_string_lossy();
    if name.to_ascii_lowercase().ends_with(EXTENSION) {
        path.to_path_buf()
    } else {
        PathBuf::from(format!("{name}{EXTENSION}"))
    }
}

/// Write the project atomically (temporary file, then rename) and read it back.
pub fn save(song: &Song, path: &Path) -> Result<(), String> {
    save_with_layout(song, path, &WindowLayout::default())
}

/// `save` with the window layout added to the document.
pub fn save_with_layout(song: &Song, path: &Path, layout: &WindowLayout) -> Result<(), String> {
    let path = with_project_extension(path);
    let json = with_window_layout(&to_json(song, true), layout);
    let tmp = path.with_extension(format!("{}.tmp", std::process::id()));
    std::fs::write(&tmp, json.as_bytes()).map_err(|e| format!("cannot write {}: {e}", tmp.display()))?;
    std::fs::rename(&tmp, &path).map_err(|e| {
        let _ = std::fs::remove_file(&tmp);
        format!("cannot replace {}: {e}", path.display())
    })?;
    let back = std::fs::read_to_string(&path).map_err(|e| format!("cannot read back {}: {e}", path.display()))?;
    if back != json {
        return Err(format!("{} does not hold what was written", path.display()));
    }
    Ok(())
}

/// Open a project file.
pub fn load(path: &Path) -> Result<Song, String> {
    load_with_layout(path).map(|(song, _)| song)
}

/// `load` keeping the window layout the project carries.
pub fn load_with_layout(path: &Path) -> Result<(Song, WindowLayout), String> {
    let text = std::fs::read_to_string(path).map_err(|e| format!("cannot read {}: {e}", path.display()))?;
    let root = parse(&text).ok_or_else(|| format!("{}: invalid JSON", path.display()))?;
    let layout = window_layout_of(&root);
    let song = from_json(&text).map_err(|e| format!("{}: {e}", path.display()))?;
    Ok((song, layout))
}

#[cfg(test)]
mod tests {
    use super::*;
    use lynx_core::song::clip::Clip;
    use lynx_core::song::mixer::MixerTrack;
    use lynx_core::song::note::Note;

    fn project() -> Song {
        let mut song = Song::default();
        song.bpm = 128.0;
        song.beats_per_bar = 3;
        song.beat_unit = 8;
        song.swing = 0.25;
        song.info.title = "Porting Test".into();
        song.info.author = "SubQ".into();
        song.channels.push(ChannelDef {
            name: "Kick".into(),
            instrument: InstrumentKind::Kick,
            volume: 0.5,
            pan: -0.25,
            muted: true,
            mixer_track: 2,
            colour: 0xFFFF0000,
            ..ChannelDef::default()
        });
        let mut pattern = Pattern { name: "P1".into(), length_ticks: 1920, ..Pattern::default() };
        pattern.notes.push(Note { start: 0, length: 480, channel: 0, key: 36, velocity: 0.9, ..Note::default() });
        pattern.notes.push(Note { start: 480, length: 480, channel: 0, key: 38, velocity: 0.4, pan: -0.5, ..Note::default() });
        song.patterns.push(pattern);
        song.playlist.push(Clip { pattern: 0, track: 1, start: 0, length: 1920, ..Clip::default() });
        song.mixer.push(MixerTrack { name: "Insert 1".into(), volume: 0.7, pan: 0.3, muted: true, ..MixerTrack::default() });
        song
    }

    #[test]
    fn round_trip_the_core() {
        let song = project();
        let json = to_json(&song, true);
        assert!(json.contains("\"format\":\"lynx-project\""));
        assert!(json.contains(&format!("\"savedBy\":\"{SAVED_BY}\"")));
        let (back, saved_by) = from_json_with_version(&json).unwrap();
        assert_eq!(saved_by, SAVED_BY);
        assert_eq!(back.bpm, 128.0);
        assert_eq!(back.beats_per_bar, 3);
        assert_eq!(back.beat_unit, 8);
        assert!((back.swing - 0.25).abs() < 1e-6);
        assert_eq!(back.info.title, "Porting Test");
        assert_eq!(back.info.author, "SubQ");
        assert_eq!(back.channels.size(), 1);
        assert_eq!(back.channels[0].name, "Kick");
        assert_eq!(back.channels[0].instrument, InstrumentKind::Kick);
        assert_eq!(back.channels[0].mixer_track, 2);
        assert!(back.channels[0].muted);
        assert_eq!(back.patterns.len(), 1);
        assert_eq!(back.patterns[0].name, "P1");
        assert_eq!(back.patterns[0].notes.size(), 2);
        assert_eq!(back.patterns[0].notes.get(1).unwrap().key, 38);
        assert_eq!(back.playlist.size(), 1);
        assert_eq!(back.playlist.get(0).unwrap().track, 1);
        assert_eq!(back.mixer.size(), 1);
        assert_eq!(back.mixer.get(0).unwrap().name, "Insert 1");
    }

    #[test]
    fn file_save_and_load() {
        let dir = std::env::temp_dir().join(format!("lynx-project-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let named = dir.join("beat.v2.lynx");
        assert_eq!(with_project_extension(&dir.join("beat.v2")), named);
        assert_eq!(with_project_extension(&named), named);
        save(&project(), &named).unwrap();
        let back = load(&named).unwrap();
        let _ = std::fs::remove_dir_all(&dir);
        assert_eq!(back.patterns[0].notes.size(), 2);
    }

    #[test]
    fn bad_documents() {
        assert!(from_json("not json").unwrap_err().contains("invalid JSON"));
        assert!(from_json("{\"format\":\"other\"}").unwrap_err().contains("not a project"));
        assert!(from_json("{\"format\":\"lynx-project\",\"version\":99}").unwrap_err().contains("newer version"));
    }

    #[test]
    fn base64_round_trip() {
        for data in [&b""[..], b"a", b"ab", b"abc", &[0u8, 255, 128, 1, 2][..]] {
            assert_eq!(base64_decode(&base64_encode(data)).unwrap(), data);
        }
    }

    fn round_trip(song: &Song) -> Song {
        from_json(&to_json(song, true)).unwrap()
    }

    #[test]
    fn root_settings_round_trip() {
        let mut song = Song::default();
        song.fl_automation_ppq = 960;
        song.chance_seed = 424242;
        song.channel_groups = vec!["Drums".into(), "Bass".into()];
        song.master_look = MasterLookSettings { id: 42, intensity: 0.85, tone: [1.5, -2.0, 3.25], input_db: -4.5 };
        song.substitutes_bypassed = true;
        song.crossfader = -0.5;
        song.crossfade_curve = 4;
        song.clean_mixer = true;
        song.performance_mode = true;
        song.auto_crossfades = true;
        song.link_tracks_to_mixer = true;
        song.tracker = TrackerSettings {
            rows_per_beat: 8,
            show_pan: true,
            show_delay: false,
            show_fx: false,
            groups: vec![TrackerGroup { name: "G".into(), channels: vec![0x0a, 0x0b] }],
        };
        song.comp_crossfade_ms = 12.5;
        song.play_truncated_notes = true;
        song.mute_runs_effects = true;
        song.slide_note_props = true;
        song.export_markers = true;
        song.pattern_clip_takeover = true;
        song.muted_inserts_skip = true;
        song.fast_declick = true;
        song.pan_triangular = true;
        song.fl_plugin_levels = true;
        song.fl_trial_saved = true;
        song.auto_pdc = false;
        song.compensate_automations = false;
        song.compensate_mixer_levels = false;
        song.time_signature_mode = true;
        song.scale_highlight.scale = 3;
        song.scale_highlight.root = 7;
        song.data_folder = "/projects/data".into();
        song.keyboard_chords.push(KeyboardChord { root: 1, quality: 2, octave: 3, extensions: vec![10, 11] });
        song.midi_generate.tool = 4;
        song.playlist_row_height = 90;
        song.track_range = TrackRange { from: 10, to: 20, tracks: vec![1, 3], lane_automation: 2 };
        song.automation_write_mode = 3;
        song.tempo_view_low = 60.0;
        song.tempo_view_high = 180.0;
        song.next_uid = 123;
        song.arrangements[0].uid = 456;

        let back = round_trip(&song);
        assert_eq!(back.fl_automation_ppq, 960);
        assert_eq!(back.chance_seed, 424242);
        assert_eq!(back.channel_groups, vec!["Drums".to_string(), "Bass".to_string()]);
        assert_eq!(back.master_look.id, 42);
        assert!((back.master_look.intensity - 0.85).abs() < 1e-4);
        assert!((back.master_look.tone[2] - 3.25).abs() < 1e-4);
        assert!((back.master_look.input_db + 4.5).abs() < 1e-4);
        assert!(back.substitutes_bypassed && back.clean_mixer && back.performance_mode);
        assert!(back.auto_crossfades && back.link_tracks_to_mixer);
        assert!((back.crossfader + 0.5).abs() < 1e-6);
        assert_eq!(back.crossfade_curve, 4);
        assert_eq!(back.tracker, song.tracker);
        assert!((back.comp_crossfade_ms - 12.5).abs() < 1e-4);
        assert!(back.play_truncated_notes && back.mute_runs_effects && back.slide_note_props);
        assert!(back.export_markers && back.pattern_clip_takeover && back.muted_inserts_skip && back.fast_declick);
        assert!(back.pan_triangular && back.fl_plugin_levels && back.fl_trial_saved);
        assert!(!back.auto_pdc && !back.compensate_automations && !back.compensate_mixer_levels);
        assert!(back.time_signature_mode);
        assert_eq!(back.scale_highlight, song.scale_highlight);
        assert_eq!(back.data_folder, "/projects/data");
        assert_eq!(back.keyboard_chords, song.keyboard_chords);
        assert_eq!(back.midi_generate, song.midi_generate);
        assert_eq!(back.playlist_row_height, 90);
        assert_eq!(back.track_range, song.track_range);
        assert_eq!(back.automation_write_mode, 3);
        assert!((back.tempo_view_low - 60.0).abs() < 1e-6);
        assert!((back.tempo_view_high - 180.0).abs() < 1e-6);
        assert_eq!(back.next_uid, 123);
        assert_eq!(back.arrangements[0].uid, 456);
    }

    #[test]
    fn cpp_root_settings_load() {
        let json = r#"{"format":"lynx-project","version":1,
          "masterLook":"300 2 9 -9 1 30",
          "tracker":{"rowsPerBeat":99,"pan":true,
            "groups":[{"name":"G","channels":["000000000000000a","000000000000000b"]},
                      {"name":"H","channels":["000000000000000c"]}]},
          "scaleHighlight":[300,-2],
          "keyboardChords":[[12,9,12,[0,36]]],
          "trackRange":{"from":5,"to":10,"tracks":[3,1,3,700],"lane":-9},
          "tempoView":[1000,5],
          "automationWriteMode":"latch",
          "playlistRowHeight":1,
          "nextUid":"00000000000000ff",
          "arrangementUids":["0000000000000001"],
          "panLaw":"triangular","pluginLevels":"fl","timeSettings":"signature",
          "mixerLevelPdc190hq":true}"#;
        let (song, _) = from_json_with_version(json).unwrap();
        assert_eq!(song.master_look.id, 255);
        assert!((song.master_look.intensity - 1.0).abs() < 1e-6);
        assert!((song.master_look.tone[0] - 6.0).abs() < 1e-6);
        assert!((song.master_look.tone[1] + 6.0).abs() < 1e-6);
        assert!((song.master_look.input_db - 18.0).abs() < 1e-6);
        assert_eq!(song.tracker.rows_per_beat, 16);
        assert!(song.tracker.show_pan);
        assert!(song.tracker.show_delay && song.tracker.show_fx); // absent: true
        assert_eq!(song.tracker.groups.len(), 1);
        assert_eq!(song.tracker.groups[0].channels, vec![10, 11]);
        assert_eq!(song.scale_highlight.scale, 255);
        assert_eq!(song.scale_highlight.root, 0);
        assert_eq!(song.keyboard_chords[0], KeyboardChord { root: 11, quality: 5, octave: 9, extensions: vec![1, 35] });
        assert_eq!(song.track_range, TrackRange { from: 5, to: 10, tracks: vec![1, 3], lane_automation: -1 });
        assert_eq!(song.tempo_view_low, 0.0); // [1000, 5]: not an increasing range
        assert_eq!(song.automation_write_mode, 2);
        assert_eq!(song.playlist_row_height, MIN_TRACK_HEIGHT);
        assert_eq!(song.next_uid, 255);
        assert_eq!(song.arrangements[0].uid, 1);
        assert!(song.pan_triangular && song.fl_plugin_levels && song.time_signature_mode);
        assert!(song.compensate_mixer_levels);
    }

    #[test]
    fn sampler_synth_envelopes_and_lfos() {
        let mut song = Song::default();
        let mut channel = ChannelDef::default();
        channel.sampler.attack = 0.12;
        channel.sampler.cutoff = 1234.0;
        channel.sampler.filter_env.amount = 3.5;
        channel.sampler.filter_env.decay = 0.7;
        channel.sampler.pitch_env.amount = -12.0;
        channel.sampler.lfo[1].amount = 0.25;
        channel.sampler.lfo[1].period = 0.75;
        channel.sampler.lfo[1].sync = true;
        channel.synth.attack = 0.03;
        channel.synth.cutoff = 4321.0;
        channel.synth.osc[1].wave = Waveform::Square;
        channel.synth.osc[1].level = 0.5;
        channel.synth.filter_env.sustain = 0.4;
        channel.synth.lfo[2].amount = 0.5;
        song.channels.push(channel);

        let back = round_trip(&song);
        let c = back.channels.get(0).unwrap();
        assert!((c.sampler.attack - 0.12).abs() < 1e-6);
        assert!((c.sampler.cutoff - 1234.0).abs() < 1e-3);
        assert!((c.sampler.filter_env.amount - 3.5).abs() < 1e-6);
        assert!((c.sampler.filter_env.decay - 0.7).abs() < 1e-6);
        assert!((c.sampler.pitch_env.amount + 12.0).abs() < 1e-6);
        assert!((c.sampler.lfo[1].amount - 0.25).abs() < 1e-6);
        assert!((c.sampler.lfo[1].period - 0.75).abs() < 1e-6);
        assert!(c.sampler.lfo[1].sync);
        assert!((c.synth.attack - 0.03).abs() < 1e-6);
        assert!((c.synth.cutoff - 4321.0).abs() < 1e-3);
        assert_eq!(c.synth.osc[1].wave, Waveform::Square);
        assert!((c.synth.osc[1].level - 0.5).abs() < 1e-6);
        assert!((c.synth.filter_env.sustain - 0.4).abs() < 1e-6);
        assert!((c.synth.lfo[2].amount - 0.5).abs() < 1e-6);
    }

    #[test]
    fn effects_and_sends() {
        use lynx_core::song::mixer::{EffectKind, MixerSend};

        let mut song = Song::default();
        let mut effect = EffectSlot { kind: EffectKind::Compressor, enabled: false, mix: 0.4, sidechain: 2, ..EffectSlot::default() };
        effect.params[0] = 0.5;
        effect.params[3] = 0.25;
        effect.state = lynx_core::cowvector::CowVector::from_vec(vec![1, 2, 255]);
        effect.plugin.id = "comp".into();
        effect.plugin.name = "Comp".into();
        effect.title = "My Comp".into();
        let mut track = MixerTrack::default();
        track.name = "Insert 2".into();
        track.effects.push(effect);
        track.sends.push(MixerSend { target: 3, level: 0.3, ..MixerSend::default() });
        song.mixer.push(track);

        let back = round_trip(&song);
        let t = back.mixer.get(0).unwrap();
        assert_eq!(t.name, "Insert 2");
        assert_eq!(t.effects.size(), 1);
        let e = &t.effects.get(0).unwrap();
        assert_eq!(e.kind, EffectKind::Compressor);
        assert!(!e.enabled);
        assert!((e.mix - 0.4).abs() < 1e-6);
        assert_eq!(e.sidechain, 2);
        assert!((e.params[0] - 0.5).abs() < 1e-6);
        assert!((e.params[3] - 0.25).abs() < 1e-6);
        assert_eq!(e.state.vec(), &[1, 2, 255]);
        assert_eq!(e.plugin.id, "comp");
        assert_eq!(e.plugin.name, "Comp");
        assert_eq!(e.title, "My Comp");
        assert_eq!(t.sends.len(), 1);
        assert_eq!(t.sends[0].target, 3);
        assert!((t.sends[0].level - 0.3).abs() < 1e-6);
    }

    #[test]
    fn automation_lanes() {
        use lynx_core::song::automation::{AutomationLink, AutomationPoint, AutomationTarget, AutomationTargetKind};

        let mut song = Song::default();
        let mut a = Automation::default();
        a.name = "Cutoff".into();
        a.target = AutomationTarget { kind: AutomationTargetKind::EffectParam, index: 2, slot: 1, param: 7 };
        a.points.push(AutomationPoint { tick: 0, value: 0.1, tension: 0.0, mode: 0 });
        a.points.push(AutomationPoint { tick: 480, value: 0.9, tension: 0.5, mode: 2 });
        a.links.push(AutomationLink {
            target: AutomationTarget { kind: AutomationTargetKind::ChannelVolume, index: 1, slot: 0, param: 0 },
            formula: "Input*2".into(),
            scale: vec![0.0, 1.0],
        });
        a.muted = true;
        a.colour = 0xFFFF0000;
        a.range_min = 0.2;
        a.range_max = 0.8;
        song.automations.push(a);

        let back = round_trip(&song);
        let a = back.automations.get(0).unwrap();
        assert_eq!(a.name, "Cutoff");
        assert_eq!(a.target.kind, AutomationTargetKind::EffectParam);
        assert_eq!((a.target.index, a.target.slot, a.target.param), (2, 1, 7));
        assert_eq!(a.points.size(), 2);
        assert_eq!(a.points.get(1).unwrap().tick, 480);
        assert!((a.points.get(1).unwrap().value - 0.9).abs() < 1e-6);
        assert_eq!(a.points.get(1).unwrap().mode, 2);
        assert_eq!(a.links.len(), 1);
        assert_eq!(a.links[0].formula, "Input*2");
        assert_eq!(a.links[0].scale, vec![0.0, 1.0]);
        assert!(a.muted);
        assert_eq!(a.colour, 0xFFFF0000);
        assert!((a.range_min - 0.2).abs() < 1e-6);
    }

    #[test]
    fn arrangements_sections_markers_and_grooves() {
        use lynx_core::song::marker::Marker;
        use lynx_core::song::project::{Arrangement, Groove, GrooveBase, GroovePoint, SongChord, SongSection};

        let mut song = Song::default();
        let mut first = Arrangement::default();
        first.name = "Main".into();
        first.loop_start = 100;
        first.loop_end = 900;
        first.markers.push(Marker {
            tick: 100,
            name: "Verse".into(),
            numerator: 4,
            denominator: 4,
            action: 0,
            key_root: -1,
            key_fl_scale: -2,
            notes: "soft".into(),
        });
        first.markers.push(Marker {
            tick: 500,
            name: "Key".into(),
            numerator: 0,
            denominator: 4,
            action: Marker::KEY_SCALE,
            key_root: 5,
            key_fl_scale: 1,
            notes: String::new(),
        });
        first.sections.push(SongSection { start: 0, length: 400, name: "Intro".into(), colour: 0xFF00FF00, uid: 7 });
        first.chords.push(SongChord { start: 0, length: 400, root: 3, quality: 1, extensions: vec![2, 5], bass: -1, uid: 9 });
        song.arrangements = vec![first, Arrangement { name: "Alt".into(), ..Arrangement::default() }];
        song.current_arrangement = 1;
        song.grooves.amount = 0.6;
        song.grooves.grooves.push(Groove {
            id: 5,
            name: "Shuffle".into(),
            base: GrooveBase::Eighth,
            quantize: 0.5,
            timing: 0.8,
            random: 0.1,
            velocity: 0.2,
            length: 960,
            points: vec![GroovePoint { tick: 0, velocity: 0.5 }, GroovePoint { tick: 480, velocity: 1.0 }],
        });

        let back = round_trip(&song);
        assert_eq!(back.arrangements.len(), 2);
        assert_eq!(back.current_arrangement, 1);
        let a = &back.arrangements[0];
        assert_eq!(a.name, "Main");
        assert_eq!((a.loop_start, a.loop_end), (100, 900));
        assert_eq!(a.markers.len(), 2);
        assert_eq!(a.markers[0].notes, "soft");
        assert_eq!(a.markers[1].action, Marker::KEY_SCALE);
        assert_eq!(a.markers[1].key_root, 5);
        assert_eq!(a.sections.len(), 1);
        assert_eq!(a.sections[0].name, "Intro");
        assert_eq!(a.sections[0].uid, 7);
        assert_eq!(a.chords.len(), 1);
        assert_eq!(a.chords[0].extensions, vec![2, 5]);
        assert_eq!(a.chords[0].uid, 9);

        assert!((back.grooves.amount - 0.6).abs() < 1e-6);
        assert_eq!(back.grooves.grooves.len(), 1);
        let g = &back.grooves.grooves[0];
        assert_eq!(g.id, 5);
        assert_eq!(g.name, "Shuffle");
        assert_eq!(g.base, GrooveBase::Eighth);
        assert_eq!(g.points.len(), 2);
        assert_eq!(g.points[1].tick, 480);
    }

    #[test]
    fn video_adr_ara_and_session() {
        use lynx_core::adr::{AdrCue, AdrTake, Status};
        use lynx_core::song::channel::AraDocumentArchive;
        use lynx_core::song::project::SessionParticipant;
        use lynx_core::song::video::{VideoClip, VideoTrack};
        use lynx_core::videotime::Rate;

        let mut song = Song::default();
        song.video.rate = Rate { num: 30000, den: 1001, drop: true };
        song.video.start_timecode = 3600.5;
        song.video.burn_in = true;
        song.video_tracks.push(VideoTrack {
            name: "Camera".into(),
            muted: true,
            height: 90,
            colour: 0xFF112233,
            clips: vec![VideoClip { path: "/v/a.mp4".into(), start: 1.0, offset: 2.0, length: 3.0, duration: 4.0, uid: 11 }],
        });
        song.adr.settings.pre_roll = 1.5;
        song.adr.settings.beeps = false;
        song.adr.current = 0;
        song.adr.cues.push(AdrCue {
            id: "C1".into(),
            r#in: 1.0,
            out: 2.0,
            character: "Hero".into(),
            line: "Hello".into(),
            notes: "n".into(),
            status: Status::Approved,
            takes: vec![AdrTake { number: 1, name: "T1".into(), clip: 3, rating: 5, circled: true, note: "good".into(), aligned: true }],
            selected: 1,
            ..AdrCue::default()
        });
        song.ara_documents.push(AraDocumentArchive { plugin_id: "melodyne".into(), archive: "<ara/>".into(), archive_id: "doc1".into() });
        song.session.me = 2;
        song.session.participants.push(SessionParticipant {
            tag: 2,
            name: "Guest".into(),
            colour: 0xFF00FF00,
            insert_first: 20,
            insert_count: 4,
            row_first: 16,
            row_count: 2,
            keep_full: true,
        });

        let back = round_trip(&song);
        assert_eq!(back.video.rate, Rate { num: 30000, den: 1001, drop: true });
        assert!((back.video.start_timecode - 3600.5).abs() < 1e-9);
        assert!(back.video.burn_in);
        assert_eq!(back.video_tracks.len(), 1);
        assert_eq!(back.video_tracks[0].name, "Camera");
        assert_eq!(back.video_tracks[0].clips[0].path, "/v/a.mp4");
        assert_eq!(back.video_tracks[0].clips[0].uid, 11);
        assert!((back.adr.settings.pre_roll - 1.5).abs() < 1e-9);
        assert!(!back.adr.settings.beeps);
        assert_eq!(back.adr.cues.len(), 1);
        assert_eq!(back.adr.cues[0].status, Status::Approved);
        assert_eq!(back.adr.cues[0].takes[0].note, "good");
        assert_eq!(back.ara_documents.len(), 1);
        assert_eq!(back.ara_documents[0].archive_id, "doc1");
        assert_eq!(back.session.me, 2);
        assert_eq!(back.session.participants[0].name, "Guest");
        assert_eq!(back.session.participants[0].insert_count, 4);
        assert!(back.session.participants[0].keep_full);
    }

    #[test]
    fn window_layout_round_trip() {
        let dir = std::env::temp_dir().join(format!("lynx-layout-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let file = dir.join("layout.lynx");
        let layout = WindowLayout {
            style: 3,
            text: "workspace text".into(),
            places: Some(Json::Object(vec![("channel".into(), Json::Number(4.0))])),
        };
        save_with_layout(&project(), &file, &layout).unwrap();
        let (song, back) = load_with_layout(&file).unwrap();
        let _ = std::fs::remove_dir_all(&dir);
        assert_eq!(song.bpm, 128.0);
        assert_eq!(back.style, 3);
        assert_eq!(back.text, "workspace text");
        assert_eq!(back.places, layout.places);
        // An empty layout leaves the text alone.
        let json = to_json(&project(), true);
        assert_eq!(with_window_layout(&json, &WindowLayout::default()), json);
    }

    #[test]
    fn mixer_track_state_file() {
        use lynx_core::song::mixer::{EffectKind, MixerTrack};

        let mut track = MixerTrack::default();
        track.name = "Lead".into();
        track.volume = 0.6;
        track.muted = true;
        track.solo = true;
        track.effects.push(EffectSlot { kind: EffectKind::Reverb, ..EffectSlot::default() });
        let json = mixer_track_state_to_json(&track);
        let back = mixer_track_state_from_json(&json).unwrap();
        assert_eq!(back.name, "Lead");
        assert!((back.volume - 0.6).abs() < 1e-6);
        assert_eq!(back.effects.size(), 1);
        assert_eq!(back.effects.get(0).unwrap().kind, EffectKind::Reverb);
        // Routing, mute and solo belong to the project, not the state.
        assert!(!back.muted && !back.solo);
        assert!(back.to_master);
        assert!(mixer_track_state_from_json("{}").is_err());
    }

    #[test]
    fn mixer_track_state_applies_settings_but_keeps_routing() {
        use lynx_core::song::mixer::{EffectKind, MixerTrack};

        let mut target = MixerTrack::default();
        target.name = "Target".into();
        target.colour = 0xFF11_2233;
        target.input_channel = 2;
        target.output_channel = 3;
        target.muted = true;
        target.solo = true;
        target.sends.push(lynx_core::song::mixer::MixerSend { target: 4, level: 0.5, ..Default::default() });

        let mut state = MixerTrack::default();
        state.name = "State".into();
        state.colour = 0xFF44_5566;
        state.volume = 0.4;
        state.pan = -0.5;
        state.stereo = 0.2;
        state.invert_phase = true;
        state.swap_channels = true;
        state.threaded = false;
        state.chain_blend = 0.3;
        state.chain_preset = "Preset".into();
        state.smart_controls = "1:2".into();
        state.effects.push(EffectSlot { kind: EffectKind::Reverb, ..EffectSlot::default() });
        state.input_channel = 5;
        state.output_channel = 7;

        apply_mixer_track_state(&mut target, &state, false);
        // The name stays without takeName, the colour is taken because the state has one.
        assert_eq!(target.name, "Target");
        assert_eq!(target.colour, state.colour);
        assert_eq!(target.volume, 0.4);
        assert_eq!(target.pan, -0.5);
        assert_eq!(target.stereo, 0.2);
        assert!(target.invert_phase && target.swap_channels);
        assert!(!target.threaded);
        assert_eq!(target.chain_blend, 0.3);
        assert_eq!(target.chain_preset, "Preset");
        assert_eq!(target.smart_controls, "1:2");
        assert_eq!(target.effects.size(), 1);
        // Routing, input, mute, solo and sends belong to the project.
        assert_eq!(target.input_channel, 2);
        assert_eq!(target.output_channel, 3);
        assert!(target.muted && target.solo);
        assert_eq!(target.sends.len(), 1);

        // Without takeName a zero colour leaves the target's colour alone.
        state.colour = 0;
        apply_mixer_track_state(&mut target, &state, false);
        assert_eq!(target.colour, 0xFF44_5566);
        // takeName copies a non-empty name and takes the colour even when it is zero.
        state.name = String::new();
        apply_mixer_track_state(&mut target, &state, true);
        assert_eq!(target.name, "Target");
        state.name = "State".into();
        apply_mixer_track_state(&mut target, &state, true);
        assert_eq!(target.name, "State");
        assert_eq!(target.colour, 0);
    }

    #[test]
    fn channel_and_effect_state_bytes_round_trip() {
        use lynx_core::song::mixer::EffectKind;

        let channel = ChannelDef {
            name: "Lead".into(),
            instrument: InstrumentKind::Sytrus,
            volume: 0.7,
            pan: 0.25,
            muted: true,
            mixer_track: 4,
            colour: 0xFF00_FF00,
            sample_path: "lead.wav".into(),
            max_polyphony: 8,
            ..ChannelDef::default()
        };
        let back = channel_from_state_bytes(&channel_state_bytes(&channel)).unwrap();
        assert_eq!(back.name, "Lead");
        assert_eq!(back.instrument, InstrumentKind::Sytrus);
        assert!((back.volume - 0.7).abs() < 1e-6);
        assert!((back.pan - 0.25).abs() < 1e-6);
        assert!(back.muted);
        assert_eq!(back.mixer_track, 4);
        assert_eq!(back.colour, 0xFF00_FF00);
        assert_eq!(back.sample_path, "lead.wav");
        assert_eq!(back.max_polyphony, 8);

        let mut slot = EffectSlot { kind: EffectKind::Reverb, ..EffectSlot::default() };
        slot.enabled = false;
        slot.params[0] = 0.5;
        slot.mix = 0.4;
        slot.preset_name = "Hall".into();
        let back = effect_from_state_bytes(&effect_state_bytes(&slot)).unwrap();
        assert_eq!(back.kind, EffectKind::Reverb);
        assert!(!back.enabled);
        assert!((back.params[0] - 0.5).abs() < 1e-6);
        assert!((back.mix - 0.4).abs() < 1e-6);
        assert_eq!(back.preset_name, "Hall");

        // Not JSON, the wrong format or no object: refused.
        assert!(channel_from_state_bytes(b"not json").is_none());
        assert!(channel_from_state_bytes(br#"{"format":"lynx-effect","channel":{}}"#).is_none());
        assert!(channel_from_state_bytes(br#"{"format":"lynx-channel","channel":3}"#).is_none());
        assert!(effect_from_state_bytes(b"not json").is_none());
        assert!(effect_from_state_bytes(br#"{"format":"lynx-channel","effect":{}}"#).is_none());
        assert!(effect_from_state_bytes(br#"{"format":"lynx-effect","effect":3}"#).is_none());
    }

    #[test]
    fn exact_snapshot_and_unknown_members() {
        let mut song = Song::default();
        song.bpm = 123.456_789_012_345;
        let normal = to_json(&song, true);
        assert!(normal.contains("123.4568"), "{normal}");
        let exact = to_json_exact(&song);
        assert!(exact.contains("123.456789"), "{exact}");
        let back = from_json(&exact).unwrap();
        assert_eq!(back.bpm, song.bpm);
        // A member from a future version is ignored, not an error.
        let with_future = exact.replacen('{', "{\"futureMember\":{\"x\":1},", 1);
        assert_eq!(from_json(&with_future).unwrap().bpm, song.bpm);
    }

    #[test]
    fn more_channel_members() {
        use lynx_core::song::channel::SampleZone;

        let mut song = Song::default();
        let mut c = ChannelDef::default();
        c.zones.push(SampleZone { path: "/z.wav".into(), root_key: 48, low_key: 10, high_key: 90, tune: 2.0, gain: 0.5, ..SampleZone::default() });
        c.arp.direction = 2;
        c.arp.range = 3;
        c.arp.chord = vec![0, 4, 7];
        c.arp.slide = true;
        c.misc.mono = true;
        c.misc.porta = true;
        c.misc.pitch_range = 4;
        c.misc.fine_tune = -12.5;
        c.sampler.fl_channel = vec![1, 2, 3];
        c.sampler.fl_volume_envelope = vec![9, 8];
        c.sampler.flm_pad = vec![0.5, 0.25];
        c.synth.spectrum[0] = 0.5;
        c.synth.spectrum[7] = 0.25;
        c.synth.spectrum_phase[1] = 0.75;
        c.synth.spectrum_decay[2] = 0.125;
        c.synth.spectrum_target[3] = 0.0625;
        song.channels.push(c);

        let back = round_trip(&song);
        let c = back.channels.get(0).unwrap();
        assert_eq!(c.zones.len(), 1);
        assert_eq!(c.zones[0].path, "/z.wav");
        assert_eq!(c.zones[0].root_key, 48);
        assert!((c.zones[0].tune - 2.0).abs() < 1e-6);
        assert_eq!(c.arp.direction, 2);
        assert_eq!(c.arp.range, 3);
        assert_eq!(c.arp.chord, vec![0, 4, 7]);
        assert!(c.arp.slide);
        assert!(c.misc.mono && c.misc.porta);
        assert_eq!(c.misc.pitch_range, 4);
        assert!((c.misc.fine_tune + 12.5).abs() < 1e-6);
        assert_eq!(c.sampler.fl_channel, vec![1, 2, 3]);
        assert_eq!(c.sampler.fl_volume_envelope, vec![9, 8]);
        assert_eq!(c.sampler.flm_pad, vec![0.5, 0.25]);
        assert!((c.synth.spectrum[0] - 0.5).abs() < 1e-6);
        assert!((c.synth.spectrum[7] - 0.25).abs() < 1e-6);
        assert!((c.synth.spectrum_phase[1] - 0.75).abs() < 1e-6);
        assert!((c.synth.spectrum_decay[2] - 0.125).abs() < 1e-6);
        assert!((c.synth.spectrum_target[3] - 0.0625).abs() < 1e-6);
    }

    #[test]
    fn cpp_sampler_synth_settings_load() {
        // A channel in the C++ ProjectFile shape only (`samplerSettings`/`synthSettings`, no port shape):
        // ProjectFile.cpp channelFromVar, tests/Sampler190dhTests.inc + WarpModes190fmTests.inc.
        let json = r#"{"format":"lynx-project","version":1,"channels":[
          {"name":"S","instrument":"sampler","volume":0.5,"ghostHidden":true,"zipped":true,"soloLock":true,
           "keyLabels":{"60":"C","61":"  ","200":"skip"},"cut":[3,2],"cutOthersOnly":true,"cutAtNoteEnd":true,
           "keyRegion":[36,96],"receiveFrom":["Keys",9],"icon":42,"editorScale":10,"flWrapperFlags":7,
           "smartDisable":true,"loopStarter":[2,"Slot","Cat",true],"deactivated":true,"uid":"000000000000002a",
           "samplerSettings":{"pitch":-3,"attack":0.1,"decay":0.2,"sustain":0.5,"release":0.3,"stretchBeats":4,
             "keepPitch":true,"stretchMethod":4,"flStretchMode":2,"flStretchPitch":-5,"loopKey":[9,1,2],
             "stretchPitch":3.5,"warpModes":[4,0,50,20,40,10,90,64,1],"warp":[[0.5,1],[2,4]],
             "region":[0.25,0.75],"startOffset":0.125,"slices":[0.1,0.5,1.5],"porta":true,"portaTime":0.5,
             "filter":[8000,0.5,2],"gainDb":-6,
             "precomputed":{"removeDc":true,"fadeIn":100,"boost":10,"eq":200,"clip":true},
             "flVelocityLaw":true,"declickMode":3,"stretchMul":-500,"loopStart":100,"loopEnd":50,"keepOnDisk":true},
           "synthSettings":{"osc":[[3,1,10,2,4,0.5],[0,0,0,1]],"adsr":[0.1,0.2,0.5,0.3],
             "filter":[1000,0.25,1],"ladder":true,"chorus":2,"stereoTremolo":0.5,"vibratoCents":25,
             "mono":true,"porta":true,"portaTime":0.25,"bands":"0.5 1.5 2","sweep":10,"sweepTime":2,
             "fm":[1,0.5,0.25],"spectrum":"0.5 0.25"}}]}"#;
        let song = from_json(json).unwrap();
        let c = song.channels.get(0).unwrap();
        assert!(c.ghost_hidden && c.zipped && c.solo_lock && c.deactivated && c.smart_disable);
        assert_eq!(c.key_labels.len(), 1);
        assert_eq!(c.key_labels.get(&60).map(String::as_str), Some("C"));
        assert_eq!((c.cut_group, c.cut_by), (3, 2));
        assert!(c.cut_others_only && c.cut_at_note_end);
        assert_eq!((c.key_low, c.key_high), (36, 96));
        assert_eq!(c.receive_from, "Keys");
        assert_eq!(c.receive_midi_channel, 9);
        assert_eq!(c.icon, 42);
        assert_eq!(c.editor_scale, 40); // editorscale::storedFor clamps to the 40..400 menu range
        assert_eq!(c.fl_wrapper_flags, 7);
        assert_eq!(c.loop_starter_pattern, 2);
        assert_eq!(c.loop_starter_slot, "Slot");
        assert!(c.loop_starter_locked);
        assert_eq!(c.uid, 42);
        let s = &c.sampler;
        assert!((s.pitch + 3.0).abs() < 1e-6);
        assert_eq!(s.stretch_method, StretchMethod::Tones);
        assert_eq!((s.fl_stretch_mode, s.fl_stretch_pitch), (2, -5));
        assert_eq!(s.loop_key_root, 9);
        assert!(s.loop_key_minor);
        assert_eq!(s.loop_key_source, 2);
        assert!((s.stretch_pitch - 3.5).abs() < 1e-6);
        assert_eq!(s.warp_modes.beats_preserve, 4);
        assert_eq!(s.warp_modes.beats_law, WarpModeSettings::BEATS_LAW_CLASSIC); // a nine-number list
        assert_eq!(s.warp_modes.warp_law, WarpModeSettings::WARP_LAW_CLASSIC);
        assert!(s.warp_modes.complex_pro);
        assert_eq!(s.warp.len(), 2);
        assert!((s.region_start - 0.25).abs() < 1e-6 && (s.region_end - 0.75).abs() < 1e-6);
        assert_eq!(s.slices, vec![0.1, 0.5, 1.0]);
        assert_eq!(s.filter_type, 2);
        assert!((s.gain_db + 6.0).abs() < 1e-6);
        assert!(s.precompute.remove_dc && s.precompute.clip);
        assert_eq!(s.precompute.fade_in, 100);
        assert_eq!(s.precompute.eq, 200);
        assert_eq!(s.precompute.stereo_delay, 2048); // absent: the default
        assert!(s.fl_velocity_law && s.keep_on_disk);
        assert_eq!(s.declick_mode, 3);
        assert_eq!(s.stretch_mul, -500);
        assert_eq!((s.loop_start, s.loop_end), (-1, -1)); // end before start: no override
        assert!(s.use_loop_points && s.load_regions);
        let y = &c.synth;
        assert_eq!(y.osc[0].semitones, 4);
        assert!((y.osc[0].pan - 0.5).abs() < 1e-6);
        assert_eq!(y.osc[1].level, 1.0); // a four-number osc row keeps the rest
        assert!((y.attack - 0.1).abs() < 1e-6 && (y.sustain - 0.5).abs() < 1e-6);
        assert!(y.ladder);
        assert_eq!(y.chorus, 2);
        assert!((y.stereo_tremolo - 0.5).abs() < 1e-6);
        assert!((y.vibrato_cents - 25.0).abs() < 1e-6);
        assert_eq!(y.band_gain, [0.5, 1.5, 2.0]);
        assert!((y.sweep - 10.0).abs() < 1e-6 && (y.sweep_time - 2.0).abs() < 1e-6);
        assert!((y.fm - 1.0).abs() < 1e-6 && (y.fm_sustain - 0.25).abs() < 1e-6);
        assert!((y.spectrum[0] - 0.5).abs() < 1e-6 && (y.spectrum[1] - 0.25).abs() < 1e-6);
        // Pre-168l fallback: no `misc` mono/porta, so they come from the synth/sampler settings.
        assert!(c.misc.mono && c.misc.porta);
        assert!((c.misc.porta_beats - 0.5).abs() < 1e-6);
    }

    #[test]
    fn cpp_sampler_synth_settings_round_trip() {
        let mut song = Song::default();
        let mut c = ChannelDef::default();
        c.ghost_hidden = true;
        c.zipped = true;
        c.key_labels.insert(60, "C".into());
        c.cut_group = 3;
        c.key_low = 36;
        c.key_high = 96;
        c.icon = 42;
        c.editor_scale = 150;
        c.fl_wrapper_flags = 7;
        c.smart_disable = true;
        c.loop_starter_pattern = 2;
        c.loop_starter_slot = "Slot".into();
        c.uid = 42;
        c.sampler.stretch_method = StretchMethod::Texture;
        c.sampler.loop_key_root = 9;
        c.sampler.loop_key_minor = true;
        c.sampler.warp_modes.beats_preserve = 4;
        c.sampler.warp_modes.beats_envelope = 50.0;
        c.sampler.warp.push(WarpPoint { seconds: 0.5, beats: 1.0 });
        c.sampler.slices = vec![0.25, 0.75];
        c.sampler.precompute.remove_dc = true;
        c.sampler.precompute.fade_in = 100;
        c.sampler.precompute.eq = 200;
        c.sampler.fl_velocity_law = true;
        c.sampler.declick_mode = 2;
        c.sampler.stretch_mul = -500;
        c.sampler.loop_start = 10;
        c.sampler.loop_end = 20;
        c.sampler.keep_on_disk = true;
        c.synth.band_gain = [0.5, 1.5, 2.0];
        c.synth.sweep = 10.0;
        c.synth.sweep_time = 2.0;
        c.synth.fm = 1.0;
        c.synth.fm_decay = 0.5;
        c.synth.fm_sustain = 0.25;
        c.synth.spectrum[0] = 0.5;
        c.synth.spectrum_decay[2] = 0.125;
        song.channels.push(c);

        let json = to_json(&song, true);
        assert!(json.contains("\"samplerSettings\""), "{json}");
        assert!(json.contains("\"synthSettings\""), "{json}");
        assert!(json.contains("\"precomputed\""), "{json}");
        assert!(json.contains("\"warpModes\""), "{json}");
        let back = from_json(&json).unwrap();
        let c = back.channels.get(0).unwrap();
        assert!(c.ghost_hidden && c.zipped && c.smart_disable);
        assert_eq!(c.key_labels.get(&60).map(String::as_str), Some("C"));
        assert_eq!((c.key_low, c.key_high), (36, 96));
        assert_eq!((c.icon, c.editor_scale, c.fl_wrapper_flags, c.uid), (42, 150, 7, 42));
        assert_eq!(c.loop_starter_slot, "Slot");
        assert_eq!(c.sampler.stretch_method, StretchMethod::Texture);
        assert_eq!(c.sampler.loop_key_root, 9);
        assert!(c.sampler.loop_key_minor);
        assert_eq!(c.sampler.warp_modes.beats_preserve, 4);
        assert!((c.sampler.warp_modes.beats_envelope - 50.0).abs() < 1e-6);
        assert_eq!(c.sampler.warp.len(), 1);
        assert_eq!(c.sampler.slices, vec![0.25, 0.75]);
        assert!(c.sampler.precompute.remove_dc);
        assert_eq!(c.sampler.precompute.fade_in, 100);
        assert_eq!(c.sampler.precompute.eq, 200);
        assert!(c.sampler.fl_velocity_law && c.sampler.keep_on_disk);
        assert_eq!(c.sampler.declick_mode, 2);
        assert_eq!(c.sampler.stretch_mul, -500);
        assert_eq!((c.sampler.loop_start, c.sampler.loop_end), (10, 20));
        assert_eq!(c.synth.band_gain, [0.5, 1.5, 2.0]);
        assert!((c.synth.sweep - 10.0).abs() < 1e-6);
        assert!((c.synth.fm_sustain - 0.25).abs() < 1e-6);
        assert!((c.synth.spectrum[0] - 0.5).abs() < 1e-6);
        assert!((c.synth.spectrum_decay[2] - 0.125).abs() < 1e-6);
    }

    #[test]
    fn effect_containers_and_links() {
        use lynx_core::song::mixer::{EffectBranch, EffectKind, EffectLink, MixerTrack};

        let mut child = EffectSlot { kind: EffectKind::Reverb, mix: 0.5, ..EffectSlot::default() };
        child.params[1] = 0.25;
        let container = EffectSlot {
            kind: EffectKind::Parallel,
            branches: vec![EffectBranch { gain: 0.5, chain: vec![child] }],
            links: vec![EffectLink { branch: 0, source: 1, target: 2, param: 3, curve: vec![0.0, 1.0] }],
            ..EffectSlot::default()
        };
        let mut song = Song::default();
        let mut track = MixerTrack::default();
        track.effects.push(container);
        song.mixer.push(track);

        let back = round_trip(&song);
        let e = &back.mixer.get(0).unwrap().effects.get(0).unwrap();
        assert_eq!(e.kind, EffectKind::Parallel);
        assert_eq!(e.branches.len(), 1);
        assert!((e.branches[0].gain - 0.5).abs() < 1e-6);
        assert_eq!(e.branches[0].chain.len(), 1);
        assert_eq!(e.branches[0].chain[0].kind, EffectKind::Reverb);
        assert!((e.branches[0].chain[0].mix - 0.5).abs() < 1e-6);
        assert_eq!(e.links.len(), 1);
        assert_eq!(e.links[0].curve, vec![0.0, 1.0]);
    }

    #[test]
    fn clip_grid_and_playlist_tracks() {
        use lynx_core::song::project::{ClipGrid, ClipGridScene, ClipGridSlot};
        use lynx_core::song::playlist::TrackVersion;

        let mut song = Song::default();
        let mut grid = ClipGrid::default();
        grid.scenes.push(ClipGridScene { name: "Verse".into(), colour: 0xFF102030, tempo: 140.0, beats_per_bar: 3, ..ClipGridScene::default() });
        grid.slots.push(ClipGridSlot { scene: 0, name: "Slot".into(), legato: true, r#loop: false, groove: 4, ..ClipGridSlot::default() });
        let mut clip = Clip { pattern: 0, track: 0, start: 0, length: 960, grid_slot: 0, ..Clip::default() };
        clip.muted = true;
        grid.clips.push(clip);
        song.clip_grid = Some(grid);

        let mut track = PlaylistTrack::default();
        track.name = "Drums".into();
        track.colour = 0xFF445566;
        track.mode = lynx_core::song::links::PlaylistTrackMode::Instrument;
        track.mixer_track = 3;
        track.active_version = 0;
        track.versions.push(TrackVersion {
            name: "v1".into(),
            clips: vec![Clip { pattern: 0, track: 0, start: 0, length: 960, ..Clip::default() }],
            has_chain: true,
            ..TrackVersion::default()
        });
        song.playlist_tracks.push(track);

        let back = round_trip(&song);
        let grid = back.clip_grid.as_ref().unwrap();
        assert_eq!(grid.scenes.len(), 1);
        assert_eq!(grid.scenes[0].name, "Verse");
        assert_eq!(grid.scenes[0].tempo, 140.0);
        assert_eq!(grid.slots.len(), 1);
        assert!(grid.slots[0].legato);
        assert!(!grid.slots[0].r#loop);
        assert_eq!(grid.clips.len(), 1);
        assert!(grid.clips[0].muted);
        assert_eq!(grid.clips[0].grid_slot, 0);

        assert_eq!(back.playlist_tracks.len(), 1);
        let t = &back.playlist_tracks[0];
        assert_eq!(t.name, "Drums");
        assert_eq!(t.colour, 0xFF445566);
        assert_eq!(t.mode, lynx_core::song::links::PlaylistTrackMode::Instrument);
        assert_eq!(t.mixer_track, 3);
        assert_eq!(t.versions.len(), 1);
        assert_eq!(t.versions[0].name, "v1");
        assert_eq!(t.versions[0].clips.len(), 1);
        assert!(t.versions[0].has_chain);
    }

    #[test]
    fn cpp_channel_patcher_load() {
        use lynx_core::song::mixer::EffectKind;
        use lynx_core::song::values::{PatchWireKind, SurfaceControlKind, SurfaceMidi, PATCH_FROM_HOST, PATCH_SURFACE, PATCH_TO_HOST};

        // The C++ patcherFromVar shape only: no `generator` flag, wires/published/surface in the
        // C++ layouts, with the clamps and drops of the C++ reader.
        let json = r#"{"format":"lynx-project","version":1,"channels":[
          {"name":"P","instrument":"patcher",
           "patcher":{
            "nodes":[
              {"channel":{"name":"Lead","instrument":"synth","volume":0.5},"label":"osc","x":10,"y":20,
               "paramIns":[3,1,1,-5,999999999],"paramOuts":[2,2,7]},
              {"effect":{"kind":"utility","on":true},"x":30},
              {"effect":{"kind":"no-such-kind"},"x":40},
              {}],
            "wires":[
              [0,-1,0,0,0,0.5,true,0.25,1.5],
              [1,0,0,-2,0,1,true],
              [0,3,0,-1,0,1,true],
              [0,-2,0,0,0,1,true],
              [0,-3,0,1,0,1,true],
              [2,-3,0,1,0,1,true],
              [2,-3,5,1,0,1,true],
              [9,99,0,-99,0,99,true],
              [0,0,0,1]],
            "io":[1,2,3,4],
            "published":[[0,4,"cutoff",0.5,2],[99,0,"x"],[-5,1,"y"]],
            "outputTracks":[-1,0,501,999],
            "fromMidiPorts":[5,1,5,-1,256,2],
            "surface":[[1,"knob",0.5,0.25,10,20,2,0,74,0,127],[0,"k2",2,0.5,0,0]],
            "surfaceAt":[7,8]}}]}"#;
        let song = from_json(json).unwrap();
        let c = song.channels.get(0).unwrap();
        assert_eq!(c.instrument, InstrumentKind::Patcher);
        let d = &c.patcher;
        assert_eq!(d.nodes.size(), 4);
        let gen_node = d.nodes.get(0).unwrap();
        assert!(gen_node.generator);
        assert_eq!(gen_node.channel.name, "Lead");
        assert_eq!(gen_node.label, "osc");
        assert_eq!(gen_node.param_ins, vec![1, 3]); // sorted, deduplicated, in range
        assert_eq!(gen_node.param_outs, vec![2, 7]);
        assert!(!d.nodes.get(1).unwrap().generator);
        assert_eq!(d.nodes.get(1).unwrap().effect.kind, EffectKind::Utility);
        assert_eq!(d.nodes.get(2).unwrap().effect.kind, EffectKind::Utility); // future kind: pass-through
        assert_eq!(d.nodes.get(3).unwrap().effect.kind, EffectKind::Utility);
        // Kept wires: host-in, to-host, Surface control at port 0, and the clamped last one.
        assert_eq!(d.wires.len(), 4);
        assert_eq!(d.wires[0].from, PATCH_FROM_HOST);
        assert_eq!(d.wires[0].curve, vec![0.25, 1.0]);
        assert_eq!(d.wires[1].kind, PatchWireKind::Midi);
        assert_eq!(d.wires[1].to, PATCH_TO_HOST);
        assert_eq!(d.wires[2].from, PATCH_SURFACE);
        assert_eq!(d.wires[2].kind, PatchWireKind::Control);
        assert_eq!(d.wires[3].kind, PatchWireKind::Control); // kind 9 clamped to 2
        assert_eq!(d.wires[3].from, 3); // clamped to count - 1
        assert_eq!(d.wires[3].to, PATCH_TO_HOST);
        assert!((d.wires[3].gain - 16.0).abs() < 1e-6);
        assert_eq!((d.input_x, d.input_y, d.output_x, d.output_y), (1.0, 2.0, 3.0, 4.0));
        assert_eq!(d.published.len(), 3);
        assert_eq!(d.published[0].name, "cutoff");
        assert_eq!(d.published[0].curve, vec![0.5, 1.0]);
        assert_eq!(d.published[1].node, 3);
        assert_eq!(d.published[2].node, -1);
        assert_eq!(d.output_tracks, vec![-1, 0, 500, 500]);
        assert_eq!(d.from_midi_ports, vec![1, 2, 5]);
        assert_eq!(d.surface.len(), 2);
        let s0 = &d.surface[0];
        assert_eq!(s0.kind, SurfaceControlKind::Slider);
        assert!((s0.size - 2.0).abs() < 1e-6);
        assert_eq!(s0.midi, SurfaceMidi::Cc);
        assert_eq!((s0.midi_number, s0.midi_low, s0.midi_high), (74, 0, 127));
        let s1 = &d.surface[1];
        assert_eq!(s1.kind, SurfaceControlKind::Knob);
        assert!((s1.value - 1.0).abs() < 1e-6); // clamped to 0..1
        assert!((s1.size - 1.0).abs() < 1e-6); // absent: the default
        assert_eq!(s1.midi, SurfaceMidi::None);
        assert_eq!((d.surface_x, d.surface_y), (7.0, 8.0));
    }

    #[test]
    fn channel_patcher_checked_and_round_trip() {
        use lynx_core::song::mixer::{EffectKind, PatchNode};
        use lynx_core::song::values::{PatchParam, PatchWire, SurfaceControl};

        // The strict loader: plain documents parse, a RackDoc document's cables/Surface/published
        // are recompiled from the RackDoc, malformed shapes name the member at fault.
        let plain = parse(r#"{"nodes":[],"wires":[]}"#).unwrap();
        assert!(patcher_from_json_checked(&plain).is_ok());
        let rack = parse(r#"{"nodes":[],"rack":{"kind":"chain"}}"#).unwrap();
        let compiled = patcher_from_json_checked(&rack).unwrap();
        assert_eq!(compiled.rack.len(), 1);
        assert_eq!(compiled.surface.len(), crate::rack::SURFACE_OUTPUTS);
        assert_eq!(compiled.published.len(), crate::rack::SURFACE_OUTPUTS);
        assert_eq!(compiled.surface[crate::rack::SELECTOR_OUTPUT as usize].name, "Chain Selector");
        assert!(patcher_from_json_checked(&parse("3").unwrap()).is_err());
        let err = patcher_from_json_checked(&parse(r#"{"nodes":{}}"#).unwrap()).unwrap_err();
        assert!(err.contains("nodes"), "{err}");

        // A Patcher channel round-trips its document in the port's own shape.
        let mut song = Song::default();
        let mut c = ChannelDef { name: "P".into(), instrument: InstrumentKind::Patcher, ..ChannelDef::default() };
        c.patcher.nodes.push(PatchNode {
            generator: true,
            channel: ChannelDef { name: "Lead".into(), ..ChannelDef::default() },
            label: "osc".into(),
            ..PatchNode::default()
        });
        c.patcher.nodes.push(PatchNode {
            effect: EffectSlot { kind: EffectKind::Utility, ..EffectSlot::default() },
            ..PatchNode::default()
        });
        c.patcher.wires.push(PatchWire { from: -1, to: 0, gain: 0.5, curve: vec![0.5], zone: 2, pan: 0.25, gain_source: 3, ..PatchWire::default() });
        c.patcher.published.push(PatchParam { node: 0, param: 4, name: "cutoff".into(), curve: vec![0.5], ..PatchParam::default() });
        c.patcher.surface.push(SurfaceControl { name: "knob".into(), value: 0.5, midi_number: 74, ..SurfaceControl::default() });
        song.channels.push(c);

        let json = to_json(&song, true);
        assert!(json.contains("\"patcher\""), "{json}");
        let back = from_json(&json).unwrap();
        let c = back.channels.get(0).unwrap();
        assert_eq!(c.instrument, InstrumentKind::Patcher);
        assert_eq!(c.patcher.nodes.size(), 2);
        assert!(c.patcher.nodes.get(0).unwrap().generator);
        assert_eq!(c.patcher.nodes.get(0).unwrap().channel.name, "Lead");
        assert_eq!(c.patcher.nodes.get(0).unwrap().label, "osc");
        assert_eq!(c.patcher.nodes.get(1).unwrap().effect.kind, EffectKind::Utility);
        assert_eq!(c.patcher.wires.len(), 1);
        assert_eq!(c.patcher.wires[0].curve, vec![0.5]);
        assert_eq!(c.patcher.wires[0].zone, 2);
        assert!((c.patcher.wires[0].pan - 0.25).abs() < 1e-6);
        assert_eq!(c.patcher.wires[0].gain_source, 3);
        assert_eq!(c.patcher.published[0].name, "cutoff");
        assert_eq!(c.patcher.published[0].curve, vec![0.5]);
        assert_eq!(c.patcher.surface[0].midi_number, 74);

        // A non-Patcher channel's `patcher` member is not read (the C++ gate).
        let json = r#"{"format":"lynx-project","version":1,"channels":[
          {"name":"S","instrument":"synth","patcher":{"nodes":[{"label":"x"}]}}]}"#;
        let song = from_json(json).unwrap();
        assert!(song.channels.get(0).unwrap().patcher.empty());
    }

    #[test]
    fn patcher_documents_and_channel_extras() {
        use lynx_core::song::mixer::{EffectKind, PatchNode};
        use lynx_core::song::values::{PatchParam, PatchWire, PatchZone, SurfaceControl, WarpPoint};

        let mut song = Song::default();
        let mut patcher = PatcherDoc::default();
        patcher.nodes.push(PatchNode { label: "in".into(), x: 10.0, y: 20.0, ..PatchNode::default() });
        patcher.wires.push(PatchWire { from: 0, to: 1, from_port: 2, to_port: 3, gain: 0.5, ..PatchWire::default() });
        patcher.published.push(PatchParam { node: 0, param: 4, name: "cutoff".into(), ..PatchParam::default() });
        patcher.surface.push(SurfaceControl { name: "knob".into(), value: 0.5, ..SurfaceControl::default() });
        patcher.zones.push(PatchZone { selector: 1, play_key: 60, ..PatchZone::default() });
        patcher.output_x = 99.0;
        let effect = EffectSlot { kind: EffectKind::Patcher, patcher, ..EffectSlot::default() };
        let mut track = MixerTrack::default();
        track.effects.push(effect);
        song.mixer.push(track);

        let mut c = ChannelDef::default();
        c.misc.echo.feedback = 0.5;
        c.misc.echo.echoes = 2;
        c.misc.velocity.mid = 80;
        c.misc.key.pan = 0.25;
        c.layer.children = vec![1, 2];
        c.layer.random = true;
        c.simple_pad.index = 3;
        c.simple_pad.mode = 1;
        c.ara.plugin_id = "melodyne".into();
        c.ara.plugin_name = "Melodyne".into();
        c.poly_edit = vec![1, 2, 3];
        c.sampler.warp.push(WarpPoint { seconds: 1.5, beats: 0.75 });
        song.channels.push(c);

        let back = round_trip(&song);
        let e = &back.mixer.get(0).unwrap().effects.get(0).unwrap();
        assert_eq!(e.kind, EffectKind::Patcher);
        assert_eq!(e.patcher.nodes.size(), 1);
        assert_eq!(e.patcher.nodes.get(0).unwrap().label, "in");
        assert_eq!(e.patcher.wires.len(), 1);
        assert_eq!(e.patcher.wires[0].to, 1);
        assert_eq!(e.patcher.published[0].name, "cutoff");
        assert_eq!(e.patcher.surface[0].name, "knob");
        assert_eq!(e.patcher.zones[0].play_key, 60);
        assert_eq!(e.patcher.output_x, 99.0);

        let c = back.channels.get(0).unwrap();
        assert!((c.misc.echo.feedback - 0.5).abs() < 1e-6);
        assert_eq!(c.misc.echo.echoes, 2);
        assert_eq!(c.misc.velocity.mid, 80);
        assert!((c.misc.key.pan - 0.25).abs() < 1e-6);
        assert_eq!(c.layer.children, vec![1, 2]);
        assert!(c.layer.random);
        assert_eq!(c.simple_pad.index, 3);
        assert_eq!(c.simple_pad.mode, 1);
        assert_eq!(c.ara.plugin_name, "Melodyne");
        assert_eq!(c.poly_edit, vec![1, 2, 3]);
        assert_eq!(c.sampler.warp.len(), 1);
        assert_eq!(c.sampler.warp[0].seconds, 1.5);
        assert_eq!(c.sampler.warp[0].beats, 0.75);
    }

    #[test]
    fn clip_follow_mixer_view_and_playlist_performance() {
        use lynx_core::song::links::{AutomationLane, Motion, Press, Sync, TrackPerformance};
        use lynx_core::song::playlist::TrackVersion;
        use lynx_core::song::project::{ClipFollow, FollowKind, SessionCue, SessionMixerView};

        let mut song = Song::default();
        let mut grid = ClipGrid::default();
        grid.mixer_view = SessionMixerView { shown: false, io: false, sends: true, volume: false, track_options: true, returns: false, crossfader: true };
        grid.cue = SessionCue { cue_mode: true, out: 4, out_mode: OutputMode::MonoLeft, volume: 0.5 };
        grid.scenes.push(ClipGridScene {
            name: "S".into(),
            follow: ClipFollow { enabled: true, a: FollowKind::Next, b: FollowKind::Stop, chance_a: 30, iterations: 2, ticks: 480, ..ClipFollow::default() },
            ..ClipGridScene::default()
        });
        grid.slots.push(ClipGridSlot {
            scene: 0,
            follow: ClipFollow { enabled: true, a: FollowKind::Jump, jump_a: 2, ..ClipFollow::default() },
            ..ClipGridSlot::default()
        });
        song.clip_grid = Some(grid);

        let mut track = PlaylistTrack::default();
        track.performance = TrackPerformance { press: Press::Latch, motion: Motion::Random, trigger_sync: Sync::Beat, queue: true, tolerant: true, position_sync: Sync::FourBeats };
        track.lanes.push(AutomationLane { automation: 2, height: 40 });
        track.versions.push(TrackVersion { name: "v".into(), lanes: vec![AutomationLane { automation: 3, height: 50 }], ..TrackVersion::default() });
        song.playlist_tracks.push(track);

        let back = round_trip(&song);
        let grid = back.clip_grid.as_ref().unwrap();
        assert!(!grid.mixer_view.shown);
        assert!(grid.mixer_view.track_options);
        assert!(grid.mixer_view.crossfader);
        assert!(grid.cue.cue_mode);
        assert_eq!(grid.cue.out_mode, OutputMode::MonoLeft);
        assert!(grid.scenes[0].follow.enabled);
        assert_eq!(grid.scenes[0].follow.a, FollowKind::Next);
        assert_eq!(grid.scenes[0].follow.chance_a, 30);
        assert_eq!(grid.slots[0].follow.a, FollowKind::Jump);
        assert_eq!(grid.slots[0].follow.jump_a, 2);

        let t = &back.playlist_tracks[0];
        assert_eq!(t.performance.press, Press::Latch);
        assert_eq!(t.performance.motion, Motion::Random);
        assert_eq!(t.performance.trigger_sync, Sync::Beat);
        assert!(t.performance.queue && t.performance.tolerant);
        assert_eq!(t.lanes[0].automation, 2);
        assert_eq!(t.lanes[0].height, 40);
        assert_eq!(t.versions[0].lanes[0].automation, 3);
    }

    #[test]
    fn pattern_channel_loops() {
        let mut song = Song::default();
        let mut pattern = Pattern { name: "P".into(), ..Pattern::default() };
        pattern.channel_loops.push(lynx_core::song::pattern::ChannelLoop { channel: 2, setting: 3 });
        song.patterns.push(pattern);
        let back = round_trip(&song);
        assert_eq!(back.patterns[0].channel_loops.len(), 1);
        assert_eq!(back.patterns[0].channel_loops[0].channel, 2);
        assert_eq!(back.patterns[0].channel_loops[0].setting, 3);
    }

    #[test]
    fn pattern_events_markers_modulators_and_initial_values() {
        use lynx_core::song::automation::{AutomationTarget, AutomationTargetKind, PatternEvent};
        use lynx_core::song::links::{ModKind, ModRoute, ModShape, Modulator};
        use lynx_core::song::marker::Marker;
        use lynx_core::song::song::InitialValue;

        let mut song = Song::default();
        let mut pattern = Pattern { name: "P".into(), ..Pattern::default() };
        pattern.events.push(PatternEvents {
            target: AutomationTarget { kind: AutomationTargetKind::ChannelParam, index: 1, slot: 2, param: 3 },
            events: vec![PatternEvent { tick: 0, value: 0.25 }, PatternEvent { tick: 240, value: 0.75 }],
        });
        pattern.markers.push(Marker {
            tick: 0,
            name: "M".into(),
            numerator: 4,
            denominator: 4,
            action: 0,
            key_root: -1,
            key_fl_scale: -2,
            notes: "note".into(),
        });
        pattern.auto_notes.push(Note { start: 0, key: 60, ..Note::default() });
        song.patterns.push(pattern);

        song.modulators.push(Modulator {
            name: "LFO".into(),
            shape: ModShape::Square,
            kind: ModKind::Envelope,
            hz: 2.5,
            steps: vec![0.5, 1.0],
            routes: vec![ModRoute {
                target: AutomationTarget { kind: AutomationTargetKind::MixerVolume, index: 2, slot: 0, param: 0 },
                depth: 0.5,
                base: 0.25,
            }],
            ..Modulator::default()
        });
        song.initial_values.push(InitialValue {
            target: AutomationTarget { kind: AutomationTargetKind::Tempo, index: 0, slot: 0, param: 0 },
            value: 0.75,
        });

        let back = round_trip(&song);
        let p = &back.patterns[0];
        assert_eq!(p.events.len(), 1);
        assert_eq!(p.events[0].target.kind, AutomationTargetKind::ChannelParam);
        assert_eq!(p.events[0].events.len(), 2);
        assert!((p.events[0].events[1].value - 0.75).abs() < 1e-6);
        assert_eq!(p.markers.len(), 1);
        assert_eq!(p.markers[0].notes, "note");
        assert_eq!(p.auto_notes.size(), 1);

        assert_eq!(back.modulators.len(), 1);
        let m = &back.modulators[0];
        assert_eq!(m.name, "LFO");
        assert_eq!(m.shape, ModShape::Square);
        assert_eq!(m.kind, ModKind::Envelope);
        assert_eq!(m.steps, vec![0.5, 1.0]);
        assert_eq!(m.routes.len(), 1);
        assert_eq!(m.routes[0].target.kind, AutomationTargetKind::MixerVolume);
        assert!((m.routes[0].depth - 0.5).abs() < 1e-6);

        assert_eq!(back.initial_values.len(), 1);
        assert_eq!(back.initial_values[0].target.kind, AutomationTargetKind::Tempo);
        assert!((back.initial_values[0].value - 0.75).abs() < 1e-6);
    }

    #[test]
    fn rack_document_bus_heads_and_misc_levels() {
        use lynx_core::song::mixer::{
            BusHead, EffectKind, RackChain, RackDoc, RackKind, RackMapping, RackTarget, RackVariation,
        };

        let mut song = Song::default();
        let mut rack = RackDoc { kind: RackKind::Instrument, name: "Keys".into(), drum: true, ..RackDoc::default() };
        let mut chain = RackChain { name: "Pad".into(), colour: 3, solo: true, receive: 36, play: 60, choke: 1, audio_to: 0, ..RackChain::default() };
        chain.nodes = vec![0, 5];
        chain.sends = vec![lynx_core::song::mixer::RackSend { level: 0.5, on: true }];
        rack.chains.push(chain);
        rack.returns.push(RackChain { name: "Verb".into(), ..RackChain::default() });
        rack.macros[0].name = "Cutoff".into();
        rack.macros[0].value = 64.0;
        rack.macros[0].default_value = 32.0;
        rack.macros[0].mappings.push(RackMapping { target: RackTarget::Param, node: 0, chain: -1, param: 2, min: 0.1, max: 0.9 });
        let mut variation = RackVariation { name: "Bright".into(), ..RackVariation::default() };
        variation.values[0] = 80.0;
        variation.values[1] = -1.0;
        variation.has[0] = true;
        rack.variations.push(variation);
        rack.selected_variation = 0;
        rack.morph_on = true;
        let mut patcher = PatcherDoc::default();
        let mut node = PatchNode { label: "split".into(), ..PatchNode::default() };
        node.bus_heads.push(BusHead {
            bus: 2,
            gain: 0.75,
            head: Some(EffectSlot { kind: EffectKind::Utility, ..EffectSlot::default() }),
        });
        patcher.nodes.push(node);
        patcher.rack.push(rack);
        let effect = EffectSlot { kind: EffectKind::Patcher, patcher, ..EffectSlot::default() };
        let mut track = MixerTrack::default();
        track.effects.push(effect);
        song.mixer.push(track);

        let mut c = ChannelDef::default();
        c.misc.levels.pan = 0.25;
        c.misc.levels.volume = 1.5;
        c.misc.levels.mod_x = -0.5;
        song.channels.push(c);

        let json = to_json(&song, true);
        assert!(json.contains("\"busHeads\""), "{json}");
        assert!(json.contains("\"rack\""), "{json}");
        assert!(json.contains("\"levels\":[0.25,1.5,-0.5,0]"), "{json}");
        let back = from_json(&json).unwrap();

        let e = back.mixer.get(0).unwrap().effects.get(0).unwrap();
        assert_eq!(e.patcher.nodes.get(0).unwrap().bus_heads.len(), 1);
        let head = &e.patcher.nodes.get(0).unwrap().bus_heads[0];
        assert_eq!(head.bus, 2);
        assert!((head.gain - 0.75).abs() < 1e-6);
        assert_eq!(head.head.as_ref().unwrap().kind, EffectKind::Utility);
        assert_eq!(e.patcher.rack.len(), 1);
        let rack = &e.patcher.rack[0];
        assert_eq!(rack.kind, RackKind::Instrument);
        assert!(rack.drum);
        assert_eq!(rack.chains.len(), 1);
        assert_eq!(rack.chains[0].name, "Pad");
        assert_eq!(rack.chains[0].nodes, vec![0]);
        assert_eq!(rack.chains[0].sends.len(), 1);
        assert_eq!(rack.returns.len(), 1);
        assert_eq!(rack.macros[0].name, "Cutoff");
        assert_eq!(rack.macros[0].mappings.len(), 1);
        assert_eq!(rack.variations.len(), 1);
        assert!(rack.variations[0].has[0] && !rack.variations[0].has[1]);
        assert_eq!(rack.selected_variation, 0);
        assert!(rack.morph_on);

        let levels = &back.channels.get(0).unwrap().misc.levels;
        assert!((levels.pan - 0.25).abs() < 1e-6);
        assert!((levels.volume - 1.5).abs() < 1e-6);
        assert!((levels.mod_x + 0.5).abs() < 1e-6);
    }

    #[test]
    fn cpp_playlist_versions_clip_notes_and_clip_grid() {
        // C++ shapes: versions in a root row (active holds only its name), clip notes by saved
        // index, and clip-grid entries carrying their slot fields with the clip in an array.
        let json = r#"{"format":"lynx-project","version":1,"bpm":120,
          "playlist":[[0,0,0,960,0,0,-1]],
          "playlistClipNotes":[[0,"main note"]],
          "playlistTracks":[[0,"Drums",false]],
          "playlistTrackVersions":[{"track":0,"active":1,"arrangement":2,"versions":[
            {"name":"old","clips":[[0,0,0,480,0,0,-1]],"playlistClipNotes":[[0,"old note"]],
             "lanes":[[3,40]],"chain":[]},
            {"name":"new"}]}],
          "playlistTrackLocks":[[0,1,120]],
          "playlistOwnClips":[0],
          "playlistTrackNotes":[[0,"track note"]],
          "clipGrid":{"quant":5,"cue":{"mode":true,"out":2,"outMode":1,"volume":0.5},
            "scenes":[{"name":"S","follow":[true,4,1,30,0,0,0,true,2,480]}],
            "clips":[{"scene":0,"name":"Slot","legato":true,"loop":false,"groove":7,
                      "follow":[true,9,0,0,0,2,0,true,1,960],
                      "clip":[[0,0,0,960,0,0,-1]]}]}}"#;
        let (song, _) = from_json_with_version(json).unwrap();
        assert_eq!(song.clip_notes, vec!["main note".to_string(), "old note".to_string()]);
        assert_eq!(song.playlist[0].note, 1);
        let t = &song.playlist_tracks[0];
        assert_eq!(t.versions.len(), 2);
        assert_eq!(t.active_version, 1);
        assert_eq!(t.version_arrangement, 2);
        assert_eq!(t.versions[0].clips[0].note, 2);
        assert_eq!(t.versions[0].lanes[0].automation, 3);
        assert!(t.versions[0].has_chain);
        assert_eq!(t.versions[1].name, "new");
        assert!(t.versions[1].clips.is_empty());
        assert!(t.locked_to_content && t.locked_height == 120 && t.own_clips);
        assert_eq!(t.notes, "track note");

        let grid = song.clip_grid.as_ref().unwrap();
        assert!(grid.cue.cue_mode && grid.cue.out == 2);
        assert_eq!(grid.slots.len(), 1);
        assert!(grid.slots[0].legato && !grid.slots[0].r#loop);
        assert_eq!(grid.slots[0].groove, 7);
        assert_eq!(grid.slots[0].follow.a, FollowKind::Jump);
        assert_eq!(grid.clips.len(), 1);
        assert_eq!(grid.clips[0].grid_slot, 0);
        assert_eq!(grid.scenes[0].follow.a, FollowKind::Next);

        // And this port's own shapes round-trip the same fields.
        let mut own = Song::default();
        own.clip_notes = vec!["hello".into()];
        own.playlist.push(Clip { pattern: 0, track: 0, start: 0, length: 960, note: 1, ..Clip::default() });
        let mut track = PlaylistTrack::default();
        track.locked_height = 90;
        track.own_clips = true;
        track.version_arrangement = 1;
        track.versions.push(TrackVersion { name: "v".into(), ..TrackVersion::default() });
        own.playlist_tracks.push(track);
        let back = round_trip(&own);
        assert_eq!(back.clip_notes, vec!["hello".to_string()]);
        assert_eq!(back.playlist[0].note, 1);
        assert_eq!(back.playlist_tracks[0].locked_height, 90);
        assert!(back.playlist_tracks[0].own_clips);
        assert_eq!(back.playlist_tracks[0].version_arrangement, 1);
    }

    #[test]
    fn modulators_split_vcas_mixsnapshots_sfmod_and_held_notes() {
        use lynx_core::song::links::{ModKind, ModRoute, ModShape, Modulator};
        use lynx_core::song::mixer::{MixSnapshot, MixSnapshotInsert, MixerSend, Vca};

        let mut song = Song::default();
        song.soundfont_mod_base_real = true;

        // Mixed modulators: LFO stays in "modulators", Envelope goes to "modulators190ox" with "at".
        song.modulators.push(Modulator {
            name: "LFO 1".into(),
            shape: ModShape::Sine,
            sync: true,
            beats: 2.0,
            routes: vec![ModRoute { target: AutomationTarget { kind: AutomationTargetKind::ChannelVolume, index: 0, slot: 0, param: 0 }, depth: 0.5, base: -1.0 }],
            ..Modulator::default()
        });
        song.modulators.push(Modulator {
            name: "Env".into(),
            kind: ModKind::Envelope,
            attack: 10.0,
            decay: 200.0,
            sustain: 0.7,
            release: 300.0,
            gain: 1.5,
            steps: vec![0.0, 1.0, -1.0],
            glide: 0.2,
            smooth: 0.1,
            macro_value: 0.8,
            routes: vec![ModRoute { target: AutomationTarget { kind: AutomationTargetKind::ChannelPan, index: 1, slot: 0, param: 0 }, depth: 0.25, base: 0.4 }],
            ..Modulator::default()
        });

        song.vcas.push(Vca { name: "Drums".into(), colour: 0xFF112233, level: 0.7, muted: true, members: vec![1, 2], parent: -1 });
        song.mix_snapshots.push(MixSnapshot {
            name: "A".into(),
            inserts: vec![MixSnapshotInsert {
                track: 1,
                volume: 0.8,
                pan: -0.2,
                stereo: 0.5,
                muted: false,
                to_master: true,
                master_level: 1.0,
                sends: vec![MixerSend { target: 2, level: 0.6, pre: true }],
            }],
        });
        song.mix_snapshot_current = 0;
        song.mix_snapshot_previous = -1;

        // Held note: held flag is stored out-of-band as heldNotes indices.
        let mut p = Pattern { name: "held".into(), length_ticks: 960, ..Pattern::default() };
        p.notes.push(Note { start: 0, length: 120, channel: 0, key: 60, velocity: 1.0, held: true, ..Note::default() });
        p.notes.push(Note { start: 120, length: 120, channel: 0, key: 64, velocity: 1.0, held: false, ..Note::default() });
        song.patterns.push(p);

        let json = to_json(&song, false);
        // C++ format: LFOs in "modulators", others in "modulators190ox", macro name is "macro".
        let root = parse(&json).unwrap();
        let mods = get(&root, "modulators").unwrap();
        let more = get(&root, "modulators190ox").unwrap();
        assert_eq!(list(Some(mods)).len(), 1);
        assert_eq!(list(Some(more)).len(), 1);
        let more0 = &list(Some(more))[0];
        assert!(get(more0, "macro").is_some());
        assert!(get(more0, "macroValue").is_none());
        assert_eq!(as_i64(get(more0, "at"), -1), 1); // original index preserved
        // Route base is written only when >= 0.
        let routes = list(get(more0, "routes"));
        let Json::Array(r0) = &routes[0] else { panic!("route"); };
        assert_eq!(r0.len(), 6); // has base

        let back = from_json(&json).unwrap();
        assert!(back.soundfont_mod_base_real);
        assert_eq!(back.modulators.len(), 2);
        assert_eq!(back.modulators[0].name, "LFO 1");
        assert_eq!(back.modulators[0].kind, ModKind::Lfo);
        assert_eq!(back.modulators[1].name, "Env");
        assert_eq!(back.modulators[1].kind, ModKind::Envelope);
        assert!((back.modulators[1].macro_value - 0.8).abs() < 1e-4);
        assert!((back.modulators[1].routes[0].base - 0.4).abs() < 1e-4);

        assert_eq!(back.vcas.len(), 1);
        assert_eq!(back.vcas[0].name, "Drums");
        assert_eq!(back.vcas[0].members, vec![1, 2]);
        assert!(back.vcas[0].muted);
        assert_eq!(back.mix_snapshots.len(), 1);
        assert_eq!(back.mix_snapshots[0].name, "A");
        assert_eq!(back.mix_snapshots[0].inserts[0].sends[0].target, 2);
        assert!(back.mix_snapshots[0].inserts[0].sends[0].pre);

        assert!(back.patterns[0].notes[0].held);
        assert!(!back.patterns[0].notes[1].held);

        // Back-compat: accept the old "macroValue" name and a route without base.
        let compat = r#"{"format":"lynx-project","version":1,"modulators190ox":[
            {"name":"M","shape":0,"sync":true,"beats":1,"hz":1,"phase":0,"unipolar":false,"seed":1,
             "kind":2,"routes":[["channelVolume",0,0,0,0.5]],"macroValue":0.3,
             "attack":1,"decay":2,"sustain":0.5,"release":3,"gain":0,"steps":[],"glide":0,"smooth":0}
        ]}"#;
        let (compat_song, _) = from_json_with_version(compat).unwrap();
        assert_eq!(compat_song.modulators.len(), 1);
        assert!((compat_song.modulators[0].macro_value - 0.3).abs() < 1e-4);
        assert!((compat_song.modulators[0].routes[0].base - (-1.0)).abs() < 1e-4);
        // absent sfModBase190he means false (C++ default for old files)
        assert!(!compat_song.soundfont_mod_base_real);
    }

    #[test]
    fn clip_envelopes_extended_clip_fields_and_follow_chords() {
        let mut song = Song::default();
        let mut ch = ChannelDef::default();
        ch.name = "Bass".into();
        ch.follow_chords = 2; // followBass
        song.channels.push(ch);
        song.patterns.push(Pattern::default());
        song.grooves.grooves.push(Groove { id: 42, name: "Swing".into(), ..Groove::default() });

        // Unused envelope at index 0 should be pruned by clipenv::used_order; active envelope at index 1
        // should be remapped to index 0 on save.
        song.clip_envelopes.push(ClipEnvelope {
            volume: vec![AutomationPoint { tick: 0, value: 0.5, tension: 0.0, mode: 0 }],
            ..ClipEnvelope::default()
        });
        song.clip_envelopes.push(ClipEnvelope {
            volume: vec![
                AutomationPoint { tick: 480, value: 0.25, tension: 0.0, mode: 0 },
                AutomationPoint { tick: 0, value: 0.75, tension: 0.3, mode: AutomationPoint::LEGACY_CURVE },
            ],
            pan: vec![AutomationPoint { tick: 0, value: 0.5, tension: -0.25, mode: 2 }],
            shown: 1,
        });

        song.playlist.push(Clip {
            kind: ClipKind::Audio,
            channel: 0,
            start: 0,
            length: 960,
            uid: 0x1234_5678_9abc_def0,
            fade_in_tension: 0.4,
            fade_out_tension: -0.2,
            linear_fades: 2,
            fl_fade_flags: 0x15,
            fade_curve: 3,
            follow_key: true,
            key_shift: -5,
            envelope: 1,
            ghosts_hidden: true,
            ..Clip::default()
        });
        song.playlist.push(Clip {
            kind: ClipKind::Pattern,
            pattern: 0,
            start: 960,
            length: 960,
            groove: 42,
            ..Clip::default()
        });

        let json = to_json(&song, true);
        assert!(json.contains("\"clipEnvelopes\""), "{json}");
        assert!(json.contains("\"followChords\":2"), "{json}");

        let back = from_json(&json).unwrap();
        assert_eq!(back.channels[0].follow_chords, 2);
        // Only the used envelope was written and it was remapped to 0.
        assert_eq!(back.clip_envelopes.len(), 1);
        assert_eq!(back.clip_envelopes[0].shown, 1);
        assert_eq!(back.clip_envelopes[0].volume.len(), 2);
        // Sorted by tick on load; legacyCurve preserved for 3-element point with non-zero tension.
        assert_eq!(back.clip_envelopes[0].volume[0].tick, 0);
        assert_eq!(back.clip_envelopes[0].volume[0].mode, AutomationPoint::LEGACY_CURVE);
        assert_eq!(back.clip_envelopes[0].volume[1].tick, 480);
        assert_eq!(back.clip_envelopes[0].pan[0].mode, 2);

        let c0 = &back.playlist[0];
        assert_eq!(c0.uid, 0x1234_5678_9abc_def0);
        assert!((c0.fade_in_tension - 0.4).abs() < 1e-4);
        assert!((c0.fade_out_tension + 0.2).abs() < 1e-4);
        assert_eq!(c0.linear_fades, 2);
        assert_eq!(c0.fl_fade_flags, 0x15);
        assert_eq!(c0.fade_curve, 3);
        assert!(c0.follow_key);
        assert_eq!(c0.key_shift, -5);
        assert_eq!(c0.envelope, 0);
        assert!(c0.ghosts_hidden);

        assert_eq!(back.playlist[1].groove, 42);
    }

    // C++ Main.cpp: stand-ins and a freeze travel with the channel; each freeze kind keeps its key.
    #[test]
    fn stand_ins_and_freeze_members() {
        let mut song = Song::default();
        let mut plain = ChannelDef::default();
        plain.name = "Ana".into();
        plain.stand_ins.push(StandIn {
            pattern: 0x1234_5678_9abc_def0,
            r#loop: true,
            path: "/stems/ana.wav".into(),
            source_hash: "h1".into(),
            length_ticks: 480,
            plugin: "Serum".into(),
            by: "Rui".into(),
        });
        plain.freeze = FreezeState {
            stems: plain.stand_ins.clone(),
            source: "mic".into(),
            insert: 0,
            levels: false,
        };
        song.channels.push(plain);

        let mut track = ChannelDef::default();
        track.name = "Rui".into();
        track.freeze = FreezeState {
            stems: vec![StandIn { path: "/stems/rui.wav".into(), ..Default::default() }],
            source: "out".into(),
            insert: 3,
            levels: false, // ignored under trackFreeze, same as the C++ writer
        };
        song.channels.push(track);

        let mut levels = ChannelDef::default();
        levels.name = "Host".into();
        levels.freeze = FreezeState {
            stems: vec![StandIn { path: "/stems/host.wav".into(), ..Default::default() }],
            source: "bus".into(),
            insert: 0,
            levels: true,
        };
        song.channels.push(levels);

        let json = to_json(&song, true);
        assert!(json.contains("\"standIns\""), "{json}");
        assert!(json.contains("\"freeze\":"), "{json}");
        assert!(json.contains("\"trackFreeze\""), "{json}");
        assert!(json.contains("\"levelsFreeze\""), "{json}");
        let back = from_json(&json).unwrap();
        assert_eq!(back.channels[0].stand_ins, song.channels[0].stand_ins);
        assert_eq!(back.channels[0].freeze, song.channels[0].freeze);
        assert_eq!(back.channels[1].freeze, song.channels[1].freeze);
        assert_eq!(back.channels[1].freeze.insert, 3);
        assert_eq!(back.channels[2].freeze, song.channels[2].freeze);
        assert!(back.channels[2].freeze.levels);

        // A stand-in with no path is not a stem: the reader drops it.
        let raw = r#"{"format":"lynx-project","version":1,"channels":[{"name":"x","standIns":[{"path":""},{"path":"/ok.wav","length":-5}]}]}"#;
        let c = from_json(raw).unwrap();
        assert_eq!(c.channels[0].stand_ins.len(), 1);
        assert_eq!(c.channels[0].stand_ins[0].path, "/ok.wav");
        assert_eq!(c.channels[0].stand_ins[0].length_ticks, 0);
    }

    // C++ Main.cpp: the option and every arrangement's blocks are saved; a project without them has neither.
    #[test]
    fn pattern_blocks_and_arrangement_blocks_round_trip() {
        use lynx_core::song::meter::PPQ;
        use lynx_core::song::patternblocks;

        let mut song = Song::default();
        let plain = to_json(&song, true);
        assert!(!plain.contains("patternBlocks"), "{plain}");
        assert!(!plain.contains("\"blocks\""), "{plain}");

        song.patterns.push(Pattern { name: "P1".into(), length_ticks: 4 * 4 * PPQ, ..Pattern::default() });
        song.pattern_blocks_on = true;
        assert!(patternblocks::place(&mut song, 0, 0));
        assert!(patternblocks::place(&mut song, 0, 4 * 4 * PPQ));
        assert!(patternblocks::set_muted(&mut song, 1, true));
        song.add_arrangement("Second", false);
        assert!(patternblocks::place(&mut song, 0, 2 * 4 * PPQ));
        song.select_arrangement(0);

        let json = to_json(&song, true);
        assert!(json.contains("\"patternBlocks\":true"), "{json}");
        assert!(json.contains("\"blocks\""), "{json}");
        let back = from_json(&json).unwrap();
        assert!(back.pattern_blocks_on);
        assert_eq!(back.blocks, song.blocks);
        assert_eq!(back.blocks.len(), 2);
        assert!(back.blocks[1].muted);
        assert_eq!(back.arrangements.len(), 2);
        assert_eq!(back.arrangements[1].blocks, song.arrangements[1].blocks);
        assert_eq!(back.arrangements[1].blocks.len(), 1);
        assert!(back.arrangements[0].blocks.is_empty());

        let plain_back = from_json(&plain).unwrap();
        assert!(!plain_back.pattern_blocks_on);
        assert!(plain_back.blocks.is_empty());
    }
}
